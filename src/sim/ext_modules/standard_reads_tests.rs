//! Host-seat policy adversarial checks for `StandardPlayer`.

use super::*;
use super::super::orders::SimExtOrders;
use crate::rules::ini_parser::IniFile;
use crate::sim::arena_fixture::clear_ground_ini;
use crate::sim::command::{Command, CommandEnvelope, CommandSender};
use crate::sim::ext_modules::{REF_GLOBAL, REF_KIND_SHIFT, SimExtModulesExt, cell_ref};
use crate::sim::ext_state::ModuleSource;
use crate::sim::vision::FogState;
use crate::skirmish_launch::BotSeatPolicy;
use vera20k_wasm_ext::{
    ActionParams, Area, Clause, ClauseSubject, Op, Order, Query, NAME_STRING, SCOPE_CELLS,
    SCOPE_OBJECTS, SimHost, Status, property_id,
};
use vera20k_wasm_ext::triggers::{
    ACTION_MODULE, ActionDef, ActionTarget, EVENT_COMMANDED, EVENT_ORDER_REFUSED,
    EVENT_ORDER_SUCCEEDED, EVENT_TIMER, EventDef, Repeat,
};

fn rules_ini() -> IniFile {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=4\n{drive}"
    ))
}

fn rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&rules_ini()).expect("test rules")
}

struct Arena {
    sim: Simulation,
    rules: crate::rules::ruleset::RuleSet,
    own: u64,
    hidden_enemy: u64,
    visible_enemy: u64,
}

fn arena(policy: BotSeatPolicy) -> Arena {
    let rules = rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x51A7);
    let own = sim
        .spawn_object("MTNK", "Russians", 4, 4, 0, &rules)
        .expect("own tank");
    let hidden_enemy = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("hidden enemy");
    let visible_enemy = sim
        .spawn_object("MTNK", "Americans", 6, 6, 0, &rules)
        .expect("visible enemy");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let mut fog = FogState::new(32, 32);
    fog.mark_visible_for_owner(russians, 4, 4);
    fog.mark_visible_for_owner(russians, 6, 6);
    *sim.fog_mut_for_test() = fog;
    assert!(
        sim.ext_modules_mut()
            .claims_mut_for_test()
            .seat_bot_with_policy_for_test(0, 0, policy)
    );
    Arena {
        sim,
        rules,
        own,
        hidden_enemy,
        visible_enemy,
    }
}

fn type_of(id: u64) -> i32 {
    let _ = id;
    property_id("Type").expect("Type")
}

fn object_query() -> Query {
    Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: Vec::new(),
        max_scan: 1024,
    }
}

fn visible_query() -> Query {
    let mut query = object_query();
    query.clauses.push(Clause {
        subject: ClauseSubject::Property(property_id("Visible").expect("Visible")),
        op: Op::Eq,
        value: 1,
    });
    query
}

fn relation_visible_query() -> Query {
    let mut query = object_query();
    for (name, op, value) in [
        ("OnMap", Op::Eq, 1),
        ("Visible", Op::Eq, 1),
        ("Relation", Op::Eq, 2),
        ("HealthPercent", Op::Gt, 0),
    ] {
        query.clauses.push(Clause {
            subject: ClauseSubject::Property(property_id(name).expect(name)),
            op,
            value,
        });
    }
    query
}

fn unrevealed_cell_query(cell: i64) -> Query {
    Query {
        scope: SCOPE_CELLS,
        area: Area::Rect {
            cell,
            width: 1,
            height: 1,
        },
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(property_id("Revealed").expect("Revealed")),
            op: Op::Eq,
            value: 0,
        }],
        max_scan: 1024,
    }
}

fn trigger(house: i64, event_kind: i32) -> vera20k_wasm_ext::TriggerDef {
    vera20k_wasm_ext::TriggerDef {
        house,
        repeat: Repeat::Repeating,
        difficulty: 7,
        flags: 0,
        decide_key: -1,
        events: vec![EventDef {
            kind: event_kind,
            op: 0,
            interval: 0,
            id: 0,
            value: 0,
            clauses: Vec::new(),
        }],
        actions: Vec::new(),
    }
}

/// A trigger that queues a module record under `key` when it fires.
fn recording_trigger(house: i64, event_kind: i32, key: i32) -> vera20k_wasm_ext::TriggerDef {
    let mut def = trigger(house, event_kind);
    def.actions.push(ActionDef {
        kind: ACTION_MODULE,
        target: ActionTarget::Subject,
        params: ActionParams {
            id: key,
            ..ActionParams::default()
        },
        text: String::new(),
    });
    def
}

#[test]
fn standard_seat_blocks_hidden_reads_but_open_seat_keeps_them() {
    let mut open = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    let run = |scene: &mut Arena| {
        let own = scene.own;
        let hidden = scene.hidden_enemy;
        let visible = scene.visible_enemy;
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                let page = host.find(&object_query(), 64).expect("find").0;
                let listed = |id: u64| {
                    page.found
                        .iter()
                        .any(|&(_, reference)| reference == id as i64)
                };
                (
                    host.get(own as i64, type_of(own)).expect("own read"),
                    host.get(hidden as i64, type_of(hidden)).expect("hidden read"),
                    host.get(house_ref(0), property_id("Money").expect("Money"))
                        .expect("own house"),
                    host.get(house_ref(1), property_id("Money").expect("Money"))
                        .expect("other house"),
                    host.get(house_ref(0), property_id("BotSeat").expect("BotSeat"))
                        .expect("bot metadata"),
                    host.get(
                        REF_GLOBAL << REF_KIND_SHIFT,
                        property_id("SeatHouse").expect("SeatHouse"),
                    )
                        .expect("seat house"),
                    listed(own),
                    listed(visible),
                    listed(hidden),
                )
            })
    };
    let (open_own, open_hidden, open_own_money, open_other_money, open_bot, open_seat, open_own_found, open_visible_found, open_hidden_found) =
        run(&mut open);
    let (std_own, std_hidden, std_own_money, std_other_money, std_bot, std_seat, std_own_found, std_visible_found, std_hidden_found) =
        run(&mut standard);
    assert_eq!(open_own.1, Status::Ok);
    assert_eq!(open_hidden.1, Status::Ok, "open bot reads hidden Type");
    assert_eq!(open_own_money.1, Status::Ok);
    assert_eq!(open_other_money.1, Status::Ok, "open bot reads other Money");
    assert_eq!(open_bot.1, Status::Ok, "open bot reads own BotSeat");
    assert_eq!(open_seat, (house_ref(0), Status::Ok));
    assert!(open_own_found && open_visible_found && open_hidden_found);
    assert_eq!(std_own.1, Status::Ok, "standard bot keeps own Type");
    assert_eq!(std_hidden.1, Status::Gone, "hidden object must not leak Type");
    assert_eq!(std_own_money.1, Status::Ok, "standard bot keeps own Money");
    assert_eq!(std_other_money, HIDDEN, "standard bot hides other Money");
    assert_eq!(std_bot, HIDDEN, "standard bot hides simulated BotSeat");
    assert_eq!(std_seat, (house_ref(0), Status::Ok), "own seat identity remains");
    assert!(std_own_found, "standard find lists own object");
    assert!(std_visible_found, "standard find lists currently visible enemy");
    assert!(!std_hidden_found, "standard find skips hidden enemy");
}

#[test]
fn standard_seat_refuses_privileged_writes_and_keeps_ordinary_orders() {
    let mut open = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    let run = |scene: &mut Arena| {
        let own = scene.own;
        let hidden = scene.hidden_enemy;
        let move_order = Order {
            kind: 0,
            target: cell_ref(5, 5),
            value: 0,
            units: vec![own as i64],
        };
        let hidden_order = Order {
            kind: 3,
            target: hidden as i64,
            value: 0,
            units: vec![own as i64],
        };
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                let set = host
                    .set(
                        house_ref(0),
                        property_id("InstantProduction").expect("InstantProduction"),
                        1,
                    )
                    .expect("set");
                let ordinary = host.order(house_ref(0), &move_order).expect("order");
                let hidden_target = host.order(house_ref(0), &hidden_order).expect("order");
                (set, ordinary, hidden_target)
            })
    };
    let (open_set, open_move, open_hidden) = run(&mut open);
    let (std_set, std_move, std_hidden) = run(&mut standard);
    assert_eq!(open_set, Status::Ok, "open bot keeps privileged set");
    assert_eq!(std_set, Status::Refused, "standard bot cannot set house controls");
    assert_eq!(open_move, Status::Ok, "open bot own move order");
    assert_eq!(std_move, Status::Ok, "standard bot own move order");
    assert_eq!(open_hidden, Status::Ok, "open bot hidden object attack order");
    assert_eq!(std_hidden, Status::Gone, "standard hidden object target looks gone");
}

#[test]
fn standard_seat_filters_rules_and_raw_string_names() {
    let mut open = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    let run = |scene: &mut Arena| {
        let ini: &'static IniFile =
            Box::leak(Box::new(IniFile::from_str(
                "[Houses]\n0=Americans\n[VeraStandardTest]\nValue=7\n",
            )));
        let secret = scene
            .sim
            .ext_modules_mut()
            .ini_mut()
            .intern("other-seat-bot.wasm");
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                host.rules_ini = Some(ini);
                let house = host.rules_get("Houses", "0").expect("rules");
                let public = host.rules_get("VeraStandardTest", "Value").expect("rules");
                let string_name = host.name_of(NAME_STRING, secret).expect("name_of");
                (house, public, string_name)
            })
    };
    let open = run(&mut open);
    let standard = run(&mut standard);
    assert_eq!(open.0 .1, Status::Ok, "open bot sees hidden rules section");
    assert_eq!(open.0 .0.as_deref(), Some("Americans"));
    assert_eq!(standard.0 .1, Status::Refused, "standard bot hides scenario houses");
    assert_eq!(standard.1 .1, Status::Ok, "standard bot keeps public static rules");
    assert_eq!(standard.1 .0.as_deref(), Some("7"));
    assert_eq!(open.2 .1, Status::Ok, "open bot resolves raw string");
    assert_eq!(open.2 .0, "other-seat-bot.wasm");
    assert_eq!(standard.2 .1, Status::Refused, "standard bot hides raw strings");
}

#[test]
fn standard_seat_keeps_only_own_house_command_subscriptions() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let own = scene.own;
    let hidden = scene.hidden_enemy;
    let mtnk = scene.sim.interner().get("MTNK").expect("MTNK");
    let type_ok = type_ref(
        NAME_TECHNO_TYPE,
        scene
            .sim
            .interner()
            .type_handle(mtnk, &scene.rules)
            .expect("MTNK handle")
            .0,
    );
    let (unbind, own_bind, type_bind, hidden_bind) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let commanded = host
                .trigger_create(&trigger(house_ref(0), EVENT_COMMANDED))
                .expect("commanded create");
            let refused = host
                .trigger_create(&trigger(house_ref(0), EVENT_ORDER_REFUSED))
                .expect("refused create");
            let timer = host
                .trigger_create(&trigger(house_ref(0), EVENT_TIMER))
                .expect("timer create");
            let other_house = host
                .trigger_create(&trigger(house_ref(1), EVENT_ORDER_REFUSED))
                .expect("other house create");
            assert_eq!(commanded.1, Status::Ok, "COMMANDED own-house trigger");
            assert_eq!(refused.1, Status::Ok, "ORDER_REFUSED own-house trigger");
            assert_eq!(timer.1, Status::Refused, "TIMER subscription is not the safe subset");
            assert_eq!(other_house.1, Status::Refused, "other-house trigger is refused");
            let handle = commanded.0;
            let own_bind = host.trigger_bind(handle, own as i64).expect("own bind");
            let type_bind = host.trigger_bind(handle, type_ok).expect("type bind");
            let hidden_bind = host
                .trigger_bind(handle, hidden as i64)
                .expect("hidden bind");
            (
                host.trigger_unbind(handle, type_ok).expect("type unbind"),
                own_bind,
                type_bind,
                hidden_bind,
            )
        });
    assert_eq!(own_bind, Status::Ok, "own object binding");
    assert_eq!(type_bind, Status::Ok, "public TechnoType binding");
    assert_eq!(hidden_bind, Status::Refused, "hidden object binding is refused");
    assert_eq!(unbind, Status::Ok, "type unbind");
}

#[test]
fn standard_seat_filters_order_succeeded_by_issuing_house() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let mtnk = scene.sim.interner().get("MTNK").expect("MTNK");
    let source = ModuleSource::Bot(0);
    let (own, global, other) = scene.sim.with_module_host(&scene.rules, source, |host| {
        let own = host
            .trigger_create(&recording_trigger(
                house_ref(0),
                EVENT_ORDER_SUCCEEDED,
                0x150,
            ))
            .expect("own-house success create");
        let global = host
            .trigger_create(&recording_trigger(0, EVENT_ORDER_SUCCEEDED, 0x151))
            .expect("unbound success create");
        let other = host
            .trigger_create(&recording_trigger(
                house_ref(1),
                EVENT_ORDER_SUCCEEDED,
                0x152,
            ))
            .expect("other-house success create");
        (own, global, other)
    });
    assert_eq!(own.1, Status::Ok, "own-house OrderSucceeded is admitted");
    assert_eq!(
        global.1,
        Status::Ok,
        "global OrderSucceeded subscription is admitted"
    );
    assert_eq!(
        other.1,
        Status::Refused,
        "another house's OrderSucceeded subscription is refused"
    );

    let houses = scene.sim.houses().order();
    assert!(houses.len() >= 2, "two arena houses");
    let (own_house, other_house) = (houses[0], houses[1]);
    let mut effects = crate::sim::world::FrameEffects::default();
    let own_command =
        CommandEnvelope::new(own_house, 0, Command::QueueProduction { type_id: mtnk });
    scene.sim.raise_module_command_outcome_impl(
        &scene.rules,
        &mut effects,
        CommandSender::ModuleOrder,
        &own_command,
        Ok(()),
    );
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let got = scene.sim.module_triggers_mut().take(source, count);
    assert_eq!(
        got.len(),
        2,
        "own-house and global triggers receive: {got:?}"
    );
    assert!(
        got.iter().all(|record| {
            record.kind == EVENT_ORDER_SUCCEEDED
                && record.subject == 0
                && record.house == house_ref(0)
                && record.value == 9
                && record.id == vera20k_wasm_ext::command_issuer::SIM_MODULE
        }),
        "{got:?}"
    );
    assert!(got.iter().all(|record| record.trigger != other.0));
    let serial = got[0].value2;
    assert_ne!(serial, 0);
    assert!(got.iter().all(|record| record.value2 == serial));

    let other_command =
        CommandEnvelope::new(other_house, 0, Command::QueueProduction { type_id: mtnk });
    scene.sim.raise_module_command_outcome_impl(
        &scene.rules,
        &mut effects,
        CommandSender::ModuleOrder,
        &other_command,
        Ok(()),
    );
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    assert_eq!(
        count, 0,
        "another house's OrderSucceeded is not delivered to this StandardPlayer"
    );
    assert!(
        scene
            .sim
            .module_triggers_mut()
            .take(source, count)
            .is_empty()
    );
}

#[test]
fn standard_seat_answers_visible_for_seen_enemy_and_excludes_hidden() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (own, visible, hidden) = (scene.own, scene.visible_enemy, scene.hidden_enemy);
    let (own_visible, visible_visible, hidden_visible, page) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let prop = property_id("Visible").expect("Visible");
            (
                host.get(own as i64, prop).expect("own Visible"),
                host.get(visible as i64, prop).expect("seen Visible"),
                host.get(hidden as i64, prop).expect("hidden Visible"),
                host.find(&visible_query(), 64).expect("Visible query").0,
            )
        });
    assert_eq!(own_visible, (1, Status::Ok), "own object is visible to its seat");
    assert_eq!(visible_visible, (1, Status::Ok), "seen enemy answers Visible");
    assert_eq!(hidden_visible, (0, Status::Gone), "fogged enemy stays absent");
    let listed = |id: u64| {
        page.found
            .iter()
            .any(|&(_, reference)| reference == id as i64)
    };
    assert!(listed(own), "Visible query keeps own object");
    assert!(listed(visible), "Visible query keeps seen enemy");
    assert!(!listed(hidden), "Visible query drops fogged enemy");
}

#[test]
fn standard_seat_answers_relation_for_seen_enemy_and_keeps_other_props_hidden() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (visible, hidden) = (scene.visible_enemy, scene.hidden_enemy);
    let (visible_relation, hidden_relation, visible_ammo, page) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let relation = property_id("Relation").expect("Relation");
            let ammo = property_id("Ammo").expect("Ammo");
            (
                host.get(visible as i64, relation).expect("seen Relation"),
                host.get(hidden as i64, relation).expect("hidden Relation"),
                host.get(visible as i64, ammo).expect("seen Ammo"),
                host.find(&relation_visible_query(), 64)
                    .expect("Relation query")
                    .0,
            )
        });
    assert_eq!(visible_relation, (2, Status::Ok), "visible enemy Relation is Enemy");
    assert_eq!(hidden_relation, (0, Status::Gone), "fogged enemy Relation is Gone");
    assert_eq!(visible_ammo, HIDDEN, "non-allowlisted Ammo stays hidden on seen enemy");
    let listed = |id: u64| {
        page.found
            .iter()
            .any(|&(_, reference)| reference == id as i64)
    };
    assert!(listed(visible), "combined Relation/Visible query lists seen enemy");
    assert!(!listed(hidden), "combined query excludes fogged enemy");
}

#[test]
fn standard_seat_lists_unrevealed_cells_but_hides_dynamic_cell_props() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let cell = cell_ref(20, 20);
    let (revealed, ore, cell_tag, page, status) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let (page, status) = host
                .find(&unrevealed_cell_query(cell), 64)
                .expect("Revealed=0 cell query");
            (
                host.get(cell, property_id("Revealed").expect("Revealed"))
                    .expect("Revealed read"),
                host.get(cell, property_id("Ore").expect("Ore"))
                    .expect("Ore read"),
                host.get(cell, property_id("CellTag").expect("CellTag"))
                    .expect("CellTag read"),
                page,
                status,
            )
        });
    assert_eq!(revealed, (0, Status::Ok), "fogged cell is unrevealed, not Gone");
    assert_eq!(ore, HIDDEN, "dynamic Ore cell property stays hidden out of sight");
    assert_eq!(cell_tag, HIDDEN, "sim CellTag stays hidden out of sight");
    assert_eq!(status, Status::Ok, "Revealed=0 cell query succeeds");
    assert!(
        page.found
            .iter()
            .any(|&(_, reference)| reference == cell),
        "unexplored cell is listed by Revealed=0"
    );
}
