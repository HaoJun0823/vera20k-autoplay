// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12J: frame-bound global authority publication. The native world is the
//! sole writable owner. The coordinator serves immutable region views of a
//! single committed observation; it never executes House AI or sums wallets.
//! No region can submit a manufactured global delta or stale House update.
use std::{collections::BTreeSet,sync::Arc};
use vera20k_core::sim::{intern::InternedId,world::native_global::{
    NativeGlobalSnapshot,NativeGlobalAuditEvent,
}};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeWalletChange {
    pub owner:InternedId,
    /// [cash, available_money, spent_credits], directly observed before and
    /// after, including native wrapping/sentinel semantics. No summing.
    pub before:[i32;3],
    pub after:[i32;3],
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeGlobalDelta {
    pub changed_houses:Vec<InternedId>,
    pub changed_ai:Vec<InternedId>,
    pub changed_power:Vec<InternedId>,
    pub wallet_changes:Vec<NativeWalletChange>,
    pub outcome_changes:Vec<InternedId>,
    pub alliances_added:Vec<(InternedId,InternedId)>,
    pub alliances_removed:Vec<(InternedId,InternedId)>,
    pub production_changed:bool,
    pub team_state_changed:bool,
    pub rng_changed:bool,
    pub commands_changed:bool,
}

#[derive(Debug)]
pub struct NativeGlobalPublication {
    /// The same immutable value made available to every region at commit.
    pub snapshot:Arc<NativeGlobalSnapshot>,
    pub delta:NativeGlobalDelta,
    /// Ordered actual native House/strategy completions, not inferred from
    /// a configuration flag, wallet delta, or the number of actors.
    pub audit:Vec<NativeGlobalAuditEvent>,
}

pub(crate) struct PreparedGlobal {
    pub(crate) authority:NativeGlobalAuthority,
    pub(crate) publication:NativeGlobalPublication,
}

pub struct NativeGlobalAuthority {
    committed:Arc<NativeGlobalSnapshot>,
    /// Region IDs, not creation lanes. Each slot points to exactly the same
    /// immutable record. Staging is complete before the map may publish.
    replicas:Vec<Arc<NativeGlobalSnapshot>>,
}

impl NativeGlobalAuthority {
    pub(crate) fn new(snapshot:NativeGlobalSnapshot,regions:usize)->Result<Self,String>{
        if regions==0||snapshot.session_id==0||snapshot.creation_lanes==0{
            return Err("invalid native global authority namespace or region census".into());
        }
        let committed=Arc::new(snapshot);
        Ok(Self{replicas:vec![committed.clone();regions],committed})
    }

    pub fn committed(&self)->&NativeGlobalSnapshot{&self.committed}

    /// A stale reader may hold its immutable old Arc but cannot install it,
    /// act as a writer, or obtain it for a different requested frontier.
    pub fn for_region(&self,region:u16,frontier:u64)->Option<Arc<NativeGlobalSnapshot>>{
        let replica=self.replicas.get(usize::from(region))?;
        (replica.tick==frontier).then(||replica.clone())
    }

    /// Called only with native capture after the actual exclusive turn. No
    /// externally supplied completion receipts are accepted. All checks run
    /// before Cell publication and replacement of any committed projection.
    pub(crate) fn prepare(&self,after:NativeGlobalSnapshot,audit:Vec<NativeGlobalAuditEvent>)
        ->Result<PreparedGlobal,String>{
        let before=&*self.committed;
        if before.tick.checked_add(1)!=Some(after.tick)
            ||before.binary_frame.wrapping_add(1)!=after.binary_frame
            ||before.session_id!=after.session_id||before.creation_lanes!=after.creation_lanes
            ||before.team_driver_attached!=after.team_driver_attached
            ||!after.dictionary.starts_with(&before.dictionary)
            ||before.houses.len()!=after.houses.len(){
            return Err("native global turn changed session, clock, dictionary, driver or House census".into());
        }
        for (old,new) in before.houses.iter().zip(&after.houses){
            if (old.owner,&old.name,old.numeric_id)!=(new.owner,&new.name,new.numeric_id){
                return Err("global House registration identity/order changed during turn".into());
            }
        }
        // The actual native pass visits each registered House in order.
        // A strategy completion is optional, reached only behind the native
        // timer/control gates, and can appear at most once within that body.
        let mut completed=0usize;
        let mut strategy_seen=BTreeSet::new();
        let mut team_seen=BTreeSet::new();
        for event in &audit{
            let expected=before.houses.get(completed).ok_or("extra native global House event")?.owner;
            match event{
                NativeGlobalAuditEvent::TeamDriverVisited{tick,binary_frame,owner}=>{
                    if !before.team_driver_attached||*tick!=before.tick||*binary_frame!=before.binary_frame
                        ||*owner!=expected||strategy_seen.contains(owner)||!team_seen.insert(*owner){
                        return Err("duplicate, stale or out-of-order native team-driver visit".into());
                    }
                }
                NativeGlobalAuditEvent::StrategyCompleted{tick,binary_frame,owner,..}=>{
                    if *tick!=before.tick||*binary_frame!=before.binary_frame||*owner!=expected
                        ||(before.team_driver_attached&&!team_seen.contains(owner))||!strategy_seen.insert(*owner){
                        return Err("duplicate, stale or out-of-order native strategy execution".into());
                    }
                }
                NativeGlobalAuditEvent::HouseCompleted{tick,binary_frame,index,owner,..}=>{
                    if *tick!=before.tick||*binary_frame!=before.binary_frame||*index!=completed||*owner!=expected
                        ||(before.team_driver_attached&&!team_seen.contains(owner)){
                        return Err("duplicate, stale or out-of-order native House execution".into());
                    }
                    completed+=1;
                }
            }
        }
        if completed!=before.houses.len(){
            return Err("native global frame did not complete every actual House exactly once".into());
        }
        let mut delta=NativeGlobalDelta{
            changed_houses:Vec::new(),changed_ai:Vec::new(),changed_power:Vec::new(),
            wallet_changes:Vec::new(),outcome_changes:Vec::new(),
            alliances_added:after.alliances.difference(&before.alliances).copied().collect(),
            alliances_removed:before.alliances.difference(&after.alliances).copied().collect(),
            production_changed:before.production_record!=after.production_record,
            team_state_changed:before.team_record!=after.team_record,
            rng_changed:before.rng!=after.rng,
            commands_changed:before.do_list_record!=after.do_list_record
                ||before.local_commands_record!=after.local_commands_record,
        };
        for (old,new) in before.houses.iter().zip(&after.houses){
            if old!=new{delta.changed_houses.push(new.owner);}
            if old.ai_record!=new.ai_record||old.difficulty!=new.difficulty||old.ai_profile!=new.ai_profile
                ||old.activation!=new.activation{delta.changed_ai.push(new.owner);}
            if old.power_record!=new.power_record{delta.changed_power.push(new.owner);}
            let prior_wallet=[old.cash,old.available,old.spent];
            let next_wallet=[new.cash,new.available,new.spent];
            if prior_wallet!=next_wallet{
                delta.wallet_changes.push(NativeWalletChange{owner:new.owner,before:prior_wallet,after:next_wallet});
            }
            if (old.defeated,old.won,old.lost)!=(new.defeated,new.won,new.lost){
                delta.outcome_changes.push(new.owner);
            }
        }
        let authority=Self::new(after,self.replicas.len())?;
        let publication=NativeGlobalPublication{snapshot:authority.committed.clone(),delta,audit};
        Ok(PreparedGlobal{authority,publication})
    }
}
