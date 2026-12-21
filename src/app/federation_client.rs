//! Experimental desktop operator view. A native regional checkpoint replaces
//! the local display world; the client never admits a simulation frame.
use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use super::{AppState, GameScreen};
use crate::app::match_runtime::sim_host::SimWrite;
use crate::sim::snapshot::GameSnapshot;

const MAX_BYTES: u64 = 64 * 1024 * 1024;
static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

fn path() -> Option<&'static PathBuf> {
    PATH.get_or_init(|| std::env::var_os("VERA20K_FEDERATION_VIEW_FILE").map(PathBuf::from)).as_ref()
}
#[path="federation_play_client.rs"] mod play;
pub(super) fn enabled() -> bool { path().is_some() || play::enabled() }

#[derive(Default)]
struct Viewer {
    next_poll: Option<Instant>,
    stamp: Option<(SystemTime, u64)>,
    tick: Option<u64>,
    announced: bool,
    content: Option<(u64, u64)>,
}
thread_local! { static VIEWER: RefCell<Viewer> = RefCell::new(Viewer::default()); }

fn title(state: &AppState, message: &str) {
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(window) = state.platform.window.as_winit() {
        window.set_title(&format!("VERA20k | Federation | {message}"));
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (state, message);
}

fn import(state: &mut AppState, viewer: &mut Viewer, path: &PathBuf) -> Result<(), String> {
    if state.match_state.live_network.is_some() || state.match_state.session_mode().is_network() {
        return Err("native view only admits an offline bootstrap map".into());
    }
    let Some(runtime) = state.match_state.sim_runtime.home_runtime() else { return Ok(()); };
    let map_hash=state.match_state.map_meta.hash().ok_or("native view bootstrap has no map digest")?;
    let file=match std::fs::File::open(path) {
        Ok(file)=>file,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),
        Err(e)=>return Err(e.to_string()),
    };
    let meta=file.metadata().map_err(|e|e.to_string())?;
    let stamp=(meta.modified().map_err(|e|e.to_string())?,meta.len());
    if viewer.stamp==Some(stamp) {return Ok(());}
    viewer.stamp=Some(stamp);
    if meta.len()>MAX_BYTES {return Err("native view file exceeds cap".into());}
    let mut bytes=Vec::new();
    file.take(MAX_BYTES+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len() as u64!=meta.len() {return Err("native view file changed during read".into());}
    let started=Instant::now();
    let content=(map_hash,runtime.resources.rules.simulation_config_hash());
    if viewer.content.is_some_and(|previous|previous!=content) {
        return Err("native viewer bootstrap changed during this session".into());
    }
    let incoming=GameSnapshot::restore_federation_view(&bytes,map_hash,&runtime.resources,
        *runtime.simulation.terrain_speed_config(),vera20k_core::sim_drivers(),viewer.tick)?;
    if let Some(sim)=incoming {
        let tick=sim.session().tick();
        let objects=sim.entities().len();
        let runtime=state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle)
            .ok_or("native view lost bootstrap runtime")?;
        runtime.simulation=sim;
        viewer.tick=Some(tick);
        viewer.content=Some(content);
        state.match_state.control.set_sandbox_full_visibility(true);
        // Presentation receives a new world generation, but preserves the
        // same map, asset atlases, camera and scenario generation.
        title(state,&format!("READ ONLY | server tick {tick}"));
        let elapsed_ms=started.elapsed().as_secs_f64()*1000.0;
        log::info!("federation_native_view tick={tick} objects={objects} bytes={} restore_ms={elapsed_ms:.2}",bytes.len());
        if let Some(receipt)=std::env::var_os("VERA20K_FEDERATION_VIEW_RECEIPT") {
            let result=std::fs::OpenOptions::new().append(true).open(receipt)
                .and_then(|mut f|writeln!(f,"{tick},{objects},{},{elapsed_ms:.2}",bytes.len()));
            if let Err(e)=result {log::warn!("native view receipt failed: {e}");}
        }
        state.platform.window.request_redraw();
    }
    Ok(())
}

pub(super) fn managed_exit_requested()->bool{play::enabled()&&play::managed_exit_requested()}
pub(super) fn render_clock(state:&AppState)->Option<std::time::Instant>{
    (play::enabled()&&*state.frontend.chrome.screen()==GameScreen::InGame).then(std::time::Instant::now)
}
pub(super) fn record_render(start:Option<std::time::Instant>){
    use std::time::{Duration,Instant};
    struct Timing{began:Instant,count:u64,sum:Duration,max:Duration}
    thread_local!{static TIMING:std::cell::RefCell<Option<Timing>>=const{std::cell::RefCell::new(None)};}
    let Some(start)=start else{return;};
    let now=Instant::now();let elapsed=now.saturating_duration_since(start);
    TIMING.with(|slot|{
        let mut slot=slot.borrow_mut();
        let t=slot.get_or_insert(Timing{began:start,count:0,sum:Duration::ZERO,max:Duration::ZERO});
        t.count+=1;t.sum+=elapsed;t.max=t.max.max(elapsed);
        let interval=now.saturating_duration_since(t.began);
        if interval>=Duration::from_secs(1){
            log::info!("federation_render presented={} interval_ms={:.3} mean_cpu_pass_ms={:.3} max_cpu_pass_ms={:.3}",
                t.count,interval.as_secs_f64()*1000.0,t.sum.as_secs_f64()*1000.0/t.count as f64,t.max.as_secs_f64()*1000.0);
            *slot=None;
        }
    });
}
/// True means this entire ordinary runtime service must be bypassed. Even
/// missing, stale, incompatible, or corrupt data may never fall back to ticks.
pub(super) fn service(state: &mut AppState) -> bool {
    if *state.frontend.chrome.screen()!=GameScreen::InGame {return false;}
    if play::enabled(){play::service(state);return true;}
    let Some(path)=path() else {return false;};
    VIEWER.with(|cell| {
        let mut viewer=cell.borrow_mut();
        if !viewer.announced {
            viewer.announced=true;
            log::info!("federation native viewer waiting for {}",path.display());
            title(state,"WAITING FOR SERVER - NO LOCAL TICKS");
        }
        let now=Instant::now();
        if viewer.next_poll.is_some_and(|due|now<due) {return;}
        viewer.next_poll=Some(now+Duration::from_millis(150));
        if let Err(e)=import(state,&mut viewer,path) {
            title(state,"VIEW REJECTED - NO LOCAL TICKS");
            log::warn!("federation native view rejected: {e}");
        }
    });
    true
}

/// Only the camera may change. This deliberately does not route game input,
/// save, restart, chat, cheats or normal command handling.
pub(super) fn input(state: &mut AppState, event: &winit::event::WindowEvent,
    event_loop: &winit::event_loop::ActiveEventLoop) -> bool {
    use winit::event::{WindowEvent,MouseScrollDelta};
    use winit::keyboard::{PhysicalKey,KeyCode};
    if !enabled() || *state.frontend.chrome.screen()!=GameScreen::InGame {return false;}
    if play::enabled()&&play::tactical(state,event){return true;}
    let (mut dx,mut dy,mut zoom)=(0.0f32,0.0f32,1.0f32);
    match event {
        WindowEvent::CloseRequested=>{event_loop.exit();return true;},
        WindowEvent::KeyboardInput{event,..}=>{
            if !event.state.is_pressed(){return true;}
            match event.physical_key {
                PhysicalKey::Code(KeyCode::Escape)=>{event_loop.exit();return true;},
                PhysicalKey::Code(KeyCode::ArrowLeft)=>dx=-80.0,
                PhysicalKey::Code(KeyCode::ArrowRight)=>dx=80.0,
                PhysicalKey::Code(KeyCode::ArrowUp)=>dy=-80.0,
                PhysicalKey::Code(KeyCode::ArrowDown)=>dy=80.0,
                PhysicalKey::Code(KeyCode::Equal|KeyCode::NumpadAdd)=>zoom=1.15,
                PhysicalKey::Code(KeyCode::Minus|KeyCode::NumpadSubtract)=>zoom=1.0/1.15,
                _=>return true,
            }
        }
        WindowEvent::MouseWheel{delta,..}=>{
            let y=match delta {MouseScrollDelta::LineDelta(_,y)=>*y,MouseScrollDelta::PixelDelta(p)=>p.y as f32};
            if y>0.0 {zoom=1.15;} else if y<0.0 {zoom=1.0/1.15;}
        }
        WindowEvent::MouseInput{..}|WindowEvent::Touch(_)|WindowEvent::Ime(_)=>return true,
        _=>return false,
    }
    let sw=state.renderer.render_width(state.frontend.chrome.screen()) as f32;
    let sh=state.renderer.render_height(state.frontend.chrome.screen()) as f32;
    let (input,world)=state.match_state.camera_mut();
    input.set_camera_position(input.camera_x()+dx,input.camera_y()+dy);
    if zoom!=1.0 {input.set_zoom_immediate((input.zoom_level()*zoom).clamp(0.5,2.0));}
    crate::app::input::camera::clamp_camera_to_playable_area(
        &state.platform,&state.renderer,input,world,&state.settings,sw,sh);
    state.platform.window.request_redraw();
    true
}
