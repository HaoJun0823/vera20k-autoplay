# 12O 缺陷清单（本轮集中验收）

基线：12G3 → 12N 累计补丁，commit `e06b56f8fd34c2f3a2ed8c1a37bb65fa8ecbba35`
补丁 SHA-256：`121a975a08444b0060f92f36d6725bccb5960eb78b3c386b31b9c4cced60e348`（校验通过）
验收日期：2026-12-22
原则：正确性优先；未关闭任何校验、未删减 AI、未改原版规则、未放宽门槛。

---

## 12O.1 — Rust 编译错误（BLOCK，确认，阻断 Gate B–E）

**严重度：阻塞（Blocker）** — 生产 binary `vera20k-native-server` 无法构建，Gate B/C/D/E 全部无法执行。

**现象**：`vera20k-sim-runtime` lib 编译失败，16 个错误。三条编译入口（指定测试、`--profile fast` build、`check -p vera20k-core --features region-authority`）全部收敛到同一批错误，无法绕过。

**可复现命令**：
```sh
python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-native-server
python -m tools.cargo_run -- test -p vera20k-authority --lib native_acceptance
python -m tools.cargo_run -- check -p vera20k-sim-runtime --features region-authority
```

**预期**：编译成功，产出可执行 `vera20k-native-server`。
**实际**：`error: could not compile vera20k-sim-runtime (lib) due to 16 previous errors`，exit 101。

**证据**：`08_build_native_server.log`（production build，16 错误）、`04_list_acceptance.txt`（default features，10 错误）、`05_check_runtime_with_feature.log`（region-authority，16 错误）、`09_check_core.log`（core 路径，16 错误）。

### 根因（已证实）

补丁在**无 rustc 环境**开发（12H–12N checkpoint 多处自述"新增 Rust 测试未编译运行"），引入两类系统性结构问题：

**A 类 — feature gate 不一致（4 错误）**
新增模块 `native_region_phase` / `native_region_combat` / `native_global` 等在 `src/sim/world/mod.rs:242-248` 用 `#[cfg(feature = "region-authority")]` gate；但引用它们的调用点在 `actor_pass.rs` / `combat_phase.rs` / `movement_phase.rs` 中：**部分调用点有 gate、部分没有**，且 `frame_effects` 为私有 `mod` 却经 `super::FrameEffects` 访问。
- `E0425` `FrameEffects` not found in `super` — `src/sim/world/actor_pass.rs:296`
- `E0433` `native_region_phase` not found in `super` — `actor_pass.rs:391`, `movement_phase.rs:112`
- `E0433` `native_region_combat` not found in `super` — `combat_phase.rs:32`

**B 类 — 跨 crate 类型身份 / 方法缺失（12 错误）**
仓库架构用 `#[path = "../mod.rs"] pub mod sim;` 把同一份 `src/sim/` 源码在 `vera20k-sim-world`、`vera20k-sim-runtime`、`vera20k-core` 等多个 crate 中各自编译。方法在某一个 crate 的源码里存在，但在另一个 crate 编译出的同名类型上不存在（Rust 视为不同类型）。补丁作者按单一 crate 直觉写代码。
- `E0116` inherent `impl` for external type — `native_region_combat.rs:123`（`impl NativeCombatPlans`，该类型定义在外部 crate）
- `E0599` `validated_counts` on `&RegionComputeReceipt` — `native_region_combat.rs:163/171/196`（impl 放错 crate 导致方法不可见）
- `E0599` `state_words` on `SharedCellDummy` — `native_lifecycle.rs:97/186`, `native_map.rs:81/97`（方法定义在 `src/map/resolved_terrain/native_cell.rs:721`，跨 crate 不可见）
- `E0599` `native_unique_id` on `SmudgeObject` — `native_numeric.rs`（方法未见定义）
- `E0599` `mutation_epoch` on `OverlayGrid` — `native_map.rs`（方法定义在 `src/sim/overlay_grid.rs:567`，跨 crate 不可见）
- `E0599` `zone_at` on `ZoneGrid` ×2 — `native_map.rs:281`（三参数版定义在 `src/sim/pathfinding/zone_map.rs:150`，跨 crate 不可见；12F 引入，12G–12N 沿用，上轮已记录）

**归属建议**：12O.1（Rust 编译 / crate / feature / 构建 API）。需在**独立修复周期**提交最小 diff，不混入本轮基线。

**修复方向（供授权评估，未实施）**：
- A 类：统一 gate 条件——将所有引用 `native_region_*` 的代码点与其模块声明使用同一 `#[cfg(feature = "region-authority")]`；将 `frame_effects` 改为 `pub(crate) mod` 或经 `pub use` 暴露。
- B 类：确定 `NativeCombatPlans` / `RegionComputeReceipt` 的权威 crate，把 `impl` 移到类型定义所在 crate；对 `state_words`/`mutation_epoch`/`zone_at` 等跨 crate 方法，改为从权威 crate re-export 类型，或定义统一 trait 在调用 crate 实现。需架构判断，属"大范围修复"，**本轮未擅自修改**。

---

## 未发现缺陷的验收项（PASS）

| 项目 | 结果 | 证据 |
|---|---|---|
| 补丁 SHA-256 校验 | PASS（匹配 `121a975a...`） | `00_environment.txt` |
| `git apply --check` | PASS（干净） | 命令输出 |
| 补丁 pre-image blob 与 12G3 基线一致 | PASS（无错位） | 命令输出 |
| Python federation 回归 222 项 | PASS（skipped=1） | `01_python_federation.log` |
| 12D inventory check | PASS（44 owners/853 members/436 unclassified/10 hooks/853 unverified） | `02_12d_inventory.log` |
| 12N 专项测试 16 项 | PASS | `07_test_12n.log` |
| 清理 dry-run | PASS（reserve_met，92.9GB 空闲） | `00_environment.txt` |
| 环境/资源定位 | PASS（7950X3D/59.6GB/Steam YR/120席 fixture） | `00_environment.txt` |

---

## 未执行项（NOT RUN / BLOCKED，因 12O.1 阻断）

- Gate B：启动、规则加载、Battle/FFA smoke、300–1000 帧活动比较 — BLOCKED（无 binary）
- Gate C：确定性矩阵、指令 schedule、重启恢复、场景规则覆盖 — BLOCKED
- Gate D：120 席 8T/16T 18k/36k 压力、专项交界负载 — BLOCKED
- Gate E：性能统计与归因 — BLOCKED
- 所有 Rust 原生专项测试（native_lifecycle/cohort/region/effects 等）— BLOCKED（编译失败）
