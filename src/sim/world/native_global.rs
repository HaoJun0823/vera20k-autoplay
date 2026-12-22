// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12J: immutable observations of the actual global owners. The authoritative
//! House, Factory, Team and diplomacy writes remain in the native frame.
//! Nothing here can debit a wallet, generate an AI order or modify a House.
use std::collections::BTreeSet;
use serde::Serialize;
use crate::{rules::vera_ai::AiProfile,sim::{
    command::CommandEnvelope,house_state::{HouseAiActivationLatches,HouseDifficulty},
    intern::InternedId,
}};
use super::{Simulation,SimulationRngState,native_namespace::NativeDictionary};

/// Instrumentation at the reached native strategy branch and the completion
/// of the actual per-House body. A House visit alone is NOT evidence that
/// the timer/control/eligibility gates admitted a strategy decision.
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum NativeGlobalAuditEvent {
    /// The actual attached team driver's per-House entry returned. The
    /// driver may decide not to create any team; this is not a birth event.
    TeamDriverVisited { tick:u64, binary_frame:u32, owner:InternedId },
    StrategyCompleted { tick:u64, binary_frame:u32, owner:InternedId,
        difficulty:HouseDifficulty, profile:AiProfile },
    HouseCompleted { tick:u64, binary_frame:u32, index:usize, owner:InternedId,
        generated_commands:usize },
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeHouseGlobal {
    pub owner:InternedId,
    pub name:String,
    pub numeric_id:Option<i32>,
    pub human:bool,
    pub player_control:bool,
    pub controlled_by_human:bool,
    pub passive:bool,
    pub bot_seat:bool,
    pub difficulty:HouseDifficulty,
    pub ai_profile:AiProfile,
    pub activation:HouseAiActivationLatches,
    pub defeated:bool,
    pub won:bool,
    pub lost:bool,
    pub cash:i32,
    pub available:i32,
    pub spent:i32,
    pub score:i32,
    pub kills:u32,
    pub losses:u32,
    pub power:Option<(i32,i32,bool)>,
    /// Complete persisted House record; scalar columns are read projections,
    /// never an alternative mutable wallet or a reconstruction of AI state.
    pub house_record:Vec<u8>,
    /// Named production/choice/activation/timer subset for diagnostics.
    /// Other AI fields remain in the complete House record.
    pub ai_record:Vec<u8>,
    pub power_record:Vec<u8>,
}

/// A committed global observation is independent of actor residency and of
/// the receiving region. Exact native persistent records are evidence, NOT
/// a save/load format or permission to install these into running worlds.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeGlobalSnapshot {
    pub session_id:u64,
    pub tick:u64,
    pub binary_frame:u32,
    pub creation_lanes:u16,
    pub dictionary:Vec<String>,
    pub houses:Vec<NativeHouseGlobal>,
    /// Directed edges between registered distinct Houses. Self-alliance is
    /// implicit in native queries. The raw graph below also retains entries
    /// outside this projection, rather than assuming symmetric teams.
    pub alliances:BTreeSet<(InternedId,InternedId)>,
    pub alliance_record:Vec<u8>,
    pub alliance_writes:u64,
    pub house_array_record:Vec<u8>,
    pub power_record:Vec<u8>,
    pub session_record:Vec<u8>,
    pub production_record:Vec<u8>,
    pub team_record:Vec<u8>,
    pub team_driver_attached:bool,
    pub active_teams:usize,
    pub rng:SimulationRngState,
    pub pending_commands:Vec<CommandEnvelope>,
    pub do_list_record:Vec<u8>,
    pub local_commands_record:Vec<u8>,
}

fn encode<T:Serialize+?Sized>(value:&T)->Result<Vec<u8>,String>{
    crate::util::save_codec::serialize(value).map_err(|e|format!("native global evidence: {e:?}"))
}

impl Simulation {
    /// The 12H independent native-frame experiment has no split House rung.
    /// Keep it bounded to its one human/passive House movement fixture.
    /// Multiple Houses, a live computer policy or the native match outcome
    /// gate need the sole full-world native writer, even if input is empty.
    pub fn federation_requires_global_turn(&self)->bool{
        self.federation_global_rules||self.houses.len()>1
            ||self.session.rule_policy().uses_elimination_results()
            ||self.houses.iter().any(|(_,h)|h.federation_foreign()
                ||(!h.multiplay_passive()&&!h.is_controlled_by_human(self.session.rule_policy())))
    }

    pub fn federation_capture_native_global(&self)->Result<NativeGlobalSnapshot,String>{
        if self.has_suspended_frame()||self.object_placement_scope_active(){
            return Err("global authority evidence requires a committed boundary".into());
        }
        // The old region-home/proxy experiment has different defeat/escrow
        // rules. It cannot be treated as the full-world single native writer.
        if self.federation_global_rules||self.houses.iter().any(|(_,h)|h.federation_foreign()){
            return Err("global authority requires actual non-proxy Houses and native outcome policy".into());
        }
        if self.team_driver.is_some()&&crate::sim::teams::DormantTeams::of(&*self.team_script_vm).is_some(){
            return Err("attached native team driver still has a dormant roster".into());
        }
        let numeric=self.federation_numeric_receipt()?;
        let lane=self.substrate.next_stable_object_id.federation_lane().ok_or("missing global creation namespace")?;
        let dictionary=NativeDictionary::from_interner(&self.interner)?.names().to_vec();
        let mut houses=Vec::with_capacity(self.houses.len());
        let mut seen=BTreeSet::new();
        let mut numbers=BTreeSet::new();
        for &owner in self.houses.order(){
            let h=self.houses.get(&owner).ok_or("House order names missing actual House")?;
            let name=self.interner.try_resolve(owner).ok_or("House name not in native dictionary")?;
            let numeric_id=h.native_unique_id();
            if !seen.insert(owner)||numeric_id.is_some_and(|n|n>0&&!numbers.insert(n)){
                return Err("duplicate global House identity".into());
            }
            let e=h.economy();
            let p=self.power_states.get(&owner);
            houses.push(NativeHouseGlobal{owner,name:name.to_owned(),numeric_id,
                human:h.is_human(),player_control:h.player_control(),
                controlled_by_human:h.is_controlled_by_human(self.session.rule_policy()),
                passive:h.multiplay_passive(),bot_seat:h.bot_seat(),difficulty:h.difficulty(),
                ai_profile:h.ai_profile(),activation:h.ai_activation(),defeated:h.is_defeated(),
                won:h.has_won(),lost:h.has_lost(),cash:e.credits(),available:e.available_money(),
                spent:e.spent_credits(),score:e.score(),kills:h.stats().kills(),losses:h.stats().losses(),
                power:p.map(|p|(p.total_output(),p.total_drain(),p.is_low_power())),
                house_record:encode(h)?,
                ai_record:encode(&(h.ai_production(),h.ai_unit_choices(),h.ai_activation(),h.strategy_timer()))?,
                power_record:encode(&p)?,
            });
        }
        if seen.len()!=self.houses.len(){return Err("incomplete native House registration order".into());}
        let mut alliances=BTreeSet::new();
        for &a in self.houses.order(){
            for &b in self.houses.order(){
                if a!=b&&self.house_alliances.is_allied(&self.interner,a,b){alliances.insert((a,b));}
            }
        }
        Ok(NativeGlobalSnapshot{session_id:numeric.grant.session,tick:self.session.tick(),
            binary_frame:self.session.binary_frame(),creation_lanes:lane.count(),dictionary,houses,
            alliances,alliance_record:encode(&self.house_alliances)?,alliance_writes:self.house_alliances.writes(),
            house_array_record:encode(&self.houses)?,power_record:encode(&self.power_states)?,
            session_record:encode(&self.session)?,production_record:encode(&self.production)?,
            team_record:encode(&*self.team_script_vm)?,team_driver_attached:self.team_driver.is_some(),
            active_teams:self.team_script_vm.teams_in_order().count(),rng:self.rng_state(),
            pending_commands:self.pending_command_snapshot(),do_list_record:encode(&self.pending_commands)?,
            local_commands_record:encode(&self.local_commands)?})
    }
}
