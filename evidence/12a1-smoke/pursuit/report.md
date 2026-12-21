# 12A headless evidence

Regional serial and parallel use identical split worlds and native rules; no client. The monolith is a different geometry, AI opponent set and seed trajectory. Its ratio is descriptive, not same-game speedup. The serialized control orders native steps, not all coordinator work.

| Seed / repeat | Case | Seconds | Post-warmup P95 / P99 ms | Traffic | Status |
|---|---|---:|---:|---|---|
| 24301 / 1 | serial | 1.971 | 8.174 / 9.098 | 0 crossings, 0 impacts | passed |
| 24301 / 1 | parallel | 0.908 | 5.539 / 6.265 | 0 crossings, 0 impacts | passed |

Paired assessment: {"gameplay_equivalent": false, "throughput_verified_for_shared_battlefield": false, "regional_parity_mismatches": [], "regional_samples_match": true, "serial_over_parallel_elapsed": 2.1702740670117735, "serial_over_parallel_post_warmup": 2.2904115827825793, "serial_over_parallel_inactive": 2.2904115827825793, "serial_over_parallel_without_phase_5": 2.2882314863348747, "serial_over_parallel_fixture_injection_frames": 2.7250580046403714, "measured_traffic": {"crossed": 0, "pursuit_started": 0, "combat_dispatched": 0, "impact_delivered": 0, "impact_unsupported": 0, "halo_partial": 0, "strategic_raids": 0, "income_applied": 0, "eliminated": 0, "pressure_candidates": 0, "pressure_queued": 0, "travel_rejected": 0, "travel_retried": 0, "impact_empty": 0, "impact_records": 0, "pressure_profiles": 0, "pressure_eligible": 0, "pressure_targeted": 0, "pressure_rearming": 0, "pressure_other_only": 0, "fixture_attempted": 4, "fixture_spawned": 4, "fixture_eligible": 0, "fixture_target_spawned": 4, "fixture_queued": 0, "fixture_crossed": 0, "fixture_attack_accepted": 0, "fixture_attack_latched": 0}, "longest_contiguous_active_frames": 0, "active_fraction": 0.0, "minimum_traffic_met": false, "fixture_receipts": {"fixture_attempted": 4, "fixture_spawned": 4, "fixture_eligible": 0, "fixture_target_spawned": 4, "fixture_queued": 0, "fixture_crossed": 0, "fixture_attack_accepted": 0, "fixture_attack_latched": 0}, "fixture_source_statuses": {"ineligible_health_or_ammo": 4}, "fixture_destination_statuses": {"ready": 4}, "fixture_conversion": 0.0, "fixture_is_controlled_non_stock": true, "fixture_qualified": false, "fixture_qualified_elapsed_ratio": null, "traffic_label": "idle", "unsupported_impacts": 0, "partial_halos": 0}


Native schedule ratios (matched trials only): median 2.170×; range 2.170–2.170×, n=1.

Raw per-owner tick CSVs, per-frame traffic, phase buckets, fixed windows, active/inactive and combat-event intervals are retained. Windows represent actual measured activity, not assumed sustained combat. Fixture and travel pressure are not stock AI. Fixture receipts prove only the tested native path, not seamless combat. Unsupported impacts and partial halos are reported; even a matching regional pair is not proof of full battlefield equivalence.
