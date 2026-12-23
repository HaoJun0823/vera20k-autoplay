//! Optional private one-client development endpoint. The host never waits on
//! the network thread, and the native worker owns every order admission.
use anyhow::{Result,ensure};
use serde_json::{Value,json};
use std::{net::{SocketAddr,TcpListener,TcpStream},sync::{Arc,Mutex,mpsc::{self,Receiver,SyncSender}},
    time::{Duration,Instant},thread,io::Write};
use vera20k_util::util::watch_local::{self,Command,Request,MAX_REQUEST,MAX_RESPONSE,NativeHeader};

pub struct Call {
    pub instance:u64,pub generation:u64,pub command:CallKind,pub expires:Instant,pub reply:SyncSender<Value>,pub delivered:Receiver<()>,
}
pub enum CallKind { Order(Value), Admin(watch_local::AdminAction) }
#[derive(Clone)]
pub struct NativeView {
    pub generation:u64,
    pub tick:u64,
    pub sha256:String,
    pub bytes:Arc<Vec<u8>>,
}
struct Published {snapshot:Value,native:Option<NativeView>,reason:Option<String>}
pub struct Local {
    latest:Arc<Mutex<Option<Arc<Published>>>>,
    pub commands:Receiver<Call>,
    sequence:u64,
    pub address: SocketAddr,
}
impl Local {
    pub fn start(address:SocketAddr,token:String)->Result<Self> {
        ensure!(address.ip().is_loopback(),"local development endpoint must be loopback");
        ensure!(watch_local::valid_token(&token),"local token must contain 16..128 ASCII letters/digits/-/_");
        let listener=TcpListener::bind(address)?;
        let address=listener.local_addr()?;
        let latest=Arc::new(Mutex::new(None::<Arc<Published>>));
        let view=Arc::clone(&latest);
        let (tx,commands)=mpsc::sync_channel::<Call>(1);
        let _thread=thread::Builder::new().name("dedicated-local-view".into()).spawn(move || {
            for socket in listener.incoming() {
                let Ok(socket)=socket else {break;};
                if socket.peer_addr().is_ok_and(|a|a.ip().is_loopback()) {
                    let _result=serve(socket,&view,&tx,&token);
                }
            }
        })?;
        Ok(Self{latest,commands,sequence:0,address})
    }
    pub fn publish(&mut self,mut body:Value,seat:Option<Value>,native:Option<NativeView>,reason:Option<String>) {
        let Some(seq)=self.sequence.checked_add(1) else {return;};
        self.sequence=seq;
        if let Some(p)=body.pointer_mut("/observer/projection").and_then(Value::as_object_mut) {
            if ["ground","overlays","scenery"].iter().all(|n|p.get(*n).is_some_and(|v|!v.is_null())) {
                // Complete reliable replacement; unique revision per publication.
                p.insert("map_revision".into(),Value::from(seq));
            }
        }
        let snapshot=Arc::new(Published{snapshot:json!({"kind":"snapshot","sequence":seq,"body":body,"seat":seat}),native,reason});
        if let Ok(mut slot)=self.latest.lock() {*slot=Some(snapshot);}
    }
}
fn error(message:&str)->Value {json!({"kind":"error","message":message})}
fn serve(mut socket:TcpStream,latest:&Mutex<Option<Arc<Published>>>,tx:&SyncSender<Call>,token:&str)->Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    socket.set_write_timeout(Some(Duration::from_secs(15)))?;
    socket.set_nodelay(true)?;
    loop {
        let request:Request=watch_local::read(&mut socket,MAX_REQUEST)?;
        if request.token!=token {watch_local::write(&mut socket,&error("unauthorized"),MAX_RESPONSE)?;return Ok(());}
        let view=latest.lock().ok().and_then(|s|s.clone());
        let Some(view)=view else {
            watch_local::write(&mut socket,&error("starting"),MAX_RESPONSE)?;continue;
        };
        let body=&view.snapshot["body"];
        if body["instance"].as_u64()!=Some(request.instance) {
            watch_local::write(&mut socket,&error("instance mismatch"),MAX_RESPONSE)?;return Ok(());
        }
        match request.command {
            Command::Snapshot=>watch_local::write(&mut socket,&view.snapshot,MAX_RESPONSE)?,
            Command::NativeSnapshot{known_generation,known_tick,known_sha256}=>{
                let generation=body["generation"].as_u64().unwrap_or(0);
                let phase=body["phase"].as_str().unwrap_or("faulted").to_owned();
                let frame=view.native.as_ref().filter(|n|n.generation==generation
                    && (known_generation!=generation || known_tick!=n.tick || known_sha256.as_deref()!=Some(n.sha256.as_str())));
                let header=NativeHeader{kind:"native_state".into(),instance:request.instance,
                    generation,tick:frame.map_or(body["tick"].as_u64().unwrap_or(0),|n|n.tick),
                    phase,length:frame.map_or(0,|n|n.bytes.len()),
                    sha256:frame.map(|n|n.sha256.clone()),reason:view.reason.clone()};
                watch_local::write(&mut socket,&header,MAX_RESPONSE)?;
                if let Some(frame)=frame {socket.write_all(&frame.bytes)?;socket.flush()?;}
            },
            Command::Order{generation,order}=>{
                if view.snapshot["seat"].is_null() || body["generation"].as_u64()!=Some(generation) {
                    watch_local::write(&mut socket,&error("no active local seat or stale generation"),MAX_RESPONSE)?;continue;
                }
                forward(&mut socket, tx, request.instance, generation, CallKind::Order(order))?;
            }
            Command::Admin{generation,action}=>{
                if body["generation"].as_u64()!=Some(generation) {
                    watch_local::write(&mut socket,&error("stale generation"),MAX_RESPONSE)?;continue;
                }
                forward(&mut socket, tx, request.instance, generation, CallKind::Admin(action))?;
            }
        }
    }
}

fn forward(socket:&mut TcpStream,tx:&SyncSender<Call>,instance:u64,generation:u64,command:CallKind)->Result<()> {
    let (reply,rx)=mpsc::sync_channel(1);
    let (ack,delivered)=mpsc::sync_channel(1);
    let call=Call{instance,generation,command,expires:Instant::now()+Duration::from_secs(2),reply,delivered};
    let result=if tx.try_send(call).is_err(){error("local command queue busy")}
        else {rx.recv_timeout(Duration::from_secs(3)).unwrap_or_else(|_|error("command outcome unknown; do not retransmit automatically"))};
    let written=watch_local::write(socket,&result,MAX_RESPONSE);
    let _=ack.try_send(());
    written?;
    Ok(())
}
