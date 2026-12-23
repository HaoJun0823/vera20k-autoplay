//! Private same-build native player. The ordinary client owns assets, input,
//! camera and presentation; the dedicated worker alone advances gameplay.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque, fs, io::{Read, Write}, net::{SocketAddr, TcpStream, Shutdown},
    path::PathBuf, process::{Child, Command}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc},
    time::{Duration, Instant},
};
use winit::{event::{ElementState, WindowEvent}, keyboard::{Key, NamedKey}};
use crate::{
    app::{App, state::AppState, shell_route::ShellRoute, match_bootstrap::{MatchSeedClock, MatchSeedSource}},
    sim::{command::{Command as Input, CommandEnvelope, EXIT_OPCODE, OPTIONS_OPCODE}, runtime::SimRuntime, world::Simulation},
    skirmish_launch::SkirmishLaunchSession,
    ui::game_screen::GameScreen,
    util::{sha256::sha256_hex, watch_local::{self, Command as Wire, AdminAction, Request, NativeHeader, MAX_REQUEST, MAX_RESPONSE, MAX_NATIVE_FRAME, MAX_NATIVE_COMMANDS}},
};

pub(super) struct AuthoritySeed(pub u32);
impl MatchSeedClock for AuthoritySeed {
    fn low_u32(&mut self)->u32 {self.0}
    fn source(&self)->MatchSeedSource {MatchSeedSource::Controlled}
    fn seed_authority_certifying(&self)->bool {false}
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {address:SocketAddr,instance:u64}
#[derive(Clone,Serialize)]
struct ConnectionRecord {address:SocketAddr,instance:u64,token:String}
#[derive(Clone)]
struct Connection {
    record:ConnectionRecord, directory:PathBuf, launch:SkirmishLaunchSession,
    seed:u32, map_sha256:String,
}
struct Pending {
    directory:PathBuf, launch:SkirmishLaunchSession, seed:u32, token:String,
    map_sha256:String, child:Option<Child>, deadline:Instant,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(mut child)=self.child.take() {
            // The server owns its lifetime, not the client window.
            std::thread::spawn(move || {let _=child.wait();});
        }
    }
}
fn private_file(path: &std::path::Path) -> Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    Ok(opts.open(path)?)
}


impl Pending {
    fn poll(&mut self)->Result<Option<Connection>> {
        ensure!(Instant::now()<self.deadline,"Dedicated startup timed out; inspect host.log");
        if let Some(child)=&mut self.child {
            if let Some(status)=child.try_wait()? {
                self.child=None;
                anyhow::bail!("Authority exited before attachment: {status}");
            }
        }
        let path=self.directory.join("endpoint.json");
        if !path.exists(){return Ok(None);}
        ensure!(fs::metadata(&path)?.len()<=4096,"endpoint record too large");
        let e:Endpoint=serde_json::from_reader(fs::File::open(path)?)?;
        ensure!(e.address.ip().is_loopback() && e.address.port()!=0 && e.instance!=0,"invalid endpoint");
        let record=ConnectionRecord{address:e.address,instance:e.instance,token:self.token.clone()};
        let tmp=self.directory.join("local-connection.tmp");
        let mut file=private_file(&tmp)?;
        serde_json::to_writer_pretty(&mut file,&record)?;
        file.flush()?;drop(file);
        fs::rename(tmp,self.directory.join("local-connection.json"))?;
        let _=fs::remove_file(self.directory.join("client-token"));
        Ok(Some(Connection{record,directory:self.directory.clone(),launch:self.launch.clone(),
            seed:self.seed,map_sha256:self.map_sha256.clone()}))
    }
}
struct Frame {generation:u64,tick:u64,sim:Simulation}
#[derive(Default)]
struct Inbox {status:Option<NativeHeader>,latest:Option<Frame>,notice:Option<String>,fatal:Option<String>}
struct Link {
    tx:mpsc::SyncSender<Wire>, inbox:Arc<Mutex<Inbox>>,
    stop:Arc<AtomicBool>, socket:TcpStream,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true,Ordering::Release);
        let _=self.socket.shutdown(Shutdown::Both);
    }
}
impl Link {
    fn connect(c:&Connection,template:SimRuntime,map_hash:u64)->Result<Self> {
        let socket=TcpStream::connect_timeout(&c.record.address,Duration::from_secs(3))?;
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(15)))?;
        socket.set_write_timeout(Some(Duration::from_secs(15)))?;
        let mut network=socket.try_clone()?;
        let (tx,rx)=mpsc::sync_channel(16);
        let inbox=Arc::new(Mutex::new(Inbox::default()));
        let stop=Arc::new(AtomicBool::new(false));
        let (shared,stopped,record)=(inbox.clone(),stop.clone(),c.record.clone());
        std::thread::Builder::new().name("dedicated-native-ingress".into()).spawn(move || {
            let result=receive(&mut network,&record,template,map_hash,&rx,&shared,&stopped);
            if let Err(e)=result {
                if !stopped.load(Ordering::Acquire){shared.lock().unwrap().fatal=Some(format!("{e:#}"));}
            }
        })?;
        Ok(Self{tx,inbox,stop,socket})
    }
}
fn request(socket:&mut TcpStream,record:&ConnectionRecord,command:Wire)->Result<serde_json::Value> {
    watch_local::write(socket,&Request{token:record.token.clone(),instance:record.instance,command},MAX_REQUEST)?;
    Ok(watch_local::read(socket,MAX_RESPONSE)?)
}
fn receive(socket:&mut TcpStream,record:&ConnectionRecord,template:SimRuntime,map_hash:u64,
    rx:&mpsc::Receiver<Wire>,inbox:&Mutex<Inbox>,stop:&AtomicBool)->Result<()> {
    let terrain=template.resources.terrain_template.as_ref().context("native terrain template missing")?;
    let (mut known_generation,mut known_tick)=(0,u64::MAX);
    let mut failures=0;
    let mut known_sha256=None;
    while !stop.load(Ordering::Acquire) {
        // Drain at most one order/control per iteration; snapshots cannot starve.
        if let Ok(command)=rx.try_recv() {
            let stopping=matches!(&command,Wire::Admin{action:AdminAction::Stop,..});
            let response=request(socket,record,command)?;
            if response["kind"]=="admin_ok" || response["kind"]=="admitted" {
                log::debug!("Dedicated native acknowledgement: {}",response);
                if stopping {
                    inbox.lock().unwrap().fatal=Some("Authority stopped; F6 returns to shell".into());
                    return Ok(());
                }
            }else{
                inbox.lock().unwrap().notice=Some(format!("Authority refused input: {}",response));
            }
        }
        let value=request(socket,record,Wire::NativeSnapshot{known_generation,known_tick,known_sha256:known_sha256.clone()})?;
        if value["kind"]=="error" {
            if value["message"]=="starting" {std::thread::sleep(Duration::from_millis(80));continue;}
            anyhow::bail!("Native snapshot request rejected: {value}");
        }
        let header:NativeHeader=serde_json::from_value(value)?;
        ensure!(header.kind=="native_state" && header.instance==record.instance && header.generation>=known_generation,
            "native frontier identity mismatch");
        ensure!(header.length<=MAX_NATIVE_FRAME,"native frame exceeds bound");
        let mut frame=None;
        if header.length!=0 {
            let mut bytes=vec![0;header.length];
            socket.read_exact(&mut bytes)?;
            ensure!(header.sha256.as_deref()==Some(sha256_hex(&bytes).as_str()),"native frame hash mismatch");
            ensure!(known_tick==u64::MAX || header.generation!=known_generation || header.tick>=known_tick,"native tick regressed");
            let start=Instant::now();
            known_generation=header.generation;known_tick=header.tick;known_sha256=header.sha256.clone();
            match Simulation::restore_server_checkpoint(&bytes,map_hash,&template.simulation,
                &template.resources.rules,terrain.clone(),vera20k_core::sim_drivers()) {
                Ok(sim)=>{
                    ensure!(sim.session().tick()==header.tick,"native frame tick mismatch");
                    log::debug!("Native frame g{} t{} {} bytes decode={}ms",header.generation,header.tick,
                        bytes.len(),start.elapsed().as_millis());
                    failures=0;
                    frame=Some(Frame{generation:header.generation,tick:header.tick,sim});
                }
                Err(e)=>{
                    failures+=1;
                    log::error!("Native frame g{} t{} rejected: {e}",header.generation,header.tick);
                    inbox.lock().unwrap().notice=Some(format!("Native frame restore failed: {e}"));
                    ensure!(failures<3,"three native frames failed strict restore: {e}");
                }
            }
        } else {ensure!(header.sha256.is_none(),"empty native frame has a digest");}
        {
            let mut shared=inbox.lock().unwrap();
            if let Some(frame)=frame {shared.latest=Some(frame);}
            if shared.latest.as_ref().is_some_and(|f|f.generation!=header.generation){shared.latest=None;}
            shared.status=Some(header);
        }
        std::thread::sleep(Duration::from_millis(35));
    }
    Ok(())
}
#[derive(Default)]
pub(crate) struct DedicatedClient {
    pending:Option<Pending>, connection:Option<Connection>, last:Option<Connection>,
    template:Option<(SimRuntime,u64)>, link:Option<Link>,
    active:bool, ready:bool, generation:u64, tick:u64, phase:String,
    queued:VecDeque<CommandEnvelope>, notice:Option<String>, fatal:Option<String>,
    title:String, confirm_stop:bool, selection_expected:Option<(Vec<u64>,Instant)>, last_frame:Option<Instant>, connected_at:Option<Instant>,
}
impl DedicatedClient {
    pub(crate) fn active(&self)->bool {self.active}
    pub(crate) fn begin(&mut self,mut command:Command,directory:PathBuf,launch:SkirmishLaunchSession,
        seed:u32,token:String,map_sha256:String)->Result<()> {
        ensure!(!self.active,"A dedicated match is already active");
        let mut capability=private_file(&directory.join("client-token"))?;
        capability.write_all(token.as_bytes())?;capability.flush()?;drop(capability);
        let child=command.spawn().context("Starting headless authority")?;
        self.pending=Some(Pending{directory,launch,seed,token,map_sha256,child:Some(child),
            deadline:Instant::now()+Duration::from_secs(180)});
        self.active=true;
        Ok(())
    }
    pub(super) fn abandon(&mut self){
        let last=self.last.take();
        *self=Self{last,..Self::default()};
    }
    fn can_input(&self)->bool {self.ready && self.fatal.is_none() && matches!(self.phase.as_str(),"running"|"paused")}
}
pub(super) fn native_loaded(state:&mut AppState){
    if !state.dedicated_client.active{return;}
    let result=(||->Result<_>{
        let expected=state.dedicated_client.pending.as_ref().map(|p|p.map_sha256.as_str())
            .or_else(||state.dedicated_client.connection.as_ref().map(|c|c.map_sha256.as_str()))
            .context("dedicated map identity missing")?;
        let template=state.match_state.sim_runtime.begin_dedicated_replica().context("native runtime unavailable")?;
        let meta=&state.match_state.map_meta;
        ensure!(meta.source().and_then(|s|s.physical_identity()).is_some_and(|(_,sha)|sha.eq_ignore_ascii_case(expected)),
            "native client source map differs from authority launch");
        let hash=meta.hash().context("native map hash missing")?;
        Ok((template,hash))
    })();
    match result {
        Ok(template)=>state.dedicated_client.template=Some(template),
        Err(e)=>state.dedicated_client.fatal=Some(format!("{e:#}")),
    }
}
fn detach(state:&mut AppState,error:Option<String>){
    state.dedicated_client.abandon();
    if *state.frontend.chrome.screen()==GameScreen::InGame {
        App::return_to_main_menu(state);
        let _=state.match_state.sim_runtime.take_runtime();
        state.match_state.match_presentation.retire_frame();
    }
    if let Some(w)=state.platform.window.as_winit(){w.set_title("VERA20k");}
    let message=if let Some(error)=error {log::error!("Dedicated connection: {error}");format!("{error}\nF6: reconnect from Skirmish if available.")}
        else {format!("Detached. Authority continues independently.\nF6: reconnect from Skirmish.")};
    super::shell_skirmish::show_dedicated_notice(&state.platform.window,&mut state.frontend.skirmish_shell_state,
        &mut state.dialogs,message);
    state.platform.window.request_redraw();
}
fn pressed(event:&WindowEvent,key:NamedKey)->bool{
    matches!(event,WindowEvent::KeyboardInput{event,..}
        if event.state==ElementState::Pressed && !event.repeat && event.logical_key==Key::Named(key))
}
fn administer(state:&mut AppState,action:AdminAction){
    let d=&mut state.dedicated_client;
    if !d.ready{return;}
    let result=d.link.as_ref().map(|link|link.tx.try_send(Wire::Admin{generation:d.generation,action}));
    if !matches!(result,Some(Ok(()))){d.notice=Some("Authority control busy or disconnected; not sent".into());}
}
pub(super) fn route_window_event(state:&mut AppState,event:&WindowEvent)->bool{
    if matches!(event,WindowEvent::CloseRequested){return false;}
    if state.dedicated_client.active && *state.frontend.chrome.screen()==GameScreen::InGame {
        if pressed(event,NamedKey::F6){detach(state,None);return true;}
        if pressed(event,NamedKey::F7){administer(state,AdminAction::Save);return true;}
        if pressed(event,NamedKey::F8){
            let action=if state.dedicated_client.phase=="paused"{AdminAction::Resume}else{AdminAction::Pause};
            administer(state,action);return true;
        }
        if pressed(event,NamedKey::F9){administer(state,AdminAction::Checkpoint);return true;}
        if pressed(event,NamedKey::F10){
            if state.dedicated_client.confirm_stop{administer(state,AdminAction::Stop);}
            else{state.dedicated_client.notice=Some("Press F10 again to stop authority".into());}
            state.dedicated_client.confirm_stop=!state.dedicated_client.confirm_stop;
            return true;
        }
        if !state.dedicated_client.can_input(){
            if pressed(event,NamedKey::Escape){detach(state,None);return true;}
            return !matches!(event,WindowEvent::RedrawRequested|WindowEvent::Resized(_)
                |WindowEvent::ScaleFactorChanged{..}|WindowEvent::Focused(_)|WindowEvent::Occluded(_));
        }
        return false; // native gameplay event routing, not a custom player
    }
    if !state.dedicated_client.active && *state.frontend.chrome.screen()==GameScreen::MainMenu
        && state.frontend.chrome.shell_route()==ShellRoute::Skirmish && pressed(event,NamedKey::F6)
        && let Some(c)=state.dedicated_client.last.clone(){
        state.dedicated_client.active=true;
        state.dedicated_client.connection=Some(c.clone());
        if let Err(e)=App::start_skirmish_session(state,c.launch,&mut AuthoritySeed(c.seed)){
            detach(state,Some(format!("{e:#}")));
        }
        return true;
    }
    false
}
fn menu(state:&mut AppState){
    let source=super::shell_rules::RulesSource::of(state.frontend.chrome.shell_route(),state.frontend.chrome.screen());
    App::enter_in_game_menu_state(&mut state.platform,&state.config,&state.renderer,&mut state.shell_art,
        &mut state.frontend,&mut state.dialogs,&state.shell_layout,&mut state.match_state,source,&state.shell_rules,
        &state.process_assets,&state.strings,&mut state.audio,&state.persistence,&mut state.settings,
        crate::ui::pause_menu::InGameMenuState::Menu);
}
fn drain_input(state:&mut AppState){
    let input=state.match_state.sim_runtime.take_dedicated_replica_input();
    for e in input {
        match &e.payload {
            Input::ExitMatch=>{detach(state,None);return;}
            Input::SynchronizedRecord{record} if record.opcode()==EXIT_OPCODE=>{detach(state,None);return;}
            Input::OpenOptions=>{menu(state);continue;}
            Input::SynchronizedRecord{record} if record.opcode()==OPTIONS_OPCODE=>{menu(state);continue;}
            Input::Destruct|Input::SetGameSpeed{..}|Input::LiveGameSpeed{..}|Input::PlanningRecord{..}=>{
                state.dedicated_client.notice=Some("This control is not supported by the private native prototype".into());continue;
            }
            _=>{}
        }
        let d=&mut state.dedicated_client;
        if !d.can_input(){continue;}
        if matches!(&e.payload,Input::Select{..}|Input::SelectGesture{..}) {
            d.selection_expected=Some((state.match_state.input.selection_order().to_vec(),Instant::now()));
        }
        if d.queued.len()<512 {d.queued.push_back(e);}
        else{d.notice=Some("Native command queue full; additional inputs not sent".into());}
    }
}
fn send_input(d:&mut DedicatedClient){
    if !d.can_input(){d.queued.clear();return;}
    let Some(link)=&d.link else{return;};
    if d.queued.is_empty(){return;}
    let mut count=d.queued.len().min(MAX_NATIVE_COMMANDS);
    loop {
        let commands:Vec<_>=d.queued.iter().take(count).cloned().collect();
        let command=Wire::Order{generation:d.generation,order:serde_json::json!({"action":"native_input","commands":commands})};
        let test=Request{token:d.connection.as_ref().unwrap().record.token.clone(),
            instance:d.connection.as_ref().unwrap().record.instance,command};
        if serde_json::to_vec(&test).is_ok_and(|v|v.len()<=MAX_REQUEST) {
            match link.tx.try_send(test.command){
                Ok(())=>{d.queued.drain(..count);}
                Err(mpsc::TrySendError::Full(_))=>{}
                Err(mpsc::TrySendError::Disconnected(_))=>{d.fatal=Some("Authority disconnected; queued orders not sent".into());}
            }
            return;
        }
        if count==1{d.queued.pop_front();d.notice=Some("Native command exceeds private request bound".into());return;}
        count/=2;
    }
}
pub(super) fn presentation_pass(state:&mut AppState,committed:bool){
    if !state.dedicated_client.active || !state.match_state.sim_runtime.is_dedicated_replica(){return;}
    super::match_runtime::sim_tick_driver::finish_watcher_catch_up_burst(
        &state.platform,&state.renderer,&state.diag,&state.frontend,&mut state.match_state,
        &state.shell_rules,&state.process_assets,&state.strings,&mut state.audio,&state.settings,committed);
}
fn install(state:&mut AppState,mut frame:Frame){
    let d=&mut state.dedicated_client;
    if d.generation!=frame.generation{d.selection_expected=None;}
    if let Some((desired,when))=&mut d.selection_expected {
        desired.retain(|id|frame.sim.entities().is_object_alive(*id));
        let confirmed=desired.len()==frame.sim.entities().selected_ids().count()
            && desired.iter().all(|&id|frame.sim.entities().is_selected(id));
        if confirmed || when.elapsed()>Duration::from_secs(2) {d.selection_expected=None;}
        else {frame.sim.project_dedicated_replica_selection(desired);}
    }
    let overlays=frame.sim.overlay_grid().map(|grid|grid.occupied_entries()).unwrap_or_default();
    if !state.match_state.sim_runtime.replace_dedicated_replica(frame.sim){
        state.dedicated_client.fatal=Some("Native replica install failed".into());return;
    }
    state.match_state.match_presentation.map_view_mut().overlays_mut().replace_from_source(overlays);
    crate::app::input::dispatch::reconcile_selection_order_after_sim(
        &mut state.match_state.input,&mut state.match_state.sim_runtime,false,&[]);
    let source=super::shell_rules::RulesSource::of(state.frontend.chrome.shell_route(),state.frontend.chrome.screen());
    let frontend=state.frontend.presentation_view(state.match_state.session_mode());
    super::presentation::sidebar_render::refresh_sidebar_projection(
        &state.platform,&state.renderer,&state.diag,frontend,&mut state.match_state.presentation_mut(),source,
        &state.shell_rules,&state.process_assets,&state.strings,&mut state.audio,&state.settings);
    let d=&mut state.dedicated_client;
    if d.generation!=frame.generation{d.queued.clear();}
    if !d.ready{log::info!("Native dedicated player attached: g{} t{}; local simulation disabled",frame.generation,frame.tick);}
    d.generation=frame.generation;d.tick=frame.tick;d.ready=true;d.last_frame=Some(Instant::now());
    if d.notice.as_deref()==Some("Waiting for fresh authority state"){d.notice=None;}
    presentation_pass(state,true);
    state.platform.window.request_redraw();
}
pub(super) fn poll(state:&mut AppState){
    if !state.dedicated_client.active{return;}
    if let Some(p)=state.dedicated_client.pending.as_mut(){
        match p.poll(){
            Ok(Some(c))=>{
                state.dedicated_client.pending=None;
                log::info!("Native authority discovered: client PID {} instance {} at {}",std::process::id(),c.record.instance,c.directory.display());
                state.dedicated_client.last=Some(c.clone());
                state.dedicated_client.connection=Some(c);
            }
            Ok(None)=>{}
            Err(e)=>state.dedicated_client.fatal=Some(format!("{e:#}")),
        }
    }
    if *state.frontend.chrome.screen()!=GameScreen::InGame {
        if *state.frontend.chrome.screen()!=GameScreen::Loading{state.dedicated_client.abandon();}
        return;
    }
    let d=&mut state.dedicated_client;
    if d.fatal.is_none() && d.link.is_none() && d.connection.is_some() && let Some((template,hash))=d.template.take(){
        match Link::connect(d.connection.as_ref().unwrap(),template,hash){
            Ok(link)=>{d.link=Some(link);d.connected_at=Some(Instant::now());},
            Err(e)=>d.fatal=Some(format!("{e:#}")),
        }
    }
    let (status,frame,notice,fatal)=if let Some(link)=&d.link{
        let mut i=link.inbox.lock().unwrap();
        (i.status.take(),i.latest.take(),i.notice.take(),i.fatal.take())
    }else{(None,None,None,None)};
    if let Some(f)=fatal{log::error!("Dedicated native connection: {f}");d.fatal=Some(f);}
    if let Some(n)=notice{log::warn!("{n}");d.notice=Some(n);}
    // Drain before any authoritative world replacement, never lose accepted local input.
    drain_input(state);
    if !state.dedicated_client.active{return;}
    if let Some(h)=status{
        let d=&mut state.dedicated_client;
        if h.generation!=d.generation{d.ready=false;d.queued.clear();d.selection_expected=None;}
        d.phase=h.phase;
        if let Some(reason)=h.reason{d.notice=Some(reason);}
    }
    if let Some(frame)=frame{install(state,frame);}
    let d=&mut state.dedicated_client;
    if d.last_frame.is_none() && d.connected_at.is_some_and(|t|t.elapsed()>Duration::from_secs(120)) {
        d.fatal=Some("No valid native authority frame within startup deadline; inspect host.log".into());
    }
    if d.phase=="running" && d.last_frame.is_some_and(|t|t.elapsed()>Duration::from_secs(3)) {
        d.ready=false;
        d.notice=Some("Waiting for fresh authority state".into());
    }
    send_input(d);
    let title=format!("VERA20k | Dedicated native | {} g{} t{}{}{}",if d.ready{d.phase.as_str()}else{"connecting"},
        d.generation,d.tick,d.notice.as_ref().map(|n|format!(" | {n}")).unwrap_or_default(),
        d.fatal.as_ref().map(|n|format!(" | {n} (F6 detach)")).unwrap_or_default());
    if title!=d.title{if let Some(w)=state.platform.window.as_winit(){w.set_title(&title);}d.title=title;}
}
