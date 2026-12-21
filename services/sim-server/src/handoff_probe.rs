// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! One real stock startup; a second pristine Simulation is only a receiver.
//! No gameplay frame, no published migration, no performance measurements.
use std::{fmt::Write as _, path::Path};
use vera20k_core::sim::world::{
    Simulation, StableIdLane,
    native_namespace::{NativeDictionary, NativeNamespacePlan},
};
use crate::{LoadConfig, engine, session, numeric_authority::NumericAuthority};

pub fn run(config:&LoadConfig, dir:&Path, mode_id:i32) -> Result<(),String> {
    let mode=session::validate_stock_config(config,mode_id)?;
    std::fs::create_dir(dir).map_err(|e|format!("new handoff evidence directory: {e}"))?;
    let lane=StableIdLane::new(0,2).ok_or("invalid bootstrap lane")?;
    let (mut runtime,map_hash,_)=engine::load_bootstrap_mode(config,mode.clone(),lane)?;
    session::validate_stock_runtime(config,&runtime,&mode)?;
    let rules_hash=runtime.resources.rules.simulation_config_hash();
    let inputs_hash=runtime.resources.rules.file_inputs_hash();
    let source=&mut runtime.simulation;
    let dictionary=NativeDictionary::from_interner(source.interner())?;
    let audit=source.federation_namespace_audit(&NativeNamespacePlan {lane,dictionary:dictionary.clone()})?;
    let ids:Vec<_>=source.entities().iter_sorted().map(|(id,_)|id).collect();
    if ids.is_empty(){return Err("handoff probe requires actual stock actors".into());}
    let numeric=source.federation_numeric_inventory();
    let boot=source.federation_seal_numeric_bootstrap(1)?;
    let mut csv=String::from("kind,numeric_id\n");
    for (kind,id) in &numeric {
        writeln!(csv,"{kind},{}",id.map(|id|id.to_string()).unwrap_or_default()).unwrap();
    }
    std::fs::write(dir.join("numeric.csv"),csv).map_err(|e|e.to_string())?;
    let mut receiver=Simulation::with_seed(u64::from(config.seed));
    receiver.federation_install_namespace(&NativeNamespacePlan {
        lane:StableIdLane::new(1,2).ok_or("invalid receiver lane")?, dictionary:dictionary.clone(),
    })?;
    receiver.federation_admit_numeric_receiver(boot)?;
    let mut authority=NumericAuthority::new(boot)?;
    // The known demand is for this zero-turn admission diagnostic ONLY;
    // do not interpret it as a bound on a stock game's next native frame.
    let grants=authority.admit(0,&mut [&mut *source,&mut receiver],&[64,512])?;
    let report=source.federation_receiver_roundtrip(&mut receiver,&ids)?;
    let receiver_dictionary=NativeDictionary::from_interner(receiver.interner())?;
    let mut csv=String::from("index,source,receiver\n");
    for (index,(a,b)) in dictionary.names().iter().zip(receiver_dictionary.names()).enumerate() {
        let field=|s:&str| format!("\"{}\"",s.replace('"',"\"\""));
        writeln!(csv,"{index},{},{}",field(a),field(b)).unwrap();
    }
    std::fs::write(dir.join("dictionary.csv"),csv).map_err(|e|e.to_string())?;
    let source_receipt=source.federation_numeric_receipt()?;
    let receiver_receipt=receiver.federation_numeric_receipt()?;
    let mut csv=String::from("lane,demand,sequence_before,start_before,end_before,consumed_before,sequence_after,start_after,end_after,consumed_after,consumed_final\n");
    for (row,receipt) in grants.iter().zip([source_receipt,receiver_receipt]) {
        let a=row.before;
        let b=row.after;
        if receipt!=b{return Err("handoff unexpectedly consumed native numeric grant".into());}
        writeln!(csv,"{},{},{},{},{},{},{},{},{},{},{}",row.lane,row.demand,
            a.grant.sequence,a.grant.start,a.grant.end,a.consumed_through,
            b.grant.sequence,b.grant.start,b.grant.end,b.consumed_through,receipt.consumed_through).unwrap();
    }
    std::fs::write(dir.join("grants.csv"),csv).map_err(|e|e.to_string())?;
    let mut csv=String::from("id,numeric_id,live,limbo,logic,display_entries,anchor_occupied,pending_delete,miner,bomb,spawn,slave,native_references\n");
    for row in &report.rows {
        writeln!(csv,"{},{},{},{},{},{},{},{},{},{},{},{},{}",row.id,row.numeric_id,row.live,row.limbo,
            row.logic,row.display_entries,row.anchor_occupied,row.pending_delete,row.miner,row.bomb,row.spawn,row.slave,row.native_references).unwrap();
    }
    std::fs::write(dir.join("actors.csv"),csv).map_err(|e|e.to_string())?;
    let mut csv=String::from("id,kind\n");
    for (id,kind) in &audit.objects {writeln!(csv,"{id},{kind}").unwrap();}
    std::fs::write(dir.join("objects.csv"),csv).map_err(|e|e.to_string())?;
    std::fs::write(dir.join("manifest.csv"),format!(concat!(
        "key,value\nschema,12E3-handoff-v1\nbackend,NativeReceiverProbe\n",
        "stock_bootstraps,1\nreceivers,1\nframes,0\nmatch_partitioned,false\n",
        "published_migrations,0\nclient,false\ndifficulty,Hard\n",
        "mode_id,{}\nseed,{}\nmap_hash,{:016x}\nrules_hash,{:016x}\nrules_inputs_hash,{:016x}\n",
        "dictionary_names,{}\nsource_next_ordinal,{}\nsource_objects,{}\nsource_actors,{}\nnumeric_rows,{}\n",
        "session,{}\nlanes,{}\nsaved_prefix,{}\nbootstrap_end,{}\nhigh_water,{}\n",
        "accepted,{}\nrejected,{}\nsource_hash_before,{:016x}\nsource_hash_after,{:016x}\n",
        "receiver_hash_before,{:016x}\nreceiver_hash_after,{:016x}\nreceiver_objects,0\n",
        "numeric_inventory_complete,false\nworld_membership_published,false\n"),
        mode_id,config.seed,map_hash,rules_hash,inputs_hash,dictionary.names().len(),audit.next_ordinal,
        audit.objects.len(),ids.len(),numeric.len(),boot.session,boot.lanes,boot.saved_prefix,boot.reserved_through,
        authority.high_water(),report.accepted,report.rejected,report.source_hash_before,report.source_hash_after,
        report.receiver_hash_before,report.receiver_hash_after)).map_err(|e|e.to_string())?;
    std::fs::write(dir.join("COMPLETE"),"one-bootstrap, zero-turn receiver rollback only\n").map_err(|e|e.to_string())?;
    Ok(())
}
