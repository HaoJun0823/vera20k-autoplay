//! F2.2a executable reference: route real serial native entity visits through
//! explicit per-region executors without changing native Logic order.
//! The world is still shared. No regional storage, independent tick, mutation
//! isolation, parallel worker, or frame commit is asserted by this harness.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::spatial_contract::{OwnerDirectory, RegionId};
use super::FrameAdvanceError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativeTurnStage { Full, PreMovement, PostMovement }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Visit {
    tick: u64,
    binary_frame: u32,
    actor: u64,
    owner: RegionId,
    stage: NativeTurnStage,
    target: Option<u64>,
    cross_owner_target: bool,
}

/// Synchronous executor selected by owner. The closure runs the real native
/// turn, exactly once, against the SAME world; never a worker's claimed receipt.
#[derive(Default)]
struct SerialLane { completed: usize }
impl SerialLane {
    fn execute<T>(&mut self, native: impl FnOnce() -> Result<T, FrameAdvanceError>)
        -> Result<T, FrameAdvanceError>
    {
        let result = native();
        if result.is_ok() { self.completed += 1; }
        result
    }
}

struct Router {
    directory: OwnerDirectory,
    partitioned: bool,
    lanes: BTreeMap<RegionId, SerialLane>,
    visits: Vec<Visit>,
}

thread_local! {
    static ROUTER: RefCell<Option<Router>> = const { RefCell::new(None) };
}

pub(super) fn active() -> bool {
    ROUTER.with(|slot| slot.borrow().is_some())
}

pub(super) fn route<T>(
    tick: u64, binary_frame: u32, actor: u64, stage: NativeTurnStage,
    target: Option<u64>, native: impl FnOnce() -> Result<T, FrameAdvanceError>,
) -> Result<T, FrameAdvanceError> {
    ROUTER.with(|slot| {
        let mut slot = slot.borrow_mut();
        let router = slot.as_mut().expect("serial reference scope");
        let owner = router.directory.owner(actor).ok_or_else(|| FrameAdvanceError::new(
            tick, binary_frame, actor, "serial reference: unknown native entity owner".into(),
        ))?;
        let cross_owner_target = target.and_then(|id| router.directory.owner(id))
            .is_some_and(|other| other != owner);
        let result = if router.partitioned {
            router.lanes.entry(owner).or_default().execute(native)
        } else {
            // Ordinary reference is not routed through a regional lane.
            native()
        };
        if result.is_ok() {
            router.visits.push(Visit {
                tick, binary_frame, actor, owner, stage, target, cross_owner_target,
            });
        }
        result
    })
}

#[derive(Debug)]
struct Evidence {
    visits: Vec<Visit>,
    lane_counts: BTreeMap<RegionId, usize>,
}

/// Scope ends even on unwind; no state survives into another native match.
struct ScopeReset;
impl Drop for ScopeReset {
    fn drop(&mut self) { ROUTER.with(|slot| { slot.borrow_mut().take(); }); }
}

fn run_scoped<T>(directory: &OwnerDirectory, partitioned: bool, native: impl FnOnce() -> T)
    -> (T, Evidence)
{
    ROUTER.with(|slot| {
        let mut slot = slot.borrow_mut();
        assert!(slot.is_none(), "nested serial reference is unsupported");
        *slot = Some(Router {
            directory: directory.clone(), partitioned,
            lanes: BTreeMap::new(), visits: Vec::new(),
        });
    });
    let _reset = ScopeReset;
    let result = native();
    let router = ROUTER.with(|slot| slot.borrow_mut().take().expect("reference router"));
    (result, Evidence {
        visits: router.visits,
        lane_counts: router.lanes.into_iter().map(|(region, lane)| (region, lane.completed)).collect(),
    })
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::arena_fixture::rival_arena;
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{Simulation, path_grid_snapshot};
    use crate::sim::world::spatial_contract::OwnershipEpoch;

    // Exact rule and coordinates from research/f2-preflight-same-frame-death,
    // fc0993e5db. Keep original shared-RNG and explicitly separate-stream
    // comparisons distinct; do not compare hashes across RNG modes.
    fn rules() -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\n\
             [Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n\
             [Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=100\nArmor=heavy\nSpeed=7\nSight=8\nPrimary=105mm\n\
             [105mm]\nDamage=100\nROF=20\nRange=6\nProjectile=InvisibleLow\nSpeed=40\nWarhead=AP\n\
             [InvisibleLow]\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )).expect("preflight rules")
    }

    fn duel(rules: &RuleSet, first: &str, second: &str, streams: bool) -> (Simulation, u64, u64) {
        let mut sim = rival_arena(rules, 0xF2_0001);
        sim.separate_turn_streams(streams);
        sim.input_delay_ticks = 0;
        let a = sim.spawn_object("MTNK", first, 10, 10, 0, rules).unwrap();
        let b = sim.spawn_object("MTNK", second, 12, 10, 0, rules).unwrap();
        let _ = sim.reveal(a);
        let _ = sim.reveal(b);
        assert!(sim.rebuild_dynamic_navigation(rules));
        let owner_a = sim.substrate.entities.get(a).unwrap().owner();
        let owner_b = sim.substrate.entities.get(b).unwrap().owner();
        for owner in [owner_a, owner_b] {
            sim.houses.get_mut(&owner).unwrap().set_player_control_for_test(true);
        }
        sim.queue_command(CommandEnvelope::new(owner_a, sim.session.tick() + 1,
            Command::Attack { attacker_id: a, target_id: b }));
        sim.queue_command(CommandEnvelope::new(owner_b, sim.session.tick() + 1,
            Command::Attack { attacker_id: b, target_id: a }));
        (sim, a, b)
    }

    fn health(sim: &Simulation, actor: u64) -> Option<i32> {
        sim.substrate.entities.get_with_core(actor).map(|(_, core)| core.health().current())
    }

    fn compare(first: &str, second: &str, streams: bool) {
        let rules = rules();
        let (mut ordinary, a, b) = duel(&rules, first, second, streams);
        let (mut partitioned, aa, bb) = duel(&rules, first, second, streams);
        assert_eq!((a,b), (aa,bb));
        let dir = OwnerDirectory::propose_native_vertical_split(
            &partitioned, OwnershipEpoch(1), 11,
        ).expect("two native entities must admit the ownership proposal");
        assert_eq!(dir.owner(a), Some(RegionId(0)));
        assert_eq!(dir.owner(b), Some(RegionId(1)));
        assert_eq!(ordinary.state_hash(), partitioned.state_hash());
        let ordinary_grid = path_grid_snapshot(&ordinary.map.path_grid);
        let partition_grid = path_grid_snapshot(&partitioned.map.path_grid);
        let mut frames = 0;
        let mut visits = 0;
        let mut cross = 0;
        let mut per_region = BTreeMap::<RegionId, usize>::new();
        let mut post = 0;
        let mut full = 0;
        let mut death = None;
        for _ in 0..240 {
            let tick = ordinary.session.tick();
            assert_eq!(tick, partitioned.session.tick());
            let ordinary_due = ordinary.take_due_commands();
            let partition_due = partitioned.take_due_commands();
            let (left, left_route) = run_scoped(&dir, false, ||
                ordinary.advance_tick(&ordinary_due, Some(&rules), ordinary_grid.as_deref(), None, 67));
            let (right, right_route) = run_scoped(&dir, true, ||
                partitioned.advance_tick(&partition_due, Some(&rules), partition_grid.as_deref(), None, 67));
            assert!(left.frame_committed && right.frame_committed, "uncommitted native frame {tick}");
            assert_eq!(ordinary.session.tick(), partitioned.session.tick());
            assert_eq!(ordinary.state_hash(), partitioned.state_hash(),
                "first committed divergence: tick={tick} streams={streams}");
            assert_eq!(left_route.visits, right_route.visits,
                "native visit order changed at tick={tick}");
            assert!(left_route.lane_counts.is_empty(), "ordinary control used region lanes");
            assert_eq!(right_route.lane_counts.values().sum::<usize>(), right_route.visits.len());
            for (region, count) in right_route.lane_counts {
                *per_region.entry(region).or_default() += count;
            }
            for visit in right_route.visits {
                visits += 1;
                cross += visit.cross_owner_target as usize;
                post += (visit.stage == NativeTurnStage::PostMovement) as usize;
                full += (visit.stage == NativeTurnStage::Full) as usize;
            }
            frames += 1;
            let lhs = (health(&ordinary, a), health(&ordinary, b));
            let rhs = (health(&partitioned, a), health(&partitioned, b));
            assert_eq!(lhs, rhs, "health mismatch at tick {tick}");
            assert_eq!(ordinary.live_object_order_snapshot(), partitioned.live_object_order_snapshot());
            let alive = (ordinary.substrate.entities.is_object_alive(a),
                         ordinary.substrate.entities.is_object_alive(b));
            assert_eq!(alive, (partitioned.substrate.entities.is_object_alive(a),
                               partitioned.substrate.entities.is_object_alive(b)));
            if !alive.0 || !alive.1 {
                assert_ne!(alive.0, alive.1, "expected exactly one native death");
                death = Some((tick, alive, lhs));
                break;
            }
        }
        let (tick, alive, hp) = death.expect("NOT_COVERED: no native death within 240 frames");
        if !streams {
            assert_eq!((tick, alive, hp), (12, (false,true), (None,Some(100))),
                "shared-stream preflight reference changed");
            assert!(full > 0, "NOT_COVERED: no actual Full native visits");
        } else {
            assert!(post > 0, "NOT_COVERED: no actual deferred PostMovement visits");
        }
        assert!(per_region.get(&RegionId(0)).copied().unwrap_or(0) > 0);
        assert!(per_region.get(&RegionId(1)).copied().unwrap_or(0) > 0);
        assert!(cross > 0, "NOT_COVERED: no real cross-owner target");
        eprintln!("f2_serial_equal streams={streams} first={first} frames={frames} visits={visits} lanes={per_region:?} cross_owner_targets={cross} full={full} post={post} first_death={tick} alive={alive:?} hp={hp:?}");
    }

    #[test]
    fn spatial_live_compute_preserves_native_same_frame_death() {
        use super::super::spatial_compute::{
            ComputeConfig, ComputeMode, ComputeEvidence, with_config_for_test,
        };
        let rules=rules();
        for (first,second) in [("Americans","Russians"),("Russians","Americans")] {
            let (ordinary,a,b)=duel(&rules,first,second,true);
            let (serial,aa,bb)=duel(&rules,first,second,true);
            let (parallel,aaa,bbb)=duel(&rules,first,second,true);
            assert_eq!((a,b),(aa,bb));
            assert_eq!((a,b),(aaa,bbb));
            let mut worlds=[ordinary,serial,parallel];
            let configs=[
                ComputeConfig::ORDINARY,
                ComputeConfig{mode:ComputeMode::Serial,tile_side:11},
                ComputeConfig{mode:ComputeMode::Parallel,tile_side:11},
            ];
            let grids=worlds.each_ref().map(|sim|path_grid_snapshot(&sim.map.path_grid));
            let mut evidence=[ComputeEvidence::default();3];
            let mut death=None;
            assert_eq!(worlds[0].state_hash(),worlds[1].state_hash());
            assert_eq!(worlds[0].state_hash(),worlds[2].state_hash());
            for _ in 0..240 {
                let tick=worlds[0].session.tick();
                for (i,sim) in worlds.iter_mut().enumerate() {
                    let due=sim.take_due_commands();
                    let (result,report)=with_config_for_test(configs[i],||
                        sim.advance_tick(&due,Some(&rules),grids[i].as_deref(),None,67));
                    assert!(result.frame_committed,"native frame not committed: {tick}");
                    evidence[i].add(report);
                }
                for peer in &worlds[1..] {
                    assert_eq!(worlds[0].session.tick(),peer.session.tick());
                    assert_eq!(worlds[0].state_hash(),peer.state_hash(),
                        "live spatial compute divergence at {tick}");
                    assert_eq!(worlds[0].live_object_order_snapshot(),peer.live_object_order_snapshot());
                    assert_eq!((health(&worlds[0],a),health(&worlds[0],b)),
                        (health(peer,a),health(peer,b)));
                }
                if !worlds[0].substrate.entities.is_object_alive(a)
                    || !worlds[0].substrate.entities.is_object_alive(b)
                {
                    death=Some((tick,health(&worlds[0],a),health(&worlds[0],b)));
                    break;
                }
            }
            assert_eq!(death,Some((11,None,Some(100))),"preflight native combat outcome");
            assert_eq!(evidence[0].candidates,0);
            for report in &evidence[1..] {
                assert!(report.movement_phases>0 && report.combat_phases>0);
                assert!(report.multi_region_phases>0);
                assert!(report.max_regions>=2);
            }
            assert_eq!(evidence[1].max_threads,1);
            assert_eq!(evidence[1].cross_region_overlap_phases,0);
            eprintln!("spatial_live_duel first={first} death={death:?} serial={:?} parallel={:?}",
                evidence[1],evidence[2]);
        }
    }

    #[test]
    fn spatial_persistent_full_frame_duel() {
        use super::super::spatial_compute::{
            ComputeConfig, ComputeMode, ComputeEvidence, with_regional_config_for_test,
        };
        let rules=rules();
        for (first,second) in [("Americans","Russians"),("Russians","Americans")] {
            let (ordinary,a,b)=duel(&rules,first,second,true);
            let (serial,aa,bb)=duel(&rules,first,second,true);
            let (parallel,aaa,bbb)=duel(&rules,first,second,true);
            assert_eq!((a,b),(aa,bb));
            assert_eq!((a,b),(aaa,bbb));
            let mut worlds=[ordinary,serial,parallel];
            let configs=[
                ComputeConfig::ORDINARY,
                ComputeConfig{mode:ComputeMode::Serial,tile_side:11},
                ComputeConfig{mode:ComputeMode::Parallel,tile_side:11},
            ];
            let grids=worlds.each_ref().map(|sim|path_grid_snapshot(&sim.map.path_grid));
            let mut evidence=[ComputeEvidence::default();3];
            let mut death=None;
            assert_eq!(worlds[0].state_hash(),worlds[1].state_hash());
            assert_eq!(worlds[0].state_hash(),worlds[2].state_hash());
            for _ in 0..240 {
                let tick=worlds[0].session.tick();
                for (i,sim) in worlds.iter_mut().enumerate() {
                    let due=sim.take_due_commands();
                    let (result,report)=with_regional_config_for_test(configs[i],||
                        sim.advance_tick(&due,Some(&rules),grids[i].as_deref(),None,67));
                    assert!(result.frame_committed,"native frame not committed: {tick}");
                    evidence[i].add(report);
                    if i==0 {
                        assert!(!sim.substrate.entities.regional_storage_enabled());
                    } else {
                        assert!(sim.substrate.entities.regional_storage_enabled());
                        assert_eq!(sim.substrate.entities.regional_storage_summary().unwrap().1,
                            sim.substrate.entities.len());
                        if sim.substrate.entities.contains(b) {
                            assert_eq!(sim.substrate.entities.regional_owner(b),Some((1,0)));
                        }
                    }
                }
                for peer in &worlds[1..] {
                    assert_eq!(worlds[0].session.tick(),peer.session.tick());
                    assert_eq!(worlds[0].state_hash(),peer.state_hash(),
                        "live spatial compute divergence at {tick}");
                    assert_eq!(worlds[0].live_object_order_snapshot(),peer.live_object_order_snapshot());
                    assert_eq!(crate::util::save_codec::serialize(&worlds[0].substrate.entities).unwrap(),
                        crate::util::save_codec::serialize(&peer.substrate.entities).unwrap());
                    assert_eq!((health(&worlds[0],a),health(&worlds[0],b)),
                        (health(peer,a),health(peer,b)));
                }
                if !worlds[0].substrate.entities.is_object_alive(a)
                    || !worlds[0].substrate.entities.is_object_alive(b)
                {
                    death=Some((tick,health(&worlds[0],a),health(&worlds[0],b)));
                    break;
                }
            }
            assert_eq!(death,Some((11,None,Some(100))),"preflight native combat outcome");
            assert_eq!(evidence[0].candidates,0);
            for report in &evidence[1..] {
                assert!(report.movement_phases>0 && report.combat_phases>0);
                assert!(report.multi_region_phases>0);
                assert!(report.max_regions>=2);
            }
            assert_eq!(evidence[1].max_threads,1);
            assert_eq!(evidence[1].cross_region_overlap_phases,0);
            for peer in &worlds[1..] {
                let receiver=peer.substrate.entities.regional_receiver_evidence();
                assert!(receiver.cross_owner_hp_losses>0,"native cross-owner death receiver not covered");
                eprintln!("spatial_transfer_lethal_receiver first={first} receiver={receiver:?}");
            }
            eprintln!("spatial_persistent_duel first={first} death={death:?} serial={:?} parallel={:?}",
                evidence[1],evidence[2]);
        }
    }

    #[test]
    fn spatial_transfer_live_projectile_crosses_and_reaches_native_receiver() {
        use super::super::spatial_compute::{
            ComputeConfig,ComputeMode,with_migrating_config_for_test,with_native_flight_trace_for_test,
        };
        use crate::sim::projectile::ProjectileTarget;
        // Persistent non-Inviso projectile, one armed source, one unarmed
        // receiver. Actual Attack order and ordinary native projectile turn.
        // No preloaded bullet, injected damage, or synthetic impact packet.
        // The arena's relaxed LocalSize is not the native Bullet Size
        // diamond. The old source (10,10) lies outside Size=(20,20).
        // Keep the entire crossing inside the actual native flight bounds.
        const SOURCE:(u16,u16)=(14,16);
        const TARGET:(u16,u16)=(18,16);
        const TILE:u16=16;
        let rules=RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(
            "[General]\nGravity=6\n[Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=SHOOTER\n1=TARGET\n\
             [SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=8\nROT=5\nTurret=yes\nPrimary=GUN\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\nSight=8\nROT=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [GUN]\nDamage=10\nROF=200\nRange=10\nSpeed=40\nProjectile=TESTPROJ\nWarhead=TESTWH\n\
             [TESTPROJ]\nInviso=no\nAG=yes\nAA=no\nArcing=yes\nROT=0\nRanged=yes\nInaccurate=no\nImage=TESTBULLET\n\
             [TESTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ),&IniFile::from_str("[SHOOTER]\nPrimaryFireFLH=0,0,128\n")).unwrap();
        let projectile_rule=rules.projectile("TESTPROJ").expect("fixture projectile");
        assert!(projectile_rule.ag && projectile_rule.arcing && projectile_rule.ranged);
        assert!(!projectile_rule.inviso && !projectile_rule.inaccurate);
        assert_eq!(projectile_rule.rot,0);
        let scene=|| {
            let mut sim=rival_arena(&rules,0xF3_0001);
            sim.separate_turn_streams(true);
            sim.input_delay_ticks=0;
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let (width,height)=sim.map_size_diamond().expect("native Size diamond");
            assert_eq!((width,height),(20,20));
            assert!(!crate::map::playfield::size_diamond_contains(width,height,(10,10)),
                "old fixture's launch cell was outside the native Bullet Size");
            for x in SOURCE.0..=TARGET.0 {
                assert!(crate::map::playfield::size_diamond_contains(width,height,
                    (x as i16,SOURCE.1 as i16)),"fixture flight corridor outside native Size");
            }
            let a=sim.spawn_object("SHOOTER","Americans",SOURCE.0,SOURCE.1,0,&rules).unwrap();
            let b=sim.spawn_object("TARGET","Russians",TARGET.0,TARGET.1,0,&rules).unwrap();
            assert_eq!(health(&sim,a),Some(300));
            assert_eq!(health(&sim,b),Some(500));
            let _=sim.reveal(a);let _=sim.reveal(b);
            assert!(sim.rebuild_dynamic_navigation(&rules));
            for id in [a,b] {
                let owner=sim.substrate.entities.get(id).unwrap().owner();
                sim.houses.get_mut(&owner).unwrap().set_player_control_for_test(true);
            }
            let owner=sim.substrate.entities.get(a).unwrap().owner();
            sim.queue_command(CommandEnvelope::new(owner,sim.session.tick()+1,
                Command::Attack{attacker_id:a,target_id:b}));
            (sim,a,b)
        };
        let (ordinary,a,b)=scene();
        let (serial,aa,bb)=scene();
        let (parallel,aaa,bbb)=scene();
        assert_eq!((a,b),(aa,bb));assert_eq!((a,b),(aaa,bbb));
        let mut worlds=[ordinary,serial,parallel];
        let configs=[ComputeConfig::ORDINARY,
            ComputeConfig{mode:ComputeMode::Serial,tile_side:TILE},
            ComputeConfig{mode:ComputeMode::Parallel,tile_side:TILE}];
        let grids=worlds.each_ref().map(|sim|path_grid_snapshot(&sim.map.path_grid));
        let mut projectile=None;
        let mut source_side=None;
        let mut target_side=None;
        let mut impact=None;
        let mut previous=Vec::new();
        eprintln!("spatial_flight_fixture source={SOURCE:?} target={TARGET:?} seam_x={TILE} native_size=(20,20) arcing=true ranged=true");
        for _ in 0..180 {
            let tick=worlds[0].session.tick();
            for (i,sim) in worlds.iter_mut().enumerate() {
                let due=sim.take_due_commands();
                let (result,_)=with_native_flight_trace_for_test(configs[i].mode,||
                    with_migrating_config_for_test(configs[i],||
                        sim.advance_tick(&due,Some(&rules),grids[i].as_deref(),None,67)));
                assert!(result.frame_committed);
            }
            let flight=|sim:&Simulation|sim.projectiles.iter().map(|(&id,p)|
                (id,p.source_id(),p.target(),p.position())).collect::<Vec<_>>();
            let left=flight(&worlds[0]);
            if tick<20 || tick%20==0 || left!=previous {
                let entities=&worlds[0].substrate.entities;
                eprintln!("spatial_flight_frame tick={tick} source_cell={:?} target_cell={:?} source_target={:?} source_mission={:?} target_hp={:?} bullets={left:?}",
                    entities.get(a).map(|e|(e.position.rx(),e.position.ry())),
                    entities.get(b).map(|e|(e.position.rx(),e.position.ry())),
                    entities.attack_target_of(a),entities.mission(a),health(&worlds[0],b));
            }
            for &(id,_,_,_) in &previous {
                if !left.iter().any(|p|p.0==id) {
                    eprintln!("spatial_flight_retired tick={tick} bullet={id} target_hp={:?}",health(&worlds[0],b));
                }
            }
            previous=left.clone();
            for peer in &worlds[1..] {
                assert_eq!(worlds[0].state_hash(),peer.state_hash(),"flight parity at {tick}");
                assert_eq!(left,flight(peer),"exact live bullet trajectory at {tick}");
                assert_eq!(health(&worlds[0],b),health(peer,b));
                assert_eq!(peer.substrate.entities.regional_owner(a),Some((SOURCE.0/TILE,SOURCE.1/TILE)));
                assert_eq!(peer.substrate.entities.regional_owner(b),Some((TARGET.0/TILE,TARGET.1/TILE)));
            }
            for &(id,source,target,position) in &left {
                if source!=a || target!=ProjectileTarget::Entity(b) {continue;}
                if let Some(old)=projectile {assert_eq!(id,old,"more than one test shot");}
                projectile=Some(id);
                if position.x<i32::from(TILE)*256 {source_side=Some(tick);}
                else {target_side=Some(tick);}
            }
            if health(&worlds[0],b).is_some_and(|hp|hp<500) {
                let id=projectile.expect("NOT_COVERED: native persistent projectile not observed");
                assert!(source_side.is_some() && target_side.is_some(),
                    "NOT_COVERED: same live projectile not observed on both sides");
                assert!(!left.iter().any(|p|p.0==id),"impact did not retire the observed projectile");
                assert_eq!(health(&worlds[0],b),Some(490));
                for peer in &worlds[1..] {
                    let report=peer.substrate.entities.regional_receiver_evidence();
                    assert_eq!(report.cross_owner_hp_losses,1);
                    assert_eq!(report.cross_owner_projectile_hp_losses,1);
                    assert_eq!(report.last_cross_owner_projectile_hp_loss,Some(id));
                    assert!(report.cross_owner_commits>=1);
                }
                impact=Some(tick);
                break;
            }
        }
        assert!(impact.is_some(),
            "NOT_COVERED: no actual native projectile damage; observed_bullet={projectile:?} source_side={source_side:?} target_side={target_side:?} last_live={previous:?} target_hp={:?}",
            health(&worlds[0],b));
        assert!(source_side.unwrap()<target_side.unwrap());
        assert!(target_side.unwrap()<impact.unwrap());
        eprintln!("spatial_transfer_projectile id={projectile:?} source_side={source_side:?} target_side={target_side:?} impact={impact:?} hp=490 actual_cross_owner_hp_receiver=true all_frame_hashes_equal=true");
    }

    #[test]
    fn spatial_scope_retained_path_windows_link_conflicting_owners() {
        use crate::sim::components::{FootPathQueue,NavTargetRef};
        use super::super::spatial_compute::{ComputeConfig,ComputeMode,with_regional_world_config_for_test};
        let rules=rules();
        let mut sim=rival_arena(&rules,0xF4B2);
        let a=sim.spawn_object("MTNK","Americans",14,16,0,&rules).unwrap();
        let b=sim.spawn_object("MTNK","Russians",18,16,0,&rules).unwrap();
        // Actual Foot path replay values in an explicit conflict fixture;
        // not evidence that native Find_Path admitted a new reservation.
        let east=crate::util::direction::DIRECTION_DELTAS.iter().position(|&(x,y)|x==1 && y==0).unwrap() as u8;
        let west=crate::util::direction::DIRECTION_DELTAS.iter().position(|&(x,y)|x == -1 && y==0).unwrap() as u8;
        for (id,anchor,dir) in [(a,(14,16),east),(b,(18,16),west)] {
            let actor=sim.substrate.entities.get_mut_for_test(id).unwrap();
            actor.navigation.set_path_replay_for_test(FootPathQueue::for_test(vec![dir,dir],0,Some(anchor)));
            actor.navigation.set_nav_com_for_test(Some(NavTargetRef::cell(16,16)));
        }
        with_regional_world_config_for_test(ComputeConfig{mode:ComputeMode::Serial,tile_side:16},||{
            sim.prepare_regional_storage();
            sim.prepare_regional_world();
        });
        let deps=sim.regional_dependency_snapshot(16);
        assert!(deps.navigation_links>=2 && deps.path_claims>=4);
        assert!(deps.path_conflicts>=1);
        assert!(deps.edges.contains(&((0,1),(1,1))));
        assert!(!deps.full_frame_eligibility().independent_frame_eligible);
        eprintln!("spatial_scope_path_windows path_claims={} path_conflicts={} closure_complete=false independent_frame_eligible=false",deps.path_claims,deps.path_conflicts);
    }

    #[test]
    fn spatial_scope_native_boarding_retains_cross_owner_cargo() {
        use crate::sim::passenger::{board_passenger,BoardingArm};
        use super::super::spatial_compute::{ComputeConfig,ComputeMode,with_regional_world_config_for_test};
        let rules=RuleSet::from_ini(&IniFile::from_str(
            "[General]\n[Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=TRNS\n[InfantryTypes]\n0=E1\n\
             [TRNS]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=8\nPassengers=5\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nSight=8\nSize=1\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n"
        )).unwrap();
        let mut dense=rival_arena(&rules,0xF4B);
        dense.intern_rule_type_ids(&rules);
        dense.resolve_type_handles(&rules);
        let passenger=dense.spawn_object("E1","Americans",15,16,0,&rules).unwrap();
        let carrier=dense.spawn_object("TRNS","Americans",16,16,0,&rules).unwrap();
        let mut regional=dense.clone();
        with_regional_world_config_for_test(ComputeConfig{mode:ComputeMode::Serial,tile_side:16},|| {
            regional.prepare_regional_storage();
            regional.prepare_regional_world();
        });
        assert_eq!(regional.substrate.entities.regional_owner(passenger),Some((0,1)));
        assert_eq!(regional.substrate.entities.regional_owner(carrier),Some((1,1)));
        // This is the real receiver after native admission, not a claim
        // of full GUI/command approach coverage.
        for sim in [&mut dense,&mut regional] {
            assert!(board_passenger(sim,&rules,passenger,carrier,BoardingArm::InfantryTransport,
                None,&mut crate::sim::world::FrameEffects::default()));
            let entities=&sim.substrate.entities;
            assert_eq!(entities.get(passenger).unwrap().passenger_role().inside_transport_id(),Some(carrier));
            assert!(entities.get(carrier).unwrap().passenger_role().cargo().unwrap().passengers().contains(&passenger));
        }
        assert_eq!(dense.state_hash(),regional.state_hash());
        assert_eq!(crate::util::save_codec::serialize(&dense.substrate.entities).unwrap(),
            crate::util::save_codec::serialize(&regional.substrate.entities).unwrap());
        assert_eq!(crate::util::save_codec::serialize(&dense.substrate.occupancy).unwrap(),
            crate::util::save_codec::serialize(&regional.substrate.occupancy).unwrap());
        let deps=regional.regional_dependency_snapshot(16);
        assert!(deps.cargo_links>=2);
        assert!(deps.edges.contains(&((0,1),(1,1))));
        assert!(!deps.full_frame_eligibility().independent_frame_eligible);
        eprintln!("spatial_scope_native_boarding actual_receiver=true cargo_links={} cross_owner_edge=true canonical_equal=true ordered_coordinator=true",
            deps.cargo_links);
    }

    #[test]
    fn spatial_world_live_projectile_physical_ownership() {
        use super::super::spatial_compute::{
            ComputeConfig,ComputeMode,with_regional_world_config_for_test,with_native_flight_trace_for_test,
        };
        use crate::sim::projectile::ProjectileTarget;
        // Persistent non-Inviso projectile, one armed source, one unarmed
        // receiver. Actual Attack order and ordinary native projectile turn.
        // No preloaded bullet, injected damage, or synthetic impact packet.
        // The arena's relaxed LocalSize is not the native Bullet Size
        // diamond. The old source (10,10) lies outside Size=(20,20).
        // Keep the entire crossing inside the actual native flight bounds.
        const SOURCE:(u16,u16)=(14,16);
        const TARGET:(u16,u16)=(18,16);
        const TILE:u16=16;
        let rules=RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(
            "[General]\nGravity=6\n[Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=SHOOTER\n1=TARGET\n\
             [SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=8\nROT=5\nTurret=yes\nPrimary=GUN\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\nSight=8\nROT=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [GUN]\nDamage=10\nROF=200\nRange=10\nSpeed=40\nProjectile=TESTPROJ\nWarhead=TESTWH\n\
             [TESTPROJ]\nInviso=no\nAG=yes\nAA=no\nArcing=yes\nROT=0\nRanged=yes\nInaccurate=no\nImage=TESTBULLET\n\
             [TESTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ),&IniFile::from_str("[SHOOTER]\nPrimaryFireFLH=0,0,128\n")).unwrap();
        let projectile_rule=rules.projectile("TESTPROJ").expect("fixture projectile");
        assert!(projectile_rule.ag && projectile_rule.arcing && projectile_rule.ranged);
        assert!(!projectile_rule.inviso && !projectile_rule.inaccurate);
        assert_eq!(projectile_rule.rot,0);
        let scene=|| {
            let mut sim=rival_arena(&rules,0xF3_0001);
            sim.separate_turn_streams(true);
            sim.input_delay_ticks=0;
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let (width,height)=sim.map_size_diamond().expect("native Size diamond");
            assert_eq!((width,height),(20,20));
            assert!(!crate::map::playfield::size_diamond_contains(width,height,(10,10)),
                "old fixture's launch cell was outside the native Bullet Size");
            for x in SOURCE.0..=TARGET.0 {
                assert!(crate::map::playfield::size_diamond_contains(width,height,
                    (x as i16,SOURCE.1 as i16)),"fixture flight corridor outside native Size");
            }
            let a=sim.spawn_object("SHOOTER","Americans",SOURCE.0,SOURCE.1,0,&rules).unwrap();
            let b=sim.spawn_object("TARGET","Russians",TARGET.0,TARGET.1,0,&rules).unwrap();
            assert_eq!(health(&sim,a),Some(300));
            assert_eq!(health(&sim,b),Some(500));
            let _=sim.reveal(a);let _=sim.reveal(b);
            assert!(sim.rebuild_dynamic_navigation(&rules));
            for id in [a,b] {
                let owner=sim.substrate.entities.get(id).unwrap().owner();
                sim.houses.get_mut(&owner).unwrap().set_player_control_for_test(true);
            }
            let owner=sim.substrate.entities.get(a).unwrap().owner();
            sim.queue_command(CommandEnvelope::new(owner,sim.session.tick()+1,
                Command::Attack{attacker_id:a,target_id:b}));
            (sim,a,b)
        };
        let (ordinary,a,b)=scene();
        let (serial,aa,bb)=scene();
        let (parallel,aaa,bbb)=scene();
        assert_eq!((a,b),(aa,bb));assert_eq!((a,b),(aaa,bbb));
        let mut worlds=[ordinary,serial,parallel];
        let configs=[ComputeConfig::ORDINARY,
            ComputeConfig{mode:ComputeMode::Serial,tile_side:TILE},
            ComputeConfig{mode:ComputeMode::Parallel,tile_side:TILE}];
        let grids=worlds.each_ref().map(|sim|path_grid_snapshot(&sim.map.path_grid));
        let mut projectile=None;
        let mut source_side=None;
        let mut target_side=None;
        let mut impact=None;
        let mut previous=Vec::new();
        eprintln!("spatial_flight_fixture source={SOURCE:?} target={TARGET:?} seam_x={TILE} native_size=(20,20) arcing=true ranged=true");
        for _ in 0..180 {
            let tick=worlds[0].session.tick();
            for (i,sim) in worlds.iter_mut().enumerate() {
                let due=sim.take_due_commands();
                let (result,_)=with_native_flight_trace_for_test(configs[i].mode,||
                    with_regional_world_config_for_test(configs[i],||
                        sim.advance_tick(&due,Some(&rules),grids[i].as_deref(),None,67)));
                assert!(result.frame_committed);
            }
            let flight=|sim:&Simulation|sim.projectiles.iter().map(|(&id,p)|
                (id,p.source_id(),p.target(),p.position())).collect::<Vec<_>>();
            let left=flight(&worlds[0]);
            if tick<20 || tick%20==0 || left!=previous {
                let entities=&worlds[0].substrate.entities;
                eprintln!("spatial_flight_frame tick={tick} source_cell={:?} target_cell={:?} source_target={:?} source_mission={:?} target_hp={:?} bullets={left:?}",
                    entities.get(a).map(|e|(e.position.rx(),e.position.ry())),
                    entities.get(b).map(|e|(e.position.rx(),e.position.ry())),
                    entities.attack_target_of(a),entities.mission(a),health(&worlds[0],b));
            }
            for &(id,_,_,_) in &previous {
                if !left.iter().any(|p|p.0==id) {
                    eprintln!("spatial_flight_retired tick={tick} bullet={id} target_hp={:?}",health(&worlds[0],b));
                }
            }
            previous=left.clone();
            for peer in &worlds[1..] {
                assert_eq!(worlds[0].state_hash(),peer.state_hash(),"flight parity at {tick}");
                assert_eq!(left,flight(peer),"exact live bullet trajectory at {tick}");
                assert_eq!(crate::util::save_codec::serialize(&peer.projectiles).unwrap(),
                    crate::util::save_codec::serialize(&worlds[0].projectiles).unwrap());
                assert_eq!(crate::util::save_codec::serialize(&peer.substrate.occupancy).unwrap(),
                    crate::util::save_codec::serialize(&worlds[0].substrate.occupancy).unwrap());
                assert_eq!(crate::util::save_codec::serialize(&peer.substrate.raw_cell_occupation).unwrap(),
                    crate::util::save_codec::serialize(&worlds[0].substrate.raw_cell_occupation).unwrap());
                assert!(peer.substrate.occupancy.regional_summary().is_some());
                assert!(peer.substrate.raw_cell_occupation.regional_summary().is_some());
                assert!(peer.substrate.hidden_occupation.regional_summary().is_some());
                assert!(peer.substrate.air_slots.regional_summary().is_some());
                assert_eq!(crate::util::save_codec::serialize(&peer.substrate.hidden_occupation).unwrap(),
                    crate::util::save_codec::serialize(&worlds[0].substrate.hidden_occupation).unwrap());
                assert_eq!(crate::util::save_codec::serialize(&peer.substrate.air_slots).unwrap(),
                    crate::util::save_codec::serialize(&worlds[0].substrate.air_slots).unwrap());
                let cells=&peer.substrate.occupancy;
                assert!(cells.regional_cell((0,1),TARGET,0).is_none());
                assert!(cells.regional_cell((0,1),TARGET,3).unwrap().iter().any(|o|o.entity_id==b));
                for &(id,_,_,pos) in &left {
                    let side=i32::from(TILE)*256;
                    assert_eq!(peer.projectiles.regional_owner(id),Some((pos.x.div_euclid(side),pos.y.div_euclid(side))));
                    let deps=peer.regional_dependency_snapshot(TILE);
                    assert!(deps.projectile_links>=2);
                    assert!(deps.edges.contains(&((0,1),(1,1))));
                }
                assert_eq!(health(&worlds[0],b),health(peer,b));
                assert_eq!(peer.substrate.entities.regional_owner(a),Some((SOURCE.0/TILE,SOURCE.1/TILE)));
                assert_eq!(peer.substrate.entities.regional_owner(b),Some((TARGET.0/TILE,TARGET.1/TILE)));
            }
            for &(id,source,target,position) in &left {
                if source!=a || target!=ProjectileTarget::Entity(b) {continue;}
                if let Some(old)=projectile {assert_eq!(id,old,"more than one test shot");}
                projectile=Some(id);
                if position.x<i32::from(TILE)*256 {source_side=Some(tick);}
                else {target_side=Some(tick);}
            }
            if health(&worlds[0],b).is_some_and(|hp|hp<500) {
                let id=projectile.expect("NOT_COVERED: native persistent projectile not observed");
                assert!(source_side.is_some() && target_side.is_some(),
                    "NOT_COVERED: same live projectile not observed on both sides");
                assert!(!left.iter().any(|p|p.0==id),"impact did not retire the observed projectile");
                assert_eq!(health(&worlds[0],b),Some(490));
                for peer in &worlds[1..] {
                    let report=peer.substrate.entities.regional_receiver_evidence();
                    assert_eq!(report.cross_owner_hp_losses,1);
                    assert_eq!(report.cross_owner_projectile_hp_losses,1);
                    assert_eq!(report.last_cross_owner_projectile_hp_loss,Some(id));
                    assert!(report.cross_owner_commits>=1);
                    assert!(peer.projectiles.regional_owner(id).is_none());
                    let stats=peer.projectiles.regional_summary().unwrap().2;
                    assert!(stats.transfers>0 && stats.pure_writes>0);
                    eprintln!("spatial_world_live_bullet id={id} physical={stats:?} same_bullet_crossed=true native_hp_receiver=true");
                }
                impact=Some(tick);
                break;
            }
        }
        assert!(impact.is_some(),
            "NOT_COVERED: no actual native projectile damage; observed_bullet={projectile:?} source_side={source_side:?} target_side={target_side:?} last_live={previous:?} target_hp={:?}",
            health(&worlds[0],b));
        assert!(source_side.unwrap()<target_side.unwrap());
        assert!(target_side.unwrap()<impact.unwrap());
        eprintln!("spatial_world_projectile id={projectile:?} source_side={source_side:?} target_side={target_side:?} impact={impact:?} hp=490 actual_cross_owner_hp_receiver=true all_frame_hashes_equal=true");
    }

    #[test]
    fn spatial_closed_track_live_commanded_vehicles_match_committed_frames() {
        use super::super::spatial_compute::{ComputeConfig,ComputeMode,with_regional_world_config_for_test};
        const TILE:u16=16;
        const SOURCES:[(u16,u16);2]=[(14,16),(18,19)];
        const TARGETS:[(u16,u16);2]=[(18,16),(14,19)];
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[General]\n[Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [Clear]\nFoot=100%\nTrack=100%\nWheel=100%\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=8\nROT=10\n\
             SpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n"
        )).unwrap();
        let scene=||{
            let mut sim=rival_arena(&rules,0xF4D_0001);
            sim.separate_turn_streams(true);
            sim.input_delay_ticks=0;
            sim.session.game_options_mut_for_test().short_game=false;
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let (width,height)=sim.map_size_diamond().expect("native Size diamond");
            for (from,to) in SOURCES.into_iter().zip(TARGETS) {
                for x in from.0.min(to.0)..=from.0.max(to.0){
                    assert!(crate::map::playfield::size_diamond_contains(width,height,(x as i16,from.1 as i16)));
                }
            }
            let ids=[0,1].map(|i|{
                let (x,y)=SOURCES[i];
                sim.spawn_object("MTNK",if i==0{"Americans"}else{"Russians"},x,y,0,&rules).unwrap()
            });
            for &id in &ids {
                let _=sim.reveal(id);
                let owner=sim.substrate.entities.get(id).unwrap().owner();
                sim.houses.get_mut(&owner).unwrap().set_player_control_for_test(true);
            }
            assert!(sim.rebuild_dynamic_navigation(&rules));
            for (i,id) in ids.into_iter().enumerate() {
                let owner=sim.substrate.entities.get(id).unwrap().owner();
                sim.queue_command(CommandEnvelope::new(owner,sim.session.tick()+1,
                    Command::Move{entity_id:id,target_rx:TARGETS[i].0,target_ry:TARGETS[i].1}));
            }
            (sim,ids)
        };
        let (a,ids)=scene();let (b,bi)=scene();let (c,ci)=scene();
        assert_eq!(ids,bi);assert_eq!(ids,ci);
        let mut worlds=[a,b,c];
        let configs=[ComputeConfig::ORDINARY,ComputeConfig{mode:ComputeMode::Serial,tile_side:TILE},
            ComputeConfig{mode:ComputeMode::Parallel,tile_side:TILE}];
        let grids=worlds.each_ref().map(|sim|path_grid_snapshot(&sim.map.path_grid));
        let mut crossed=[false;2];
        let mut frames=0;
        for _ in 0..240 {
            for (i,sim) in worlds.iter_mut().enumerate() {
                let due=sim.take_due_commands();
                let (result,_evidence)=with_regional_world_config_for_test(configs[i],||
                    sim.advance_tick(&due,Some(&rules),grids[i].as_deref(),None,67));
                assert!(result.frame_committed);
            }
            frames+=1;
            let dense=&worlds[0];
            let positions=ids.map(|id|{
                let pos=&dense.substrate.entities.get(id).expect("same native vehicle").position;
                (pos.rx(),pos.ry())
            });
            for peer in &worlds[1..] {
                assert_eq!(dense.session.tick(),peer.session.tick());
                assert_eq!(dense.state_hash(),peer.state_hash(),"vehicle parity frame {frames}");
                assert_eq!(crate::util::save_codec::serialize(&dense.substrate.entities).unwrap(),
                    crate::util::save_codec::serialize(&peer.substrate.entities).unwrap());
                assert_eq!(crate::util::save_codec::serialize(&dense.substrate.occupancy).unwrap(),
                    crate::util::save_codec::serialize(&peer.substrate.occupancy).unwrap());
                assert_eq!(crate::util::save_codec::serialize(&dense.substrate.raw_cell_occupation).unwrap(),
                    crate::util::save_codec::serialize(&peer.substrate.raw_cell_occupation).unwrap());
                for (i,id) in ids.into_iter().enumerate(){
                    let pos=positions[i];
                    assert_eq!(peer.substrate.entities.regional_owner(id),Some((pos.0/TILE,pos.1/TILE)));
                }
            }
            for i in 0..2 {crossed[i]|=positions[i].0/TILE!=SOURCES[i].0/TILE;}
            if frames%20==0 {
                eprintln!("spatial_closed_track_live frame={frames} ids={ids:?} positions={positions:?} crossed={crossed:?}");
            }
            if crossed==[true,true] && worlds[1..].iter().all(|sim|
                sim.substrate.entities.regional_closed_track_evidence().batches>0) {
                break;
            }
        }
        assert_eq!(crossed,[true,true],"NOT_COVERED: both native Move orders must cross the physical seam");
        let serial=worlds[1].substrate.entities.regional_closed_track_evidence();
        let parallel=worlds[2].substrate.entities.regional_closed_track_evidence();
        assert!(serial.batches>0 && parallel.batches>0,
            "NOT_COVERED: actual commanded vehicle play must enter the new closed track corridor");
        assert_eq!((serial.batches,serial.tracks,serial.starts,serial.raw_marks,serial.raw_clears,
            serial.crossings,serial.seam_crossings,serial.actor_writes,serial.raw_writes,serial.cell_writes),
            (parallel.batches,parallel.tracks,parallel.starts,parallel.raw_marks,parallel.raw_clears,
            parallel.crossings,parallel.seam_crossings,parallel.actor_writes,parallel.raw_writes,parallel.cell_writes));
        eprintln!("spatial_closed_track_live_verified frames={frames} both_native_move_crossed=true all_committed_hashes_equal=true actual_closed_phase=true serial={serial:?} parallel={parallel:?}");
    }

    #[test]
    fn spatial_serial_partition_native_shared_stream_same_frame_death() {
        compare("Americans", "Russians", false);
        compare("Russians", "Americans", false);
    }

    #[test]
    fn spatial_serial_partition_native_deferred_phase_same_frame_death() {
        compare("Americans", "Russians", true);
        compare("Russians", "Americans", true);
    }
}
