// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Single trusted local graphical client. Socket IO and delta encoding are
//! outside Simulation owners. A disconnect disables view work, not gameplay.
use crate::playable::{Client,Intent,Picture,native_id};
use crate::topology::WorldCell;
use std::net::{SocketAddr,TcpListener,TcpStream};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};
use std::thread::{self,JoinHandle};
use std::time::Duration;
use vera20k_core::federation_wire as w;

pub struct Service{stop:Arc<AtomicBool>,socket:Arc<Mutex<Option<TcpStream>>>,thread:Option<JoinHandle<()>>}
impl Drop for Service{
    fn drop(&mut self){
        self.stop.store(true,Ordering::Release);
        if let Ok(socket)=self.socket.lock(){if let Some(socket)=socket.as_ref(){let _=socket.shutdown(std::net::Shutdown::Both);}}
        if let Some(thread)=self.thread.take(){let _=thread.join();}
    }
}
impl Service{
    pub fn start(addr:SocketAddr,token:String,client:Client)->Result<Self,String>{
        if !addr.ip().is_loopback()||addr.port()==0||!(32..=128).contains(&token.len()){
            return Err("playable socket needs explicit loopback port and 32..128 byte token".into());
        }
        let listener=TcpListener::bind(addr).map_err(|e|e.to_string())?;
        listener.set_nonblocking(true).map_err(|e|e.to_string())?;
        let stop=Arc::new(AtomicBool::new(false));let running=stop.clone();
        let socket=Arc::new(Mutex::new(None));let active=socket.clone();
        let thread=thread::Builder::new().name("federation-playable-io".into()).spawn(move||{
            while !running.load(Ordering::Acquire){
                match listener.accept(){
                    Ok((socket,peer))=>{
                        if !peer.ip().is_loopback(){continue;}
                        if let Ok(mut slot)=active.lock(){
                            if running.load(Ordering::Acquire){break;}
                            *slot=socket.try_clone().ok();
                        }
                        let result=serve(socket,&token,&client,&running);
                        if let Ok(mut slot)=active.lock(){slot.take();}
                        client.disable_view();
                        if let Err(e)=result{eprintln!("playable client disconnected: {e}");}
                        // One capability per session. No reconnect/replay yet.
                        break;
                    }
                    Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(25)),
                    Err(e)=>{eprintln!("playable listen failed: {e}");break;}
                }
            }
        }).map_err(|e|e.to_string())?;
        Ok(Self{stop,socket,thread:Some(thread)})
    }
}
fn world(c:w::Cell)->WorldCell{WorldCell{u:c.u,v:c.v}}
fn intent(c:w::Command,picture:Option<&Picture>)->Option<Intent>{
    let own=|id,epoch|picture?.actors.get(&id).filter(|a|a.epoch==epoch&&a.player==Some(0)).map(|_|native_id(id));
    let seen=|id,epoch|picture?.actors.get(&id).filter(|a|a.epoch==epoch).map(|_|native_id(id));
    let valid_name=|name:&str|!name.is_empty()&&name.len()<=w::MAX_NAME;
    Some(match c{
        w::Command::Move{actor,epoch,target}=>Intent::Move{actor:own(actor,epoch)?,epoch,target:world(target)},
        w::Command::Stop{actor,epoch}=>Intent::Stop{actor:own(actor,epoch)?,epoch},
        w::Command::Deploy{actor,epoch}=>Intent::Deploy{actor:own(actor,epoch)?,epoch},
        w::Command::Attack{actor,epoch,target,target_epoch}=>Intent::Attack{actor:own(actor,epoch)?,epoch,
            target:seen(target,target_epoch)?,target_epoch},
        w::Command::ForceAttackCell{actor,epoch,target}=>Intent::ForceAttackCell{actor:own(actor,epoch)?,epoch,target:world(target)},
        w::Command::QueueProduction{type_name} if valid_name(&type_name)=>Intent::QueueProduction{type_name},
        w::Command::CancelProduction{type_name,all} if valid_name(&type_name)=>Intent::CancelProduction{type_name,all},
        w::Command::PlaceBuilding{type_name,cell} if valid_name(&type_name)=>Intent::PlaceBuilding{type_name,cell:world(cell)},
        _=>return None,
    })
}
fn patch(current:&Picture,previous:Option<&Picture>,baseline:Option<w::Stamp>)->w::Patch{
    let base=previous.filter(|p|Some(p.stamp)==baseline&&p.stamp.generation==current.stamp.generation&&p.rect==current.rect);
    let remove=base.into_iter().flat_map(|p|p.actors.keys()).filter(|id|!current.actors.contains_key(*id)).copied().collect();
    let upsert=current.actors.iter().filter(|(id,a)|base.is_none_or(|p|p.actors.get(*id)!=Some(*a))).map(|(_,a)|a.clone()).collect();
    w::Patch{stamp:current.stamp,baseline:base.map(|p|p.stamp),rect:current.rect,
        partial:current.partial,remove,upsert,player:current.player.clone(),fog:current.fog.clone(),overlays:current.overlays.clone(),production:current.production.clone(),effects:current.effects.clone()}
}
fn serve(mut socket:TcpStream,token:&str,client:&Client,stop:&AtomicBool)->Result<(),String>{
    socket.set_read_timeout(Some(Duration::from_secs(2))).map_err(|e|e.to_string())?;
    socket.set_write_timeout(Some(Duration::from_secs(2))).map_err(|e|e.to_string())?;
    socket.set_nodelay(true).map_err(|e|e.to_string())?;
    let w::Request::Hello{version,token:given,bootstrap_content}=w::read_packet(&mut socket)? else{return Err("expected hello".into());};
    if version!=w::VERSION||given!=token{
        w::write_packet(&mut socket,&w::Response::Rejected)?;return Err("hello rejected".into());
    }
    let manifest=match client.enable_view(bootstrap_content){
        Ok(m)=>m,Err(_)=>{w::write_packet(&mut socket,&w::Response::Rejected)?;return Err("content rejected".into());}
    };
    w::write_packet(&mut socket,&w::Response::Hello(manifest))?;
    let mut previous:Option<Arc<Picture>>=None;
    let mut last_request=0u64;let mut sequence=0u64;
    while !stop.load(Ordering::Acquire){
        let w::Request::Poll{rect,baseline,commands}=w::read_packet(&mut socket)? else{return Err("expected poll".into());};
        if commands.len()>w::MAX_COMMANDS{return Err("command batch cap".into());}
        // Request validation happens before accepting any commands in this poll.
        let (_,picture)=client.view_picture(rect)?;
        let mut expected=last_request;
        for order in &commands{
            expected=expected.checked_add(1).ok_or("request sequence overflow")?;
            if order.request!=expected{return Err("out-of-order command request".into());}
        }
        let mut admissions=Vec::with_capacity(commands.len());
        for order in commands{
            // Only identities explicitly delivered in the acknowledged view
            // are usable. Execution rechecks authoritativeness/visibility.
            let candidate=intent(order.command,previous.as_deref().filter(|p|Some(p.stamp)==baseline));
            let accepted=sequence.checked_add(1).and_then(|seq|candidate.and_then(|i|client.submit(seq,i).ok()));
            if let Some(a)=accepted{sequence=a.sequence;}
            admissions.push(w::Admission{request:order.request,sequence:accepted.map(|a|a.sequence),frame:accepted.map(|a|a.frame)});
        }
        last_request=expected;
        let receipts=client.take_receipts()?.into_iter().map(|r|w::Receipt{
            sequence:r.admission.sequence,frame:r.admission.frame,admitted:r.admitted}).collect();
        let update=picture.as_ref().filter(|p|Some(p.stamp)!=baseline)
            .map(|p|patch(p,previous.as_deref(),baseline));
        let committed=client.committed()?;
        w::write_packet(&mut socket,&w::Response::Poll{committed,patch:update,admissions,receipts})?;
        if picture.is_some(){previous=picture;}
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    fn picture()->Picture{
        let id=w::Id{session:1,origin:0,serial:1};
        let row=w::Actor{id,epoch:2,region:0,player:Some(0),type_name:"MTNK".into(),
            cell:w::Cell{u:33,v:32},native_xy:[8192,8192],height:0,level:0,facing:0,health:100,strength:100};
        Picture{stamp:w::Stamp{generation:1,frame:3},rect:w::Rect{u:0,v:0,width:64,height:64},
            partial:false,actors:std::collections::BTreeMap::from([(id,row)]),fog:vec![],overlays:vec![],production:Default::default(),effects:vec![],
            player:w::Player{frame:3,cash:10,available:10,eliminated:false,outcome:w::Outcome::Running}}
    }
    #[test]
    fn visibility_removal_and_wrong_baseline_full(){
        let old=picture();let mut now=old.clone();now.stamp.frame=6;now.player.frame=6;now.actors.clear();
        let d=patch(&now,Some(&old),Some(old.stamp));assert_eq!(d.remove.len(),1);assert!(d.upsert.is_empty());
        let d=patch(&now,Some(&old),None);assert!(d.baseline.is_none());assert!(d.remove.is_empty());
    }
    #[test]
    fn command_capability_only_uses_visible_identity_and_epoch(){
        let old=picture();let id=*old.actors.keys().next().unwrap();
        assert!(intent(w::Command::Stop{actor:id,epoch:2},Some(&old)).is_some());
        assert!(intent(w::Command::Stop{actor:id,epoch:1},Some(&old)).is_none());
        assert!(intent(w::Command::Stop{actor:id,epoch:2},None).is_none());
        let target=w::Id{serial:99,..id};
        assert!(intent(w::Command::Attack{actor:id,epoch:2,target,target_epoch:0},Some(&old)).is_none());
    }
}
