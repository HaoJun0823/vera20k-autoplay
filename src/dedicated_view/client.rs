use super::watch_art::{ArtStats, WatchArt};
use super::watch_gpu::{Renderer, GpuStats};
use crate::render::gpu::GpuContext;
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use serde::Deserialize;
use serde_json::{Value,json};
use crate::util::watch_local::{self,Command as LocalCommand,Request as LocalRequest,MAX_REQUEST,MAX_RESPONSE};
use std::{fs, io::Read, net::{SocketAddr, UdpSocket,TcpStream}, path::{Path, PathBuf},
    sync::{Arc,Mutex,mpsc::{self,SyncSender},atomic::{AtomicBool,Ordering}}, thread, time::{Duration, Instant}};
use crate::net::dedicated_watch::{Committed, Counters, Receiver, DATAGRAM};
use crate::util::watch_pages::Stats as PageStats;
use crate::util::sha256::sha256_hex;
use winit::{application::ApplicationHandler, dpi::LogicalSize, event::{WindowEvent, ElementState,MouseButton},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop}, keyboard::{Key, NamedKey},
    window::{Window, WindowId}};

const MAX_SIDE: u32 = 2048;
const MAX_PNG: u64 = 32 * 1024 * 1024;
const MAX_METADATA:u64=48*1024*1024;

#[derive(Deserialize)]
struct Metadata {
    schema: u32,
    kind: String,
    #[serde(default)]
    overlay_free: bool,
    ground: crate::util::watch_terrain::GroundBase,
    map: String,
    map_hash: String,
    area: [i64; 4],
    factor: u32,
    width: u32,
    height: u32,
    png_sha256: String,
}

struct Background {
    metadata: Metadata,
    pixels: RgbaImage,
}

fn bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file() && metadata.len() <= limit, "local file size limit");
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "local file grew above limit");
    Ok(bytes)
}

impl Background {
    fn load(png: &Path, metadata: &Path) -> Result<Self> {
        let m: Metadata = serde_json::from_slice(&bounded(metadata, MAX_METADATA)?)?;
        ensure!(m.schema == 3 && m.overlay_free && m.ground.valid() && m.kind == "native_watch_background",
            "DS-C5 requires a regenerated schema-3 native ground template and overlay-free background");
        ensure!(m.factor > 0 && m.factor <= 65536
            && (1..=MAX_SIDE).contains(&m.width) && (1..=MAX_SIDE).contains(&m.height)
            && m.area[0..2].iter().all(|v| (-1_000_000..=1_000_000).contains(v))
            && m.area[2] >= 0 && m.area[3] >= 0
            && m.area[2] / i64::from(m.factor) == i64::from(m.width)
            && m.area[3] / i64::from(m.factor) == i64::from(m.height),
            "invalid native background geometry");
        let bytes = bounded(png, MAX_PNG)?;
        ensure!(sha256_hex(&bytes) == m.png_sha256, "background PNG digest mismatch");
        ensure!(bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n"
            && &bytes[12..16] == b"IHDR"
            && u32::from_be_bytes(bytes[16..20].try_into()?) == m.width
            && u32::from_be_bytes(bytes[20..24].try_into()?) == m.height,
            "background header/dimensions mismatch");
        let pixels = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.to_rgba8();
        ensure!(pixels.dimensions() == (m.width, m.height), "decoded background dimensions mismatch");
        Ok(Self { metadata: m, pixels })
    }

}

#[derive(Default)]
struct Inbox {
    latest:Option<(Committed,Instant)>,
    counters:Counters,
    pages:PageStats,
    waiting:bool,
    overwritten:u64,
    max_ingest_us:u64,
    error:Option<String>,
    seat:Option<Value>,
    notice:Option<String>,
}
struct Network {
    inbox:Arc<Mutex<Inbox>>,
    stop:Arc<AtomicBool>,
    thread:Option<thread::JoinHandle<()>>,
    command:Option<SyncSender<LocalCommand>>,
    interrupt:Option<TcpStream>,
}
impl Network {
    fn start(socket:UdpSocket,mut receiver:Receiver,base_hash:String,dims:(u16,u16))->Result<Self> {
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        let inbox=Arc::new(Mutex::new(Inbox::default()));
        let stop=Arc::new(AtomicBool::new(false));
        let shared=Arc::clone(&inbox);
        let stopped=Arc::clone(&stop);
        let thread=thread::Builder::new().name("watch-ingress".into()).spawn(move || {
            let mut packet=[0u8;DATAGRAM+1];
            let mut reported=Instant::now();
            let mut max_ingest_us=0u64;
            while !stopped.load(Ordering::Relaxed) {
                let frame=match socket.recv_from(&mut packet) {
                    Ok((len,source)) if source.ip().is_loopback()=>{
                        let started=Instant::now();
                        let frame=receiver.ingest(&packet[..len]);
                        max_ingest_us=max_ingest_us.max(started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64);
                        frame
                    },
                    Ok(_)=>None,
                    Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut)=>None,
                    Err(e)=>{
                        if let Ok(mut i)=shared.lock(){i.error=Some(e.to_string());}
                        break;
                    }
                };
                if let Some(f)=frame.as_ref() {
                    if !f.baseline.observer.as_ref().is_none_or(|scene|
                        scene.projection.overlays.is_some() && scene.projection.scenery.is_some()
                        && scene.projection.map_revision.is_some()
                        && scene.projection.ground.as_ref().is_some_and(|p|p.base_signature==base_hash && p.omitted==0)
                        && (scene.map_width,scene.map_height)==dims) {
                        if let Ok(mut i)=shared.lock(){i.error=Some("DS-C6 requires matching complete authoritative ground/map projection".into());}
                        break;
                    }
                }
                if frame.is_some() || reported.elapsed()>=Duration::from_millis(20) {
                    let Ok(mut i)=shared.lock() else {break;};
                    i.counters=receiver.counters;i.pages=receiver.paged.stats;
                    i.waiting=receiver.waiting_for_map_keyframe;i.max_ingest_us=max_ingest_us;
                    if let Some(f)=frame {
                        if i.latest.replace((f,Instant::now())).is_some(){i.overwritten+=1;}
                    }
                    reported=Instant::now();
                }
            }
        })?;
        Ok(Self{inbox,stop,thread:Some(thread),command:None,interrupt:None})
    }
    fn connect(address:SocketAddr,instance:u64,token:String,mut receiver:Receiver,base_hash:String,dims:(u16,u16),player:bool)->Result<Self> {
        ensure!(address.ip().is_loopback() && watch_local::valid_token(&token),"private loopback endpoint/token required");
        let mut socket=TcpStream::connect_timeout(&address,Duration::from_secs(4))?;
        socket.set_nodelay(true)?;
        let interrupt=socket.try_clone()?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        socket.set_write_timeout(Some(Duration::from_secs(5)))?;
        let inbox=Arc::new(Mutex::new(Inbox::default()));
        let stop=Arc::new(AtomicBool::new(false));
        let shared=Arc::clone(&inbox);let stopped=Arc::clone(&stop);
        let (command,rx)=mpsc::sync_channel::<LocalCommand>(1);
        let thread=thread::Builder::new().name("local-authoritative-view".into()).spawn(move || {
            let result=(||->Result<()>{
                let mut last=0u64;
                while !stopped.load(Ordering::Relaxed) {
                    if let Ok(command)=rx.try_recv() {
                        let stopping=matches!(&command,LocalCommand::Admin{action:watch_local::AdminAction::Stop,..});
                        let r=LocalRequest{token:token.clone(),instance,command};
                        watch_local::write(&mut socket,&r,MAX_REQUEST)?;
                        let reply:Value=watch_local::read(&mut socket,MAX_RESPONSE)?;
                        let notice=if reply["kind"]=="admitted" {format!("admitted at tick {} (not necessarily executed yet)",reply["tick"])}
                            else if reply["kind"]=="admin_ok" {
                                if stopping {"Authority stop accepted; Esc detaches".to_owned()}
                                else {format!("Authority {} accepted",reply["action"])}
                            } else {reply["message"].as_str().unwrap_or("order refused").to_owned()};
                        if let Ok(mut i)=shared.lock(){i.notice=Some(notice);}
                        if stopping && reply["kind"]=="admin_ok" { return Ok(()); }
                    }
                    let r=LocalRequest{token:token.clone(),instance,command:LocalCommand::Snapshot};
                    watch_local::write(&mut socket,&r,MAX_REQUEST)?;
                    let mut reply:Value=watch_local::read(&mut socket,MAX_RESPONSE)?;
                    if reply["kind"]=="error" {
                        ensure!(reply["message"]=="starting","local endpoint: {}",reply["message"]);
                    } else {
                        ensure!(reply["kind"]=="snapshot","invalid local reply");
                        ensure!(player || reply["seat"].is_null(),
                            "observer cannot attach to an active player endpoint");
                        let seq=reply["sequence"].as_u64().context("snapshot identity")?;
                        if seq!=last {
                            let started=Instant::now();
                            let body=std::mem::take(&mut reply["body"]);
                            let f=receiver.ingest_reliable(seq,body).context("invalid authoritative snapshot")?;
                            ensure!(f.baseline.observer.as_ref().is_none_or(|scene|
                                scene.projection.overlays.is_some() && scene.projection.scenery.is_some()
                                && scene.projection.map_revision.is_some()
                                && scene.projection.ground.as_ref().is_some_and(|p|p.base_signature==base_hash && p.omitted==0)
                                && (scene.map_width,scene.map_height)==dims),"local ground identity mismatch or incomplete projection");
                            let seat=std::mem::take(&mut reply["seat"]);
                            let Ok(mut i)=shared.lock() else {break;};
                            i.counters=receiver.counters;
                            i.max_ingest_us=i.max_ingest_us.max(started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64);
                            i.seat=(!seat.is_null()).then_some(seat);
                            if i.latest.replace((f,Instant::now())).is_some(){i.overwritten+=1;}
                            last=seq;
                        }
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                Ok(())
            })();
            if let Err(e)=result {if let Ok(mut i)=shared.lock(){i.error=Some(format!("local connection: {e:#}"));}}
        })?;
        Ok(Self{inbox,stop,thread:Some(thread),command:player.then_some(command),interrupt:Some(interrupt)})
    }
}
impl Drop for Network {
    fn drop(&mut self) {
        self.stop.store(true,Ordering::Relaxed);
        if let Some(socket)=self.interrupt.take(){let _=socket.shutdown(std::net::Shutdown::Both);}
        if let Some(t)=self.thread.take(){let _=t.join();}
    }
}

struct App {
    network:Network,
    receive_counters:Counters,
    page_stats:PageStats,
    waiting_pages:bool,
    overwritten:u64,
    max_ingest_us:u64,
    seat:Option<Value>,
    notice:String,
    selected:Option<u64>,
    cursor:[f64;2],
    type_input:Option<(bool,String)>,
    // Snapshot of explicitly offered native types while the picker is open.
    // Admission always happens again on the server, never locally.
    picker:Option<(bool,Vec<Value>,usize)>,
    confirm_stop:Option<Instant>,
    placing:Option<String>,
    background: Background,
    art: Option<WatchArt>,
    stats: ArtStats,
    gpu_stats: GpuStats,
    current: Option<Committed>,
    renderer: Option<Renderer>,
    standalone_gpu: Option<GpuContext>,
    window: Option<Arc<Window>>,
    last_packet: Option<Instant>,
    redraw_pending: bool,
    deferred_retries: u8,
    title_cache: String,
    witness: Option<PathBuf>,
    first_tick: Option<u64>,
    first_generation: Option<u64>,
    first_digest: Option<String>,
    first_resource_signature: Option<String>,
    first_resource_draw_signature: Option<u64>,
    min_gap: u64,
    deadline: Option<Instant>,
    result: Option<Result<()>>,
    max_render_us:u64,
    last_render_us:u64,
}

impl App {
    fn finish(&mut self, event_loop: &ActiveEventLoop, result: Result<()>) {
        self.result = Some(result);
        event_loop.exit();
    }

    fn receive(&mut self) -> Result<()> {
        // The ingress thread drains UDP and builds complete scenes even
        // while the GPU is busy. Only the latest scene crosses this lock.
        let (frame,counters,pages,waiting,overwritten,max_ingest_us,error,seat,notice)={
            let mut i=self.network.inbox.lock().map_err(|_|anyhow::anyhow!("watch inbox poisoned"))?;
            (i.latest.take(),i.counters,i.pages,i.waiting,i.overwritten,i.max_ingest_us,i.error.take(),i.seat.clone(),i.notice.take())
        };
        if let Some(error)=error {anyhow::bail!("{error}");}
        self.receive_counters=counters;self.page_stats=pages;
        self.waiting_pages=waiting;self.overwritten=overwritten;self.max_ingest_us=max_ingest_us;
        if let Some(notice)=notice {self.notice=notice;self.redraw_pending=true;}
        if let Some((frame,at))=frame {
            if self.current.as_ref().is_none_or(|old|old.key.generation!=frame.key.generation) {
                self.selected=None;self.placing=None;self.type_input=None;self.picker=None;self.confirm_stop=None;
            }
            self.seat=seat;
            if self.selected.is_some_and(|id|!self.owns(id)){self.selected=None;}
            self.last_packet=Some(at);self.current=Some(frame);
            self.deferred_retries=0;self.redraw_pending=true;
        }
        Ok(())
    }

    fn owns(&self,id:u64)->bool {
        self.seat.as_ref().and_then(|s|s["owned"].as_array())
            .is_some_and(|rows|rows.iter().any(|v|v.as_u64()==Some(id)))
    }

    fn send_order(&mut self,order:Value) {
        let Some(f)=self.current.as_ref() else {return;};
        if self.seat.is_none() || !matches!(f.baseline.phase,crate::net::dedicated_watch::Phase::Running|crate::net::dedicated_watch::Phase::Paused)
            || self.last_packet.is_none_or(|at|at.elapsed()>Duration::from_secs(3)) {self.notice="no current active seat".into();return;}
        self.notice=if self.network.command.as_ref().is_some_and(|tx|tx.try_send(LocalCommand::Order{generation:f.key.generation,order}).is_ok()){
            "order sent; awaiting native receipt".into()
        } else {"local order queue busy".into()};
    }

    fn pointer_order(&mut self,button:MouseButton) {
        if self.seat.is_none(){return;}
        let Some(world)=self.renderer.as_ref().and_then(|r|r.world_at(self.cursor[0],self.cursor[1])) else {return;};
        let Some(scene)=self.current.as_ref().and_then(|f|f.baseline.observer.as_ref()) else {return;};
        let near=|own:bool|scene.objects.iter().filter(|a|!a.visual.hidden && (!own || self.owns(a.id)))
            .filter_map(|a|{
                let dx=a.visual.world_x as f32-world[0];let dy=a.visual.world_y as f32-world[1];
                let d=(dx*dx+dy*dy)*world[2]*world[2];
                (d<=22.*22.).then_some((a.id,d))
            }).min_by(|a,b|a.1.total_cmp(&b.1)).map(|(id,_)|id);
        let cell=||{
            use crate::map::terrain::{iso_to_screen,TILE_WIDTH,TILE_HEIGHT};
            let patch=scene.projection.ground.as_ref()?;
            self.background.metadata.ground.rows.iter().filter_map(|base|{
                let r=patch.rows.binary_search_by_key(&base.order(),|r|r.order()).ok().map_or(*base,|i|patch.rows[i]);
                let (x,y)=iso_to_screen(r.0,r.1,r.5);
                let d=(world[0]-x-TILE_WIDTH/2.).abs()/(TILE_WIDTH/2.)
                     +(world[1]-y-TILE_HEIGHT/2.).abs()/(TILE_HEIGHT/2.);
                (d<=1.1).then_some((r.0,r.1,d))
            }).min_by(|a,b|a.2.total_cmp(&b.2)).map(|(x,y,_)|(x,y))
        };
        if button==MouseButton::Left {
            if let Some(ty)=self.placing.clone() {
                if let Some((x,y))=cell(){self.placing=None;self.send_order(json!({"action":"place","type_name":ty,"x":x,"y":y}));}
            } else {self.selected=near(true);}
        } else if button==MouseButton::Right {
            if let Some(unit)=self.selected {
                if let Some(target)=near(false).filter(|id|!self.owns(*id)) {
                    self.send_order(json!({"action":"attack","unit":unit,"target":target}));
                } else if let Some((x,y))=cell(){self.send_order(json!({"action":"move","unit":unit,"x":x,"y":y}));}
            }
        }
        self.redraw_pending=true;
    }

    fn play_key(&mut self,key:&Key)->bool {
        use watch_local::AdminAction;
        if self.network.command.is_some() {
            let admin=match key {
                Key::Named(NamedKey::F7)=>Some(AdminAction::Checkpoint),
                Key::Named(NamedKey::F8)=>Some(if self.current.as_ref().is_some_and(|f|
                    f.baseline.phase==crate::net::dedicated_watch::Phase::Paused) {
                    AdminAction::Resume
                } else {AdminAction::Pause}),
                Key::Named(NamedKey::F9)=>Some(AdminAction::Save),
                Key::Named(NamedKey::F10)=>{
                    if self.confirm_stop.take().is_some_and(|t|t.elapsed()<Duration::from_secs(5)) {
                        Some(AdminAction::Stop)
                    } else {
                        self.confirm_stop=Some(Instant::now());
                        self.notice="Press F10 again within 5 seconds to stop the authority".into();
                        self.redraw_pending=true;return true;
                    }
                },
                _=>None,
            };
            if let Some(action)=admin {
                self.picker=None;self.type_input=None;self.placing=None;
                if let Some(frame)=self.current.as_ref() {
                    self.notice=if self.network.command.as_ref().is_some_and(|tx|
                        tx.try_send(LocalCommand::Admin{generation:frame.key.generation,action}).is_ok()) {
                        "administrator request sent".into()
                    } else {"local command queue busy".into()};
                }
                self.redraw_pending=true;return true;
            }
        }
        if self.seat.is_none(){return false;}
        if let Some((place,rows,mut index))=self.picker.take() {
            match key {
                Key::Named(NamedKey::Enter)=>{
                    if let Some(ty)=rows.get(index).and_then(|v|v["type_name"].as_str()) {
                        if place{self.placing=Some(ty.to_owned());}
                        else{self.send_order(json!({"action":"build","type_name":ty}));}
                    }
                    self.redraw_pending=true;return true;
                }
                Key::Named(NamedKey::ArrowLeft|NamedKey::ArrowUp)=>index=index.checked_sub(1).unwrap_or(rows.len()-1),
                Key::Named(NamedKey::ArrowRight|NamedKey::ArrowDown)=>index=(index+1)%rows.len(),
                _=>{}
            }
            self.picker=Some((place,rows,index));self.redraw_pending=true;return true;
        }
        // Configured desktop sessions supply the real native build roster.
        // D1's typed fallback remains available for old manifests.
        if let Key::Character(v)=key {
            let place=v.eq_ignore_ascii_case("p");
            if place || v.eq_ignore_ascii_case("b") {
                if let Some(options)=self.seat.as_ref().and_then(|s|s["build_options"].as_array()) {
                    let rows=if place {
                        self.seat.as_ref().and_then(|s|s["factories"].as_array()).into_iter().flatten()
                            .filter(|f|f["state"]=="Done" && matches!(f["category"].as_str(),Some("Building"|"Defense")))
                            .cloned().collect::<Vec<_>>()
                    } else {options.clone()};
                    if rows.is_empty() {self.notice=if place{"No ready structure".into()}else{"No native build options yet".into()};}
                    else {self.picker=Some((place,rows,0));}
                    self.redraw_pending=true;return true;
                }
            }
        }
        if let Some((place,mut text))=self.type_input.take() {
            match key {
                Key::Named(NamedKey::Enter)=>{
                    if !text.is_empty() {
                        if place{self.placing=Some(text);}else{self.send_order(json!({"action":"build","type_name":text}));}
                    }
                },
                Key::Named(NamedKey::Backspace)=>{text.pop();self.type_input=Some((place,text));},
                Key::Character(v)=>{if v.len()==1 && v.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_') && text.len()<32 {
                    text.push_str(&v.to_ascii_uppercase());
                }self.type_input=Some((place,text));},
                _=>{self.type_input=Some((place,text));}
            }
            return true;
        }
        match key {
            Key::Named(NamedKey::Tab)=>{
                let mut ids:Vec<u64>=self.seat.as_ref().and_then(|s|s["owned"].as_array()).into_iter().flatten().filter_map(Value::as_u64).collect();
                ids.sort_unstable();
                self.selected=ids.iter().copied().find(|id|self.selected.is_none_or(|old|*id>old)).or_else(||ids.first().copied());
                if let Some(a)=self.current.as_ref().and_then(|f|f.baseline.observer.as_ref())
                    .and_then(|s|s.objects.iter().find(|a|Some(a.id)==self.selected)) {
                    if let Some(r)=self.renderer.as_mut(){r.focus(a.visual.world_x as f32,a.visual.world_y as f32);}
                }
            },
            Key::Character(v) if v.eq_ignore_ascii_case("d")=>{if let Some(unit)=self.selected {self.send_order(json!({"action":"deploy","unit":unit}));}},
            Key::Character(v) if v.eq_ignore_ascii_case("s")=>{if let Some(unit)=self.selected {self.send_order(json!({"action":"stop","unit":unit}));}},
            Key::Character(v) if v.eq_ignore_ascii_case("v")=>self.send_order(json!({"action":"place_mobile","category":"Vehicle"})),
            Key::Character(v) if v.eq_ignore_ascii_case("i")=>self.send_order(json!({"action":"place_mobile","category":"Infantry"})),
            Key::Character(v) if v.eq_ignore_ascii_case("b")=>self.type_input=Some((false,String::new())),
            Key::Character(v) if v.eq_ignore_ascii_case("p")=>self.type_input=Some((true,String::new())),
            _=>return false,
        }
        self.redraw_pending=true;true
    }

    fn title(&self) -> String {
        let state = if self.waiting_pages {
            "WAITING PAGES / last complete scene".to_owned()
        } else if self.last_packet.is_some_and(|at| at.elapsed() > Duration::from_secs(3)) {
            "STALE / waiting".to_owned()
        } else if let Some(frame) = &self.current {
            format!("{:?}", frame.baseline.phase)
        } else { "Waiting for server".to_owned() };
        let progress = self.current.as_ref().map_or(String::new(), |frame| format!(
            " | gen {} | tick {} | actors {}", frame.key.generation, frame.baseline.tick,
            frame.baseline.observer.as_ref().map_or(0, |scene| scene.objects.len())));
        if let Some(seat)=self.seat.as_ref() {
            let selected=self.current.as_ref().and_then(|f|f.baseline.observer.as_ref()).and_then(|s|s.objects.iter().find(|a|Some(a.id)==self.selected));
            let choice=selected.map_or("none".to_owned(),|a|format!("{} #{} HP {}",a.type_name,a.id,a.health));
            let prompt=self.picker.as_ref().and_then(|(place,rows,index)|rows.get(*index).map(|row|
                format!("{} {}/{}: {} {} [arrows, Enter, Esc]",if *place{"Place"}else{"Build"},index+1,rows.len(),
                    row["type_name"].as_str().unwrap_or("?"),row["cost"].as_i64().map_or(String::new(),|c|format!("cost {c}")))))
                .or_else(||self.type_input.as_ref().map(|(place,text)|format!("{}: {text} [Enter]",if *place{"Place type"}else{"Build type"})))
                .or_else(||self.placing.as_ref().map(|t|format!("Place {t}: click ground"))).unwrap_or_else(||self.notice.clone());
            let factory=seat["factories"].as_array().and_then(|v|v.first()).map_or(String::new(),|f|
                format!(" | {} {} {}",f["type_name"],f["state"],f["progress"]));
            return format!("{prompt} | {state} | credits {} | power {}/{}{factory} | {choice}{progress} | VERA20k authority player (local full-view)",
                seat["house"]["credits"],seat["house"]["power_output"],seat["house"]["power_drain"]);
        }
        if self.network.command.is_some() {
            return format!("{} | VERA20k local observer | {state}{progress}",self.notice);
        }
        format!("VERA20k dedicated watch — {} — {state}{progress} | SHP {} VXL {} fallback {} | FX {}/{} | cells {} ore {} bridge {} missing/deferred/omitted {}/{}/{} | TMP {} ({} missing) live changes {} | scenery {}/{} missing/deferred/omitted {}/{}/{} | +/- zoom, arrows pan | local sim: none",
            self.background.metadata.map, self.stats.shp, self.stats.voxel, self.stats.fallback, self.stats.animations, self.stats.projectiles,
            self.stats.overlays, self.stats.resources, self.stats.bridges,
            self.stats.overlays_missing, self.stats.overlays_deferred, self.stats.overlays_omitted,
            self.gpu_stats.ground_instances,self.gpu_stats.ground_missing,self.gpu_stats.ground_changed_rows,
            self.stats.terrain_objects,self.stats.smudges,self.stats.scenery_missing,self.stats.scenery_deferred,self.stats.scenery_omitted)
    }

    fn wants_witness(&self) -> bool {
        if self.witness.is_none() { return false; }
        let Some(frame)=&self.current else { return false; };
        let Some(scene)=&frame.baseline.observer else { return false; };
        let Some(layer)=&scene.projection.overlays else { return false; };
        if layer.omitted != 0 || layer.resource_cells == 0 { return false; }
        !scene.objects.is_empty() && (self.first_tick.is_none()
            || self.first_generation != Some(frame.key.generation)
            || (scene.tick >= self.first_tick.unwrap_or(scene.tick).saturating_add(self.min_gap)
                && self.first_resource_signature.as_deref()!=Some(layer.resource_signature.as_str())))
    }

    fn witness_after_present(&mut self, image: RgbaImage) -> Result<bool> {
        let Some(dir) = &self.witness else { return Ok(false); };
        let Some(frame) = &self.current else { return Ok(false); };
        let Some(scene) = &frame.baseline.observer else { return Ok(false); };
        let Some(layer) = &scene.projection.overlays else { return Ok(false); };
        let Some(ground)=&scene.projection.ground else {return Ok(false);};
        let Some(scenery)=&scene.projection.scenery else {return Ok(false);};
        let tick = scene.tick;
        let generation = frame.key.generation;
        let first = self.first_tick.is_none() || self.first_generation != Some(generation);
        let digest = sha256_hex(image.as_raw());
        if !first && (self.first_digest.as_deref() == Some(digest.as_str())
            || self.first_resource_draw_signature == Some(self.stats.resource_draw_signature)) {
            return Ok(false);
        }
        let tag = if first { "first" } else { "later" };
        image.save(dir.join(format!("{tag}-projection.png")))?;
        let json = serde_json::json!({
            "kind":"native_batch_gpu_surface_readback", "instance":frame.baseline.instance,
            "generation":generation, "sequence":frame.key.sequence, "tick":tick,
            "binary_frame":scene.binary_frame, "map_hash":scene.projection.map_hash,
            "actors":scene.objects.len(), "effect_rows":scene.projection.effects.as_ref().map_or(0, |e| e.rows.len()),
            "effects_contract":scene.projection.effects.is_some(),
            "overlay_contract":true, "overlay_rows":layer.rows.len(),
            "ground_contract":true,"ground_base_signature":ground.base_signature,
            "ground_rows":ground.rows.len(),"ground_omitted":ground.omitted,
            "ground_patch_sha256":sha256_hex(&serde_json::to_vec(ground)?),
            "scenery_rows":scenery.rows.len(), "map_revision":scene.projection.map_revision,
            "map_keyframes":self.receive_counters.map_keyframes,
            "map_references":self.receive_counters.map_references,
            "map_keyframe_bytes":self.receive_counters.map_keyframe_bytes,
            "map_reference_bytes":self.receive_counters.map_reference_bytes,
            "missing_map_keyframe":self.receive_counters.missing_map_keyframe,
            "overlay_occupied":layer.occupied, "overlay_ignored":layer.ignored,
            "resource_cells":layer.resource_cells, "resource_data_sum":layer.resource_data_sum,
            "resource_signature":layer.resource_signature,
            "resource_draw_signature":format!("{:016x}",self.stats.resource_draw_signature),
            "bridge_cells":layer.bridge_cells,"bridge_signature":layer.bridge_signature,
            "rgba_sha256":digest,"width":image.width(),"height":image.height(),
            "local_simulation":false, "art_mode":self.art.is_some(),
            "art":&self.stats,"gpu":&self.gpu_stats, "accepted":self.receive_counters.accepted,
            "rejected":self.receive_counters.rejected, "stale":self.receive_counters.stale,
            "incomplete_dropped":self.receive_counters.incomplete_dropped+self.page_stats.incomplete,
            "paged_map_pages":self.page_stats.map_pages,
            "paged_actor_pages":self.page_stats.actor_pages,
            "paged_map_bytes":self.page_stats.map_bytes,
            "paged_actor_bytes":self.page_stats.actor_bytes,
            "paged_manifest_bytes":self.page_stats.manifest_bytes,
            "paged_pages_reused":self.page_stats.pages_reused,
            "paged_missing_scenes":self.page_stats.missing_scenes,
            "paged_rejected":self.page_stats.rejected,
            "paged_stale":self.page_stats.stale,
            "paged_datagrams":self.page_stats.datagrams,"paged_map_fragments":self.page_stats.map_fragments,
            "paged_actor_fragments":self.page_stats.actor_fragments,"paged_manifest_fragments":self.page_stats.manifest_fragments,
            "last_render_us":self.last_render_us,"max_render_us":self.max_render_us,
            "viewer_overwritten_scenes":self.overwritten,"max_ingest_us":self.max_ingest_us,
            "note":"Actual native sprite-batch target copied before presentation; native TMP ground/Z pass, live scenery and overlays; body ordering remains approximate"
        });
        fs::write(dir.join(format!("{tag}.json")), serde_json::to_vec_pretty(&json)?)?;
        if first {
            self.first_tick = Some(tick);
            self.first_generation = Some(generation);
            self.first_digest = Some(digest);
            self.first_resource_signature = Some(layer.resource_signature.clone());
            self.first_resource_draw_signature = Some(self.stats.resource_draw_signature);
        }
        Ok(!first)
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let result = (|| -> Result<()> {
            let window = Arc::new(event_loop.create_window(Window::default_attributes()
                .with_title(self.title()).with_inner_size(LogicalSize::new(1280., 820.)))?);
            let gpu=GpuContext::new(window.clone(),event_loop.owned_display_handle(),false,
                wgpu::Backends::all(), |_| {})?;
            self.renderer=Some(Renderer::new(&gpu,&self.background.pixels,
                [self.background.metadata.area[0],self.background.metadata.area[1]],self.background.metadata.factor)?);
            self.standalone_gpu=Some(gpu);
            window.request_redraw();
            self.window = Some(window);
            Ok(())
        })();
        if let Err(error) = result { self.finish(event_loop, Err(error)); }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|window| window.id() != id) { return; }
        match event {
            WindowEvent::CloseRequested => {
                let result = if self.witness.is_some() {
                    Err(anyhow::anyhow!("window closed before second witness"))
                } else { Ok(()) };
                self.finish(event_loop, result);
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && event.logical_key == Key::Named(NamedKey::Escape) => {
                if self.picker.take().is_some() || self.type_input.take().is_some() || self.placing.take().is_some(){self.redraw_pending=true;return;}
                let result = if self.witness.is_some() {
                    Err(anyhow::anyhow!("window closed before second witness"))
                } else { Ok(()) };
                self.finish(event_loop, result);
            }
            WindowEvent::CursorMoved{position,..}=>{self.cursor=[position.x,position.y];}
            WindowEvent::MouseInput{state:ElementState::Pressed,button,..}=>self.pointer_order(button),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && !event.repeat => {
                if self.play_key(&event.logical_key){return;}
                if self.renderer.as_mut().is_some_and(|r| r.camera_key(&event.logical_key)) {
                    self.deferred_retries = 0;
                    self.redraw_pending = true;
                    if let Some(window) = &self.window { window.request_redraw(); }
                }
            }
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                if let Some(gpu)=&mut self.standalone_gpu { gpu.resize(size.width,size.height); if let Some(renderer)=&mut self.renderer {renderer.sync_size(gpu);} }
                if let Some(window) = &self.window { window.request_redraw(); }
            }
            WindowEvent::RedrawRequested => {
                let want_capture = self.wants_witness();
                let require_art = self.art.is_some();
                // First capture proves bodies; a later one must show an
                // actual live animation/projectile for the C3 gate.
                let require_effects = require_art && self.first_tick.is_some();
                let scene = self.current.as_ref().and_then(|frame| frame.baseline.observer.as_ref());
                let Some(renderer) = &mut self.renderer else { return; };
                let Some(gpu)=self.standalone_gpu.as_ref() else {return;};
                if let Some(window) = &self.window { window.pre_present_notify(); }
                let started=Instant::now();
                let drawn=renderer.draw(gpu,scene,&self.background.metadata.ground,self.art.as_mut(),want_capture,require_art,require_effects,self.selected);
                self.last_render_us=started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
                self.max_render_us=self.max_render_us.max(self.last_render_us);
                match drawn {
                    Ok(Some(presented)) => {
                        self.stats=presented.stats;
                        self.gpu_stats=presented.gpu;
                        let retry = (self.stats.deferred > 0 || self.stats.effects_deferred > 0 || self.stats.overlays_deferred > 0 || self.stats.scenery_deferred > 0)
                            && self.deferred_retries < 3;
                        if retry { self.deferred_retries += 1; }
                        self.redraw_pending=retry;
                        if let Some(image)=presented.readback {
                            match self.witness_after_present(image) {
                                Ok(true)=>self.finish(event_loop,Ok(())),
                                Ok(false)=>{},
                                Err(e)=>self.finish(event_loop,Err(e)),
                            }
                        }
                    }
                    Ok(None)=>self.redraw_pending=true,
                    Err(e)=>self.finish(event_loop,Err(e)),
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.result.is_some() { return; }
        if self.deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            self.finish(event_loop, Err(anyhow::anyhow!("native witness timed out")));
            return;
        }
        if let Err(error) = self.receive() {
            self.finish(event_loop, Err(error));
            return;
        }
        if let Some(window) = &self.window {
            let title = self.title();
            if title != self.title_cache {
                window.set_title(&title);
                self.title_cache = title;
            }
            if self.redraw_pending { window.request_redraw(); }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(16)));
    }
}

const USAGE: &str = "vera20k-watch (--listen 127.0.0.1:32020 | --connect 127.0.0.1:32021 --local-token TOKEN) --instance ID --background map.png --metadata map.json --ra2-dir RETAIL [--witness NEW_DIR --min-gap 90]";

pub fn run() -> Result<()> {
    let _ = crate::util::logging::init_stderr_logger("warn");
    let mut args = std::env::args().skip(1);
    let mut listen = None;
    let mut connect=None;
    let mut local_token=None;
    let mut instance = None;
    let mut png = None;
    let mut metadata = None;
    let mut witness = None;
    let mut ra2_dir = None;
    let mut min_gap = 90u64;
    while let Some(flag) = args.next() {
        if flag == "--help" { println!("{USAGE}"); return Ok(()); }
        let value = args.next().with_context(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--listen" => listen = Some(value.parse::<SocketAddr>()?),
            "--connect"=>connect=Some(value.parse::<SocketAddr>()?),
            "--local-token"=>local_token=Some(value),
            "--instance" => instance = Some(value.parse::<u64>()?),
            "--background" => png = Some(PathBuf::from(value)),
            "--metadata" => metadata = Some(PathBuf::from(value)),
            "--ra2-dir" => ra2_dir = Some(PathBuf::from(value)),
            "--witness" => witness = Some(PathBuf::from(value)),
            "--min-gap" => min_gap = value.parse()?,
            _ => anyhow::bail!("unknown option {flag}: {USAGE}"),
        }
    }
    ensure!(listen.is_some()!=connect.is_some(),"{USAGE}");
    ensure!(connect.is_some()==local_token.is_some(),"{USAGE}");
    let address=listen.or(connect).context(USAGE)?;
    ensure!(address.ip().is_loopback() && address.port()!=0,"local loopback only");
    ensure!(min_gap > 0, "positive --min-gap required");
    let background = Background::load(&png.context(USAGE)?, &metadata.context(USAGE)?)?;
    let art = Some(WatchArt::load(&ra2_dir.context(USAGE)?,
        &background.metadata.map, &background.metadata.map_hash)?);
    let instance=instance.context(USAGE)?;
    let mut receiver = Receiver::new(instance, background.metadata.map_hash.clone())
        .context("invalid instance/map identity")?;
    let dims=(background.metadata.ground.width,background.metadata.ground.height);
    let hash=background.metadata.ground.signature.clone();
    let network=if let Some(token)=local_token {
        receiver.set_local_mode();
        let network=Network::connect(address,instance,token,receiver,hash,dims,false)?;
        println!("WATCH_CONNECTED {address}");network
    } else {
        let socket=UdpSocket::bind(address)?;
        let network=Network::start(socket,receiver,hash,dims)?;
        println!("WATCH_LISTENING {address}");network
    };
    use std::io::Write as _;
    std::io::stdout().flush()?;
    if let Some(dir) = &witness { fs::create_dir(dir)?; }
    let deadline = witness.as_ref().map(|_| Instant::now() + Duration::from_secs(120));
    let stats=ArtStats::default();
    let gpu_stats=GpuStats::default();
    let event_loop = EventLoop::new()?;
    let mut app = App { network,receive_counters:Counters::default(),page_stats:PageStats::default(),
        waiting_pages:false,overwritten:0,max_ingest_us:0,seat:None,notice:String::new(),selected:None,cursor:[0.,0.],type_input:None,picker:None,confirm_stop:None,placing:None,background, art, stats, gpu_stats, current: None,
        renderer: None, standalone_gpu:None, window: None, last_packet: None, redraw_pending: true, deferred_retries: 0, title_cache: String::new(),
        witness, first_tick: None, first_generation: None, first_digest: None, first_resource_signature: None, first_resource_draw_signature: None,
        min_gap, deadline, result: None, max_render_us:0,last_render_us:0 };
    event_loop.run_app(&mut app)?;
    app.result.unwrap_or_else(|| anyhow::bail!("watch event loop ended without an outcome"))
}
