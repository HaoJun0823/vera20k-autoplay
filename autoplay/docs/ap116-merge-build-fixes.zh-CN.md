# SkyLyn AP107–AP116 合并、编译与 13 局验证记录

本文档记录从 AP106 基线（`f298062f4e`）合入 AP107–116 补丁链、修复原生编译错误、编译产物、
以及 Break.mmx 固定 13 局同口径验证的完整过程。

## 1. 合并基线与应用结果

补丁包：`G:/Downloads/vera20k-autoplay-ap116-patch.zip`，取 `skylyn-ap107-116.mbox`
（`patch-verification.json` 声明的 AP106 基线正是 `f298062f4ed44d534b2e253d13f69216198dfe7e`，
与本地 HEAD 完全一致）。

```sh
git am --3way E:/Projects/_incoming_ap116/skylyn-ap107-116.mbox
git rev-parse HEAD^{tree}
```

10 个提交 AP107–AP116 全部干净应用，无冲突：

| 提交 | 说明 |
|---|---|
| `f93a591f37` | AP107: recognize managed mining receipts and protect startup capital |
| `c43467889a` | AP108: separate transient purchase permission from live stock duties |
| `c34fa7855e` | AP109: bounded incremental Muster investment from witnessed spare ground capacity |
| `00c4ff4c35` | AP110: preserve progressing exact native capture on temporary unknown access |
| `e76da6acfb` | AP111: align native-ready attack stock qualification and audit preflight rejections |
| `91f4dfbda6` | AP112: bind remote attack cohorts to actual same-target participants |
| `e9bd37f1f6` | AP113: bound favorable fronts by observed native execution progress |
| `e4ce2190d4` | AP114: isolate independent attack cohort dependencies and audit admission |
| `9601568f0e` | AP115: avoid no-op duty reconstruction and seek ledger history suffix |
| `b16440334c` | AP116: seal test provenance and verify cumulative control coverage |

合并后树哈希 `08c84013263d1a69c8ed13917c1d0bf7e3f95024`，与补丁包 `verified-trees.txt`
及 `patch-verification.json` 的官方目标树**完全一致**，工作树干净。

## 2. 工程门与编译错误修复

按补丁包 README 先运行：

```sh
python tools/skylyn_review/ap090_gate.py --report target/ap116-engineering-gate.json
```

补丁作者环境缺 cargo/rustc，`native_check` 与 Rust 测试阶段均 BLOCKED；本地首次真实编译暴露如下结果：

| 阶段 | 结果 |
|---|---|
| `python_review` | PASS（288 项） |
| `test_group_manifest` | PASS |
| `benchmark_tests` | PASS（32 项） |
| `core_tests` | PASS（377 passed） |
| `native_check` | FAIL → 修复后独立复检 EXIT=0 |
| `host_assist_tests` / `host_cohort_tests` / `host_withdrawal_tests` | FAIL（lib test 编译错误，见下文） |

### 修复 1：`vera20k-sim-runtime` 缺少 `slave_manager_state` 模块导出

**现象**：`native_check` 报 4 个错误，全部是 `crate::sim::slave_manager_state` 无法解析：

- `src/sim/control/observation.rs:627`：`pub state: crate::sim::slave_manager_state::SlaveState`
- `src/sim/control/observation.rs:1599`：`use crate::sim::slave_manager_state::ManagerState;`
- `src/sim/control/observation.rs:1615`：`use crate::sim::slave_manager_state::SlaveState;`
- `src/sim/strategy/assist/advantage.rs:12`：`use crate::sim::slave_manager_state::SlaveState;`

**原因**：`src/sim/runtime_crate/lib.rs` 通过 `#[path = "../mod.rs"] pub mod sim;` 加载 `src/sim/mod.rs`，
而 `slave_manager_state` 模块定义在 `vera20k-sim-world`（`src/sim/ecs_world/lib.rs:114`）。
AP107–116 在 runtime crate 的生产代码中首次新增了对 `crate::sim::slave_manager_state::*`
的引用，但 `src/sim/mod.rs` 未把该模块 re-export 出来（AP106 及以前只有 sim-world crate 内部引用）。

**修复**：在 `src/sim/mod.rs` 的 `// --- Passengers, transport, slaves ---` 段补一行：

```rust
pub use vera20k_sim_world::sim::slave_manager_state;
```

与 `src/sim/slave_manager.rs:139–141` 中已有的 `pub use vera20k_sim_world::sim::slave_manager_state::{...}`
来源一致。修复提交 `671f0c448f`，此后 `python -m tools.cargo_run -- check --locked -p vera20k-core --lib` EXIT=0，
且 `vera20k-sim-runtime` 的 6 个 `E0432/E0433` 测试编译错误一并消除。

### 未修项：`vera20k-sim-runtime` lib test 剩余历史编译错误

修复 1 后，工程门的 `host_*_tests` 仍因 lib test 编译错误失败，包括：

- `src/sim/strategy/assist/mandates.rs:2365`：`use crate::sim::miner::miner_state::{...}`（模块未导出）
- `src/sim/control/perception.rs:165/168`：`last_sighting(b, 5)` 少第 3 个 `u64` 参数
- `src/sim/production/manual_primary_tests.rs:45/58`：`find_factory(&sim, ...)` 使用旧 7 参数签名（现为 15 参数）
- 以及同组中的其余签名漂移错误

逐项核对 `git show f298062f4e:<file>` 确认：`perception.rs` 与 `manual_primary_tests.rs`
在 AP106 基线与 AP116 完全相同，属于上游重构后的历史测试漂移，**不是 AP107–116 引入**。
按项目契约与补丁包 README 要求（不删测试、不忽略断言、不擅改未触碰文件的历史问题），
未修改这些测试，作为独立基线修复任务记录；因此工程门最终状态为 `FAIL`，不能宣称工程门 PASS。

## 3. 编译产物

```sh
python -m tools.cargo_run --label ap116-match -- build --locked --profile fast -p vera20k-core --bin autoplay-match
python -m tools.cargo_run --label ap116-final -- build --locked --profile fast -p vera20k --bin vera20k
```

| 项 | 值 |
|---|---|
| benchmark 二进制 | `target/owned-worktrees/ae136fdc2a7d7d58/fast/autoplay-match.exe` |
| benchmark SHA-256 | `9922fb2c8e251a920fc55e41f7a0a3ef3d69811cb51beb6f9314909de0f92311` |
| 主程序（固定路径） | `target/owned-worktrees/ae136fdc2a7d7d58/fast/vera20k.exe` |
| 主程序 SHA-256 | `08d004906c979382ca6edca2ee605e19645fc26c1dedc4b9a446de4750f775b3` |
| 源码 stamp | `SKYLYN_REVISION = "AP-116"` |
| 收尾备注 | `cargo_run` 收尾调用 `reg.exe` 被沙箱安全策略拦截，编译本身 EXIT=0，产物完整 |

## 4. Break.mmx 固定 13 局验证

按补丁包 README 的命令，严格模式启动（要求 git 根目录干净、源码 stamp 为 AP-116）：

```sh
python -m tools.autoplay_benchmark run --suite dev \
  --stage-seeds 20762 20764 20772 20774 20778 20794 20815 20824 20826 20833 20843 20844 20845 \
  --strict-source --require-candidate AP-116 --ai-profile original \
  --binary <autoplay-match.exe> --source-dir . \
  --ra2-dir "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II" \
  --run-dir target/autoplay-results/ap116-dev120 --label AP116 --jobs 10

python tools/skylyn_review/ap116_break13.py --candidate AP-116 \
  --run-dir target/autoplay-results/ap116-dev120 --report target/ap116-break13.json
```

- 13/13 全部完成，benchmark EXIT=0，耗时约 39 分 38 秒。
- 审计状态：`READY_FOR_MANUAL_REVIEW`（13 verified，`missing/invalid/execution_error` 均为空；
  仅表示凭证完整，不代表行为或性能通过）。
- **结果：0 胜 / 13 负**，与 AP106 的 13/13 负一致；AP022 同 13 局为 **13 胜 / 0 负**。
- `observed_ticks_per_second_median = 68.47`（补丁包记录的历史同类参考：AP022 209.28 / AP106 97.12；
  非完全受控 A/B，且该字段包含整局墙钟时间）。
- 严格完成凭证 `strict-completion.json`：`source_head = 671f0c448f…`，
  `source_tree = 6355da81f5…`，`binary_sha256 = 9922fb2c8e…`，`manifest_sha256 = e012c601…`。

**结论**：AP107–116 补丁链在固定 13 局上未恢复 AP022 强度，仍是全部告负；
工程门因历史测试编译错误未通过。按 README 建议，应回传 `ap116-dev120` 目录与本报告，
由上游据此决定 AP117 的方向，不应直接续跑剩余 107 局。
