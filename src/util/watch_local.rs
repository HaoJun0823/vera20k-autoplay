//! Private loopback development transport. One bounded length-prefixed
//! request/reply at a time. No public session, fog filtering or asset stream.
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::io::{self,Read,Write};
pub const MAX_REQUEST:usize=16*1024;
pub const MAX_RESPONSE:usize=10*1024*1024;
/// Private same-build full native frame. Binary tail, not JSON/base64.
pub const MAX_NATIVE_FRAME:usize=256*1024*1024;
pub const MAX_NATIVE_COMMANDS:usize=32;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeHeader {
    pub kind:String,
    pub instance:u64,
    pub generation:u64,
    pub tick:u64,
    pub phase:String,
    pub length:usize,
    pub sha256:Option<String>,
    pub reason:Option<String>,
}

#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub token:String,
    pub instance:u64,
    pub command:Command,
}
#[derive(Debug,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum Command {
    Snapshot,
    NativeSnapshot {known_generation:u64,known_tick:u64,known_sha256:Option<String>},
    Order {generation:u64,order:Value},
    Admin {generation:u64,action:AdminAction},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum AdminAction { Pause, Resume, Save, Checkpoint, Stop }
impl AdminAction {
    pub fn as_str(self) -> &'static str {
        match self { Self::Pause=>"pause", Self::Resume=>"resume", Self::Save=>"save", Self::Checkpoint=>"checkpoint", Self::Stop=>"stop" }
    }
}
pub fn write<T:Serialize>(stream:&mut impl Write,value:&T,cap:usize)->io::Result<()> {
    let bytes=serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.is_empty() || bytes.len()>cap {
        return Err(io::Error::new(io::ErrorKind::InvalidData,"local view record size"));
    }
    stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
    stream.write_all(&bytes)?;
    stream.flush()
}
pub fn read<T:serde::de::DeserializeOwned>(stream:&mut impl Read,cap:usize)->io::Result<T> {
    let mut size=[0;4];stream.read_exact(&mut size)?;
    let n=u32::from_be_bytes(size) as usize;
    if n==0 || n>cap {return Err(io::Error::new(io::ErrorKind::InvalidData,"local view record size"));}
    let mut bytes=vec![0;n];stream.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}
pub fn valid_token(token:&str)->bool {
    (16..=128).contains(&token.len()) && token.bytes().all(|b|b.is_ascii_alphanumeric() || b==b'-' || b==b'_')
}
#[cfg(all(test,tests_util))]
mod tests {
    use super::*;
    #[test]
    fn local_admin_is_a_typed_bounded_allowlist() {
        let r=Request{token:"local-demo-123456789".into(),instance:8,
            command:Command::Admin{generation:2,action:AdminAction::Pause}};
        let mut buf=Vec::new();write(&mut buf,&r,MAX_REQUEST).unwrap();
        let decoded:Request=read(&mut buf.as_slice(),MAX_REQUEST).unwrap();
        assert!(matches!(decoded.command,Command::Admin{generation:2,action:AdminAction::Pause}));
        assert!(serde_json::from_value::<Command>(serde_json::json!({
            "kind":"admin","generation":2,"action":"kill_worker"
        })).is_err());
    }

    #[test]
    fn bounded_records_round_trip_and_reject_truncation() {
        let r=Request{token:"local-demo-123456789".into(),instance:8,
            command:Command::Order{generation:2,order:serde_json::json!({"action":"deploy","unit":17})}};
        let mut buf=Vec::new();write(&mut buf,&r,MAX_REQUEST).unwrap();
        let read_r:Request=read(&mut buf.as_slice(),MAX_REQUEST).unwrap();
        assert_eq!(read_r.instance,8);
        assert!(matches!(read_r.command,Command::Order{generation:2,..}));
        assert!(read::<Request>(&mut &buf[..buf.len()-1],MAX_REQUEST).is_err());
        assert!(read::<Request>(&mut &buf[..],4).is_err());
    }
}
