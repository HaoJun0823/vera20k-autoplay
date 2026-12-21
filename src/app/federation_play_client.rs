// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! First live native client adapter: read-only home tile presentation and
//! basic tactical commands. The wire world supports global interests; static
//! terrain composition across regions is a separate native renderer task.
use super::{AppState,SimWrite,title};
use std::collections::BTreeMap;
use std::net::{SocketAddr,TcpStream};
use std::sync::{Arc,Mutex,mpsc};
use std::time::Duration;
use vera20k_core::federation_wire as w;
use crate::sim::world::FederationDrawActor;

#[derive(Default)]
struct Shared {
    manifest:Option<w::Manifest>,request:Option<w::Rect>,
    latest:Option<Arc<w::Replica>>,error:Option<String>,
}
struct Live {
    shared:Arc<Mutex<Shared>>,commands:mpsc::SyncSender<w::Command>,
    shown:Option<w::Stamp>,replica:Option<Arc<w::Replica>>,
    drawn:BTreeMap<w::Id,(u64,w::Actor)>,next_id:u64,selected:Option<w::Id>,fog:Vec<(u16,u16,bool)>,
}
thread_local!{static LIVE:std::cell::RefCell<Option<Live>>=const{std::cell::RefCell::new(None)};
    static FAILED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
pub(super) fn enabled()->bool{
    static ENABLED:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
    *ENABLED.get_or_init(||std::env::var_os("VERA20K_FEDERATION_PLAY_ADDR").is_some())
}

fn worker(addr:SocketAddr,token:String,home:[u64;2],shared:&Mutex<Shared>,commands:mpsc::Receiver<w::Command>)->Result<(),String>{
    let mut socket=TcpStream::connect_timeout(&addr,Duration::from_secs(3)).map_err(|e|e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e|e.to_string())?;
    socket.set_write_timeout(Some(Duration::from_secs(3))).map_err(|e|e.to_string())?;
    socket.set_nodelay(true).map_err(|e|e.to_string())?;
    w::write_packet(&mut socket,&w::Request::Hello{version:w::VERSION,token,home_content:home})?;
    let w::Response::Hello(manifest)=w::read_packet(&mut socket)?else{return Err("server rejected client content/protocol".into());};
    let(wide,tall)=manifest.dimensions().ok_or("invalid world manifest")?;
    if manifest.content.first()!=Some(&home){return Err("home content differs".into());}
    shared.lock().map_err(|_|"client mailbox poisoned")?.manifest=Some(manifest.clone());
    let mut replica=w::Replica::default();let mut sequence=0u64;
    loop{
        let rect=shared.lock().map_err(|_|"client mailbox poisoned")?.request;
        let Some(rect)=rect else{std::thread::sleep(Duration::from_millis(25));continue;};
        if !rect.valid(wide,tall){return Err("invalid client interest".into());}
        let mut batch=Vec::new();
        for _ in 0..w::MAX_COMMANDS{
            match commands.try_recv(){
                Ok(command)=>{sequence=sequence.checked_add(1).ok_or("request sequence exhausted")?;
                    batch.push(w::Order{request:sequence,command});}
                Err(mpsc::TryRecvError::Empty)=>break,
                Err(mpsc::TryRecvError::Disconnected)=>return Ok(()),
            }
        }
        let expected:Vec<_>=batch.iter().map(|o|o.request).collect();
        w::write_packet(&mut socket,&w::Request::Poll{rect,baseline:replica.stamp,commands:batch})?;
        let w::Response::Poll{committed,patch,admissions,receipts}=w::read_packet(&mut socket)?else{return Err("unexpected server response".into());};
        if !admissions.iter().map(|a|a.request).eq(expected)||receipts.iter().any(|r|r.frame>committed){
            return Err("command receipt mismatch".into());
        }
        for a in admissions{log::info!("federation order request={} sequence={:?} frame={:?}",a.request,a.sequence,a.frame);}
        for r in receipts{log::info!("federation order receipt sequence={} frame={} admitted={}",r.sequence,r.frame,r.admitted);}
        if let Some(patch)=patch{
            if patch.stamp.frame>committed||patch.rect!=rect{return Err("uncommitted or wrong-interest view".into());}
            replica.apply(&manifest,patch)?;
            shared.lock().map_err(|_|"client mailbox poisoned")?.latest=Some(Arc::new(replica.clone()));
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}
fn start(state:&mut AppState)->Result<Live,String>{
    if state.match_state.live_network.is_some()||state.match_state.session_mode().is_network(){
        return Err("playable view requires isolated offline bootstrap".into());
    }
    let addr:SocketAddr=std::env::var("VERA20K_FEDERATION_PLAY_ADDR").map_err(|_|"missing address")?
        .parse().map_err(|_|"invalid playable address")?;
    let token=std::env::var("VERA20K_FEDERATION_PLAY_TOKEN").map_err(|_|"missing playable token")?;
    if !addr.ip().is_loopback()||addr.port()==0||!(32..=128).contains(&token.len()){return Err("invalid local capability".into());}
    let hash=state.match_state.map_meta.hash().ok_or("missing bootstrap map hash")?;
    let rt=state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle).ok_or("missing bootstrap runtime")?;
    let home=[hash,rt.resources.rules.simulation_config_hash()];
    rt.simulation.federation_reset_draw_world();
    // Render the server-authorized home fog mask, not the bootstrap sight.
    state.match_state.control.set_sandbox_full_visibility(false);
    let shared=Arc::new(Mutex::new(Shared::default()));let mailbox=shared.clone();
    let (tx,rx)=mpsc::sync_channel(128);
    std::thread::Builder::new().name("federation-client-io".into()).spawn(move||{
        let result=worker(addr,token,home,&mailbox,rx);
        if let Ok(mut state)=mailbox.lock(){state.error=Some(result.err().unwrap_or_else(||"connection closed".into()));state.latest=None;}
    }).map_err(|e|e.to_string())?;
    Ok(Live{shared,commands:tx,shown:None,replica:None,drawn:BTreeMap::new(),next_id:1u64<<40,selected:None,fog:Vec::new()})
}
/// Match existing native camera coordinates to a bounded global interest.
fn interest(state:&AppState,m:&w::Manifest)->Option<w::Rect>{
    let input=&state.match_state.input;
    let sw=state.renderer.render_width(state.frontend.chrome.screen())as f32;
    let sh=state.renderer.render_height(state.frontend.chrome.screen())as f32;
    let (x,y)=crate::app::input::camera::screen_point_to_world_cell(input,&state.match_state.sim_runtime,sw*0.5,sh*0.5);
    let pitch=m.tile_size*2;
    let c=m.project(0,x,y).unwrap_or(w::Cell{u:pitch/2,v:pitch/2});
    let size=pitch.min(64);
    Some(w::Rect{u:c.u.saturating_sub(size/2).min(pitch-size),
        v:c.v.saturating_sub(size/2).min(pitch-size),width:size,height:size})
}
fn apply(state:&mut AppState,live:&mut Live,replica:Arc<w::Replica>)->Result<(),String>{
    if live.shown==replica.stamp{return Ok(());}
    let manifest=live.shared.try_lock().ok().and_then(|s|s.manifest.clone()).ok_or("missing manifest")?;
    let fog:Vec<_>=replica.fog.iter().filter_map(|f|{
        let(r,x,y)=manifest.unproject(f.cell)?;
        (r==0).then_some((x,y,f.visible))
    }).collect();
    let rt=state.match_state.sim_runtime.write_sim(SimWrite::Presentation).ok_or("missing display runtime")?;
    let sim=&mut rt.simulation;let rules=&rt.resources.rules;
    let home=sim.session().current_house().ok_or("missing display House")?;
    sim.federation_update_draw_fog(home,&live.fog,&fog);
    live.fog=fog;
    let opponent=sim.houses().order().iter().copied().find(|id|*id!=home&&sim.houses().get(id).is_some_and(|h|!h.multiplay_passive()))
        .unwrap_or(home);
    let removed:Vec<_>=live.drawn.keys().filter(|id|replica.actors.get(*id).is_none_or(|a|a.region!=0)).copied().collect();
    for id in removed{if let Some((display,_))=live.drawn.remove(&id){sim.federation_remove_draw_actor(display);}}
    for (&id,a) in &replica.actors{
        if a.region!=0{continue;}
        let display=match live.drawn.get(&id){
            Some((display,old))=>{if old==a{continue;}*display}
            None=>{live.next_id=live.next_id.checked_add(1).ok_or("display identity exhausted")?;live.next_id}
        };
        // First presentation uses player/opponent colors, not exact remote House colors.
        let owner=if a.player==Some(0){home}else{opponent};
        if sim.federation_upsert_draw_actor(FederationDrawActor{id:display,type_name:&a.type_name,owner,
            xy:a.native_xy,height:a.height,level:a.level,facing:a.facing,health:a.health,selected:live.selected==Some(id)},rules){
            live.drawn.insert(id,(display,a.clone()));
        }else{sim.federation_remove_draw_actor(display);live.drawn.remove(&id);}
    }
    if let Some(p)=replica.player.as_ref(){
        sim.federation_set_draw_cash(home,p.cash);
        title(state,&format!("LIVE | frame {} | credits {} | {:?}",p.frame,p.cash,p.outcome));
    }
    live.shown=replica.stamp;live.replica=Some(replica);
    state.platform.window.request_redraw();Ok(())
}
pub(super) fn service(state:&mut AppState){
    if FAILED.with(|failed|failed.get()){return;}
    LIVE.with(|slot|{
        let mut slot=slot.borrow_mut();
        if slot.is_none(){
            if state.match_state.sim_runtime.home_runtime().is_none(){return;}
            match start(state){Ok(live)=>*slot=Some(live),Err(e)=>{
                title(state,"PLAYABLE CONNECTION REJECTED");
                FAILED.with(|failed|failed.set(true));
                log::warn!("federation playable bootstrap: {e}");return;
            }}
        }
        let Some(live)=slot.as_mut()else{return;};
        let (manifest,latest,error)=match live.shared.try_lock(){
            Ok(s)=>(s.manifest.clone(),s.latest.clone(),s.error.clone()),Err(_)=>return,
        };
        if error.is_some(){
            if !live.drawn.is_empty(){
                if let Some(rt)=state.match_state.sim_runtime.write_sim(SimWrite::Presentation){rt.simulation.federation_reset_draw_world();}
                live.drawn.clear();live.fog.clear();live.replica=None;state.platform.window.request_redraw();
            }
            title(state,"PLAYABLE DISCONNECTED - NO LOCAL TICKS");return;
        }
        if let Some(m)=manifest{
            if let Some(rect)=interest(state,&m){if let Ok(mut s)=live.shared.try_lock(){s.request=Some(rect);}}
        }
        if let Some(picture)=latest{
            if let Err(e)=apply(state,live,picture){log::warn!("federation picture rejected: {e}");}
        }
    });
}
/// Use native pointer/camera conversion; simple anchor selection only in
/// this first home-tile renderer. No ordinary local gameplay input reaches
/// the bootstrap simulation.
pub(super) fn tactical(state:&mut AppState,event:&winit::event::WindowEvent)->bool{
    use winit::event::{WindowEvent,MouseButton};
    use winit::keyboard::{PhysicalKey,KeyCode};
    if let WindowEvent::CursorMoved{position,..}=event{
        state.match_state.input.set_cursor_from_window_in_screen(&state.platform,&state.renderer,
            state.frontend.chrome.screen(),position.x as f32,position.y as f32);
        return true;
    }
    let button=match event{
        WindowEvent::MouseInput{state:edge,button,..} if edge.is_pressed()=>Some(*button),
        WindowEvent::MouseInput{..}=>return true,
        _=>None,
    };
    let key=match event{
        WindowEvent::KeyboardInput{event,..} if event.state.is_pressed()&&!event.repeat=>match event.physical_key{
            PhysicalKey::Code(KeyCode::KeyS)=>Some(false),PhysicalKey::Code(KeyCode::KeyD)=>Some(true),_=>None},
        _=>None,
    };
    if button.is_none()&&key.is_none(){return false;}
    LIVE.with(|slot|{
        let mut slot=slot.borrow_mut();let Some(live)=slot.as_mut()else{return;};
        let Some(replica)=live.replica.as_ref()else{return;};
        let Some(manifest)=live.shared.try_lock().ok().and_then(|s|s.manifest.clone())else{return;};
        let input=&state.match_state.input;
        let (cx,cy)=input.cursor_position();
        let (x,y)=crate::app::input::camera::screen_point_to_world_cell(input,&state.match_state.sim_runtime,cx,cy);
        let Some(cell)=manifest.project(0,x,y)else{return;};
        if button.is_some()&&!crate::app::input::camera::cursor_over_battlefield(&state.platform,&state.renderer,
            state.frontend.chrome.screen(),input,state.match_state.match_presentation.sidebar_layout_spec(),&state.settings){return;}
        let pick=replica.actors.values().filter(|a|a.region==0&&a.cell==cell)
            .min_by_key(|a|a.id);
        if button==Some(MouseButton::Left){
            let next=pick.filter(|a|a.player==Some(0)).map(|a|a.id);
            if let Some(rt)=state.match_state.sim_runtime.write_sim(SimWrite::Presentation){
                for id in [live.selected,next].into_iter().flatten(){
                    if let Some((display,_))=live.drawn.get(&id){rt.simulation.federation_select_draw_actor(*display,Some(id)==next);}
                }
            }
            live.selected=next;state.platform.window.request_redraw();return;
        }
        let Some(a)=live.selected.and_then(|id|replica.actors.get(&id)).filter(|a|a.player==Some(0))else{return;};
        let command=if let Some(deploy)=key{
            if deploy{w::Command::Deploy{actor:a.id,epoch:a.epoch}}else{w::Command::Stop{actor:a.id,epoch:a.epoch}}
        }else if button==Some(MouseButton::Right){
            match pick.filter(|t|t.player!=Some(0)){
                Some(t)=>w::Command::Attack{actor:a.id,epoch:a.epoch,target:t.id,target_epoch:t.epoch},
                None=>w::Command::Move{actor:a.id,epoch:a.epoch,target:cell},
            }
        }else{return;};
        if live.commands.try_send(command).is_err(){log::warn!("federation command queue busy or disconnected");}
    });true
}
