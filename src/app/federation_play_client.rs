// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Read-only native global-map presentation and bounded tactical commands.
use super::{AppState,SimWrite,title};
use std::collections::{BTreeMap,BTreeSet};
use std::net::{SocketAddr,TcpStream};
use std::sync::{Arc,Mutex,mpsc};
use std::time::{Duration,Instant};
use vera20k_core::federation_wire as w;
use crate::sim::world::FederationDrawActor;

#[derive(Default)]
struct Shared {
    manifest:Option<w::Manifest>,request:Option<w::Rect>,
    latest:Option<Arc<w::Replica>>,error:Option<String>,smoke_receipt:Option<u64>,saw_delta:bool,
}
struct Live {
    shared:Arc<Mutex<Shared>>,commands:mpsc::SyncSender<w::Command>,
    shown:Option<w::Stamp>,bootstrap_tick:u64,ready_reported:bool,smoke_requested:bool,replica:Option<Arc<w::Replica>>,
    drawn:BTreeMap<w::Id,(u64,w::Actor)>,next_id:u64,selected:BTreeSet<w::Id>,motion:BTreeMap<w::Id,Motion>,shift:bool,drag:Option<w::Cell>,placement:Option<String>,next_motion:Option<Instant>,next_apply_log:Option<Instant>,focused:bool,effects:BTreeMap<(u32,u64),u64>,fog:Vec<(u16,u16,bool)>,
}
thread_local!{static LIVE:std::cell::RefCell<Option<Live>>=const{std::cell::RefCell::new(None)};
    static FAILED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static SMOKE_DONE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
pub(super) fn enabled()->bool{
    static ENABLED:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
    *ENABLED.get_or_init(||std::env::var_os("VERA20K_FEDERATION_PLAY_ADDR").is_some())
}

fn worker(addr:SocketAddr,token:String,home:[u64;2],shared:&Mutex<Shared>,commands:mpsc::Receiver<w::Command>)->Result<(),String>{
    let mut socket=TcpStream::connect_timeout(&addr,Duration::from_secs(3)).map_err(|e|e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e|e.to_string())?;
    socket.set_write_timeout(Some(Duration::from_secs(3))).map_err(|e|e.to_string())?;
    socket.set_nodelay(true).map_err(|e|e.to_string())?;
    w::write_packet(&mut socket,&w::Request::Hello{version:w::VERSION,token,bootstrap_content:home})?;
    let w::Response::Hello(manifest)=w::read_packet(&mut socket)?else{return Err("server rejected client content/protocol".into());};
    let(wide,tall)=manifest.dimensions().ok_or("invalid world manifest")?;
    if manifest.bootstrap_content()!=Some(home){return Err("bootstrap content differs".into());}
    if let Ok(expected)=std::env::var("VERA20K_FEDERATION_PLAY_SESSION"){
        if expected.parse::<u64>().ok()!=Some(manifest.session){return Err("local session identity differs".into());}
    }
    shared.lock().map_err(|_|"client mailbox poisoned")?.manifest=Some(manifest.clone());
    let mut replica=w::Replica::default();let mut sequence=0u64;
    let smoke=std::env::var_os("VERA20K_FEDERATION_PLAY_GUI_SMOKE_FRAME").is_some();
    let mut smoke_sequence=None;let mut next_trace=Instant::now();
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
        let poll_started=Instant::now();
        w::write_packet(&mut socket,&w::Request::Poll{rect,baseline:replica.stamp,commands:batch})?;
        let w::Response::Poll{committed,patch,admissions,receipts}=w::read_packet(&mut socket)?else{return Err("unexpected server response".into());};
        if !admissions.iter().map(|a|a.request).eq(expected)||receipts.iter().any(|r|r.frame>committed){
            return Err("command receipt mismatch".into());
        }
        for a in admissions{
            if smoke&&a.request==1{smoke_sequence=Some(a.sequence.ok_or("GUI smoke order refused")?);}
            log::info!("federation order request={} sequence={:?} frame={:?}",a.request,a.sequence,a.frame);
        }
        for r in receipts{
            if smoke&&smoke_sequence==Some(r.sequence){
                if !r.admitted{return Err("GUI smoke native order refused".into());}
                shared.lock().map_err(|_|"client mailbox poisoned")?.smoke_receipt=Some(r.frame);
            }
            log::info!("federation order receipt sequence={} frame={} admitted={}",r.sequence,r.frame,r.admitted);
        }
        if let Some(patch)=patch{
            if patch.stamp.frame>committed||patch.rect!=rect{return Err("uncommitted or wrong-interest view".into());}
            let delta=patch.baseline.is_some();
            replica.apply(&manifest,patch)?;
            // Clone outside the mailbox lock; GUI readers never wait on a large copy.
            let picture=Arc::new(replica.clone());
            let previous={
                let mut s=shared.lock().map_err(|_|"client mailbox poisoned")?;
                s.saw_delta|=delta;s.latest.replace(picture)
            };
            drop(previous);
        }
        if Instant::now()>=next_trace{
            let frame=replica.stamp.map_or(0,|s|s.frame);
            log::info!("federation_stream committed={} replica={} age_frames={} generation={} actors={} partial={} poll_ms={:.3}",
                committed,frame,committed.saturating_sub(frame),replica.stamp.map_or(0,|s|s.generation),
                replica.actors.len(),replica.partial,poll_started.elapsed().as_secs_f64()*1000.0);
            next_trace=Instant::now()+Duration::from_secs(1);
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
    let bootstrap_tick=rt.simulation.session().tick();
    if std::env::var_os("VERA20K_FEDERATION_PLAY_CLIENT_READY").is_some()&&bootstrap_tick!=0{
        return Err("managed client bootstrap was already ticking".into());
    }
    rt.simulation.federation_reset_draw_world();
    // Render the server-authorized home fog mask, not the bootstrap sight.
    state.match_state.control.set_sandbox_full_visibility(false);
    let shared=Arc::new(Mutex::new(Shared::default()));let mailbox=shared.clone();
    let (tx,rx)=mpsc::sync_channel(128);
    std::thread::Builder::new().name("federation-client-io".into()).spawn(move||{
        let result=worker(addr,token,home,&mailbox,rx);
        if let Ok(mut state)=mailbox.lock(){state.error=Some(result.err().unwrap_or_else(||"connection closed".into()));state.latest=None;}
    }).map_err(|e|e.to_string())?;
    Ok(Live{shared,commands:tx,shown:None,bootstrap_tick,ready_reported:false,smoke_requested:false,replica:None,drawn:BTreeMap::new(),next_id:1u64<<40,selected:BTreeSet::new(),motion:BTreeMap::new(),shift:false,drag:None,placement:None,next_motion:None,next_apply_log:None,focused:false,effects:BTreeMap::new(),fog:Vec::new()})
}
/// Match existing native camera coordinates to a bounded global interest.
fn interest(state:&AppState,m:&w::Manifest)->Option<w::Rect>{
    let input=&state.match_state.input;
    let sw=state.renderer.render_width(state.frontend.chrome.screen())as f32;
    let sh=state.renderer.render_height(state.frontend.chrome.screen())as f32;
    let (x,y)=crate::app::input::camera::screen_point_to_world_cell(input,&state.match_state.sim_runtime,sw*0.5,sh*0.5);
    let pitch=m.display_size()*2;
    let c=m.display_project(x,y).unwrap_or(w::Cell{u:pitch/2,v:pitch/2});
    let size=pitch.min(64);
    Some(w::Rect{u:(c.u.saturating_sub(size/2)/8*8).min(pitch-size),
        v:(c.v.saturating_sub(size/2)/8*8).min(pitch-size),width:size,height:size})
}
fn apply(state:&mut AppState,live:&mut Live,replica:Arc<w::Replica>)->Result<(),String>{
    if live.shown==replica.stamp{return Ok(());}
    let apply_started=Instant::now();
    let manifest=live.shared.lock().map_err(|_|"client mailbox poisoned")?.manifest.clone().ok_or("missing manifest")?;
    let fog:Vec<_>=replica.fog.iter().filter_map(|f|{
        let(x,y)=manifest.display_cell(f.cell)?;
        Some((x,y,f.visible))
    }).collect();
    let rt=state.match_state.sim_runtime.write_sim(SimWrite::Presentation).ok_or("missing display runtime")?;
    let sim=&mut rt.simulation;let rules=&rt.resources.rules;
    if sim.session().tick()!=live.bootstrap_tick{return Err("local simulation unexpectedly advanced".into());}
    let home=sim.session().current_house().ok_or("missing display House")?;
    sim.federation_update_draw_fog(home,&live.fog,&fog);
    live.fog=fog;
    for o in &replica.overlays{
        if o.kind.is_some_and(|id|rules.overlay_registry().name(id).is_none()){continue;}
        if let Some((x,y))=manifest.display_cell(o.cell){sim.federation_draw_overlay(x,y,o.kind,o.data);}
    }
    let opponents:Vec<_>=sim.houses().order().iter().copied()
        .filter(|id|*id!=home&&sim.houses().get(id).is_some_and(|h|!h.multiplay_passive())).collect();
    let neutral=sim.houses().order().iter().copied()
        .find(|id|*id!=home&&sim.houses().get(id).is_some_and(|h|h.multiplay_passive()));
    let now=Instant::now();
    let duration=Duration::from_millis(replica.stamp.zip(live.shown)
        .map_or(0,|(new,old)|new.frame.saturating_sub(old.frame).saturating_mul(vera20k_core::headless_scenario::SIM_TICK_MS as u64).min(150)));

    let removed:Vec<_>=live.drawn.keys().filter(|id|replica.actors.get(*id).is_none_or(|a|manifest.display_xy(a).is_none())).copied().collect();
    for id in removed{if let Some((display,_))=live.drawn.remove(&id){sim.federation_remove_draw_actor(display);live.motion.remove(&id);live.selected.remove(&id);}}
    for (&id,a) in &replica.actors{
        let Some(xy)=manifest.display_xy(a)else{continue;};
        let display=match live.drawn.get(&id){
            Some((display,old))=>{if old==a{continue;}*display}
            None=>{live.next_id=live.next_id.checked_add(1).ok_or("display identity exhausted")?;live.next_id}
        };
        let owner=match a.player{
            Some(0)=>home,Some(p)=>opponents.get((p as usize-1)%opponents.len().max(1)).copied().or(neutral).unwrap_or(home),
            None=>neutral.or_else(||opponents.first().copied()).unwrap_or(home),
        };
        // Interpolate only between two committed positions, including a
        // nearby cross-owner-region migration. Never predict movement.
        let goal=[xy[0],xy[1],a.height];
        let from=live.drawn.get(&id).and_then(|(_,old)|{
            if old.player!=a.player||old.type_name!=a.type_name||old.level!=a.level{return None;}
            let pos=manifest.display_xy(old)?;
            Some(live.motion.get(&id).map_or([pos[0],pos[1],old.height],|m|m.at(now)))
        }).filter(|p|(0..3).all(|k|(i64::from(p[k])-i64::from(goal[k])).abs()<=1024)).unwrap_or(goal);
        let motion=Motion{from,goal,start:now,duration};
        let at=motion.at(now);
        if sim.federation_upsert_draw_actor(FederationDrawActor{id:display,type_name:&a.type_name,owner,
            xy:[at[0],at[1]],height:at[2],level:a.level,facing:a.facing,health:a.health,selected:live.selected.contains(&id)},rules){
            live.drawn.insert(id,(display,a.clone()));
            if from!=goal&&!duration.is_zero(){live.motion.insert(id,motion);}else{live.motion.remove(&id);}
        }else{sim.federation_remove_draw_actor(display);live.drawn.remove(&id);live.motion.remove(&id);live.selected.remove(&id);}
    }
    let mut effects=BTreeMap::new();
    for e in &replica.effects{
        let Some(xy)=manifest.display_position(e.cell,e.native_xy)else{continue;};
        let key=(e.region,e.serial);let old=live.effects.remove(&key);
        if let Some(id)=sim.federation_draw_effect(old,&e.name,[xy[0],xy[1],e.height],e.stage,rules){
            effects.insert(key,id);
        }else if let Some(id)=old{sim.federation_remove_draw_effect(id);}
    }
    for id in live.effects.values(){sim.federation_remove_draw_effect(*id);}
    live.effects=effects;
    if let Some(p)=replica.player.as_ref(){
        sim.federation_set_draw_cash(home,p.cash);
        project_sidebar(sim,&replica.production,p.available);
        title(state,&format!("LIVE | frame {} | credits {} | {:?}{}{}",p.frame,p.cash,p.outcome,
            if replica.partial{" | PARTIAL"}else{""},if live.placement.is_some(){" | PLACE BUILDING"}else{""}));
    }
    refresh_sidebar(state);
    if !live.ready_reported&&replica.actors.iter().any(|(id,a)|a.player==Some(0)&&live.drawn.contains_key(id)){
        if let Some(path)=std::env::var_os("VERA20K_FEDERATION_PLAY_CLIENT_READY"){
            let stamp=replica.stamp.ok_or("missing first committed picture")?;
            let path=std::path::PathBuf::from(path);
            let temporary=path.with_extension("tmp");
            std::fs::write(&temporary,format!("version={}\nsession={}\nframe={}\nlocal_tick={}\nactors={}\n",
                w::VERSION,manifest.session,stamp.frame,live.bootstrap_tick,live.drawn.len())).map_err(|e|e.to_string())?;
            std::fs::rename(temporary,path).map_err(|e|e.to_string())?;
        }
        live.ready_reported=true;
    }
    if std::env::var_os("VERA20K_FEDERATION_PLAY_GUI_SMOKE_FRAME").is_some()&&!live.smoke_requested{
        if let Some(a)=replica.actors.values().find(|a|a.player==Some(0)&&live.drawn.contains_key(&a.id)){
            live.commands.try_send(w::Command::Stop{actor:a.id,epoch:a.epoch}).map_err(|_|"GUI smoke command queue unavailable")?;
            live.smoke_requested=true;
        }
    }
    if live.next_apply_log.is_none_or(|next|Instant::now()>=next){
        let frame=replica.stamp.map_or(0,|s|s.frame);
        log::info!("federation_present frame={} local_tick={} actors={} frame_gap={} apply_ms={:.3}",
            frame,live.bootstrap_tick,live.drawn.len(),frame.saturating_sub(live.shown.map_or(0,|s|s.frame)),
            apply_started.elapsed().as_secs_f64()*1000.0);
        live.next_apply_log=Some(Instant::now()+Duration::from_secs(1));
    }
    live.shown=replica.stamp;live.replica=Some(replica);
    if let Ok(value)=std::env::var("VERA20K_FEDERATION_PLAY_GUI_SMOKE_FRAME"){
        let proof=live.shared.lock().map_err(|_|"client mailbox poisoned")?;
        let receipt=proof.smoke_receipt.filter(|f|proof.saw_delta&&live.shown.is_some_and(|stamp|*f<=stamp.frame));
        drop(proof);
        if let Some(receipt)=receipt.filter(|_|live.ready_reported&&value.parse::<u64>().ok().is_some_and(|end|live.shown.is_some_and(|stamp|stamp.frame>=end))){
            if let Some(path)=std::env::var_os("VERA20K_FEDERATION_PLAY_CLIENT_READY"){
                let path=std::path::PathBuf::from(path).with_file_name("client-smoke.txt");
                let temporary=path.with_extension("tmp");
                let stamp=live.shown.ok_or("missing smoke stamp")?;
                std::fs::write(&temporary,format!("version={}\nsession={}\nframe={}\nlocal_tick={}\nactors={}\nreceipt_frame={}\ndelta=1\n",
                    w::VERSION,manifest.session,stamp.frame,live.bootstrap_tick,live.drawn.len(),receipt)).map_err(|e|e.to_string())?;
                std::fs::rename(temporary,path).map_err(|e|e.to_string())?;
            }
            SMOKE_DONE.with(|flag|flag.set(true));
        }
    }
    state.platform.window.request_redraw();Ok(())
}
fn report_failure(message:&str){
    if let Some(path)=std::env::var_os("VERA20K_FEDERATION_PLAY_CLIENT_ERROR"){
        let path=std::path::PathBuf::from(path);
        // Record once, without a token or repeated IO on the render loop.
        use std::io::Write;
        if let Ok(mut file)=std::fs::OpenOptions::new().write(true).create_new(true).open(path){
            let _=writeln!(file,"{}",message.chars().take(512).collect::<String>());
        }
    }
}
pub(super) fn managed_exit_requested()->bool{
    static MANAGED:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
    *MANAGED.get_or_init(||std::env::var_os("VERA20K_FEDERATION_PLAY_CLIENT_READY").is_some())
        &&(FAILED.with(|f|f.get())||SMOKE_DONE.with(|f|f.get()))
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
                report_failure(&e);log::warn!("federation playable bootstrap: {e}");return;
            }}
        }
        let Some(live)=slot.as_mut()else{return;};
        let (manifest,latest,error)=match live.shared.try_lock(){
            Ok(s)=>(s.manifest.clone(),s.latest.clone(),s.error.clone()),Err(_)=>return,
        };
        if state.match_state.sim_runtime.home_runtime().is_some_and(|rt|rt.simulation.session().tick()!=live.bootstrap_tick){
            report_failure("local simulation unexpectedly advanced");
            title(state,"PLAYABLE LOCAL TICK REJECTED");FAILED.with(|failed|failed.set(true));return;
        }
        if let Some(ref error)=error{
            report_failure(error);
            if !live.drawn.is_empty()||!live.effects.is_empty()||live.replica.is_some(){
                if let Some(rt)=state.match_state.sim_runtime.write_sim(SimWrite::Presentation){rt.simulation.federation_reset_draw_world();}
                live.drawn.clear();live.effects.clear();live.motion.clear();live.selected.clear();live.fog.clear();live.replica=None;live.placement=None;
                crate::app::presentation::sidebar_render::set_federation_sidebar(Vec::new(),Vec::new(),Vec::new(),0,[0,0]);
                refresh_sidebar(state);state.platform.window.request_redraw();
            }
            title(state,"PLAYABLE DISCONNECTED - NO LOCAL TICKS");FAILED.with(|failed|failed.set(true));return;
        }
        if let Some(m)=manifest{
            if !live.focused{
                live.focused=true;
                if let Some((x,y))=m.home_focus.and_then(|c|m.display_cell(c)){
                    let(input,world)=state.match_state.camera_mut();
                    crate::app::input::camera::center_camera_on_cell(&state.platform,&state.renderer,state.frontend.chrome.screen(),
                        input,world,&state.settings,x,y);
                }
            }
            if let Some(rect)=interest(state,&m){if let Ok(mut s)=live.shared.try_lock(){s.request=Some(rect);}}
        }
        if let Some(picture)=latest{
            if let Err(e)=apply(state,live,picture){report_failure(&e);log::warn!("federation picture rejected: {e}");FAILED.with(|failed|failed.set(true));return;}
        }
        let now=Instant::now();
        if !live.motion.is_empty()&&live.next_motion.is_none_or(|next|now>=next){
            live.next_motion=Some(now+Duration::from_millis(33));
            if let Some(rt)=state.match_state.sim_runtime.write_sim(SimWrite::Presentation){
                live.motion.retain(|id,m|{
                    if let Some((display,_))=live.drawn.get(id){
                        let pos=m.at(now);rt.simulation.federation_move_draw_actor(*display,pos);
                    }
                    now.saturating_duration_since(m.start)<m.duration
                });
                state.platform.window.request_redraw();
            }
        }
    });
}
fn project_sidebar(sim:&crate::sim::world::Simulation,p:&w::Production,cash:i32){
    use crate::sim::production as prod;
    let category=|c|match c{0=>Some(prod::ProductionCategory::Building),1=>Some(prod::ProductionCategory::Defense),
        2=>Some(prod::ProductionCategory::Infantry),3=>Some(prod::ProductionCategory::Vehicle),
        4=>Some(prod::ProductionCategory::Aircraft),5=>Some(prod::ProductionCategory::Ship),_=>None};
    let options=p.options.iter().filter_map(|o|{
        let c=category(o.category)?;
        Some(prod::BuildOption{type_id:sim.interner().get(&o.name)?,cost:o.cost,object_category:c.object_category(),queue_category:c,
            enabled:o.enabled,at_build_limit:o.limited,reason:if o.limited{Some(prod::BuildDisabledReason::AtBuildLimit)}
            else if !o.enabled{Some(prod::BuildDisabledReason::NoReadyFactory)}else{None}})
    }).collect();
    let queue=p.queue.iter().filter_map(|o|Some(prod::QueueItemView::new(sim.interner().get(&o.name)?,o.name.clone(),category(o.category)?,
        match o.state{0=>prod::BuildQueueState::Queued,1=>prod::BuildQueueState::Building,2=>prod::BuildQueueState::Paused,3=>prod::BuildQueueState::Done,_=>return None},
        prod::QueueItemSource::House,0))).collect();
    let ready=p.ready.iter().filter_map(|o|Some(prod::ReadyBuildingView{type_id:sim.interner().get(&o.name)?,
        display_name:o.name.clone(),queue_category:category(o.category)?})).collect();
    crate::app::presentation::sidebar_render::set_federation_sidebar(options,queue,ready,cash,p.power);
}
fn refresh_sidebar(state:&mut AppState){
    let frontend=state.frontend.presentation_view(state.match_state.session_mode());
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(&state.platform,&state.renderer,&state.diag,frontend,
        &mut state.match_state.presentation_mut(),crate::app::shell_rules::RulesSource::of(state.frontend.chrome.shell_route(),state.frontend.chrome.screen()),
        &state.shell_rules,&state.process_assets,&state.strings,&mut state.audio,&state.settings);
}
fn sidebar_click(state:&mut AppState,live:&mut Live,left:bool)->bool{
    let (x,y)=crate::app::presentation::sidebar_surface::sidebar_frame(&state.platform,&state.settings,&state.renderer,
        state.frontend.chrome.screen(),state.match_state.match_presentation.sidebar_layout_spec())
        .point_to_layout(state.match_state.input.cursor_x(),state.match_state.input.cursor_y());
    use crate::app::presentation::sidebar_render::current_sidebar_view;
    let Some(view)=current_sidebar_view(&state.match_state.match_presentation)else{return false;};
    if !view.panel_rect.contains(x,y){return false;}
    if left{
        if let Some(tab)=view.tabs.iter().find(|t|!t.disabled&&t.rect.contains(x,y)).map(|t|t.tab){
            state.match_state.match_presentation.sidebar_mut().set_active_tab(tab);refresh_sidebar(state);return true;
        }
        let delta=if view.scroll_down_button.rect.contains(x,y)&&!view.scroll_down_button.disabled{1}
            else if view.scroll_up_button.rect.contains(x,y)&&!view.scroll_up_button.disabled{-1}else{0};
        if delta!=0{
            let row=view.scroll_rows.saturating_add_signed(delta).min(view.max_scroll_rows);
            let sidebar=state.match_state.match_presentation.sidebar_mut();let tab=sidebar.active_tab();
            sidebar.projection_mut().model.set_scroll_row(tab,row);refresh_sidebar(state);return true;
        }
    }
    if let Some(item)=view.items.iter().find(|i|i.rect.contains(x,y)){
        let name=item.type_id.clone();
        if left{
            if live.replica.as_ref().is_some_and(|r|r.production.ready.iter().any(|o|o.name==name)){
                live.placement=Some(name);
            }else if item.enabled&&!item.at_build_limit{
                if live.commands.try_send(w::Command::QueueProduction{type_name:name}).is_err(){log::warn!("federation build queue busy");}
            }
        }else{
            live.placement=None;
            if live.commands.try_send(w::Command::CancelProduction{type_name:name,all:live.shift}).is_err(){log::warn!("federation build queue busy");}
        }
    }
    true
}
/// Bounded sample-to-sample visual interpolation; never extrapolate.
struct Motion {from:[i32;3],goal:[i32;3],start:Instant,duration:Duration}
impl Motion{
    fn at(&self,now:Instant)->[i32;3]{
        let t=if self.duration.is_zero(){1.0}else{(now.saturating_duration_since(self.start).as_secs_f64()/self.duration.as_secs_f64()).clamp(0.0,1.0)};
        std::array::from_fn(|k|(f64::from(self.from[k])+(f64::from(self.goal[k])-f64::from(self.from[k]))*t).round() as i32)
    }
}
/// Native camera conversion, drag/shift selection and global command routing.
pub(super) fn tactical(state:&mut AppState,event:&winit::event::WindowEvent)->bool{
    use winit::event::{WindowEvent,MouseButton};
    use winit::keyboard::{PhysicalKey,KeyCode};
    if std::env::var_os("VERA20K_FEDERATION_PLAY_GUI_SMOKE_FRAME").is_some(){
        return matches!(event,WindowEvent::MouseInput{..}|WindowEvent::CursorMoved{..}|WindowEvent::MouseWheel{..}|WindowEvent::ModifiersChanged(_));
    }
    if let WindowEvent::CursorMoved{position,..}=event{
        state.match_state.input.set_cursor_from_window_in_screen(&state.platform,&state.renderer,
            state.frontend.chrome.screen(),position.x as f32,position.y as f32);return true;
    }
    if let WindowEvent::ModifiersChanged(mods)=event{
        LIVE.with(|slot|{if let Some(l)=slot.borrow_mut().as_mut(){l.shift=mods.state().shift_key();}});return true;
    }
    let button=match event{WindowEvent::MouseInput{state:edge,button,..}=>Some((*button,edge.is_pressed())),_=>None};
    let key=match event{
        WindowEvent::KeyboardInput{event,..} if event.state.is_pressed()&&!event.repeat=>match event.physical_key{
            PhysicalKey::Code(KeyCode::KeyS)=>Some(false),PhysicalKey::Code(KeyCode::KeyD)=>Some(true),_=>None},_=>None,
    };
    if button.is_none()&&key.is_none(){return false;}
    LIVE.with(|slot|{
        let mut slot=slot.borrow_mut();let Some(live)=slot.as_mut()else{return;};
        if button==Some((MouseButton::Left,true))&&sidebar_click(state,live,true){live.drag=None;return;}
        if button==Some((MouseButton::Right,true))&&sidebar_click(state,live,false){return;}
        let Some(replica)=live.replica.as_ref()else{return;};
        let Some(manifest)=live.shared.try_lock().ok().and_then(|s|s.manifest.clone())else{return;};
        let input=&state.match_state.input;
        let (cx,cy)=input.cursor_position();
        let (x,y)=crate::app::input::camera::screen_point_to_world_cell(input,&state.match_state.sim_runtime,cx,cy);
        let cell=manifest.display_project(x,y);
        let battlefield=crate::app::input::camera::cursor_over_battlefield(&state.platform,&state.renderer,
            state.frontend.chrome.screen(),input,state.match_state.match_presentation.sidebar_layout_spec(),&state.settings);
        if button==Some((MouseButton::Right,true))&&live.placement.is_some(){live.placement=None;return;}
        if button==Some((MouseButton::Left,true)){
            if let Some(name)=live.placement.as_ref(){
                if let Some(cell)=cell.filter(|c|battlefield&&manifest.unproject(*c).is_some_and(|(region,_,_)|region==0)){
                    if live.commands.try_send(w::Command::PlaceBuilding{type_name:name.clone(),cell}).is_ok(){live.placement=None;}
                }
                return;
            }
            live.drag=cell.filter(|_|battlefield);return;
        }
        if button==Some((MouseButton::Left,false)){
            let Some(start)=live.drag.take()else{return;};
            let Some(end)=cell.filter(|_|battlefield)else{return;};
            let mut next=if live.shift{live.selected.clone()}else{BTreeSet::new()};
            let candidates=replica.actors.values().filter(|a|a.player==Some(0)&&live.drawn.contains_key(&a.id)
                &&(start.u.min(end.u)..=start.u.max(end.u)).contains(&a.cell.u)
                &&(start.v.min(end.v)..=start.v.max(end.v)).contains(&a.cell.v));
            for a in candidates.take(if start==end{1}else{w::MAX_COMMANDS}){
                if start==end&&live.shift&&next.contains(&a.id){next.remove(&a.id);}
                else if next.len()<w::MAX_COMMANDS{next.insert(a.id);}
            }
            if let Some(rt)=state.match_state.sim_runtime.write_sim(SimWrite::Presentation){
                for id in live.selected.symmetric_difference(&next){
                    if let Some((display,_))=live.drawn.get(id){rt.simulation.federation_select_draw_actor(*display,next.contains(id));}
                }
            }
            live.selected=next;state.platform.window.request_redraw();return;
        }
        let target=cell.filter(|c|manifest.unproject(*c).is_some());
        let pick=target.and_then(|c|replica.actors.values().find(|a|a.cell==c&&a.player!=Some(0)));
        for id in &live.selected{
            let Some(a)=replica.actors.get(id).filter(|a|a.player==Some(0))else{continue;};
            let command=if let Some(deploy)=key{
                if deploy{w::Command::Deploy{actor:a.id,epoch:a.epoch}}else{w::Command::Stop{actor:a.id,epoch:a.epoch}}
            }else if button==Some((MouseButton::Right,true))&&battlefield{
                let Some(cell)=target else{return;};
                if live.shift{w::Command::ForceAttackCell{actor:a.id,epoch:a.epoch,target:cell}}
                else if let Some(t)=pick{w::Command::Attack{actor:a.id,epoch:a.epoch,target:t.id,target_epoch:t.epoch}}
                else{w::Command::Move{actor:a.id,epoch:a.epoch,target:cell}}
            }else{return;};
            if live.commands.try_send(command).is_err(){log::warn!("federation command queue busy or disconnected");break;}
        }
    });true
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interpolation_stops_at_committed_position(){
        let start=Instant::now();
        let m=Motion{from:[100,200,0],goal:[300,0,60],start,duration:Duration::from_millis(100)};
        assert_eq!(m.at(start),[100,200,0]);
        assert_eq!(m.at(start+Duration::from_millis(50)),[200,100,30]);
        assert_eq!(m.at(start+Duration::from_millis(500)),[300,0,60]);
    }
}
