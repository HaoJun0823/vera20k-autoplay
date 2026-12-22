// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12L: region-local decisions, single native global effect authority.
//! These observations certify work done in an actual frame, not commands
//! for another Simulation to replay.

use super::{master_frame::FrameStep, native_region_combat::NativeCombatPlans};
use crate::sim::{intern::InternedId, radiation::RadSiteId};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeEffectStage {
    Triggers, Shroud, Lighting, IceGrowth, OreGrowth, Veinhole, IceSolidify,
    BombList, Kamikaze, TeamScript, DiskLasers, SuperweaponEffects, Radiation,
    LogicVector, Wakes, Vision, TerrainNavigation, LocalAnims, IonBlasts,
    CrateRegen, Factories,
}

impl NativeEffectStage {
    pub const ORDER: [Self; 21] = [
        Self::Triggers, Self::Shroud, Self::Lighting, Self::IceGrowth,
        Self::OreGrowth, Self::Veinhole, Self::IceSolidify, Self::BombList,
        Self::Kamikaze, Self::TeamScript, Self::DiskLasers, Self::SuperweaponEffects,
        Self::Radiation, Self::LogicVector, Self::Wakes, Self::Vision,
        Self::TerrainNavigation, Self::LocalAnims, Self::IonBlasts,
        Self::CrateRegen, Self::Factories,
    ];

    pub(crate) fn for_step(step: FrameStep) -> Option<Self> {
        Some(match step {
            FrameStep::Triggers => Self::Triggers,
            FrameStep::Shroud => Self::Shroud,
            FrameStep::Lighting => Self::Lighting,
            FrameStep::IceGrowth => Self::IceGrowth,
            FrameStep::OreGrowth => Self::OreGrowth,
            FrameStep::Veinhole => Self::Veinhole,
            FrameStep::IceSolidify => Self::IceSolidify,
            FrameStep::BombList => Self::BombList,
            FrameStep::Kamikaze => Self::Kamikaze,
            FrameStep::TeamScript => Self::TeamScript,
            FrameStep::DiskLasers => Self::DiskLasers,
            FrameStep::LightningStorm => Self::SuperweaponEffects,
            FrameStep::Radiation => Self::Radiation,
            FrameStep::LogicVector => Self::LogicVector,
            FrameStep::Wakes => Self::Wakes,
            FrameStep::Vision => Self::Vision,
            FrameStep::TerrainNavigation => Self::TerrainNavigation,
            FrameStep::LocalAnims => Self::LocalAnims,
            FrameStep::IonBlasts => Self::IonBlasts,
            FrameStep::CrateRegen => Self::CrateRegen,
            FrameStep::Factories => Self::Factories,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeAnimDecision { NoOp, Pure, CompletePlain, Deferred }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeAnimPlanRow {
    pub id: u64,
    pub owner: Option<u16>,
    pub decision: NativeAnimDecision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeAnimPlans {
    pub compute: NativeCombatPlans,
    pub rows: Vec<NativeAnimPlanRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeAnimDispatch { Removed, CompletePlain, FullVisit }

pub use crate::sim::radiation::NativeRadiationSiteReceipt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSuperweaponLaunch {
    pub house: InternedId,
    pub sw_type: InternedId,
    /// Requested Cell; an automatic selector may choose another Cell.
    pub target: (u16, u16),
    pub target_owner: Option<u16>,
    /// Real place_super_weapon return (including selector handling), not
    /// a predicted damage outcome or proof that ClickFire called Launch.
    pub applied: bool,
}

/// The actual target at the shared native ClickFire transaction, including
/// AI-selected cells. Early admission failures never reach this observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSuperweaponClick {
    pub house: InternedId,
    pub sw_type: InternedId,
    pub target: (u16, u16),
    pub target_owner: Option<u16>,
    pub automatic: bool,
    pub called_launch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeRegionEffectEvent {
    Begin(NativeEffectStage, u64, u32),
    End(NativeEffectStage, u64, u32),
    AnimPlans(NativeAnimPlans),
    AnimDispatch(u64, NativeAnimDispatch),
    RadiationSweep(Vec<RadSiteId>),
    Radiation(NativeRadiationSiteReceipt),
    SuperweaponLaunch(NativeSuperweaponLaunch),
    SuperweaponClick(NativeSuperweaponClick),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRegionEffectsReceipt {
    pub start_tick: u64,
    pub binary_frame: u32,
    pub stages: Vec<NativeEffectStage>,
    pub animations: Option<NativeAnimPlans>,
    pub anim_dispatch: Vec<(u64, NativeAnimDispatch)>,
    pub radiation_sweep: Vec<RadSiteId>,
    pub radiation: Vec<NativeRadiationSiteReceipt>,
    pub launches: Vec<NativeSuperweaponLaunch>,
    pub clicks: Vec<NativeSuperweaponClick>,
}

fn owner_valid(owner: Option<u16>, regions: usize) -> bool {
    owner.is_none_or(|owner| usize::from(owner) < regions)
}

fn coverage(report: &NativeCombatPlans, regions: usize) -> Result<BTreeMap<Option<u16>, usize>, String> {
    let mut counts = BTreeMap::new();
    let mut total = 0usize;
    for batch in &report.batches {
        if !owner_valid(batch.owner, regions) || batch.decisions == 0 || batch.decisions > 128 {
            return Err("invalid global effect compute batch".into());
        }
        total = total.checked_add(batch.decisions).ok_or("effect compute count overflow")?;
        *counts.entry(batch.owner).or_insert(0) += batch.decisions;
    }
    if total != report.candidates { return Err("effect compute coverage mismatch".into()); }
    Ok(counts)
}

impl NativeRegionEffectsReceipt {
    pub fn from_events(events: Vec<NativeRegionEffectEvent>, regions: usize,
        start_tick: u64, binary_frame: u32) -> Result<Self, String>
    {
        if regions == 0 { return Err("no canonical effect regions".into()); }
        let mut result = Self { start_tick, binary_frame, stages: Vec::new(),
            animations: None, anim_dispatch: Vec::new(), radiation_sweep: Vec::new(), radiation: Vec::new(), launches: Vec::new(), clicks: Vec::new() };
        let mut open = None;
        let mut pending = VecDeque::new();
        let mut sites = BTreeSet::new();
        let mut radiation_pending = None::<VecDeque<RadSiteId>>;
        for event in events {
            match event {
                NativeRegionEffectEvent::Begin(stage, tick, frame) => {
                    if open.is_some() || Some(&stage) != NativeEffectStage::ORDER.get(result.stages.len())
                        || tick != start_tick || frame != binary_frame {
                        return Err("out-of-order or stale global effect stage".into());
                    }
                    open = Some(stage);
                }
                NativeRegionEffectEvent::End(stage, tick, frame) => {
                    if open != Some(stage) || tick != start_tick || frame != binary_frame || !pending.is_empty() {
                        return Err("unclosed native effect work or stale stage".into());
                    }
                    if stage == NativeEffectStage::Radiation &&
                        !radiation_pending.as_ref().is_some_and(VecDeque::is_empty) {
                        return Err("incomplete native radiation sweep".into());
                    }
                    open = None;
                    result.stages.push(stage);
                }
                NativeRegionEffectEvent::AnimPlans(plans) => {
                    if open != Some(NativeEffectStage::LogicVector) || result.animations.is_some() {
                        return Err("animation compute outside native LogicVector".into());
                    }
                    let mut rows = BTreeMap::new();
                    for row in &plans.rows {
                        *rows.entry(row.owner).or_insert(0) += 1;
                        if matches!(row.decision, NativeAnimDecision::CompletePlain | NativeAnimDecision::Deferred) {
                            pending.push_back((row.id, row.decision));
                        }
                    }
                    if coverage(&plans.compute, regions)? != rows {
                        return Err("animation region coverage mismatch".into());
                    }
                    result.animations = Some(plans);
                }
                NativeRegionEffectEvent::AnimDispatch(id, dispatch) => {
                    let Some((expected, decision)) = pending.pop_front() else {
                        return Err("unscheduled animation continuation".into());
                    };
                    if open != Some(NativeEffectStage::LogicVector) || id != expected
                        || (dispatch == NativeAnimDispatch::CompletePlain && decision != NativeAnimDecision::CompletePlain) {
                        return Err("animation continuation violated native order".into());
                    }
                    result.anim_dispatch.push((id, dispatch));
                }
                NativeRegionEffectEvent::RadiationSweep(ids) => {
                    if open != Some(NativeEffectStage::Radiation) || radiation_pending.is_some()
                        || ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
                        return Err("invalid or duplicate native radiation sweep".into());
                    }
                    radiation_pending = Some(ids.iter().copied().collect());
                    result.radiation_sweep = ids;
                }
                NativeRegionEffectEvent::Radiation(site) => {
                    let counts = coverage(&site.compute, regions)?;
                    let total = site.pure.checked_add(site.skipped).and_then(|n| n.checked_add(site.ordered));
                    let owned: usize = counts.iter().filter(|(owner, _)| owner.is_some()).map(|(_, n)| *n).sum();
                    if open != Some(NativeEffectStage::Radiation) || !sites.insert(site.site)
                        || radiation_pending.as_mut().and_then(VecDeque::pop_front) != Some(site.site)
                        || !owner_valid(site.center_owner, regions)
                        || total != Some(site.compute.candidates) || site.pure > owned
                        || (site.center_owner.is_none() && site.pure != 0)
                        || (!site.phobos && site.skipped != 0) {
                        return Err("invalid native radiation site coverage".into());
                    }
                    result.radiation.push(site);
                }
                NativeRegionEffectEvent::SuperweaponClick(click) => {
                    if !owner_valid(click.target_owner, regions) {
                        return Err("unknown native superweapon click owner".into());
                    }
                    result.clicks.push(click);
                }
                NativeRegionEffectEvent::SuperweaponLaunch(launch) => {
                    if !owner_valid(launch.target_owner, regions) {
                        return Err("unknown native superweapon target owner".into());
                    }
                    result.launches.push(launch);
                }
            }
        }
        if open.is_some() || result.stages != NativeEffectStage::ORDER || !pending.is_empty() {
            return Err("incomplete native effect frame".into());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::native_region_combat::NativeCombatBatch;

    fn events() -> Vec<NativeRegionEffectEvent> {
        let mut events=Vec::new();
        for stage in NativeEffectStage::ORDER {
            events.push(NativeRegionEffectEvent::Begin(stage, 4, 9));
            if stage==NativeEffectStage::Radiation {
                events.push(NativeRegionEffectEvent::RadiationSweep(Vec::new()));
            }
            events.push(NativeRegionEffectEvent::End(stage, 4, 9));
        }
        events
    }

    #[test]
    fn global_effect_receipt_rejects_missing_duplicate_and_stale_stages() {
        let valid = events();
        assert_eq!(NativeRegionEffectsReceipt::from_events(valid.clone(), 2, 4, 9).unwrap().stages,
            NativeEffectStage::ORDER);
        let mut missing = valid.clone(); missing.remove(2);
        assert!(NativeRegionEffectsReceipt::from_events(missing, 2, 4, 9).is_err());
        let mut duplicate = valid.clone(); duplicate.insert(2, valid[0].clone());
        assert!(NativeRegionEffectsReceipt::from_events(duplicate, 2, 4, 9).is_err());
        assert!(NativeRegionEffectsReceipt::from_events(valid, 2, 3, 9).is_err());
    }

    #[test]
    fn radiation_sweep_rejects_missing_and_forged_region_work() {
        let mut valid=events();
        let i=valid.iter().position(|event|matches!(event,NativeRegionEffectEvent::RadiationSweep(_))).unwrap();
        let id=RadSiteId::default();
        valid[i]=NativeRegionEffectEvent::RadiationSweep(vec![id]);
        assert!(NativeRegionEffectsReceipt::from_events(valid.clone(),2,4,9).is_err());
        valid.insert(i+1,NativeRegionEffectEvent::Radiation(NativeRadiationSiteReceipt {
            site:id, center_owner:Some(0), phobos:false,
            compute:NativeCombatPlans{candidates:2,batches:vec![
                NativeCombatBatch{owner:Some(1),decisions:1},
                NativeCombatBatch{owner:None,decisions:1},
            ]},pure:1,skipped:0,ordered:1,
        }));
        assert!(NativeRegionEffectsReceipt::from_events(valid.clone(),2,4,9).is_ok());
        let NativeRegionEffectEvent::Radiation(ref mut site)=valid[i+1] else {panic!("fixture")};
        site.pure=2;
        site.ordered=0;
        assert!(NativeRegionEffectsReceipt::from_events(valid,2,4,9).is_err());
    }

    #[test]
    fn animation_continuation_requires_exact_original_order() {
        let mut valid = events();
        let i = valid.iter().position(|e| matches!(e,
            NativeRegionEffectEvent::End(NativeEffectStage::LogicVector, ..))).unwrap();
        drop(valid.splice(i..i, [
            NativeRegionEffectEvent::AnimPlans(NativeAnimPlans {
                compute: NativeCombatPlans { candidates: 2, batches: vec![
                    NativeCombatBatch { owner: Some(1), decisions: 1 },
                    NativeCombatBatch { owner: None, decisions: 1 },
                ] },
                rows: vec![
                    NativeAnimPlanRow { id: 8, owner: Some(1), decision: NativeAnimDecision::CompletePlain },
                    NativeAnimPlanRow { id: 3, owner: None, decision: NativeAnimDecision::Deferred },
                ],
            }),
            NativeRegionEffectEvent::AnimDispatch(8, NativeAnimDispatch::FullVisit),
            NativeRegionEffectEvent::AnimDispatch(3, NativeAnimDispatch::Removed),
        ]));
        assert!(NativeRegionEffectsReceipt::from_events(valid.clone(), 2, 4, 9).is_ok());
        valid.swap(i+1, i+2);
        assert!(NativeRegionEffectsReceipt::from_events(valid, 2, 4, 9).is_err());
    }
}
