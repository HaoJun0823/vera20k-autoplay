//! Regression tests for the JSON Lines control module.
//!
//! The session under test runs on an empty simulation: the protocol and the
//! order gate are what these cover, and neither needs retail files.

use std::io::Cursor;

use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;

use super::command::{Order, Request};
use super::observe::Event;
use super::protocol::{self, Outcome};
use super::session::Session;

/// A session over an empty match with one local house.
fn session() -> Session {
    let mut sim = Simulation::new();
    let house = sim.interner_mut_for_test().intern("Player");
    Session::from_runtime(SimRuntime::from_simulation(sim), house, None)
}

/// The events the protocol writes for `input`, read back as JSON objects.
fn events(input: &str) -> (Vec<serde_json::Value>, Outcome) {
    let mut session = session();
    let mut output: Vec<u8> = Vec::new();
    let outcome = protocol::run(&mut session, Cursor::new(input.as_bytes()), &mut output)
        .expect("the protocol loop runs");
    let text = String::from_utf8(output).expect("the protocol writes UTF-8");
    let events = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("every line is a JSON object"))
        .collect();
    (events, outcome)
}

#[test]
fn every_request_line_answers_one_event() {
    let (events, outcome) = events("{\"cmd\":\"state\"}\n{\"cmd\":\"quit\"}\n");
    assert_eq!(events.len(), 2, "one event per request line");
    assert_eq!(events[0]["event"], "state");
    assert_eq!(events[1]["event"], "finished");
    assert_eq!(events[1]["reason"], "quit");
    assert_eq!(outcome, Outcome::Finished);
}

#[test]
fn request_limit_counts_the_newline() {
    let quit = r#"{"cmd":"quit"}"#;
    let padding = " ".repeat(protocol::MAX_LINE_BYTES - quit.len() - 1);
    let (accepted, outcome) = events(&format!("{quit}{padding}\n"));
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(accepted[0]["reason"], "quit");

    let (refused, outcome) = events(&format!("{quit}{padding} \n{quit}\n"));
    assert!(matches!(outcome, Outcome::Failed(_)));
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0]["fatal"], true);
}

#[test]
fn a_blank_line_is_not_a_request() {
    let (events, _) = events("\n   \n{\"cmd\":\"quit\"}\n");
    assert_eq!(events.len(), 1, "blank lines carry no request");
    assert_eq!(events[0]["event"], "finished");
}

#[test]
fn a_malformed_line_answers_an_error_and_the_match_goes_on() {
    let (events, outcome) = events("{\"cmd\":\"nope\"\n{\"cmd\":\"quit\"}\n");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "error");
    assert_eq!(events[0]["fatal"], false, "a bad request is not fatal");
    assert_eq!(events[1]["event"], "finished");
    assert_eq!(outcome, Outcome::Finished);
}

#[test]
fn the_end_of_the_input_finishes_the_match() {
    let (events, outcome) = events("");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "finished");
    assert_eq!(events[0]["reason"], "eof");
    assert_eq!(outcome, Outcome::Finished);
}

#[test]
fn a_quit_ends_the_loop_before_the_next_request() {
    let (events, _) = events("{\"cmd\":\"quit\"}\n{\"cmd\":\"state\"}\n");
    assert_eq!(events.len(), 1, "the loop stops at the finished match");
    assert_eq!(events[0]["event"], "finished");
}

#[test]
fn an_order_for_an_unknown_object_is_refused() {
    let mut session = session();
    let event = session.handle(Request::Order {
        order: Order::Move {
            unit: 4242,
            x: 0,
            y: 0,
        },
    });
    match event {
        Event::Error { message, fatal } => {
            assert!(!fatal);
            assert!(
                message.contains("4242"),
                "the refusal names the object: {message}"
            );
        }
        other => panic!("a move for an absent unit must not be queued: {other:?}"),
    }
}

#[test]
fn a_rally_order_needs_a_producer() {
    let mut session = session();
    let event = session.handle(Request::Order {
        order: Order::Rally {
            x: 0,
            y: 0,
            producers: Vec::new(),
        },
    });
    match event {
        Event::Error { message, .. } => {
            assert!(
                message.contains("producer"),
                "the refusal explains why: {message}"
            );
        }
        other => panic!("a rally order without a producer must not be queued: {other:?}"),
    }
}

#[test]
fn a_step_beyond_the_limit_is_refused() {
    let mut session = session();
    let event = session.handle(Request::Tick { ticks: 0 });
    match event {
        Event::Error { message, .. } => {
            assert!(
                message.contains("ticks"),
                "the refusal explains why: {message}"
            );
        }
        other => panic!("a step of no ticks must not be taken: {other:?}"),
    }
}

#[test]
fn place_mobile_rejects_building_and_defense_categories() {
    use crate::sim::production::ProductionCategory;

    let mut session = session();
    for category in [ProductionCategory::Building, ProductionCategory::Defense] {
        let event = session.handle(Request::Order {
            order: Order::PlaceMobile { category },
        });
        match event {
            Event::Error { message, fatal } => {
                assert!(!fatal);
                assert!(
                    message.contains("place_mobile"),
                    "the refusal explains place_mobile category limits: {message}"
                );
            }
            other => panic!("place_mobile must reject {category:?}: {other:?}"),
        }
    }
}

#[test]
fn attack_rejects_limbo_and_shrouded_targets() {
    use crate::sim::game_entity::GameEntity;

    let mut sim = Simulation::new();
    let player = sim.interner_mut_for_test().intern("Player");
    let enemy = sim.interner_mut_for_test().intern("Enemy");
    let tank_type = sim.interner_mut_for_test().intern("MTNK");

    let mut actor = GameEntity::test_default(1, "MTNK", "Player", 4, 4);
    actor.set_owner_for_test(player);
    actor.set_type_ref_for_test(tank_type);
    sim.entities_mut_for_test().insert(actor);
    let actor_status = sim.entities_mut_for_test().status_mut_for_test(1).unwrap();
    actor_status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    actor_status
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);

    let mut limbo_target = GameEntity::test_default(2, "MTNK", "Enemy", 5, 5);
    limbo_target.set_owner_for_test(enemy);
    limbo_target.set_type_ref_for_test(tank_type);
    sim.entities_mut_for_test().insert(limbo_target);
    sim.entities_mut_for_test()
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);

    let mut shrouded_target = GameEntity::test_default(3, "MTNK", "Enemy", 6, 6);
    shrouded_target.set_owner_for_test(enemy);
    shrouded_target.set_type_ref_for_test(tank_type);
    sim.entities_mut_for_test().insert(shrouded_target);
    sim.entities_mut_for_test()
        .status_mut_for_test(3)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);

    let mut session = Session::from_runtime(SimRuntime::from_simulation(sim), player, None);
    for target in [2, 3] {
        let event = session.handle(Request::Order {
            order: Order::Attack { unit: 1, target },
        });
        match event {
            Event::Error { message, fatal } => {
                assert!(!fatal);
                assert!(
                    message.contains(&target.to_string()),
                    "refusal names non-visible/limbo target {target}: {message}"
                );
            }
            other => panic!("attack must refuse target {target}: {other:?}"),
        }
    }
}

/// The CLI reports the hash its observation computes; a session leaves the
/// launch's per-frame hash off, which only replay logs and sync checks read.
#[test]
fn a_session_does_not_hash_every_frame() {
    let mut sim = Simulation::new();
    let house = sim.interner_mut_for_test().intern("Player");
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    assert!(sim.next_frame_hashes_state(), "a launch hashes every frame");
    let session = Session::from_runtime(SimRuntime::from_simulation(sim), house, None);
    assert!(!session.sim().next_frame_hashes_state());
}

/// A retail spectated skirmish reports the same observations, state hash
/// included, as one that also hashes every frame, and its frames still do
/// not hash after the match has run.
#[test]
fn skipping_frame_hashes_leaves_the_observations_unchanged() {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let Some((retail_dir, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let start = || {
        Session::start(super::session::SessionOptions {
            retail_dir: retail_dir.clone(),
            map: "XMP03T4.MAP".into(),
            seed: 0x5eed,
            opponents: vec![
                (LaunchCountry::Russia, AiDifficulty::Hard),
                (LaunchCountry::America, AiDifficulty::Hard),
            ],
            max_ticks: None,
            spectate: true,
            bots: Vec::new(),
        })
        .expect("the retail skirmish starts")
        .0
    };
    let mut quiet = start();
    let mut hashing = start();
    hashing
        .sim_mut_for_test()
        .hash_state_every(std::num::NonZeroU64::MIN);
    for _ in 0..3 {
        let request = || Request::Tick { ticks: 100 };
        let (left, right) = (quiet.handle(request()), hashing.handle(request()));
        assert!(matches!(left, Event::State { .. }), "{left:?}");
        assert_eq!(
            serde_json::to_value(&left).unwrap(),
            serde_json::to_value(&right).unwrap()
        );
    }
    assert!(hashing.sim().next_frame_hashes_state());
    assert!(!quiet.sim().next_frame_hashes_state());
}

#[test]
fn spatial_order_ids_preserve_full_width_and_legacy_numbers() {
    for value in ["18446744073709551615", "\"18446744073709551615\""] {
        let request = serde_json::from_str::<Request>(&format!(
            r#"{{"cmd":"order","order":{{"action":"deploy","unit":{value}}}}}"#
        )).unwrap();
        assert!(matches!(request, Request::Order { order: Order::Deploy { unit: u64::MAX } }));
    }
    for value in ["\"18446744073709551616\"", "\"01\"", "\"-1\""] {
        assert!(serde_json::from_str::<Request>(&format!(
            r#"{{"cmd":"order","order":{{"action":"deploy","unit":{value}}}}}"#
        )).is_err());
    }
}

#[test]
fn spatial_view_rect_checks_bounds_without_wraparound() {
    use super::view::ViewRect;
    assert!(ViewRect { x: 448, y: 448, width: 64, height: 64 }.valid(512, 512));
    assert!(!ViewRect { x: 449, y: 448, width: 64, height: 64 }.valid(512, 512));
    assert!(!ViewRect { x: 0, y: 0, width: 65, height: 64 }.valid(512, 512));
    assert!(!ViewRect { x: 65535, y: 0, width: 1, height: 1 }.valid(65535, 512));
    assert!(!ViewRect { x: 0, y: 0, width: 0, height: 1 }.valid(512, 512));
}

#[test]
fn spatial_view_rect_rejection_distinguishes_bounds_from_area_limit() {
    use super::view::ViewRect;
    // The 2026-12-25 first-view rect was legal on the 490x490 Arctic map but
    // was sent to a 160x160 match.map host. Its 64x64 area is exactly the limit.
    let mismatch = ViewRect { x: 264, y: 131, width: 64, height: 64 };
    assert!(mismatch.valid(490, 490));
    let message = mismatch.rejection(160, 160).expect("outside the 160x160 map");
    assert!(message.contains("outside native map 160x160"), "{message}");
    assert!(!message.contains("maximum 4096 cells"), "{message}");
    let too_large = ViewRect { x: 0, y: 0, width: 65, height: 64 };
    assert!(too_large.rejection(512, 512).unwrap().contains("maximum 4096 cells"));
    assert!(ViewRect { x: 0, y: 0, width: 0, height: 1 }
        .rejection(512, 512).unwrap().contains("zero width or height"));
}

#[test]
fn spatial_view_without_terrain_fails_without_advancing() {
    let mut session = session();
    let tick = session.sim().session().tick();
    let result = session.handle(Request::View { rect: super::view::ViewRect {
        x: 0, y: 0, width: 1, height: 1,
    }});
    assert!(matches!(result, Event::Error { fatal: false, .. }));
    assert_eq!(session.sim().session().tick(), tick);
}

#[test]
fn traced_deploy_for_unknown_actor_is_not_admitted() {
    let (events, _) = events(
        "{\"cmd\":\"traced_deploy\",\"unit\":\"18446744073709551615\"}\n{\"cmd\":\"quit\"}\n"
    );
    assert_eq!(events[0]["event"], "error");
    assert_eq!(events[0]["fatal"], false);
    assert!(events[0].get("native_ticket").is_none());
}

/// Requires real retail assets; an ordinary and traced order must execute the
/// same native simulation, not merely produce matching diagnostics.
#[test]
#[ignore = "requires retail assets and a deployable starting MCV"]
fn traced_native_deploy_preserves_frame_hash_and_links_real_conversion() {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
    let (retail_dir, _) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("retail assets are required for this explicit native probe");
    // Default reproduces the original failed fixture. Overrides permit the
    // previously successful real host map and its actual admission tick.
    let map = std::env::var("VERA20K_F1D_TEST_MAP").unwrap_or_else(|_| "XMP03T4.MAP".into());
    let warmup: u32 = std::env::var("VERA20K_F1D_TEST_WARMUP_TICKS")
        .unwrap_or_else(|_| "0".into()).parse().expect("valid warmup tick count");
    assert!(warmup <= 4096, "bounded native test warmup");
    eprintln!("f1d_fixture map={map:?} seed=24301 warmup={warmup} opponents=1 difficulty=Hard");
    let start = || Session::start(super::session::SessionOptions {
        retail_dir: retail_dir.clone(), map: map.clone(), seed: 24301,
        opponents: vec![(LaunchCountry::Russia, AiDifficulty::Hard)],
        max_ticks: None, spectate: false, bots: Vec::new(),
    }).expect("retail skirmish starts").0;
    let mut plain = start();
    let mut traced = start();
    for _ in 0..warmup {
        let (Event::State { observation: a }, Event::State { observation: b }) =
            (plain.handle(Request::Tick { ticks: 1 }), traced.handle(Request::Tick { ticks: 1 }))
        else { panic!("match ended during fixture warmup"); };
        assert_eq!(a.tick, b.tick);
        assert_eq!(a.state_hash, b.state_hash, "warmup hash diverged at {}", a.tick);
    }
    let Event::State { observation } = plain.handle(Request::State) else {
        panic!("initial state absent");
    };
    let actor = observation.units.iter().find(|u|
        matches!(u.type_name.as_str(), "AMCV" | "SMCV" | "PCV"))
        .expect("starting owned MCV").id;
    let Event::State { observation: initial_traced } = traced.handle(Request::State) else {
        panic!("initial traced state absent");
    };
    assert_eq!(observation.tick, initial_traced.tick);
    assert_eq!(observation.state_hash, initial_traced.state_hash);
    let owned_summary = |ob: &super::observe::Observation| {
        ob.units.iter().filter(|u| u.id == actor ||
            u.category == crate::map::entities::EntityCategory::Structure)
            .map(|u| (u.id, u.type_name.clone(), u.x, u.y, u.health))
            .collect::<Vec<_>>()
    };
    eprintln!("f1d_before tick={} actor={actor} owned_mcv_and_structures={:?} mission={:?}",
        observation.tick, owned_summary(&observation), traced.sim().entities().mission(actor));
    let admission = plain.handle(Request::Order { order: Order::Deploy { unit: actor } });
    assert!(matches!(admission, Event::Queued { .. }), "{admission:?}");
    let admission = traced.handle(Request::TracedDeploy { unit: actor });
    assert!(matches!(admission, Event::TracedQueued { .. }), "{admission:?}");
    eprintln!("f1d_admission {admission:?}");
    let mut saw_conversion = false;
    let mut last_transition = None;
    let mut transition_logs = 0;
    let mut compared = 0;
    for step in 1..=600 {
        let a = plain.handle(Request::Tick { ticks: 1 });
        let b = traced.handle(Request::Tick { ticks: 1 });
        let (Event::State { observation: a }, Event::State { observation: b }) = (a, b) else {
            panic!("match ended before probe completed");
        };
        assert_eq!(a.tick, b.tick);
        assert_eq!(a.state_hash, b.state_hash, "trace changed native state at tick {}", a.tick);
        compared += 1;
        let mission = traced.sim().entities().mission(actor);
        let pending = traced.trace_pending_for_test(1);
        let objects = owned_summary(&b);
        let transition = (mission.map(|m| (
            m.current().raw(), m.queued().raw(), m.handler_state(),
            m.current_deploy_trace_ticket(), m.pending_deploy_trace_ticket()
        )), pending, b.units.iter().any(|u| u.id == actor),
            b.units.iter().filter(|u| u.category == crate::map::entities::EntityCategory::Structure)
                .map(|u| u.id).collect::<Vec<_>>());
        let changed = last_transition.as_ref() != Some(&transition);
        let checkpoint = matches!(step, 1 | 2 | 3 | 4 | 8 | 16 | 32 | 64 | 128 | 256 | 512 | 600);
        if checkpoint || (changed && transition_logs < 64) {
            eprintln!("f1d_checkpoint step={step} tick={} pending={pending:?} mission={mission:?} owned_mcv_and_structures={objects:?} results={:?} hash={}",
                b.tick, b.trace_results, b.state_hash);
            if changed { transition_logs += 1; }
        }
        last_transition = Some(transition);
        assert!(a.trace_results.is_empty(), "ordinary Deploy must not emit traced results");
        assert!(b.trace_results.len() <= 1, "a single ticket must not commit twice");
        if !saw_conversion {
            if let Some(result) = b.trace_results.iter().find(|r| r.native_ticket == "n1") {
                assert_eq!(result.actor_id, actor.to_string());
                assert_ne!(result.result_actor_id, result.actor_id);
                assert_eq!(result.commit_tick, b.tick.to_string());
                assert!(!b.units.iter().any(|u| u.id == actor));
                assert!(b.units.iter().any(|u| u.id.to_string() == result.result_actor_id
                    && u.category == crate::map::entities::EntityCategory::Structure));
                assert!(pending.is_none(), "committed ticket must leave pending correlation");
                eprintln!("f1d_conversion_covered tick={} result={result:?}", b.tick);
                saw_conversion = true;
            }
        }
        if saw_conversion {
            assert_eq!(b.trace_results.len(), 1, "committed result must remain in bounded history");
            assert!(pending.is_none());
        }
        // Keep comparing all 600 frames, including those after conversion.
    }
    eprintln!("f1d_summary hash_equal_frames={compared} traced_conversion={saw_conversion}");
    assert_eq!(compared, 600);
    assert!(saw_conversion, "NOT_COVERED: no directly witnessed traced Unload/pending conversion; see f1d_* checkpoints and native events");
}

/// A real stock-house production slice, without a local GUI simulation.
#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_sidebar_powerplant_production_reaches_ready() {
    let _ = native_powerplant_ready_fixture();
}

fn native_powerplant_ready_fixture() -> (Session, super::observe::Observation) {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    let (retail_dir, _) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("retail assets required for explicit production probe");
    let map = std::env::var("VERA20K_F1D_TEST_MAP").unwrap_or_else(|_| "XMP03T4.MAP".into());
    let mut session = Session::start(super::session::SessionOptions {
        retail_dir, map, seed: 24301,
        opponents: vec![(LaunchCountry::Russia, AiDifficulty::Hard)],
        max_ticks: None, spectate: false, bots: Vec::new(),
    }).expect("retail skirmish starts").0;
    let state = |session: &mut Session, request| {
        let Event::State { observation } = session.handle(request) else {
            panic!("expected committed running native state");
        };
        observation
    };
    let start = state(&mut session, Request::State);
    let actor = start.units.iter().find(|u| u.type_name == "AMCV")
        .expect("Allied starting MCV").id;
    let admission = session.handle(Request::Order { order: Order::Deploy { unit: actor } });
    assert!(matches!(admission, Event::Queued { .. }), "{admission:?}");
    let mut deployed = false;
    for _ in 0..120 {
        let ob = state(&mut session, Request::Tick { ticks: 1 });
        if !ob.units.iter().any(|u| u.id == actor)
            && ob.units.iter().any(|u| u.type_name == "GACNST")
        { deployed = true; break; }
    }
    assert!(deployed, "NOT_COVERED: initial MCV did not deploy");
    let Event::BuildOptions { options } = session.handle(Request::BuildOptions) else {
        panic!("expected authoritative build options");
    };
    let power = options.iter().find(|o| o.type_name == "GAPOWR"
        && o.category == ProductionCategory::Building).expect("server offers Allied power plant");
    let before = state(&mut session, Request::State);
    eprintln!("f1e_before tick={} credits={} cost={}", before.tick, before.house.credits, power.cost);
    let receipt = session.handle(Request::Order { order: Order::Build { type_name: "GAPOWR".into() } });
    assert!(matches!(receipt, Event::Queued { .. }), "{receipt:?}");
    let mut progressed = false;
    for _ in 0..2400 {
        let ob = state(&mut session, Request::Tick { ticks: 1 });
        if let Some(factory) = ob.factories.iter().find(|f|
            f.category == ProductionCategory::Building && f.type_name == "GAPOWR")
        {
            if factory.progress > 0 && factory.progress < 54 { progressed = true; }
            if factory.state == BuildQueueState::Done {
                assert!(progressed, "NOT_COVERED: no intermediate factory progress");
                assert!(ob.house.spent_credits > before.house.spent_credits);
                assert!(!ob.units.iter().any(|u| u.type_name == "GAPOWR"),
                    "ready held product must not appear as placed actor");
                eprintln!("f1e_native_ready tick={} progress={} credits={} spent={}",
                    ob.tick, factory.progress, ob.house.credits, ob.house.spent_credits);
                return (session, ob);
            }
        }
    }
    panic!("NOT_COVERED: native power plant did not reach ready within 2400 ticks");
}

/// Native placement positive coverage. No desktop input or client-side
/// placement prediction is manufactured by this test.
#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_ready_powerplant_query_and_place_same_product() {
    native_ready_powerplant_query_and_place(false);
}

#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_guarded_powerplant_query_and_place_same_product() {
    native_ready_powerplant_query_and_place(true);
}

fn native_ready_powerplant_query_and_place(guarded: bool) {
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    use super::view::ViewRect;
    let (mut session, ready) = native_powerplant_ready_fixture();
    let held = ready.factories.iter()
        .find(|f| f.category == ProductionCategory::Building && f.type_name == "GAPOWR"
            && f.state == BuildQueueState::Done)
        .and_then(|f| f.ready_product_id.as_deref())
        .expect("actual ready held product identity").parse::<u64>().unwrap();
    let yard = ready.units.iter().find(|u| u.type_name == "GACNST").expect("placed yard");
    assert!(!ready.units.iter().any(|u| u.id == held));
    let mut site = None;
    let mut queries = 0;
    // Read-only native queries, bounded 25 x 25 around the actual yard.
    'search: for radius in 1i32..=12 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius { continue; }
                let (x, y) = (i32::from(yard.x)+dx, i32::from(yard.y)+dy);
                if x < 0 || y < 0 || x >= i32::from(ready.map_width)
                    || y >= i32::from(ready.map_height) || (x, y) == (0, 0) { continue; }
                let (x, y) = (x as u16, y as u16);
                queries += 1;
                if matches!(session.handle(Request::Placement { type_name: "GAPOWR".into(), x, y }),
                    Event::Placement { valid: true, in_build_area: true, foundation_visible: true, .. })
                {
                    site = Some((x,y)); break 'search;
                }
            }
        }
    }
    let (x,y) = site.expect("NOT_COVERED: no valid native placement origin near yard");
    assert!(matches!(session.handle(Request::Placement {
        type_name: "GAPOWR".into(), x: u16::MAX, y: u16::MAX,
    }), Event::Error { fatal: false, .. }));
    let held_text = held.to_string();
    let Event::State { observation: queried } = session.handle(Request::State) else {
        panic!("query must leave match running");
    };
    assert_eq!(queried.tick, ready.tick);
    assert_eq!(queried.state_hash, ready.state_hash, "placement query changed native state");
    assert_eq!(queried.house.credits, ready.house.credits);
    assert_eq!(queried.factories.iter().find(|f| f.category == ProductionCategory::Building)
        .and_then(|f| f.ready_product_id.as_deref()), Some(held_text.as_str()));
    let rect = ViewRect { x, y, width: 1, height: 1 };
    let Event::View { view } = session.handle(Request::View { rect }) else {
        panic!("native view query failed");
    };
    assert!(view.factories.iter().any(|f| f.ready_product_id.as_deref() == Some(held_text.as_str())));
    assert!(!view.actors.iter().any(|a| a.id == held_text), "held product leaked into map actors");
    eprintln!("f1e_placement_query tick={} product={held} origin=({x},{y}) queries={queries} hash_unchanged=true", ready.tick);

    if guarded {
        let stale = session.handle(Request::Order { order: Order::PlaceHeld {
            type_name: "GAPOWR".into(), product: held ^ 1, x, y,
        } });
        assert!(matches!(stale, Event::Error { fatal: false, .. }), "{stale:?}");
        let wrong_type = session.handle(Request::Order { order: Order::PlaceHeld {
            type_name: "GACNST".into(), product: held, x, y,
        } });
        assert!(matches!(wrong_type, Event::Error { fatal: false, .. }), "{wrong_type:?}");
        let Event::State { observation: unchanged } = session.handle(Request::State) else {
            panic!("stale guarded admission changed match state");
        };
        assert_eq!(unchanged.state_hash, ready.state_hash);
        assert_eq!(unchanged.tick, ready.tick);
        eprintln!("f1e_guarded_refused_stale_admission product={held}");
    }
    let order = if guarded {
        Order::PlaceHeld { type_name: "GAPOWR".into(), product: held, x, y }
    } else {
        Order::Place { type_name: "GAPOWR".into(), x, y }
    };
    let receipt = session.handle(Request::Order { order });
    assert!(matches!(receipt, Event::Queued { .. }), "{receipt:?}");
    let mut placed = false;
    for _ in 0..240 {
        let Event::State { observation: ob } = session.handle(Request::Tick { ticks: 1 }) else {
            panic!("native match ended during placement");
        };
        if let Some(actor) = ob.units.iter().find(|u| u.id == held) {
            assert_eq!(actor.type_name, "GAPOWR");
            assert_eq!(actor.category, crate::map::entities::EntityCategory::Structure);
            assert_eq!((actor.x, actor.y), (x,y));
            assert!(!ob.factories.iter().any(|f| f.ready_product_id.as_deref() == Some(held_text.as_str())));
            assert_eq!(ob.house.spent_credits, ready.house.spent_credits,
                "placement must not charge the completed product a second time");
            placed = true;
            if ob.house.power_output > ready.house.power_output {
                let Event::View { view } = session.handle(Request::View { rect }) else {
                    panic!("committed placement view missing");
                };
                assert!(view.actors.iter().any(|a| a.id == held_text && a.owned
                    && a.type_name == "GAPOWR" && a.x == x && a.y == y));
                if guarded {
                    let stale = session.handle(Request::Order { order: Order::PlaceHeld {
                        type_name: "GAPOWR".into(), product: held, x, y,
                    } });
                    assert!(matches!(stale, Event::Error { fatal: false, .. }));
                    eprintln!("f1e_guarded_consumed_product_refused product={held}");
                }
                eprintln!("f1e_native_placed tick={} product={held} origin=({x},{y}) credits={} spent={} power_before={} power_after={}",
                    ob.tick, ob.house.credits, ob.house.spent_credits,
                    ready.house.power_output, ob.house.power_output);
                return;
            }
        }
    }
    panic!("NOT_COVERED: placement or power publication missing; placed={placed}");
}

#[test]
fn spatial_held_place_requires_canonical_positive_decimal_product() {
    for bad in [serde_json::json!(1), serde_json::json!("01"), serde_json::json!("0")] {
        let request = serde_json::json!({"cmd":"order","order":{
            "action":"place_held","type_name":"GAPOWR","product":bad,"x":85,"y":28,
        }});
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
    let request = serde_json::json!({"cmd":"order","order":{
        "action":"place_held","type_name":"GAPOWR",
        "product":"9007199254740995","x":85,"y":28,
    }});
    assert!(matches!(serde_json::from_value::<Request>(request).unwrap(),
        Request::Order { order: Order::PlaceHeld { product: 9007199254740995, .. } }));
}

#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_held_foundation_preview_is_read_only() {
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    let (mut session, ready) = native_powerplant_ready_fixture();
    let product = ready.factories.iter().find(|f|
        f.category == ProductionCategory::Building && f.type_name == "GAPOWR"
            && f.state == BuildQueueState::Done)
        .and_then(|f| f.ready_product_id.as_deref()).unwrap().parse::<u64>().unwrap();
    let yard = ready.units.iter().find(|u| u.type_name == "GACNST").unwrap();
    let mut site = None;
    'search: for radius in 1i32..=12 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius { continue; }
                let (x,y) = (i32::from(yard.x)+dx, i32::from(yard.y)+dy);
                if x < 0 || y < 0 || x >= i32::from(ready.map_width)
                    || y >= i32::from(ready.map_height) { continue; }
                let (x,y) = (x as u16,y as u16);
                let response = session.handle(Request::PlacementHeld {
                    type_name: "GAPOWR".into(), product, x, y,
                });
                if let Event::PlacementHeld { tick, product: echoed, x: xx, y: yy,
                    preview: Some(preview), .. } = response
                {
                    assert_eq!((tick, echoed.as_str(), xx, yy),
                        (ready.tick, product.to_string().as_str(), x,y));
                    assert!(!preview.cells.is_empty());
                    assert!(preview.cells.iter().all(|cell| session.sim().fog()
                        .is_cell_visible(session.player_house_for_preview_test(), cell.x, cell.y)));
                    if preview.valid && preview.in_build_area && preview.foundation_visible {
                        site = Some((x,y,preview.cells.len())); break 'search;
                    }
                }
            }
        }
    }
    let (x,y,cells) = site.expect("NOT_COVERED: no visible valid native foundation");
    let hidden = (0..ready.map_height).flat_map(|hy|
        (0..ready.map_width).map(move |hx| (hx,hy)))
        .find(|&(hx,hy)| session.sim().resolved_terrain()
            .and_then(|terrain| terrain.cell(hx,hy)).is_some()
            && !session.sim().fog().is_cell_visible(session.player_house_for_preview_test(),hx,hy))
        .expect("NOT_COVERED: no hidden native origin");
    assert!(matches!(session.handle(Request::PlacementHeld {
        type_name:"GAPOWR".into(), product, x:hidden.0,y:hidden.1,
    }), Event::PlacementHeld { preview:None, .. }));
    eprintln!("f1e_held_preview_hidden origin={hidden:?} withheld=true");
    assert!(matches!(session.handle(Request::PlacementHeld {
        type_name:"GAPOWR".into(), product: product ^ 1, x,y,
    }), Event::Error { fatal:false, .. }));
    assert!(matches!(session.handle(Request::PlacementHeld {
        type_name:"GAPOWR".into(), product, x:u16::MAX,y:u16::MAX,
    }), Event::Error { fatal:false, .. }));
    let Event::State { observation: after } = session.handle(Request::State) else {
        panic!("native preview changed match state");
    };
    assert_eq!(ready.tick, after.tick);
    assert_eq!(ready.state_hash, after.state_hash);
    assert_eq!(ready.house.credits, after.house.credits);
    assert_eq!(ready.house.spent_credits, after.house.spent_credits);
    eprintln!("f1e_held_preview tick={} product={product} origin=({x},{y}) cells={cells} hash_unchanged=true",
        ready.tick);
}


// F1e.5: reuse the proven real-asset Ready power plant; do not create a
// replacement economy, grant credits, reveal map cells or spawn units.
fn f1e_chain_state(session: &mut Session, request: Request) -> super::observe::Observation {
    match session.handle(request) {
        Event::State { observation } => observation,
        event => panic!("NOT_COVERED: native economy chain stopped: {event:?}"),
    }
}

fn f1e_chain_place(
    session: &mut Session, ready: &super::observe::Observation, name: &str,
) -> (super::observe::Observation, u64) {
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    let factory = ready.factories.iter().find(|f|
        f.category == ProductionCategory::Building && f.type_name == name
            && f.state == BuildQueueState::Done).expect("real Ready stock building");
    let product = factory.ready_product_id.as_deref().expect("held identity").parse::<u64>().unwrap();
    assert!(!ready.units.iter().any(|u| u.id == product));
    let anchors: Vec<_> = ready.units.iter()
        .filter(|u| u.category == crate::map::entities::EntityCategory::Structure)
        .map(|u| (u.x,u.y)).collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut origin = None;
    'search: for radius in 1i32..=16 {
        for &(ax,ay) in &anchors {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dy.abs()) != radius { continue; }
                    let (x,y) = (i32::from(ax)+dx,i32::from(ay)+dy);
                    if x < 0 || y < 0 || x >= i32::from(ready.map_width)
                        || y >= i32::from(ready.map_height) || (x,y) == (0,0) { continue; }
                    let (x,y) = (x as u16,y as u16);
                    if !seen.insert((x,y)) { continue; }
                    if matches!(session.handle(Request::Placement { type_name:name.into(),x,y }),
                        Event::Placement { valid:true,in_build_area:true,foundation_visible:true,.. })
                    {
                        origin=Some((x,y)); break 'search;
                    }
                }
            }
        }
    }
    let (x,y) = origin.unwrap_or_else(|| panic!("NOT_COVERED: no legal native site for {name}"));
    let receipt = session.handle(Request::Order { order: Order::PlaceHeld {
        type_name:name.into(),product,x,y,
    }});
    assert!(matches!(receipt,Event::Queued{..}),"{receipt:?}");
    for _ in 0..240 {
        let ob = f1e_chain_state(session,Request::Tick{ticks:1});
        if let Some(u)=ob.units.iter().find(|u|u.id==product) {
            assert_eq!((u.type_name.as_str(),u.x,u.y),(name,x,y));
            assert_eq!(u.category,crate::map::entities::EntityCategory::Structure);
            assert!(!ob.factories.iter().any(|f| f.ready_product_id.as_deref()==Some(product.to_string().as_str())));
            assert_eq!(ob.house.spent_credits,ready.house.spent_credits);
            eprintln!("f1e_chain_placed type={name} id={product} tick={} origin=({x},{y}) credits={} spent={}",
                ob.tick,ob.house.credits,ob.house.spent_credits);
            return (ob,product);
        }
    }
    panic!("NOT_COVERED: native PLACE did not release {name} {product}");
}

fn f1e_chain_build(
    session: &mut Session, name: &str, category: crate::sim::production::ProductionCategory,
) -> (super::observe::Observation, i32) {
    // Wait for the previous building's actual construction / tech-tree gate.
    for _ in 0..=120 {
        let Event::BuildOptions { options } = session.handle(Request::BuildOptions) else {
            panic!("native build options missing");
        };
        if let Some(option) = options.iter().find(|o| o.type_name==name && o.category==category) {
            let cost=option.cost;
            let before=f1e_chain_state(session,Request::State);
            assert!(before.house.credits>=cost,"NOT_COVERED: insufficient native funds for {name}");
            assert!(!before.factories.iter().any(|f|f.category==category),
                "unexpected active stock factory before {name}");
            let receipt=session.handle(Request::Order{order:Order::Build{type_name:name.into()}});
            assert!(matches!(receipt,Event::Queued{..}),"{receipt:?}");
            eprintln!("f1e_chain_build type={name} tick={} cost={cost}",before.tick);
            return (before,cost);
        }
        let _=f1e_chain_state(session,Request::Tick{ticks:1});
    }
    panic!("NOT_COVERED: native build option never became available: {name}");
}

fn f1e_chain_build_structure(
    session: &mut Session, name: &str,
) -> (super::observe::Observation,u64) {
    use crate::sim::production::{BuildQueueState,ProductionCategory};
    let (before,cost)=f1e_chain_build(session,name,ProductionCategory::Building);
    let mut progressed=false;
    for _ in 0..4800 {
        let ob=f1e_chain_state(session,Request::Tick{ticks:1});
        if let Some(f)=ob.factories.iter().find(|f|
            f.category==ProductionCategory::Building && f.type_name==name)
        {
            progressed |= f.progress>0 && f.progress<54;
            if f.state==BuildQueueState::Done {
                assert!(progressed,"NOT_COVERED: no intermediate production of {name}");
                assert_eq!(ob.house.spent_credits-before.house.spent_credits,cost);
                return f1e_chain_place(session,&ob,name);
            }
        }
    }
    panic!("NOT_COVERED: {name} did not reach Ready");
}

#[test]
#[ignore = "requires retail assets and real Allied production/exit"]
fn spatial_native_economy_infantry_automatic_exit_chain() {
    use crate::sim::production::ProductionCategory;
    use crate::map::entities::EntityCategory;
    let (mut session,ready)=native_powerplant_ready_fixture();
    let (power,_)=f1e_chain_place(&mut session,&ready,"GAPOWR");
    let (refinery,refinery_id)=f1e_chain_build_structure(&mut session,"GAREFN");
    assert!(refinery.units.iter().any(|u|u.id==refinery_id));
    let (barracks,barracks_id)=f1e_chain_build_structure(&mut session,"GAPILE");
    assert!(barracks.units.iter().any(|u|u.id==barracks_id));
    let (before,cost)=f1e_chain_build(&mut session,"E1",ProductionCategory::Infantry);
    let old: std::collections::BTreeSet<_>=before.units.iter().map(|u|u.id).collect();
    let mut progressed=false;
    let mut seen_held=None;
    // No explicit PlaceMobile: the original native strip publisher must
    // admit its own raw PLACE and the original native ExitObject must run.
    for _ in 0..4800 {
        let ob=f1e_chain_state(&mut session,Request::Tick{ticks:1});
        if let Some(factory)=ob.factories.iter().find(|f|
            f.category==ProductionCategory::Infantry && f.type_name=="E1")
        {
            progressed |= factory.progress>0 && factory.progress<54;
            let sim=session.sim();
            if let Some(view)=sim.production().factories().view(
                session.player_house_for_preview_test(),ProductionCategory::Infantry)
                && let Some(id)=view.object.and_then(|product|product.entity_id)
            {
                if let Some(previous)=seen_held { assert_eq!(previous,id); }
                seen_held=Some(id);
            }
        }
        if let Some(u)=ob.units.iter().find(|u|
            u.type_name=="E1" && u.category==EntityCategory::Infantry && !old.contains(&u.id))
        {
            assert!(progressed,"NOT_COVERED: no intermediate E1 progress");
            assert_eq!(seen_held,Some(u.id),"native held product identity must survive exit");
            assert!(!ob.factories.iter().any(|f|f.category==ProductionCategory::Infantry && f.type_name=="E1"));
            assert_eq!(ob.house.spent_credits-before.house.spent_credits,cost);
            let id=u.id;
            let rect=super::view::ViewRect{x:u.x,y:u.y,width:1,height:1};
            let Event::View{view}=session.handle(Request::View{rect}) else {
                panic!("native infantry view missing");
            };
            assert!(view.actors.iter().any(|a|a.id==id.to_string() && a.owned && a.type_name=="E1"));
            eprintln!("f1e_chain_mobile_exit type=E1 product={id} tick={} origin=({},{}) auto=true cost={cost} spent_delta={}",
                ob.tick,u.x,u.y,ob.house.spent_credits-before.house.spent_credits);
            // Economy observation is not a proof of an ore delivery. Leave
            // the actual miner/dock/income witness to the dedicated gate.
            eprintln!("f1e_chain_economy power_tick={} refinery_tick={} barracks_tick={} credits={} spent={}",
                power.tick,refinery.tick,barracks.tick,ob.house.credits,ob.house.spent_credits);
            return;
        }
    }
    panic!("NOT_COVERED: native E1 automatic exit missing; held={seen_held:?}");
}
