// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Dedicated native authority host, without importing the old experimental
//! cropped-world playable/socket backend. Trusted local management only.
use std::{collections::BTreeMap,fs::File,io::{BufRead,Read},sync::mpsc,path::{Path,PathBuf},process::ExitCode,time::{Duration,Instant}};
use vera20k_authority::{Difficulty,LoadConfig,native_acceptance::EvidenceWriter,native_server::{self,AdvanceResult,CommandKey,CommandReceipt,NativeServer,ServerConfig,ServerMode}};
use vera20k_core::{sim::{command::Command,intern::InternedId},util::sha256::{Sha256,sha256_bytes}};

const USAGE:&str="vera20k-native-server --ra2-dir DIR --map MAP --journal FILE --session-id N
    [--seed N] [--computers N] [--stock-mode 1|2] [--cols N] [--rows N] [--halo N]
    [--workers N] [--tick-ms N] [--numeric-demand N] [--ordinary]
    [--resume] [--frames N | --continuous] [--paced] [--stdin-control]
    [--order OWNER:SEQ:move:ACTOR:X:Y] [--order OWNER:SEQ:attack:ACTOR:TARGET]
    [--order OWNER:SEQ:force:ACTOR:X:Y] [--order OWNER:SEQ:ally:HOUSE_INDEX]
    [--order OWNER:SEQ:launch:TYPE:X:Y] [--order OWNER:SEQ:queue:TYPE]
    [--order OWNER:SEQ:sell:ACTOR] [--order OWNER:SEQ:deploy:ACTOR]
    [--cancel OWNER:SEQ] [--receipt OWNER:SEQ] [--type NAME]
    [--inspect | --shutdown]
    [--acceptance-dir DIR [--schedule FILE] [--timing-only]]

New sessions require a new journal. --resume rebuilds the exact tick-zero
native start and verifies all durable commits; provide the same input and
simulation options. Changing worker count, pacing and run length is allowed.
--frames (default 3000) is relative to the recovered frontier; 0 permits
management-only work. Normal bounded exit durably pauses. --inspect verifies
the journal without advancing; --shutdown permanently cancels pending orders.
--stdin-control accepts local lines at committed boundaries: order OWNER:SEQ:OP:ARGS,
cancel OWNER:SEQ, receipt OWNER:SEQ, actors, type NAME, status, pause, resume,
shutdown (permanent) or quit (resumable). EOF does not stop a running simulation.
Acceptance runs are finite and unpaced. Schedule lines are FRONTIER order OWNER:SEQ:OP:ARGS
or FRONTIER cancel OWNER:SEQ. --timing-only omits the extra diagnostic census.
Orders are trusted process-local seat handles, not authenticated network input.";

struct Args{
    load:LoadConfig,
    journal:PathBuf,
    session:u64,
    mode:i32,
    cols:u16,rows:u16,halo:u16,workers:usize,
    config:ServerConfig,
    recover:bool,inspect:bool,shutdown:bool,paced:bool,stdin_control:bool,
    frames:Option<u64>,
    acceptance:Option<PathBuf>,schedule:Option<PathBuf>,timing_only:bool,
    orders:Vec<(CommandKey,Command)>,
    cancels:Vec<CommandKey>,
    receipts:Vec<CommandKey>,
    types:Vec<String>,
}
fn number<T:std::str::FromStr>(s:&str)->Result<T,String>{
    s.parse().map_err(|_|format!("invalid numeric argument {s:?}"))
}
fn parse_key(s:&str)->Result<CommandKey,String>{
    let Some((owner,sequence))=s.split_once(':')else{return Err("use OWNER:SEQ".into());};
    Ok(CommandKey{owner:number(owner)?,sequence:number(sequence)?})
}
fn parse_order(s:&str)->Result<(CommandKey,Command),String>{
    let pieces:Vec<_>=s.split(':').collect();
    let [owner,sequence,op,args @ ..]=pieces.as_slice() else{return Err("use OWNER:SEQ:OP:ARGS".into());};
    let key=CommandKey{owner:number(owner)?,sequence:number(sequence)?};
    let command=match (*op,args){
        ("move",[actor,x,y])=>Command::Move{entity_id:number(actor)?,target_rx:number(x)?,target_ry:number(y)?},
        ("attack",[actor,target])=>Command::Attack{attacker_id:number(actor)?,target_id:number(target)?},
        ("force",[actor,x,y])=>Command::ForceAttackCell{attacker_id:number(actor)?,target_rx:number(x)?,target_ry:number(y)?},
        ("ally",[index])=>Command::Ally{house_index:number(index)?},
        ("launch",[kind,x,y])=>Command::LaunchSuperWeapon{sw_type_id:InternedId::from_index(number(kind)?),
            target_rx:number(x)?,target_ry:number(y)?},
        ("queue",[kind])=>Command::QueueProduction{type_id:InternedId::from_index(number(kind)?)},
        ("sell",[actor])=>Command::SellBuilding{entity_id:number(actor)?},
        ("deploy",[actor])=>Command::DeployMcv{entity_id:number(actor)?},
        _=>return Err(format!("unsupported local order / argument count: {s:?}")),
    };
    Ok((key,command))
}

fn parse(mut iter:impl Iterator<Item=String>)->Result<Args,String>{
    let mut retail=std::env::var_os("RA2_DIR").map(PathBuf::from);
    let mut map=None;let mut journal=None;let mut session=None;
    let mut seed=24301;let mut computers=1;let mut mode=1;
    let mut cols=2;let mut rows=1;let mut halo=2;let mut workers=6;
    let mut config=ServerConfig{tick_ms:vera20k_core::headless_scenario::SIM_TICK_MS,numeric_demand:4096,regional:true};
    let mut recover=false;let mut inspect=false;let mut shutdown=false;
    let mut paced=false;let mut stdin_control=false;let mut frames=None;let mut continuous=false;
    let mut acceptance=None;let mut schedule=None;let mut timing_only=false;
    let mut orders=Vec::new();let mut cancels=Vec::new();let mut receipts=Vec::new();let mut types=Vec::new();
    while let Some(arg)=iter.next(){
        let mut value=||iter.next().ok_or_else(||format!("missing value for {arg}"));
        match arg.as_str(){
            "--ra2-dir"=>retail=Some(PathBuf::from(value()?)),
            "--map"=>map=Some(value()?),
            "--journal"=>journal=Some(PathBuf::from(value()?)),
            "--session-id"=>session=Some(number(&value()?)?),
            "--seed"=>seed=number(&value()?)?,
            "--computers"=>computers=number(&value()?)?,
            "--stock-mode"=>mode=number(&value()?)?,
            "--cols"=>cols=number(&value()?)?,
            "--rows"=>rows=number(&value()?)?,
            "--halo"=>halo=number(&value()?)?,
            "--workers"=>workers=number(&value()?)?,
            "--tick-ms"=>config.tick_ms=number(&value()?)?,
            "--numeric-demand"=>config.numeric_demand=number(&value()?)?,
            "--frames"=>frames=Some(number(&value()?)?),
            "--continuous"=>continuous=true,
            "--ordinary"=>config.regional=false,
            "--paced"=>paced=true,
            "--stdin-control"=>stdin_control=true,
            "--resume"=>recover=true,
            "--inspect"=>inspect=true,
            "--shutdown"=>shutdown=true,
            "--acceptance-dir"=>acceptance=Some(PathBuf::from(value()?)),
            "--schedule"=>schedule=Some(PathBuf::from(value()?)),
            "--timing-only"=>timing_only=true,
            "--order"=>orders.push(parse_order(&value()?)?),
            "--cancel"=>cancels.push(parse_key(&value()?)?),
            "--receipt"=>receipts.push(parse_key(&value()?)?),
            "--type"=>types.push(value()?),
            _=>return Err(format!("unrecognized option {arg:?}")),
        }
    }
    if continuous&&frames.is_some() || inspect&&shutdown || (inspect||shutdown)&&!recover
        || (inspect||shutdown)&&(!orders.is_empty()||!cancels.is_empty()||frames.is_some()||continuous||stdin_control)
        || !(1..=128).contains(&workers)||!(1..=119).contains(&computers)
        || cols==0||rows==0||u32::from(cols)*u32::from(rows)>1024||halo>32
        || !matches!(mode,1|2)||config.tick_ms==0||config.numeric_demand==0
        || orders.len()>128||cancels.len()>4096||receipts.len()>4096{
        return Err("incompatible mode or invalid server bounds".into());
    }
    if (schedule.is_some()||timing_only)&&acceptance.is_none()
        ||acceptance.is_some()&&(inspect||shutdown||continuous||paced||stdin_control
            ||!orders.is_empty()||!cancels.is_empty()||!receipts.is_empty()||!types.is_empty()
            ||frames.is_some_and(|n|n==0||n>100_000)){
        return Err("acceptance requires finite unpaced runs with only deterministic schedule management".into());
    }
    let session=session.filter(|&n|n!=0).ok_or("--session-id must be nonzero")?;
    let load=LoadConfig{retail_dir:retail.ok_or("provide --ra2-dir or RA2_DIR")?,map:map.ok_or("provide --map")?,
        seed,computers,difficulty:Difficulty::Hard,passive_local:false,fixed_ffa:false,
        region_flights:false,region_anims:false,region_events:false,region_receivers:false,
        region_damage:false,region_volley:false,region_actors:false,region_active:false,
        region_joint_crossings:false,region_joint_claims:false,region_buildings:false,
        region_planning:false,region_post:false,region_fused:false,region_occupancy:false,region_claims:false};
    Ok(Args{load,journal:journal.ok_or("provide --journal")?,session,mode,cols,rows,halo,workers,
        config,recover,inspect,shutdown,paced,stdin_control,frames:if continuous{None}else{Some(frames.unwrap_or(3000))},
        orders,cancels,receipts,types,acceptance,schedule,timing_only})
}

fn executable_identity(path:&Path)->Result<[u8;32],String>{
    let mut file=File::open(path).map_err(|e|format!("open server executable for build identity: {e}"))?;
    let mut hash=Sha256::new();let mut bytes=[0;64*1024];
    loop{
        let n=file.read(&mut bytes).map_err(|e|e.to_string())?;
        if n==0{break;}hash.update(&bytes[..n]);
    }
    Ok(hash.finalize())
}
fn view(server:&NativeServer){
    let v=server.view();
    println!("native_server session={} committed={} hash={:016x} mode={:?} pending={} uncertain={} match_ended={}",
        v.session,v.committed,v.state_hash,v.mode,v.pending,v.uncertain,v.match_ended);
}
fn status(server:&NativeServer,args:&Args)->Result<(),String>{
    view(server);
    for &owner in server.seats(){
        println!("seat owner={owner} last_sequence={}",server.last_sequence(owner).unwrap_or(0));
    }
    for &key in &args.receipts{println!("receipt {key:?} {:?}",server.receipt(key));}
    if args.inspect&&!server.view().match_ended&&server.view().mode!=ServerMode::Faulted{
        for (owner,actor) in server.seat_actor_ids()?{println!("actor owner={owner} id={actor}");}
    }
    for name in &args.types{
        match server.type_id(name){
            Ok(id)=>println!("type {name:?} id={id:?}"),
            Err(e)=>println!("type {name:?} unavailable: {e}"),
        }
    }
    Ok(())
}
// Only the authority thread mutates the book or native owner. Stdin input
// is bounded and cannot interrupt a frame, block a running turn or wait
// for client acknowledgement. This is not a remote client protocol.
#[derive(Debug)]
enum Control {
    Order(CommandKey,Command),Cancel(CommandKey),Receipt(CommandKey),
    Actors,Type(String),Status,Pause,Resume,Shutdown,Quit,
}
fn parse_control(line:&str)->Result<Control,String>{
    let (op,arg)=line.trim().split_once(' ').unwrap_or((line.trim(),""));
    let arg=arg.trim();
    match (op,arg){
        ("order",_)=>{let (key,command)=parse_order(arg)?;Ok(Control::Order(key,command))},
        ("cancel",_)=>Ok(Control::Cancel(parse_key(arg)?)),
        ("receipt",_)=>Ok(Control::Receipt(parse_key(arg)?)),
        ("type",name) if !name.is_empty()=>Ok(Control::Type(name.into())),
        ("actors","")=>Ok(Control::Actors),
        ("status","")=>Ok(Control::Status),
        ("pause","")=>Ok(Control::Pause),
        ("resume","")=>Ok(Control::Resume),
        ("shutdown","")=>Ok(Control::Shutdown),
        ("quit","")=>Ok(Control::Quit),
        _=>Err("unknown local control or invalid argument".into()),
    }
}
fn control_input()->mpsc::Receiver<Result<Control,String>>{
    let (tx,rx)=mpsc::sync_channel(128);
    std::thread::spawn(move ||{
        let stdin=std::io::stdin();
        let mut input=stdin.lock();
        loop{
            let mut line=String::new();
            match (&mut input).take(4097).read_line(&mut line){
                Ok(0)=>break,
                Ok(n) if n<=4096=>{
                    if !line.trim().is_empty()&&tx.send(parse_control(&line)).is_err(){break;}
                }
                Ok(_)=>{let _=tx.send(Err("local control line exceeds 4096 bytes; input closed".into()));break;}
                Err(e)=>{let _=tx.send(Err(format!("local control input closed: {e}")));break;}
            }
        }
    });
    rx
}
fn apply_control(server:&mut NativeServer,control:Control)->Result<bool,String>{
    match control{
        Control::Order(key,cmd)=>println!("reserved {:?}",server.submit(key.owner,key.sequence,cmd)?),
        Control::Cancel(key)=>println!("cancelled {:?}",server.cancel(key)?),
        Control::Receipt(key)=>println!("receipt {key:?} {:?}",server.receipt(key)),
        Control::Actors=>for (owner,actor) in server.seat_actor_ids()?{println!("actor owner={owner} id={actor}");},
        Control::Type(name)=>println!("type {name:?} id={:?}",server.type_id(&name)?),
        Control::Status=>view(server),
        Control::Pause=>{server.pause()?;view(server);},
        Control::Resume=>{server.resume()?;view(server);},
        Control::Shutdown=>{server.shutdown()?;return Ok(false);},
        Control::Quit=>{server.pause()?;return Ok(false);},
    }
    Ok(true)
}
fn service_control(server:&mut NativeServer,input:&mpsc::Receiver<Result<Control,String>>)->Result<bool,String>{
    for _ in 0..128{
        let message=if server.view().mode==ServerMode::Paused{
            // No native turns run while explicitly paused. Wait for a
            // management request, or return a durable pause on EOF.
            match input.recv(){Ok(m)=>m,Err(_)=>return Ok(false)}
        }else{
            match input.try_recv(){
                Ok(m)=>m,
                Err(mpsc::TryRecvError::Empty|mpsc::TryRecvError::Disconnected)=>break,
            }
        };
        match message.and_then(|c|apply_control(server,c)){
            Ok(false)=>return Ok(false),
            Ok(true)=>{},
            Err(e) if server.view().uncertain=>return Err(e),
            Err(e)=>eprintln!("local control rejected: {e}"),
        }
    }
    Ok(true)
}
enum Scheduled{Order(CommandKey,Command),Cancel(CommandKey)}
struct Schedule{
    operations:BTreeMap<u64,Vec<Scheduled>>,
    hash:[u8;32],
}
impl Schedule{
    fn load(path:Option<&Path>)->Result<Self,String>{
        let mut bytes=Vec::new();
        if let Some(path)=path{
            File::open(path).map_err(|e|e.to_string())?.take(1024*1024+1)
                .read_to_end(&mut bytes).map_err(|e|e.to_string())?;
        }
        if bytes.len()>1024*1024{return Err("acceptance schedule too large".into());}
        Self::parse(&bytes)
    }
    fn parse(bytes:&[u8])->Result<Self,String>{
        let source=std::str::from_utf8(bytes).map_err(|e|e.to_string())?;
        let mut operations=BTreeMap::<u64,Vec<Scheduled>>::new();let mut prior=0;let mut total=0usize;
        for (index,line) in source.lines().enumerate(){
            let line=line.trim();
            if line.is_empty()||line.starts_with('#'){continue;}
            let (frontier,op)=line.split_once(' ').ok_or("schedule requires FRONTIER OP ARGS")?;
            let frontier=number::<u64>(frontier)?;
            if frontier<prior||frontier>=100_000||line.len()>4096||total>=100_000{
                return Err(format!("invalid schedule boundary/size at line {}",index+1));
            }
            prior=frontier;total+=1;
            let operation=match parse_control(op)?{
                Control::Order(key,command)=>Scheduled::Order(key,command),
                Control::Cancel(key)=>Scheduled::Cancel(key),
                _=>return Err("only order and cancel are allowed in an acceptance schedule".into()),
            };
            let batch=operations.entry(frontier).or_default();
            if batch.len()>=128{return Err("acceptance schedule exceeds 128 operations at a frontier".into());}
            batch.push(operation);
        }
        Ok(Self{operations,hash:sha256_bytes(bytes)})
    }
    fn dispatch(&self,server:&mut NativeServer)->Result<Vec<CommandReceipt>,String>{
        let mut receipts=Vec::new();
        if let Some(batch)=self.operations.get(&server.view().committed){
            for op in batch{
                let receipt=match op{
                    Scheduled::Order(key,command)=>server.submit(key.owner,key.sequence,command.clone())?,
                    Scheduled::Cancel(key)=>server.cancel(*key)?,
                };
                receipts.push(receipt);
            }
        }
        Ok(receipts)
    }
}

fn run(args:Args)->Result<(),String>{
    let schedule=Schedule::load(args.schedule.as_deref())?;
    vera20k_core::sim::parallel::worker_pool().num_threads(args.workers).build_global()
        .map_err(|e|format!("configure worker pool: {e}"))?;
    let build=executable_identity(&std::env::current_exe().map_err(|e|e.to_string())?)?;
    let (authority,source)=native_server::load_native_server(&args.load,args.mode,args.session,args.cols,args.rows,args.halo,build)?;
    let mut server=if args.recover{
        let (server,report)=NativeServer::recover(&args.journal,authority,source,args.config)?;
        println!("native_server_recovery frames={} repaired_torn_tail={}",report.replayed_frames,report.truncated_incomplete_tail);
        server
    }else{NativeServer::create(&args.journal,authority,source,args.config)?};
    if args.inspect{return status(&server,&args);}
    if args.shutdown{server.shutdown()?;return status(&server,&args);}
    match server.view().mode{
        ServerMode::Paused=>server.resume()?,
        ServerMode::Running=>{},
        _=>return Err("native session is terminal; inspect the journal instead".into()),
    }
    for (key,command) in &args.orders{
        println!("reserved {:?}",server.submit(key.owner,key.sequence,command.clone())?);
    }
    for &key in &args.cancels{println!("cancelled {:?}",server.cancel(key)?);}
    view(&server);
    let mut evidence=if let Some(dir)=&args.acceptance{
        Some(EvidenceWriter::create(dir,&server,args.workers,args.frames.expect("finite acceptance"),
            args.config.regional,!args.timing_only,schedule.hash)?)
    }else{None};
    let mut advanced=0u64;
    let controls=args.stdin_control.then(control_input);
    while args.frames.is_none_or(|n|advanced<n){
        if let Some(input)=&controls{
            if !service_control(&mut server,input)?{return status(&server,&args);}
            if server.view().mode==ServerMode::Paused{continue;}
        }
        let management=schedule.dispatch(&mut server)?;
        let started=Instant::now();
        let outcome=server.advance()?;
        let elapsed_ns=u64::try_from(started.elapsed().as_nanos()).map_err(|_|"invalid frame timing")?;
        let frame=match outcome{
            AdvanceResult::Committed(frame)=>frame,
            AdvanceResult::MatchEnded(_)=>{
                if let Some(writer)=evidence.take(){writer.finish(&server,&management)?;}
                return status(&server,&args);
            }
        };
        if let Some(writer)=&mut evidence{writer.commit(&server,&frame,&management,elapsed_ns)?;}
        advanced+=1;
        for receipt in frame.committed_orders{println!("frame_receipt {receipt:?}");}
        if advanced%100==0{view(&server);}
        if args.paced{
            let budget=Duration::from_millis(u64::from(args.config.tick_ms));
            std::thread::sleep(budget.saturating_sub(started.elapsed()));
        }
    }
    server.pause()?;
    if let Some(writer)=evidence{writer.finish(&server,&[])?;}
    status(&server,&args)
}
fn main()->ExitCode{
    let mut args=std::env::args().skip(1);
    if matches!(args.next().as_deref(),None|Some("--help")|Some("-h")){
        println!("{USAGE}");return ExitCode::SUCCESS;
    }
    match parse(std::env::args().skip(1)).and_then(run){
        Ok(())=>ExitCode::SUCCESS,
        Err(e)=>{eprintln!("native server: {e}\n{USAGE}");ExitCode::FAILURE}
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn native_server_cli_is_opt_in_and_strict(){
        let args=||["--ra2-dir","assets","--map","fixture","--journal","session","--session-id","42"].into_iter().map(str::to_owned);
        let a=parse(args()).unwrap();
        assert!(a.config.regional&&!a.recover);
        assert_eq!(a.frames,Some(3000));
        assert!(parse(args().chain(["--inspect"].into_iter().map(str::to_owned))).is_err());
        assert!(parse(args().chain(["--continuous","--frames","2"].into_iter().map(str::to_owned))).is_err());
        assert!(parse(args().chain(["--resume","--shutdown","--order","1:1:queue:2"].into_iter().map(str::to_owned))).is_err());
        assert!(parse_order("1:1:move:9:12:4").is_ok());
        assert!(parse_order("1:1:raw:9").is_err());
        assert!(parse_order("1:1:move:9:65536:4").is_err());
        assert!(parse(args().chain(["--stdin-control"].into_iter().map(str::to_owned))).unwrap().stdin_control);
        assert!(parse(args().chain(["--resume","--inspect","--stdin-control"].into_iter().map(str::to_owned))).is_err());
        assert!(matches!(parse_control("pause"),Ok(Control::Pause)));
        assert!(matches!(parse_control("order 1:1:move:9:12:4"),Ok(Control::Order(_, _))));
        assert!(parse_control("shutdown extra").is_err());
        assert!(parse(args().chain(["--acceptance-dir","out","--timing-only"].into_iter().map(str::to_owned))).is_ok());
        assert!(parse(args().chain(["--timing-only"].into_iter().map(str::to_owned))).is_err());
        assert!(parse(args().chain(["--acceptance-dir","out","--stdin-control"].into_iter().map(str::to_owned))).is_err());
        let schedule=Schedule::parse(b"0 order 1:1:queue:2\n1 cancel 1:1\n").unwrap();
        assert_eq!(schedule.operations.len(),2);
        assert!(Schedule::parse(b"2 cancel 1:1\n1 cancel 1:1").is_err());
        assert!(Schedule::parse(b"0 pause").is_err());
    }
}
