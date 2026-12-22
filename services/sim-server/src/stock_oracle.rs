// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Opt-in native oracle evidence, deliberately separate from timing benchmarks.
//! Native owner hashes are exact at their recorded committed boundaries, not
//! claimed to be a canonical federation hash. Net entity snapshots do not
//! observe a creation and removal within the same sampling interval.

use std::fmt::Write;
use std::path::Path;
use vera20k_core::sim::runtime::SimRuntime;
use crate::{LoadConfig, RunConfig, RunReport, StopReason};
use crate::session::Receipt;
use vera20k_core::sim::world::native_residency::ResidencyReport;

fn field(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn identities(runtime: &SimRuntime) -> String {
    let sim = &runtime.simulation;
    let mut out = String::from("id,house,type,rx,ry,z\n");
    for (id, entity) in sim.entities().iter_sorted() {
        writeln!(out, "{id},{},{},{},{},{}", field(sim.resolve(entity.owner())),
            field(sim.resolve(entity.type_ref())), entity.position.rx(),
            entity.position.ry(), entity.position.z()).unwrap();
    }
    out
}

fn catalog(runtime: &SimRuntime) -> String {
    catalog_rules(&runtime.resources.rules)
}

pub(crate) fn catalog_rules(rules:&vera20k_core::rules::ruleset::RuleSet) -> String {
    let mut out = String::from("registry,index,name,category,locomotor,regional_support\n");
    let mut row = |registry: &str, index: usize, name: &str, category: &str, locomotor: &str| {
        // Registration is not coverage. Future tested native semantics must
        // replace this marker with an evidence-backed coverage verdict.
        writeln!(out, "{registry},{index},{},{},{},unverified", field(name),
            field(category), field(locomotor)).unwrap();
    };
    for (i, object) in rules.object_list.iter().enumerate() {
        row("object", i, &object.id, &format!("{:?}", object.category),
            &format!("{:?}", object.locomotor));
    }
    for (i, weapon) in rules.weapon_types.iter().enumerate() {
        row("weapon", i, &weapon.id, "", "");
    }
    // The indexed registry order, not a HashMap walk.
    for (i, wh) in (0u32..).map_while(|i| rules.warhead_at(i)).enumerate() {
        row("warhead", i, &wh.id, "", "");
    }
    for (i, projectile) in (0u32..).map_while(|i| rules.projectile_at(i)).enumerate() {
        row("projectile", i, &projectile.id, "", "");
    }
    for (i, name) in rules.super_weapon_order.iter().enumerate() {
        row("superweapon", i, name, "", "");
    }
    out
}

pub(crate) struct Oracle {
    interval: u64,
    last_frame: Option<u64>,
    manifest: String,
    catalog: String,
    houses: String,
    initial: String,
    hashes: String,
    // Identity conservation at sampled boundaries (net additions/removals).
    previous: Vec<u64>,
    deltas: String,
}
impl Oracle {
    pub(crate) fn new(runtime: &SimRuntime, config: &LoadConfig, run: RunConfig,
        map_hash: u64, interval: u64, mode: &vera20k_core::skirmish_launch::SkirmishLaunchMode) -> Result<Self, String>
    {
        let limit = run.max_frames.map(|n| n.get()).ok_or("oracle requires finite run")?;
        if interval == 0 || limit > 1_000_000 || limit.div_ceil(interval) + 1 > 100_000 {
            return Err("oracle requires positive interval, at most 100000 samples and 1000000 frames".into());
        }
        let rules = &runtime.resources.rules;
        let sim = &runtime.simulation;
        let mut houses = String::from("index,house,local,human,ai_profile,difficulty_index\n");
        for (i, &owner) in sim.houses().order().iter().enumerate() {
            let house = sim.houses().get(&owner).ok_or("native house order contains missing house")?;
            writeln!(houses, "{i},{},{},{},{:?},{}", field(sim.resolve(owner)),
                sim.session().current_house() == Some(owner), house.is_human(),
                house.ai_profile(), house.difficulty().table_index()).unwrap();
        }
        let mut manifest = String::from("key,value\n");
        let mut item = |k: &str, v: &str| { writeln!(manifest, "{k},{}", field(v)).unwrap(); };
        item("schema", "12D-native-v1");
        item("backend", "NativeStock");
        item("mode_id", &mode.id.to_string());
        item("mode", mode.ui_name_key.strip_prefix("GUI:").unwrap_or(&mode.ui_name_key));
        item("compatibility", "Retail");
        item("map", &config.map);
        item("map_hash", &format!("{map_hash:016x}"));
        item("rules_hash", &format!("{:016x}", rules.simulation_config_hash()));
        item("rules_inputs_hash", &format!("{:016x}", rules.file_inputs_hash()));
        item("allies_allowed", &rules.general.allies_allowed.to_string());
        item("rule_policy", &format!("{:?}", sim.session().rule_policy()));
        item("difficulty", &format!("{:?}", config.difficulty));
        item("seed", &config.seed.to_string());
        item("computers", &config.computers.to_string());
        item("requested_frames", &limit.to_string());
        item("tick_ms", &run.tick_ms.get().to_string());
        item("interval", &interval.to_string());
        item("paced", &run.paced.to_string());
        let mut oracle = Self { interval, last_frame: None, manifest, catalog: catalog(runtime),
            houses, initial: identities(runtime), hashes: String::from("frame,tick,objects,owner,digest\n"),
            previous: Vec::new(), deltas: String::from("frame,previous,added,removed,current\n") };
        oracle.capture(runtime, 0, true);
        Ok(oracle)
    }

    pub(crate) fn capture(&mut self, runtime: &SimRuntime, frame: u64, force: bool) {
        if self.last_frame == Some(frame) || (!force && frame % self.interval != 0) { return; }
        let sim = &runtime.simulation;
        let tick = sim.session().tick();
        let ids: Vec<_> = sim.entities().iter_sorted().map(|(id, _)| id).collect();
        for (owner, digest) in sim.state_hash_owners() {
            writeln!(self.hashes, "{frame},{tick},{},{owner},{digest:016x}", ids.len()).unwrap();
        }
        let added = ids.iter().filter(|id| self.previous.binary_search(id).is_err()).count();
        let removed = self.previous.iter().filter(|id| ids.binary_search(id).is_err()).count();
        writeln!(self.deltas, "{frame},{},{added},{removed},{}", self.previous.len(), ids.len()).unwrap();
        self.previous = ids;
        self.last_frame = Some(frame);
    }

    pub(crate) fn finish(mut self, runtime: &SimRuntime, report: &RunReport, residency: Option<ResidencyReport>) -> OracleReport {
        let frame = report.final_projection.committed_frames;
        let sim = &runtime.simulation;
        // A native MatchEnded can be reported by an uncommitted advance. Do
        // not relabel its terminal state as a newly committed sample.
        let boundary = report.reason != StopReason::MatchEnded;
        if boundary { self.capture(runtime, frame, true); }
        writeln!(self.manifest, "committed_frames,{frame}").unwrap();
        writeln!(self.manifest, "final_tick,{}", report.final_projection.tick).unwrap();
        writeln!(self.manifest, "final_hash,{:016x}", report.final_hash).unwrap();
        writeln!(self.manifest, "stop_reason,{:?}", report.reason).unwrap();
        writeln!(self.manifest, "terminal_scope,{}",
            if boundary { "committed_boundary" } else { "post_native_no_commit" }).unwrap();
        let tick = sim.session().tick();
        let objects = sim.entities().len();
        writeln!(self.manifest, "terminal_tick,{tick}").unwrap();
        writeln!(self.manifest, "terminal_objects,{objects}").unwrap();
        let mut terminal = String::from("frame,tick,objects,owner,digest\n");
        for (owner, digest) in sim.state_hash_owners() {
            writeln!(terminal, "{frame},{tick},{objects},{owner},{digest:016x}").unwrap();
        }
        OracleReport { manifest: self.manifest, catalog: self.catalog, houses: self.houses,
            initial: self.initial, final_ids: identities(runtime), hashes: self.hashes,
            deltas: self.deltas, terminal, residency }
    }
}

/// Write only after the owner stops; never perform file I/O in a simulation turn.
/// A new directory is required so incomplete evidence cannot overwrite old data.
pub struct OracleReport {
    manifest: String, catalog: String, houses: String, initial: String,
    final_ids: String, hashes: String, deltas: String, terminal: String,
    residency: Option<ResidencyReport>,
}
impl OracleReport {
    pub fn write(self, dir: &Path, workers: usize, probe_actor: Option<u64>, receipts: &[Receipt]) -> std::io::Result<()> {
        std::fs::create_dir(dir)?;
        let mut commands = String::from("sequence,frame,disposition\n");
        for receipt in receipts {
            writeln!(commands, "{},{},{:?}", receipt.admission.sequence, receipt.admission.frame,
                receipt.disposition).unwrap();
        }
        for (name, content) in [
            ("catalog.csv", self.catalog), ("houses.csv", self.houses),
            ("objects-start.csv", self.initial), ("objects-end.csv", self.final_ids),
            ("hash-owners.csv", self.hashes), ("identity-deltas.csv", self.deltas),
            ("terminal-hash-owners.csv", self.terminal),
            ("receipts.csv", commands),
        ] {
            std::fs::write(dir.join(name), content)?;
        }
        if let Some(report) = self.residency {
            let mut summary = String::from("tick,actors,staged,rolled_back,hash_before,hash_after,owners_equal,rng_equal,lifecycle_count\n");
            writeln!(summary, "{},{},{},{},{:016x},{:016x},{},{},{}", report.tick,
                report.rows.len(), report.staged, report.rolled_back, report.hash_before,
                report.hash_after, report.owners_equal, report.rng_equal, report.lifecycle_count).unwrap();
            let mut actors = String::from("id,house,type,category,miner,bomb,spawn,slave,capture,cloak,reaches_all_expiries,reference_count\n");
            let mut refs = String::from("source,role,slot,target,target_kind\n");
            for row in report.rows {
                writeln!(actors, "{},{},{},{},{},{},{},{},{},{},{},{}", row.id,
                    field(&row.house), field(&row.type_name), field(&row.category),
                    row.miner,row.bomb,row.spawn,row.slave,row.capture,row.cloak,
                    row.reaches_all_expiries,row.references.len()).unwrap();
                for reference in row.references {
                    writeln!(refs,"{},{},{},{},{}",row.id,reference.role,reference.slot,
                        reference.target,field(reference.target_kind.as_deref().unwrap_or("unresolved"))).unwrap();
                }
            }
            std::fs::write(dir.join("residency-summary.csv"), summary)?;
            std::fs::write(dir.join("residency-actors.csv"), actors)?;
            std::fs::write(dir.join("residency-refs.csv"), refs)?;
        }
        // Manifest last: readers must check all evidence files and the marker.
        std::fs::write(dir.join("manifest.csv"), format!("{}workers,{}\nprobe_actor,{}\n", self.manifest, workers,
            probe_actor.map_or_else(|| "none".into(), |id| id.to_string())))?;
        std::fs::write(dir.join("COMPLETE"), "12D-native-v1\n")
    }
}
