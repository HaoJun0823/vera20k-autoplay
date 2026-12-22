# SkyLyn AP100–AP106 合并、编译与修复过程记录

本文档记录从 AP099 + 上游 main 合并版本 (`0617e28b98`) 合入 AP100–AP106 补丁链、
解决编译与测试问题、到运行 120 局 dev 基准的完整过程。所有修复均标注原因、位置与验证结果。

## 1. 合并基线与应用顺序

五个补丁包首尾相接，正好构成一条从当前 HEAD 出发的连续链：

| 顺序 | 包 | 基线 | 提交 |
|---|---|---|---|
| 1 | `vera20k-autoplay-ap100-patch.zip` | `0617e28b98`（AP099 + upstream/main） | SkyLyn AP100: pin native regression evidence and revision diagnostics |
| 2 | `vera20k-autoplay-ap101-patch.zip` | AP100 | SkyLyn AP101: separate engineer access interruption from danger retreat |
| 3 | `vera20k-autoplay-ap102-patch.zip` | AP101 | SkyLyn AP102: bound covered open-stock quota downshifts and retain negative local timing |
| 4 | `vera20k-autoplay-ap103-patch.zip` | AP102 | SkyLyn AP103: forecast observed opponent capacity and prepare affordable counters |
| 5 | `vera20k-autoplay-ap104-106-patch.zip` | AP103（mbox，3 条独立提交） | AP104 / AP105 / AP106 |

应用方式：`git am` 逐包顺序应用，7 个提交全部干净通过，无冲突。
`git am --3way` 用于 AP104–106 的 mbox。

最终 HEAD `bc60e7766f` 的树哈希为
`b46d684c394aff55405fff1f73920996c4f0264c`，
与 AP104–106 README 声明的 AP106 目标树完全一致。运行时标识 `SKYLYN_REVISION = "AP-106"`。

## 2. 首次工程门与编译诊断

按 AP104–106 README 先跑工程门：

```sh
python tools/skylyn_review/ap090_gate.py --report target/ap106-engineering-gate.json
```

结果 `Engineering: FAIL`，三个 native 阶段中：

- `python_review`：PASS（Python 审计测试全过，AP106 声明 274 项）
- `native_check`：PASS（`vera20k-core --lib` 检查通过）
- `core_tests`：FAIL（356 passed / 1 failed，见修复 4）
- `host_assist_tests`：FAIL（0 tests，见修复 1）

同时编译主程序与 benchmark 二进制时发现两处真实编译错误（见修复 2、3）。

## 3. 修复过程

### 修复 1：测试组 cfg 缺失（影响 21 个文件 / 39 处测试模块）

**现象**：`host_assist_tests` 报 `error: no test matched`；
`python -m tools.group_tests check` 报 7 个测试模块 "belongs to tests_sim_p_s but names no group"。

**原因**：本项目用测试组机制（`tools/group_tests.py` + `src/test_group_cfgs.rs`）：
每个测试模块需声明 `#[cfg(all(test, tests_<group>))]`，由 build script 按组发出 cfg。
AP100–106 新增/修改的测试模块（如 `opponent_forecast::tests`、
`regional_advantage::ap105_tests`、`regional_advantage::ap106_tests`）
只写了 `#[cfg(test)]`，没有组 cfg，导致 `cargo_run` 的组推断与实际源码不一致。

**修复**：执行仓库官方工具

```sh
python -m tools.group_tests tag
```

输出 `39 test module attributes changed`，涉及 21 个文件，仅把 `#[cfg(test)]`
改为 `#[cfg(all(test, tests_sim_p_s))]` 等组属性，不改动任何生产代码。
修复后 `python -m tools.group_tests check` 无输出（全部合规）。

### 修复 2：`build/tests.rs` 调用 `scatter_blockers` 少两个参数

**编译错误**：`error[E0061]: this function takes 5 arguments but 3 arguments were supplied`

位置：`src/sim/strategy/assist/build/tests.rs:434`

```rust
scatter_blockers(&obs, &mut out, &[77, 78]);
```

而 `src/sim/strategy/assist/build.rs:1242` 的签名为：

```rust
fn scatter_blockers(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,blockers:&[u64])
```

**修复**：补上空的 `AssistBrain` 与 `&rules`：

```rust
let brain = AssistBrain::new(0xC1EA);
scatter_blockers(&brain, &rules, &obs, &mut out, &[77, 78]);
```

语义说明：该测试验证 "production-only 不派单位移动"；空 brain 没有 census / site_jobs，
`clearable_unit` 必然返回 false，out 保持为空，正好符合断言意图。

### 修复 3：`micro.rs` 缺 `FogStateFixtures` trait 导入

**编译错误**：`error[E0599]: no method named 'reveal_cells_for_owner' found for struct FogState`

位置：`src/sim/strategy/assist/micro.rs:1538`。
该方法定义在 `src/sim/vision_fixtures.rs:26` 的 `pub trait FogStateFixtures` 上，
需要 trait 在作用域内才能调用。

**修复**：在 `micro.rs` 的 `mod tests` 中补一行：

```rust
use crate::sim::vision_fixtures::FogStateFixtures;
```

修复 2、3 后 `vera20k-sim-runtime --lib "sim::strategy::assist::"` 编译通过（此前 2 个错误归零）。

### 修复 4：AP091 遗留 authored 测试断言与既有 Defense 契约冲突

**现象**：`crates/skylyn-core/src/assignment/tests.rs:405` 失败：

```
assertion failed: !d.allows(2, s.lease, true, step(Action::Move, Local::Rally))
```

**诊断**：`assignment.rs:73–76` 的 `contract()` 对 `L::Defense` 目标会
`goals.push(L::Rally)`，即 Rally 本来就是 Defense duty 的合法 fallback goal。
`allows` 返回 `true` 是既有设计（AP077 就有，AP091/AP100–106 均未改 `assignment.rs`）。
该断言由 AP091 补丁引入，作者环境无 cargo/rustc，从未实际运行过。

**修复**：把 `assert!(!d.allows(...))` 改为 `assert!(d.allows(...))` 并加注释说明契约来源。
验证：`vera20k-skylyn-core --lib` **356 passed, 0 failed**。

### 补充：生成本地零售 INI fixture

`sim-runtime` 的许多回归测试依赖 gitignored 的 `ini/` 目录。工作树此前无 `ini/`，
38 个测试因 "retail fixture required" / "the repository's own rules" 失败。
按 `tools/README.md` 用仓库自带工具从本机零售安装生成（机器本地数据，不入 git）：

```sh
python -m tools.cargo_run -- build --bin extract-ini
python -m tools.cargo_run --resolve extract-ini --profile debug
<extractor> "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II"
```

结果：`Extracted 29 files to ini/`。

### 已知未修项：`sim-runtime` assist 测试中的 46 个历史断言失败

生成 `ini/` 后，`vera20k-sim-runtime --lib "sim::strategy::assist::"` 为
**744 passed / 46 failed**（编译已通过）。逐项核对表明：

- 失败名单绝大部分是旧测试（`orders::tests::*`、`build::tests::ap020_*` 等），
  集中在 `0617e28b98`（AP099 + 上游 164 commit 合并）之后的行为漂移；
- 典型例子 `asset_ops.rs:805` 的 `capture_travel_penalty(Some(Value::Yard),0)` 期望 0，
  但 `d.saturating_sub(40)` 在 `d=0` 时返回 `-40`（有符号饱和减法只在超出 `i32::MIN` 时饱和），
  从而得到 `-1800`。该函数在 AP099 基线 `0617e28b98` 中完全相同，
  属于基线遗留而非 AP100–106 引入；
- 工程门脚本 `ap090_gate.py` 的 `host_assist_tests` 使用 `-p vera20k-core`，
  该包并不包含 `sim::strategy::assist::` 的单元测试，因此一直以 0 tests 报错，
  这些失败直到本次真正编译运行 sim-runtime 测试才暴露。

按项目契约"find the cause of a failure in a file you didn't touch"，
这些不属于本次 AP100–106 改动引入的断言失败未逐个改动，作为独立基线修复任务记录。

### 其他构建备注

- `cargo_run` 的 label 不可复用；同一 label 第二次调用会以
  `Label already exists` 拒绝，因此 benchmark 二进制另用 `ap106-final-match` label。
- 编译期间若并发修改源码，`cargo_run` 会以
  `Source changed during Cargo; result is not a labeled validation` 拒绝标记；
  所有最终二进制都在源码稳定后重编并标记成功。
- 收尾步骤偶发 `reg.exe` 被安全策略拦截，不影响编译产物。

## 4. 最终编译与验证产物

| 项 | 值 |
|---|---|
| 主程序 label | `ap106-final` |
| 固定路径 exe | `target/owned-worktrees/ae136fdc2a7d7d58/fast/vera20k.exe` |
| 主程序 SHA-256 | `e16f956151a37fd4bc666b083f48185dcb49dd4a4caf2367bb75e362fed18a30` |
| benchmark label | `ap106-final-match` |
| benchmark 二进制 | `target/owned-worktrees/ae136fdc2a7d7d58/fast/autoplay-match.exe` |
| benchmark SHA-256 | `dfb72393e6b86af7acea8e94f06569fc21df9e2fb7b5c90ad6b11d0d2cc029c2` |
| `vera20k-skylyn-core --lib` | 356 passed, 0 failed |
| Python 审计测试 | 274 项通过（AP106 声明） |

## 5. 120 局 dev 基准（与 AP022 同口径）

命令（dev manifest `e012c601…`，120 seed，hard / 10000 credits / 200000 ticks /
512 per-frame / 3600 秒墙钟，jobs 10，`--ai-profile original`，`--require-candidate AP-106`）：

```sh
python -m tools.autoplay_benchmark run --suite dev --require-candidate AP-106 \
  --ai-profile original --binary <autoplay-match.exe> --source-dir . \
  --ra2-dir "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II" \
  --run-dir target/autoplay-results/ap106 --label AP106 --jobs 10
```

第一次运行（`target/autoplay-results/ap106`）结果：

- **0 胜 / 119 负 / 1 超时**，120/120 全部完成，benchmark exit=0，耗时约 1 小时 32 分。
- 这是**严重回归**：AP022 历史同口径为 96/120 胜，AP106 README 的验收门槛是
  ≥61 胜；AP106 远低于门槛。
- 验收器 `ap106_acceptance.py` 返回
  `INVALID_RUN_EVIDENCE: wrong or missing tracked_diff_sha256 in run.json`。
  原因是验收器要求 `tracked_diff_sha256 = sha256(b"")`（干净工作树），
  而该次运行时工作树含本次 24 个未提交修复文件。
- 按项目契约不篡改 receipts，因此先提交全部修复（commit `81bda4f28a`，
  源码树已干净、二进制 SHA-256 不变），再在
  `target/autoplay-results/ap106-valid` 重跑 120 局以获得有效证据。

第二次运行（`target/autoplay-results/ap106-valid`）：

- 结果同样为 **0 胜 / 119 负 / 1 超时**，120/120 完成，benchmark exit=0，耗时约 1 小时 32 分。
- 验收器仍报 `INVALID_RUN_EVIDENCE`（`tracked_diff_sha256 = bf6e60e4…`）。
  根因：本次运行期间编辑了本文档，导致 `git diff --binary HEAD` 非空——
  验收器要求整个运行期间工作树保持干净。这属于证据采集流程问题，不是对局结果问题。
- 因此提交本文档后，在 `target/autoplay-results/ap106-final` 做第三次运行，
  运行期间不改动任何受跟踪文件。

第三次运行（`target/autoplay-results/ap106-final`，运行期间工作树保持干净）：

- `ap106_acceptance.py` 给出 **`STRENGTH_BELOW_TARGET`**（证据有效，非 `INVALID_RUN_EVIDENCE`）：
  - `expected_cases = 120`，`completed = 120`
  - `verified_wins = 0`（门槛 61），`strength_threshold_met = false`
  - `outcomes = {lost: 119, timeout: 1}`
  - `missing_seeds / invalid_evidence_seeds / execution_error_seeds` 均为空
  - `source_head = 5df2520bf3f5…`，`binary_sha256 = dfb72393e6b8…`
- 这是三次独立运行一致的结果。

**结论**：三次独立实测均为 0/120 胜，与 AP022 的 96/120 形成全局性翻转。
AP100–AP106 补丁链未能恢复 AP022 强度，当前版本不具备实战可用性；
需回到上游合并点重新定位退化来源（AP099 基线本身、上游 164 commit 或策略链）。
`performance = NOT_ASSESSED`、`manual_observation = PENDING`：强度门失败，
性能与肉眼观察未进入评估。
