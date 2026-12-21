# 12A headless evidence

Regional serial and parallel use identical split worlds and native rules; no client. The monolith is a different geometry, AI opponent set and seed trajectory. Its ratio is descriptive, not same-game speedup. The serialized control orders native steps, not all coordinator work.

| Seed / repeat | Case | Seconds | Post-warmup P95 / P99 ms | Traffic | Status |
|---|---|---:|---:|---|---|
| 24301 / 1 | serial | 40.663 | 13.127 / 18.873 | 16 crossings, 0 impacts | passed |
| 24301 / 1 | parallel | 15.477 | 7.746 / 12.160 | 16 crossings, 0 impacts | passed |

Paired assessment: {"gameplay_equivalent": false, "throughput_verified_for_shared_battlefield": false, "regional_parity_mismatches": [], "regional_samples_match": true, "serial_over_parallel_elapsed": 2.627377306619021, "serial_over_parallel_post_warmup": 2.6369212827818225, "serial_over_parallel_active": 2.637651634365485, "serial_over_parallel_inactive": 2.6221716913356077, "serial_over_parallel_without_phase_5": 2.8146314554332195, "measured_traffic": {"crossed": 16, "pursuit_started": 0, "combat_dispatched": 0, "impact_delivered": 0, "impact_unsupported": 2, "halo_partial": 0, "strategic_raids": 0, "income_applied": 0, "eliminated": 0, "pressure_candidates": 21079, "pressure_queued": 794, "travel_rejected": 777, "travel_retried": 6, "impact_empty": 0, "impact_records": 0, "pressure_profiles": 23285, "pressure_eligible": 21893, "pressure_targeted": 968, "pressure_rearming": 51, "pressure_other_only": 373, "fixture_attempted": 0, "fixture_spawned": 0, "fixture_eligible": 0, "fixture_target_spawned": 0, "fixture_queued": 0, "fixture_crossed": 0, "fixture_attack_accepted": 0, "fixture_attack_latched": 0}, "longest_contiguous_active_frames": 6801, "active_fraction": 0.8832467532467533, "minimum_traffic_met": true, "traffic_label": "crossings", "unsupported_impacts": 2, "partial_halos": 0}


Native schedule ratios (matched trials only): median 2.627×; range 2.627–2.627×, n=1.

Raw per-owner tick CSVs, per-frame traffic, phase buckets, fixed windows, active/inactive and combat-event intervals are retained. Windows represent actual measured activity, not assumed sustained combat. Fixture and travel pressure are not stock AI. Fixture receipts prove only the tested native path, not seamless combat. Unsupported impacts and partial halos are reported; even a matching regional pair is not proof of full battlefield equivalence.
