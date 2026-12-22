# 12O.2 Gate A 原生运行时缺陷复验 — 缺陷清单

日期：2026-12-22 (GMT+8)
工作树：`E:/Projects/vera20k-federation-12g3`
基线 HEAD `af24d5adc0` → 12O.2 补丁 `8cebc9e511` → 额外修复 `c0f8cb721d`

## 摘要

- 上一轮 11 个唯一失败测试：**10 个已修复并通过**，1 个剩余（12J 类）。
- 12O.2 补丁 + 3 处额外修复引入 0 个新编译错误；所有生产 check 与 binary 构建 PASS。
- 剩余 1 个缺陷不在 12O.2 安全修复范围，已保存真实证据，未放宽校验、未删断言、未伪造成功。

## 已修复（10/11）

| 原失败 | 修复来源 | 复验结果 |
| --- | --- | --- |
| 6× handoff planning-token 分歧 | 12O.2 补丁（PlanningToken 归属/顺序证书/共享 digest） | native_lifecycle 24/24 PASS |
| native_server_restart_retains... | 12O.2 补丁（真实 BaseUnit/Side fixture） | native_server 7/7 PASS |
| native_global_hard_ai_and_diplomacy... | 12O.2 补丁（Side/Allied/BaseUnit） | native_lifecycle 24/24 PASS |
| native_lifecycle_mobile_output_retains_begin_identity | 12O.2 补丁（WeaponsFactory/ExitCoord + 明确诊断） | native_lifecycle 24/24 PASS |
| native_lifecycle_sale_releases_both_cell_owners... | 12O.2 补丁（TESTB Buildup catalog） | native_lifecycle 24/24 PASS |
| native_cohort_opposed_moves...（12O.2 新暴露） | 额外修复：fixture 先 pin 单一来源证书 | native_cohort 该测试 PASS |

## 剩余缺陷（1，12J 类）

### 12O.2-DEF-01 — native_cohort_two_active_workers... 并行 Dummy stamp 分歧

- **状态**：CONFIRMED，未修复（超出 12O.2 范围）
- **测试**：`native_cohort::tests::native_cohort_two_active_workers_match_serial_parallel_and_single_world_control`
- **失败**：`called Result::unwrap() on an Err value: "global Dummy changed in parallel cohort"`（native_cohort.rs:1022）
- **复现**：`python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort::tests::native_cohort_two_active_workers_match_serial_parallel_and_single_world_control -- --exact`
- **证据**：`08_authority_native_cohort.log`、`09_retry_two_workers.log`、`13_diag_dummy.log`、`14_diag_backtrace.log`、`15_diag_detached.log`、`17_diag_ticks.log`

**真实 native condition（诊断链）**：
1. 12O.1 时该测试失败于 `Foot precheck requires playfield bounds`；12O.2 补丁的 receiver playfield 继承修复后，测试前进到 frame 执行。
2. serial 路径 tick=3，worker0（left foot）的 audited frame stamp 了共享 fallback Dummy 的 coord `(x=7,y=8)` → cell_word `0x80007`（诊断 `DIAG_DUMMY`：`after=[524295,0,...]`）；worker1（right foot）未 stamp。
3. `commit` 的并行 cohort 检查要求所有 leader 的 `after_dummy` 一致（因 Dummy 是全局共享状态），故拒绝。

**根因归属**：这是原版 `MapClass::Get_CellClass` 在 overlay 查找 miss 时对进程全局 Dummy 的合法副作用。在真实单进程多 worker 中 Dummy 是单一共享对象；并行 cohort 中各 worker 持有独立 Dummy 副本，worker0 的 stamp 未传播给 worker1，导致全局状态视图分歧。需要 12J reconciliation（dummy 写传播/协调或并行阶段禁止该查询），不是编译/API/fixture 派生问题。

**为何不在 12O.2 修复（已实测排除的浅方案）**：
- 用 `detach_cell_dummy` 包裹 frame → 触发 `master_frame.rs:324` debug_assert「a simulation frame ran inside a detached run of its Dummy」，因 frame 的 Dummy stamp 被明确定义为真实模拟状态（`15_diag_detached.log`）。
- 在 commit 忽略/同步 Dummy 分歧 → 等于放宽并行 cohort 的全局状态守恒校验，违反 checkpoint 禁止项。
- 两者均被排除；不改测试期望、不伪造成功。

**影响**：Gate A 未全通过；按用户要求第 6 条不进入 120 席压力测试。该缺陷建议归入 12J 后续周期。

## 额外修改 diff（相对 12O.2 补丁提交 8cebc9e511，commit c0f8cb721d）

三处，均为 12O.2 范围内已证实根因的最小修复：
1. `src/sim/world/native_residency.rs` receiver：`*b.power_states_mut_for_test()=a.power_states().as_map().clone();` —— 复制 House power census，修复 2 个 power 分歧 handoff 测试（证据：DIAG_POWER 显示 lane0 有 4 个 House power 记录、lane1 无）。
2. `services/sim-server/src/native_cohort.rs`：新增 `#[cfg(test)] pin_planning_order_for_test`（从单一来源建立并锁定证书）。
3. `services/sim-server/src/native_cohort.rs` `opposed()`：`move_foot` 前调用 pin，使 fixture 迁移 token 时携带真实初始 order，修复 12O.2 新暴露的 certificate rejection。

无删除断言、无放宽校验、无改原版规则、无伪造成功。
