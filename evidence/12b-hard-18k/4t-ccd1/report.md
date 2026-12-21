# 12A headless evidence

Regional serial and parallel use identical split worlds and native rules; no client. The monolith is a different geometry, AI opponent set and seed trajectory. Its ratio is descriptive, not same-game speedup. The serialized control orders native steps, not all coordinator work.

| Seed / repeat | Case | Seconds | Post-warmup P95 / P99 ms | Traffic | Status |
|---|---|---:|---:|---|---|
| 24301 / 1 | monolith | — | — | — | failed: native exit=1; inspect raw CSV and logs |
| 24301 / 1 | serial | 173.348 | 29.663 / 42.870 | 0 crossings, 0 impacts | passed |
| 24301 / 1 | parallel | 49.324 | 9.718 / 16.670 | 0 crossings, 0 impacts | passed |

Paired assessment: {"gameplay_equivalent": false, "throughput_verified_for_shared_battlefield": false, "regional_parity_mismatches": [], "regional_samples_match": true, "serial_over_parallel_elapsed": 3.5144482649560866, "serial_over_parallel_post_warmup": 3.5171224844576496, "serial_over_parallel_inactive": 3.5171224844576496, "serial_over_parallel_without_phase_5": 3.8372503199328634, "measured_traffic": {"crossed": 0, "pursuit_started": 0, "combat_dispatched": 0, "impact_delivered": 0, "impact_unsupported": 0, "halo_partial": 0, "strategic_raids": 0, "income_applied": 0, "eliminated": 2, "pressure_candidates": 0, "pressure_queued": 0, "travel_rejected": 0, "travel_retried": 0, "impact_empty": 0, "impact_records": 0, "pressure_profiles": 0, "pressure_eligible": 0, "pressure_targeted": 0, "pressure_rearming": 0, "pressure_other_only": 0, "fixture_attempted": 0, "fixture_spawned": 0, "fixture_eligible": 0, "fixture_target_spawned": 0, "fixture_queued": 0, "fixture_crossed": 0, "fixture_attack_accepted": 0, "fixture_attack_latched": 0}, "longest_contiguous_active_frames": 0, "active_fraction": 0.0, "minimum_traffic_met": true, "traffic_label": "idle", "unsupported_impacts": 0, "partial_halos": 0}


Native schedule ratios (matched trials only): median 3.514×; range 3.514–3.514×, n=1.

Raw per-owner tick CSVs, per-frame traffic, phase buckets, fixed windows, active/inactive and combat-event intervals are retained. Windows represent actual measured activity, not assumed sustained combat. Fixture and travel pressure are not stock AI. Fixture receipts prove only the tested native path, not seamless combat. Unsupported impacts and partial halos are reported; even a matching regional pair is not proof of full battlefield equivalence.
