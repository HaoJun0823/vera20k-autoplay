# 12A headless evidence

Regional serial and parallel use identical split worlds and native rules; no client. The monolith is a different geometry, AI opponent set and seed trajectory. Its ratio is descriptive, not same-game speedup. The serialized control orders native steps, not all coordinator work.

| Seed / repeat | Case | Seconds | Post-warmup P95 / P99 ms | Traffic | Status |
|---|---|---:|---:|---|---|
| 24301 / 1 | serial | 39.619 | 13.144 / 17.693 | 6 crossings, 0 impacts | passed |
| 24301 / 1 | parallel | 14.784 | 7.563 / 10.803 | 6 crossings, 0 impacts | passed |

Paired assessment: {"gameplay_equivalent": false, "throughput_verified_for_shared_battlefield": false, "regional_parity_mismatches": [], "regional_samples_match": true, "serial_over_parallel_elapsed": 2.6798239840888716, "serial_over_parallel_post_warmup": 2.6892376313313986, "serial_over_parallel_active": 2.380994617070371, "serial_over_parallel_inactive": 2.797590124521565, "serial_over_parallel_without_phase_5": 2.8602067882985924, "measured_traffic": {"crossed": 6, "pursuit_started": 0, "combat_dispatched": 0, "impact_delivered": 0, "impact_unsupported": 1, "halo_partial": 0, "strategic_raids": 0, "income_applied": 0, "eliminated": 0, "pressure_candidates": 896, "pressure_queued": 134, "travel_rejected": 128, "travel_retried": 0, "impact_empty": 0, "impact_records": 0, "pressure_profiles": 3819, "pressure_eligible": 3810, "pressure_targeted": 5, "pressure_rearming": 4, "pressure_other_only": 0, "fixture_attempted": 0, "fixture_spawned": 0, "fixture_eligible": 0, "fixture_target_spawned": 0, "fixture_queued": 0, "fixture_crossed": 0, "fixture_attack_accepted": 0, "fixture_attack_latched": 0}, "longest_contiguous_active_frames": 1794, "active_fraction": 0.232987012987013, "minimum_traffic_met": true, "traffic_label": "crossings", "unsupported_impacts": 1, "partial_halos": 0}


Native schedule ratios (matched trials only): median 2.680×; range 2.680–2.680×, n=1.

Raw per-owner tick CSVs, per-frame traffic, phase buckets, fixed windows, active/inactive and combat-event intervals are retained. Windows represent actual measured activity, not assumed sustained combat. Fixture and travel pressure are not stock AI. Fixture receipts prove only the tested native path, not seamless combat. Unsupported impacts and partial halos are reported; even a matching regional pair is not proof of full battlefield equivalence.
