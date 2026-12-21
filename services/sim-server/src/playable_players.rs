// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11N: one writable wallet per global player (the native home House).
//! The coordinator holds frame-stamped observations, owner receipts and
//! queued income only; it cannot spend or mint a second wallet.
use super::*;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum MatchOutcome { Running, Winner(usize), Draw }

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct PlayerState {
    pub player:usize,pub home:usize,pub frame:u64,
    pub cash:i32,pub available:i32,pub spent:i32,
    pub score:i32,pub kills:u32,pub losses:u32,
    pub holding_regions:usize,pub holding_mask:u32,pub eliminated:bool,pub pending_income:i64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct PlayerAudit {
    pub frame:u64,pub alive:usize,pub eliminated:usize,pub outcome:MatchOutcome,
    pub outcome_frame:Option<u64>,pub income_queued:u64,pub income_applied:u64,pub income_pending:u64,
}
#[derive(Clone,Copy,Debug,Default)]
pub(super) struct Row {
    player:usize,foreign:bool,holds:bool,native_defeated:bool,
    cash:i32,available:i32,spent:i32,score:i32,kills:u32,losses:u32,income:i32,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) struct Payment {frame:u64,origin:usize,player:usize,amount:i32}
impl Payment {
    pub(super) fn execute(self,lane:&Lane,engine:&mut Engine)->Result<Self>{
        let owner=lane.house(self.player).ok_or("missing home income binding")?;
        engine.runtime_mut().simulation.federation_pay_home_income(owner,self.amount)?;
        Ok(self)
    }
}
struct Stage {frame:u64,rows:Vec<Row>,received:Vec<Payment>}
pub(super) struct Ledger {
    enabled:bool,homes:Vec<usize>,states:Vec<PlayerState>,
    scratch:Vec<PlayerState>,staged:Vec<Option<Stage>>,pending:Vec<Vec<Payment>>,expected:Vec<Vec<Payment>>,
    outcome:MatchOutcome,outcome_frame:Option<u64>,
    income_queued:u64,income_applied:u64,frame:u64,
}
impl Ledger {
    pub(super) fn new(players:&[Player],regions:usize)->Self{
        let homes:Vec<_>=players.iter().map(|p|p.seat.region).collect();
        let states:Vec<PlayerState>=homes.iter().enumerate().map(|(player,&home)|PlayerState{player,home,..Default::default()}).collect();
        Self{enabled:false,homes,scratch:vec![PlayerState::default();states.len()],states,staged:(0..regions).map(|_|None).collect(),
            pending:vec![vec![];regions],expected:vec![vec![];regions],
            outcome:MatchOutcome::Running,outcome_frame:None,income_queued:0,income_applied:0,frame:0}
    }
    pub(super) fn initialize(&mut self,directory:&Directory,rows:Vec<Vec<Row>>)->Result<()>{
        if self.enabled||rows.len()!=self.staged.len(){return Err("invalid global player initialization".into());}
        self.enabled=true;
        for (region,rows) in rows.into_iter().enumerate(){
            self.stage(region,0,rows,vec![])?;
        }
        self.commit(directory,0)
    }
    pub(super) fn eliminated(&self,player:usize)->bool{
        self.enabled&&self.states.get(player).is_some_and(|p|p.eliminated)
    }
    pub(super) fn ended(&self)->bool{self.enabled&&self.outcome!=MatchOutcome::Running}
    pub(super) fn state(&self,player:usize)->Option<PlayerState>{
        self.enabled.then(||self.states.get(player).copied()).flatten()
    }
    /// Strategic AI needs only coarse owner regions, not enemy object
    /// coordinates or a second attack engine. Never raid when a qualifying
    /// hostile base/force is still present in this region.
    pub(super) fn raid_regions(&self,player:usize,region:usize)->u32{
        if !self.enabled||self.ended()||self.eliminated(player){return 0;}
        let opponents=self.states.iter().filter(|p|p.player!=player&&!p.eliminated)
            .fold(0u32,|mask,p|mask|p.holding_mask);
        if opponents&(1u32<<region)!=0{0}else{opponents}
    }
    pub(super) fn final_states(&self)->Vec<PlayerState>{self.states.clone()}
    pub(super) fn audit(&self)->PlayerAudit{
        let eliminated=self.states.iter().filter(|p|p.eliminated).count();
        PlayerAudit{frame:self.frame,alive:self.states.len()-eliminated,eliminated,outcome:self.outcome,
            outcome_frame:self.outcome_frame,income_queued:self.income_queued,income_applied:self.income_applied,
            income_pending:self.states.iter().map(|p|p.pending_income as u64).sum()}
    }
    pub(super) fn take(&mut self,region:usize,frame:u64)->Result<Vec<Payment>>{
        if self.pending[region].iter().any(|p|p.frame!=frame||self.homes[p.player]!=region){
            return Err("home income delivery frame/owner mismatch".into());
        }
        Ok(std::mem::take(&mut self.pending[region]))
    }
    pub(super) fn stage(&mut self,region:usize,frame:u64,mut rows:Vec<Row>,received:Vec<Payment>)->Result<()>{
        if !self.enabled{return Ok(());}
        if self.staged[region].is_some()||!self.pending[region].is_empty()
            ||received!=self.expected[region]||rows.len()>self.homes.len(){
            return Err("duplicate stage, incomplete home income receipt or invalid house count".into());
        }
        rows.sort_by_key(|r|r.player);
        if rows.windows(2).any(|w|w[0].player==w[1].player){return Err("duplicate player observation".into());}
        self.staged[region]=Some(Stage{frame,rows,received});Ok(())
    }
    /// At strict frame commit only. House holdings use native stock tracking
    /// counters, not directory entity count, so short-game MCV/building
    /// semantics survive across multiple independent native worlds.
    pub(super) fn commit(&mut self,directory:&Directory,frame:u64)->Result<()>{
        if !self.enabled{return Ok(());}
        if (frame!=0&&frame!=self.frame+1)||self.staged.iter().any(|s|s.as_ref().is_none_or(|v|v.frame!=frame)){
            return Err("incomplete global player watermark".into());
        }
        // Reinitialize scratch, never mutate the previously committed state in place.
        let next=&mut self.scratch;
        for (player,&home) in self.homes.iter().enumerate(){
            next[player]=PlayerState{player,home,frame,eliminated:self.states[player].eliminated,..Default::default()};
        }
        for region in 0..self.staged.len(){
            let stage=self.staged[region].take().expect("verified global player stage");
            // Bind every row against the exact global directory, including
            // proxies registered in this frame; no absent house interpreted
            // as eliminated. Bounded by 32 owners x120 seats, not actors.
            let expected=directory.region_players(region);
            if !stage.rows.iter().map(|r|r.player).eq(expected){return Err("incomplete global house roster".into());}
            self.expected[region].clear();
            for payment in stage.received{
                self.income_applied=self.income_applied.checked_add(payment.amount as u64).ok_or("income counter overflow")?;
            }
            for r in stage.rows{
                let v=&mut next[r.player];
                if r.foreign!=(v.home!=region)||r.income<0||
                    (r.foreign&&(r.cash!=0||r.available!=0||r.spent!=0))||(!r.foreign&&r.income!=0){
                    return Err("home/foreign wallet ownership mismatch".into());
                }
                if r.native_defeated&&!v.eliminated{return Err("native region independently eliminated a global player".into());}
                if r.holds{v.holding_regions+=1;v.holding_mask|=1u32<<region;}
                if !r.foreign{v.cash=r.cash;v.available=r.available;v.spent=r.spent;}
                v.score=v.score.wrapping_add(r.score);
                v.kills=v.kills.wrapping_add(r.kills);
                v.losses=v.losses.wrapping_add(r.losses);
                if r.income!=0{
                    self.income_queued=self.income_queued.checked_add(r.income as u64).ok_or("income counter overflow")?;
                    v.pending_income+=i64::from(r.income);
                    self.pending[v.home].push(Payment{frame:frame+1,origin:region,player:r.player,amount:r.income});
                }
            }
        }
        for region in 0..self.pending.len(){
            self.pending[region].sort_by_key(|p|(p.player,p.origin));
            self.expected[region].clone_from(&self.pending[region]);
        }
        for v in next.iter_mut(){
            if v.eliminated&&v.holding_regions!=0{return Err("eliminated player regained native qualifying holdings".into());}
            // Frame zero is initialization; never eliminate during boot.
            if frame>0&&self.outcome==MatchOutcome::Running&&v.holding_regions==0{v.eliminated=true;}
        }
        if frame>0&&self.outcome==MatchOutcome::Running{
            let mut alive=next.iter().filter(|p|!p.eliminated);
            self.outcome=match (alive.next(),alive.next()){
                (None,_)=>MatchOutcome::Draw,
                (Some(p),None)=>MatchOutcome::Winner(p.player),
                _=>MatchOutcome::Running,
            };
            if self.outcome!=MatchOutcome::Running{self.outcome_frame=Some(frame);}
        }
        std::mem::swap(&mut self.states,&mut self.scratch);self.frame=frame;
        let a=self.audit();
        if a.income_applied.checked_add(a.income_pending)!=Some(a.income_queued){
            return Err("global income conservation failed".into());
        }
        Ok(())
    }
}

/// Capture native rows after the owner has completed its frame. The only
/// mutable read drains the nonspendable proxy outbox.
pub(super) fn capture(engine:&mut Engine,bindings:&[(InternedId,usize)])->Result<Vec<Row>>{
    let rt=engine.runtime_mut();
    let sim=&mut rt.simulation;
    let rules=&rt.resources.rules;
    let mut rows=Vec::with_capacity(bindings.len());
    for &(id,player) in bindings{
        let foreign=sim.houses().get(&id).ok_or("missing player House")?.federation_foreign();
        let income=if foreign{sim.federation_take_foreign_income(id)?}else{0};
        let h=sim.houses().get(&id).ok_or("missing player House after outbox")?;
        let e=h.economy();
        rows.push(Row{player,foreign,holds:sim.federation_house_has_holdings(id,rules).ok_or("missing native holdings")?,
            native_defeated:h.is_defeated(),cash:e.credits(),available:e.available_money(),spent:e.spent_credits(),
            score:e.score(),kills:h.stats().kills(),losses:h.stats().losses(),income});
    }
    Ok(rows)
}

/// Owner-local human visibility proof, no disclosure of position or enemy
/// state to coordinator/client. Conservative cloak/disguise rejection:
/// sensor-aware selection is reserved for the native presentation lane.
pub(super) fn human_can_target(engine:&Engine,viewer:InternedId,id:u64)->bool{
    let sim=&engine.runtime().simulation;
    if !sim.entities().is_live_on_map(id)||sim.object_is_pending_delete(id){return false;}
    let Some(actor)=sim.entities().get(id)else{return false;};
    if actor.owner()==viewer{return true;}
    if sim.fog().is_object_fogged(viewer,id) || actor.cloak().is_some_and(|c|c.is_fully_cloaked())
        ||actor.disguise_state().is_some_and(|d|d.is_disguised()){return false;}
    sim.fog().shows_objects_to(viewer,actor.position.rx(),actor.position.ry(),
        sim.effective_fog_of_war(Some(viewer)),sim.resolved_terrain())
}

/// First profile is FFA. Validate at startup and only after the native
/// alliance graph generation or binding count changes. Neutral/system
/// House alliances do not become player teams.
pub(super) fn validate_ffa(engine:&Engine,bindings:&[(InternedId,usize)])->Result<()>{
    let sim=&engine.runtime().simulation;
    for &(a,_) in bindings{
        if bindings.iter().any(|&(b,_)|a!=b&&sim.house_alliances().is_allied(sim.interner(),a,b)){
            return Err("native competitive alliance is unsupported in global FFA".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    fn fixture()->(Directory,Ledger){
        let grid=Grid::new(2,1,32).unwrap();
        let players:Vec<_>=roster(&[1,1]).into_iter().map(|seat|Player{seat,native_house:format!("H{}",seat.local_slot)}).collect();
        let proxy=crate::identity::ProxyBinding{region:1,player:0,native_house:"Proxy".into()};
        let dir=Directory::new(HouseBindings::new(grid,&players,&[proxy]).unwrap(),99,100).unwrap();
        let ledger=Ledger::new(&players,2);
        (dir,ledger)
    }
    fn row(player:usize,foreign:bool,holds:bool)->Row{
        Row{player,foreign,holds,cash:if foreign{0}else{100},available:if foreign{0}else{100},..Default::default()}
    }
    #[test]
    fn lost_home_does_not_eliminate_player_with_foreign_holdings_and_income_is_exactly_once(){
        let(dir,mut l)=fixture();
        l.initialize(&dir,vec![vec![row(0,false,true),row(1,false,true)],vec![row(0,true,true),row(2,false,true)]]).unwrap();
        let mut remote=row(0,true,true);remote.income=50;remote.score=900;remote.kills=1;
        l.stage(1,1,vec![remote,row(2,false,true)],vec![]).unwrap();
        l.stage(0,1,vec![row(0,false,false),row(1,false,false)],vec![]).unwrap();
        l.commit(&dir,1).unwrap();
        let p=l.state(0).unwrap();
        assert!(!p.eliminated);assert_eq!(p.holding_regions,1);assert_eq!(p.cash,100);
        assert_eq!(p.pending_income,50);assert_eq!(p.score,900);assert_eq!(p.kills,1);
        assert!(l.eliminated(1));assert_eq!(l.audit().outcome,MatchOutcome::Running);
        let pay=l.take(0,2).unwrap();assert_eq!(pay.len(),1);assert_eq!(pay[0].amount,50);
        assert!(l.take(0,2).unwrap().is_empty());
        assert_eq!(l.audit().income_pending,50); // in-flight lane delivery is not a commit
        assert_eq!(l.raid_regions(0,0),2);assert_eq!(l.raid_regions(2,1),0);
        let mut home=row(0,false,false);home.cash=150;home.available=150;
        let mut dead=row(1,false,false);dead.native_defeated=true;
        assert!(l.stage(0,2,vec![home,dead],vec![]).is_err());
        assert!(l.stage(0,2,vec![home,dead],vec![pay[0],pay[0]]).is_err());
        l.stage(0,2,vec![home,dead],pay).unwrap();
        l.stage(1,2,vec![row(0,true,true),row(2,false,false)],vec![]).unwrap();
        l.commit(&dir,2).unwrap();
        assert_eq!(l.audit().outcome,MatchOutcome::Winner(0));
        assert_eq!(l.audit().income_applied,50);assert_eq!(l.audit().income_pending,0);
        assert_eq!(l.state(0).unwrap().cash,150);
    }
    #[test]
    fn simultaneous_global_elimination_is_a_sticky_draw(){
        let(dir,mut l)=fixture();
        l.initialize(&dir,vec![vec![row(0,false,true),row(1,false,true)],vec![row(0,true,true),row(2,false,true)]]).unwrap();
        l.stage(0,1,vec![row(0,false,false),row(1,false,false)],vec![]).unwrap();
        l.stage(1,1,vec![row(0,true,false),row(2,false,false)],vec![]).unwrap();
        l.commit(&dir,1).unwrap();
        assert_eq!(l.audit().outcome,MatchOutcome::Draw);
        assert_eq!(l.audit().outcome_frame,Some(1));
        assert!(l.ended());assert_eq!(l.audit().alive,0);
        let mut h0=row(0,false,false);h0.native_defeated=true;
        let mut h1=row(1,false,false);h1.native_defeated=true;
        let mut p0=row(0,true,false);p0.native_defeated=true;
        let mut h2=row(2,false,false);h2.native_defeated=true;
        l.stage(0,2,vec![h0,h1],vec![]).unwrap();
        l.stage(1,2,vec![p0,h2],vec![]).unwrap();
        l.commit(&dir,2).unwrap();
        assert_eq!(l.audit().outcome_frame,Some(1));
        assert_eq!(l.audit().outcome,MatchOutcome::Draw);
    }
    #[test]
    fn missing_proxy_row_and_premature_local_defeat_fail_closed(){
        let(dir,mut l)=fixture();
        assert!(l.initialize(&dir,vec![vec![row(0,false,true),row(1,false,true)],vec![row(2,false,true)]]).is_err());
        let(dir,mut l)=fixture();
        l.initialize(&dir,vec![vec![row(0,false,true),row(1,false,true)],vec![row(0,true,true),row(2,false,true)]]).unwrap();
        let mut bad=row(0,false,false);bad.native_defeated=true;
        l.stage(0,1,vec![bad,row(1,false,true)],vec![]).unwrap();
        l.stage(1,1,vec![row(0,true,true),row(2,false,true)],vec![]).unwrap();
        assert!(l.commit(&dir,1).is_err());
    }
}
