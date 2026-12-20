// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Local, trusted diagnostic feed. Only the coordinator serializes/writes;
//! each owner publishes a capped latest sample via an existing mailbox.
use std::io::{self, BufRead, BufWriter, Write};
const MAX_CAPTURE_BYTES:u64=512*1024*1024;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;
use vera20k_authority::{LoadConfig, RunConfig};
use vera20k_authority::native_probe::joint::JointFederation;
use vera20k_authority::topology::Grid;
use vera20k_authority::battle_view::{Snapshot,Scope};

fn frame(out:&mut impl Write, snapshot:&Snapshot, sequence:u64, stopped:&[bool], homes:&[Vec<usize>])->io::Result<()>{
    // No names or untrusted strings are interpolated. Native IDs are decimal
    // strings so JS cannot truncate a u64. Category is a closed native enum.
    write!(out,"{{\"sequence\":{sequence},\"regions\":[")?;
    for (i,s) in snapshot.regions.iter().enumerate(){
        if i!=0 {write!(out,",")?;}
        write!(out,"{{\"region\":{},\"frame\":{},\"tick\":{},\"scanned\":{},\"matched\":{},\"partial\":{},\"rows\":[",
            s.region,s.frame,s.tick,s.scanned,s.matched,s.partial())?;
        for (j,r) in s.rows.iter().enumerate(){
            if j!=0 {write!(out,",")?;}
            let info=r.observer.ok_or_else(||io::Error::other("observer row missing live metadata"))?;
            write!(out,"[\"{}\",{},{},",r.local_id,r.world.u,r.world.v)?;
            match r.local_slot.and_then(|slot|homes.get(s.region)?.get(slot)).copied() {
                Some(player)=>write!(out,"{player}")?, None=>write!(out,"null")?,
            }
            write!(out,",\"{:?}\",{},{},{}]",info.category,info.health,info.strength,r.type_index)?;
        }
        write!(out,"]}}")?;
    }
    write!(out,"],\"stopped\":[")?;
    for (i,stop) in stopped.iter().enumerate(){
        if i!=0 {write!(out,",")?;}
        write!(out,"{stop}")?;
    }
    write!(out,"],\"pending\":[")?;
    for (i,r) in snapshot.pending.iter().enumerate(){
        if i!=0 {write!(out,",")?;}
        write!(out,"{r}")?;
    }
    writeln!(out,"]}}")?;
    out.flush()
}

pub fn run(loads:Vec<LoadConfig>,grid:Grid,config:RunConfig,out:&Path,native_view:bool)->Result<(),String>{
    let latest=vera20k_authority::native_view::Latest::default();
    let mut joint=if native_view {
        JointFederation::launch_native_observer(loads,config,grid,latest.clone())?
    } else {JointFederation::launch_observer(loads,config,grid)?};
    let mut homes=vec![Vec::new();grid.count()];
    for p in joint.players(){homes[p.seat.region].push(p.seat.global_id);}
    let mut query=None;
    for _ in 0..40{
        match joint.subscribe_observer(){
            Ok(q)=>{query=Some(q);break;},
            Err(_)=>std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let query=query.ok_or("observer subscription remained busy")?;
    if query.scope!=Scope::LiveStored {return Err("invalid observer scope".into());}
    // Stop is optional. Input EOF alone does not stop the run; a viewer
    // disconnect is deliberately not a frame-driving event.
    let (stop_tx,stop_rx)=mpsc::sync_channel(1);
    let _stop_reader=std::thread::spawn(move ||{
        for line in io::stdin().lock().lines().map_while(Result::ok){
            if line.trim()=="stop" {let _=stop_tx.try_send(());break;}
        }
    });
    let mut sequence=0u64;
    let mut previous=vec![None;grid.count()];
    let mut previous_stopped=vec![false;grid.count()];
    // File I/O is coordinator-only: no shared stdout lock or native owner
    // borrow. The reader tails complete lines, and disk use is bounded.
    let mut stream=BufWriter::new(std::fs::File::create(out.join("observer.jsonl")).map_err(|e|e.to_string())?);
    let mut captured=0u64;
    let mut capped=false;
    let mut native_published=0u64;
    loop{
        if native_view {
            match latest.flush(out) {
                Ok(true)=>native_published+=1,
                Ok(false)=>{},
                Err(e)=>eprintln!("native view publish skipped: {e}"),
            }
        }
        if stop_rx.try_recv().is_ok(){joint.request_stop();}
        let stopped=joint.stopped_regions();
        if let Some(snapshot)=joint.operator_view(){
            let mut stamps=vec![None;grid.count()];
            for s in &snapshot.regions{stamps[s.region]=Some(s.frame);}
            if sequence==0 || stamps!=previous || stopped!=previous_stopped {
                sequence+=1;
                let mut line=Vec::new();
                frame(&mut line,&snapshot,sequence,&stopped,&homes).map_err(|e|e.to_string())?;
                if captured+line.len() as u64>MAX_CAPTURE_BYTES {
                    capped=true;
                    joint.request_stop();
                    break;
                }
                stream.write_all(&line).and_then(|()|stream.flush()).map_err(|e|e.to_string())?;
                captured+=line.len() as u64;
                previous=stamps;
                previous_stopped=stopped.clone();
            }
        }
        if stopped.iter().all(|&s|s){break;}
        std::thread::sleep(Duration::from_millis(140));
    }
    let reports=joint.shutdown()?;
    if native_view {
        if latest.flush(out)? {native_published+=1;}
        println!("native_view_published={native_published}");
        if native_published==0 {return Err("native view exported no snapshots".into());}
    }
    let mut csv=BufWriter::new(std::fs::File::create(out.join("observer-summary.csv")).map_err(|e|e.to_string())?);
    writeln!(csv,"region,reason,frames,tick,objects,view_captures,partial_captures,view_skips,view_work_us").map_err(|e|e.to_string())?;
    for (region,r) in reports.iter().enumerate(){
        let p=r.run.final_projection;
        writeln!(csv,"{},{:?},{},{},{},{},{},{},{}",region,r.run.reason,p.committed_frames,p.tick,p.objects,
            r.view.captures,r.view.partial_captures,r.view.skipped_publishes,r.view.total_work.as_micros()).map_err(|e|e.to_string())?;
    }
    csv.flush().map_err(|e|e.to_string())?;
    if reports.len()!=grid.count() || reports.iter().any(|r|r.view.captures==0) {
        return Err("observer did not capture all owners; inspect individual reports".into());
    }
    if capped{return Err("observer capture reached 512 MiB limit; retained complete samples and stopped owners".into());}
    println!("observer_finished regions={} samples={sequence} captured_bytes={captured}",reports.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vera20k_authority::battle_view::{ObserverInfo,Query,Row,Sample};
    use vera20k_authority::topology::{LocalCell,WorldCell};
    use vera20k_core::map::entities::EntityCategory;

    #[test]
    fn observer_ids_are_strings_and_home_seats_are_global() {
        let grid=Grid::new(2,2,32).unwrap();
        let query=Query{generation:1,rect:grid.world(),scope:Scope::LiveStored};
        let local=LocalCell{x:32,y:32};
        let s=Arc::new(Sample{region:1,query,frame:6,tick:7,total_slots:2,scanned:2,index:None,matched:2,
            rows:vec![Row{local_id:9_007_199_254_740_993,cell:local,world:grid.project(1,local).unwrap(),
                type_index:5,local_slot:Some(0),observer:Some(ObserverInfo{category:EntityCategory::Unit,health:50,strength:100})},
                Row{local_id:2,cell:local,world:grid.project(1,local).unwrap(),
                type_index:6,local_slot:None,observer:Some(ObserverInfo{category:EntityCategory::Infantry,health:25,strength:50})}]});
        let mut bytes=Vec::new();
        frame(&mut bytes,&Snapshot{query,regions:vec![s],pending:vec![0,2,3]},1,
            &[false,false,false,false],&[vec![0],vec![30],vec![60],vec![90]]).unwrap();
        let result=String::from_utf8(bytes).unwrap();
        assert!(result.contains("[\"9007199254740993\",96,31,30,\"Unit\",50,100,5]"));
        assert!(result.contains("[\"2\",96,31,null,\"Infantry\",25,50,6]"));
        assert!(result.ends_with("\"pending\":[0,2,3]}\n"));
    }
}
