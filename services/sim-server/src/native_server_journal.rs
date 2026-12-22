// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Dedicated authority journal, not an ordinary player save or a socket
//! protocol. Exclusive OS file lock, bounded records, chained SHA-256 and
//! append+sync before acknowledgement. Only an incomplete final record is
//! recoverable by truncation, and only after semantic replay has succeeded.
use std::{fs::{File, OpenOptions}, io::{Read, Seek, SeekFrom, Write}, path::Path};
use serde::{Serialize, de::DeserializeOwned};
use vera20k_core::util::{save_codec, sha256::Sha256};

const MAGIC:[u8;8]=*b"V20KM001";
const HEADER:usize=16;
const DIGEST:usize=32;
const MAX_RECORD:usize=2*1024*1024;
const MAX_FILE:u64=512*1024*1024;

pub(crate) struct Journal {
    file:File,
    offset:u64,
    length:u64,
    chain:[u8;DIGEST],
    poisoned:bool,
    reading:bool,
    #[cfg(test)]
    fail_next_write:Option<usize>,
}

fn io(error:std::io::Error)->String{format!("authority journal I/O: {error}")}

fn checksum(prior:&[u8;DIGEST],header:&[u8;HEADER],body:&[u8])->[u8;DIGEST]{
    let mut hash=Sha256::new();
    hash.update(prior);hash.update(header);hash.update(body);hash.finalize()
}

pub(crate) fn encode<T:Serialize+?Sized>(value:&T)->Result<Vec<u8>,String>{
    save_codec::serialize(value).map_err(|error|format!("authority journal encode: {error:?}"))
}

fn decode<T:DeserializeOwned>(bytes:&[u8])->Result<T,String>{
    let (value,remainder)=save_codec::deserialize_with_remainder(bytes)
        .map_err(|error|format!("authority journal decode: {error:?}"))?;
    if !remainder.is_empty(){return Err("authority journal record has trailing bytes".into());}
    Ok(value)
}

impl Journal {
    pub fn create(path:&Path)->Result<Self,String>{
        let file=OpenOptions::new().read(true).write(true).create_new(true).open(path).map_err(io)?;
        file.try_lock().map_err(|e|format!("authority journal already owned or cannot lock: {e}"))?;
        // Persist the new filename as well as later record contents on Unix.
        // Windows retains file sync; directory sync is platform dependent.
        #[cfg(unix)]
        File::open(path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
            .and_then(|dir|dir.sync_all()).map_err(io)?;
        Ok(Self{file,offset:0,length:0,chain:[0;DIGEST],poisoned:false,reading:false,#[cfg(test)] fail_next_write:None})
    }

    pub fn open(path:&Path)->Result<Self,String>{
        let file=OpenOptions::new().read(true).write(true).open(path).map_err(io)?;
        file.try_lock().map_err(|e|format!("authority journal already owned or cannot lock: {e}"))?;
        let metadata=file.metadata().map_err(io)?;
        if !metadata.is_file() || metadata.len()>MAX_FILE{
            return Err("authority journal is not a bounded regular file".into());
        }
        Ok(Self{file,offset:0,length:metadata.len(),chain:[0;DIGEST],poisoned:false,reading:true,#[cfg(test)] fail_next_write:None})
    }

    /// A None at a torn tail retains offset/chain at the prior full record.
    /// Full malformed records, including checksum mismatch, are never repaired.
    pub fn read_next<T:DeserializeOwned>(&mut self)->Result<Option<T>,String>{
        if !self.reading || self.poisoned{return Err("authority journal is not reading".into());}
        let available=self.length-self.offset;
        if available==0{return Ok(None);}
        self.file.seek(SeekFrom::Start(self.offset)).map_err(io)?;
        let mut header=[0;HEADER];
        if available<HEADER as u64{
            let n=available as usize;
            self.file.read_exact(&mut header[..n]).map_err(io)?;
            let magic_len=n.min(MAGIC.len());
            if header[..magic_len]!=MAGIC[..magic_len]{
                return Err("bad authority journal tail magic".into());
            }
            return Ok(None);
        }
        self.file.read_exact(&mut header).map_err(io)?;
        if header[..8]!=MAGIC{return Err("unsupported authority journal schema or corrupt record".into());}
        let raw_len=u32::from_le_bytes(header[8..12].try_into().expect("fixed header"));
        let inverse=u32::from_le_bytes(header[12..16].try_into().expect("fixed header"));
        if inverse!=!raw_len{return Err("authority journal length header corrupted".into());}
        let len=raw_len as usize;
        if len==0 || len>MAX_RECORD{return Err("invalid authority journal record length".into());}
        let span=(HEADER+len+DIGEST) as u64;
        if available<span{return Ok(None);}
        let mut body=vec![0;len];
        self.file.read_exact(&mut body).map_err(io)?;
        let mut expected=[0;DIGEST];
        self.file.read_exact(&mut expected).map_err(io)?;
        if checksum(&self.chain,&header,&body)!=expected{
            return Err(format!("authority journal checksum mismatch at byte {}",self.offset));
        }
        let value=decode(&body)?;
        self.chain=expected;self.offset+=span;
        Ok(Some(value))
    }

    /// Never call until the record stream has been fully validated against a
    /// reconstructed native world. In particular, do not truncate on mismatch.
    pub fn finish_recovery(&mut self)->Result<bool,String>{
        if !self.reading || self.poisoned{return Err("authority journal is not recovering".into());}
        let repaired=self.offset!=self.length;
        if repaired{self.file.set_len(self.offset).map_err(io)?;}
        // A complete record from an interrupted prior writer may only be
        // in the kernel cache. Make the verified prefix durable before view.
        self.file.sync_all().map_err(io)?;
        self.file.seek(SeekFrom::Start(self.offset)).map_err(io)?;
        self.length=self.offset;self.reading=false;
        Ok(repaired)
    }

    pub fn append<T:Serialize+?Sized>(&mut self,value:&T)->Result<(),String>{
        if self.poisoned || self.reading{return Err("authority journal writer unavailable".into());}
        let body=encode(value)?;
        if body.is_empty() || body.len()>MAX_RECORD{return Err("authority journal record exceeds size limit".into());}
        let span=(HEADER+body.len()+DIGEST) as u64;
        let end=self.offset.checked_add(span).filter(|&n|n<=MAX_FILE)
            .ok_or("authority journal capacity exhausted")?;
        let mut header=[0;HEADER];header[..8].copy_from_slice(&MAGIC);
        header[8..12].copy_from_slice(&(body.len() as u32).to_le_bytes());
        header[12..16].copy_from_slice(&(!(body.len() as u32)).to_le_bytes());
        let digest=checksum(&self.chain,&header,&body);
        // From this point a failure may leave bytes on disk. No later append
        // or success acknowledgement can be issued from this writer.
        self.poisoned=true;
        #[cfg(test)]
        if let Some(bytes)=self.fail_next_write.take(){
            let record=[header.as_slice(),body.as_slice(),digest.as_slice()].concat();
            self.file.write_all(&record[..bytes.min(record.len())]).map_err(io)?;
            self.file.sync_all().map_err(io)?;
            return Err("injected ambiguous journal write result".into());
        }
        self.file.write_all(&header).and_then(|()|self.file.write_all(&body))
            .and_then(|()|self.file.write_all(&digest)).and_then(|()|self.file.sync_all()).map_err(io)?;
        self.offset=end;self.length=end;self.chain=digest;self.poisoned=false;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn inject_write_failure(&mut self,bytes:usize){self.fail_next_write=Some(bytes);}

    pub fn reserve_frame(&self)->Result<(),String>{
        // A conservative bound for a Commit or Fault record, before mutate.
        if self.poisoned || self.reading || self.offset>MAX_FILE-(MAX_RECORD+HEADER+DIGEST) as u64{
            return Err("no journal capacity for the next native frame".into());
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{path::PathBuf, sync::atomic::{AtomicU64,Ordering}};
    static NEXT:AtomicU64=AtomicU64::new(0);
    pub(crate) struct TempDir(pub PathBuf);
    impl TempDir {
        pub fn new()->Self{
            let n=NEXT.fetch_add(1,Ordering::Relaxed);
            let path=std::env::temp_dir().join(format!("vera20k-12m-{}-{n}-{:?}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir(&path).unwrap();Self(path)
        }
    }
    impl Drop for TempDir{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}

    #[test]
    fn native_server_journal_lock_chain_and_incomplete_tail(){
        let tmp=TempDir::new();let path=tmp.0.join("session");
        let mut j=Journal::create(&path).unwrap();
        j.append(&17u64).unwrap();j.append(&29u64).unwrap();
        assert!(Journal::open(&path).is_err());
        drop(j);
        let committed_len=std::fs::metadata(&path).unwrap().len();
        OpenOptions::new().append(true).open(&path).unwrap().write_all(&MAGIC[..5]).unwrap();
        let mut recovered=Journal::open(&path).unwrap();
        assert_eq!(recovered.read_next::<u64>().unwrap(),Some(17));
        assert_eq!(recovered.read_next::<u64>().unwrap(),Some(29));
        assert_eq!(recovered.read_next::<u64>().unwrap(),None);
        assert!(recovered.finish_recovery().unwrap());
        assert_eq!(std::fs::metadata(&path).unwrap().len(),committed_len);
        recovered.append(&31u64).unwrap();drop(recovered);
        let mut again=Journal::open(&path).unwrap();
        for n in [17,29,31]{assert_eq!(again.read_next::<u64>().unwrap(),Some(n));}
        assert!(again.read_next::<u64>().unwrap().is_none());
        assert!(!again.finish_recovery().unwrap());
    }

    #[test]
    fn native_server_journal_full_corrupt_record_never_truncates(){
        let tmp=TempDir::new();let path=tmp.0.join("session");
        let mut journal=Journal::create(&path).unwrap();
        journal.append(&17u64).unwrap();journal.append(&29u64).unwrap();drop(journal);
        let mut bytes=std::fs::read(&path).unwrap();let last=bytes.len()-1;bytes[last]^=1;
        std::fs::write(&path,&bytes).unwrap();
        let mut recovered=Journal::open(&path).unwrap();
        assert_eq!(recovered.read_next::<u64>().unwrap(),Some(17));
        assert!(recovered.read_next::<u64>().is_err());drop(recovered);
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
    }
}
