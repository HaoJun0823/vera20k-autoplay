# 12O.3 缺陷与处置记录

## D1（已修复）上游累计补丁漏改调用点

- 现象：`python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib sim::crates::tests::crate_mark_real_cell_without_overlay_plane_does_not_stamp_dummy -- --exact --nocapture` 编译失败，2 × E0061。
- 位置：`src/sim/crates/runtime.rs:103`（`remove_crate_overlay_from_cell`）与 `:188`（`remove_pickup_crate`）。
- 原因：12O.3 把 `resolve_crate_mark_cell` 的 `overlays` 形参删除，但这两个调用点仍传 `overlay_grid.as_ref()`。累计补丁只含 `src/sim/crates.rs`，未含 `runtime.rs`。
- 处置：删除两处多余实参；其余逻辑保持不变。完整 diff：`25_extra_diff.patch`。修复后新增回归 1/1、crates 模块 68 passed、三条生产 check 0 errors。
- 影响：这是编译阻塞，不涉及原生所有权或全局状态守恒语义放宽。

## D2（命令级，非源码）checkpoint 的 `--exact` 使 planning token 过滤器 0 tests

- 现象：checkpoint 第 10 条命令给短名 `native_planning_token_order_survives_split_merge_and_rejects_unproven_custody` 且带 `--exact`，libtest 0 passed / 5092 filtered，runner 以 exit 101 拒绝。
- 原因：该测试全名为 `sim::world::native_residency::native_worker_tests::native_planning_token_order_survives_split_merge_and_rejects_unproven_custody`；`--exact` 要求全名匹配。
- 处置：用全名重跑，1 passed（日志 `10b_planning_token_exact.log`）。`10_planning_token.log` 原样保留，未改断言、未标记预期失败。

## D3（命令级，非源码）checkpoint 的 `--exact` 阻止测试分组 feature 推断

- 现象：新增回归带 `#[cfg(tests_sim_c_g)]`；`tools.cargo_run` 在参数含 `--exact` 时不自动推断 `test-focus` / `tests-sim-c-g`，若不显式给 feature 则该测试不参与编译。
- 处置：以 `--features test-focus,tests-sim-c-g` 显式启用，1 passed（日志 `04b_new_regression_exact_featured.log`）。这与 D1 编译错误先后出现，两份日志均保留。

## D4（观察，非本轮回归）group_tests advisory

- `tools.group_tests check` 报告 14 个测试模块 out of step，首个为 `src/app/federation_play_client.rs:470` 未命名分组。上一轮 12O.2 日志中同样存在，与本轮改动无关，未在本轮处理。

## 未发生项

- 未出现 Dummy 分歧；未抓取 `SharedCellDummy::stamp_coord` 调用栈（checkpoint 条件未触发）。
- 未放宽原生所有权、custody 证明或全局状态守恒检查；未引入 detached run、全局 Dummy 同步/清零/忽略。
- 未运行 Gate B–E 或 120 席压力测试。
