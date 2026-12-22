# 12O.1 Gate A 复验 — 缺陷清单

日期：2026-12-22 (GMT+8)
工作树：`E:/Projects/vera20k-federation-12g3`，HEAD `af24d5adc0`（12N 基线 `e06b56f8fd` + 12O.1 补丁）

## 摘要

- **12O.1 范围内：0 个未解决缺陷。** 上一轮报告的 16 个编译错误全部消失；新增 3 项回归全部命中并通过；生产 binary 构建成功。
- **12O.1 范围外：13 个失败实例（11 个唯一测试）**，全部位于 `services/sim-server/src/native_lifecycle.rs`、`native_server.rs`、`native_cohort.rs`——这些文件 12O.1 补丁**完全未触及**，是本轮之前 12D–12N 源码从未编译/运行所遗留的运行时缺陷。已单独重跑 3 个代表项，均稳定复现，非并行干扰、非环境依赖。

## 12O.1 已解决（对照 checkpoint 修复表）

| 原诊断 | 数量 | 修复 | 复验结果 |
| --- | ---: | --- | --- |
| E0425/E0433 FrameEffects、native_region_phase、native_region_combat | 4 | `super::` → `crate::sim::world::` 路径 | 三条生产 check 0 错误 |
| E0116/E0599 NativeCombatPlans::validated_counts | 4 | inherent impl → 只读自由函数 | 生产 check 0 错误；新增回归 7 passed |
| E0599 SharedCellDummy::state_words | 4 | map crate 的 region-authority feature 开放原 getter | 0 错误 |
| E0599 SmudgeObject::native_unique_id | 1 | sim-world region-authority feature 开放原 getter | 0 错误 |
| E0599 OverlayGrid::mutation_epoch | 1 | sim-bridge 新增 region-authority feature 并贯穿 cfg | 0 错误；新增回归 1 passed |
| E0599 ZoneGrid::zone_at | 2 | 改走 `map_for(MovementZone::Normal)` 行 | 0 错误；新增回归 2 passed |

## 范围外缺陷（12D–12N 遗留，本轮未修复）

分类：运行时逻辑/测试数据契约缺陷（非 12O.1 编译、API/feature、直接测试修复范围）。按 checkpoint 第 4 条与用户要求第 4 条，本轮仅允许修复新出现的编译错误，故不擅自修改这些 gameplay 逻辑。

### A 组 — 12J 交接/shared-owner 规划分歧（8 个失败实例）

共同 panic：`called Result::unwrap() on an Err value: "handoff shared owner planning diverged on lane 1; 12J reconciliation required"`

| 测试 | 位置 | 证据日志 |
| --- | --- | --- |
| `native_lifecycle_zero_turn_resume_invalidates_old_plans_and_executes_native_cohort` | native_lifecycle.rs:873:34 | 12 / 13_authority_*.log |
| `native_lifecycle_handoff_coalesces_actual_split_workers_and_parks_original_cursors` | native_lifecycle.rs:841:65 | 12_authority_native_lifecycle.log |
| `native_lifecycle_handoff_then_actual_native_structure_birth_uses_original_ledger` | native_lifecycle.rs:926:34 | 同上 |
| `native_lifecycle_delta_retains_foreign_creation_lane_but_cannot_birth_from_it` | native_lifecycle.rs:1008:34 | 同上 |
| `native_global_rendezvous_parks_workers_and_publishes_one_actual_house_turn` | native_lifecycle.rs:1377:121 | 同上 |
| `native_region_phase_bridge_parks_native_workers` | native_lifecycle.rs:1290:19 | 12 / 14_authority_*.log |

分析：`plan_related_fixture` 的 relationship/lane 归属在交接后未收敛，错误文本自身标明需 12J reconciliation。属后续子目标；修复需改动规划/归属逻辑，不是编译或 API 修复。

### B 组 — 其他运行时断言（5 个失败实例）

| 测试 | 位置 | panic | 证据日志 |
| --- | --- | --- | --- |
| `native_server_restart_retains_exact_native_commit_and_pending_reservations` | native_server.rs:702:58 | `"local seat is no longer active"` | 11_authority_native_server.log |
| `native_global_hard_ai_and_diplomacy_match_direct_native_frame` | native_lifecycle.rs:1353:9 | `"the native ALLY ingress must create an actual directional edge"` | 12_authority_native_lifecycle.log |
| `native_cohort_two_active_workers_match_serial_parallel_and_single_world_control` | native_cohort.rs:999:63 | `FrameAdvanceError { tick: 1, cause: "Foot precheck requires playfield bounds" }` | 13_authority_native_cohort.log |
| `native_lifecycle_mobile_output_retains_begin_identity` | native_lifecycle.rs:1594:37 | `"no entry found for key"` | 12_authority_native_lifecycle.log |
| `native_lifecycle_sale_releases_both_cell_owners_before_id_retirement` | native_lifecycle.rs:1621:9 | `"native building sale did not finalize"` | 12_authority_native_lifecycle.log |

分析：分别涉及席位生命周期、ALLY 有向边、Foot playfield 边界、身份索引、建筑出售 finalize。均为 12D–12N 从未运行验证的 fixture/runtime 契约问题。

## 与 12O.1 补丁的因果隔离证据

1. 补丁涉及 14 个文件（见 `git show --stat af24d5adc0`），与失败测试所在的 3 个文件**无交集**。
2. 补丁对 `overlay_grid.rs`/`smudge_grid.rs`/`native_cell.rs` 的改动仅是 cfg 可见性扩展；authority 测试通过 dev-dependencies 已启用 `test-support`，这些字段在打补丁前后行为相同。
3. 补丁对 `actor_pass.rs`/`combat_phase.rs`/`movement_phase.rs` 的改动仅是模块路径重写（`super::` → `crate::sim::world::`），指向同一类型，无行为变化。
4. 补丁对 `native_map.rs` 的改动只影响 `federation_capture_native_map` 的 zone 行选择；失败项发生在规划/席位/ALLY/出售路径，与该捕获无调用关系。
5. 3 个代表失败用 `--exact` 单独运行时稳定复现，排除并行干扰。

## 结论

12O.1 编译阻塞**已彻底解决**；生产 binary 可用。Gate A 的编译门与新增直接回归全部 PASS，但既有原生专项测试存在 13 个失败实例，故 Gate A 整体**未完全 PASS**。按用户要求第 6 条，不进入 120 席压力测试；这些缺陷建议归入后续 12J 等子目标单独处理。
