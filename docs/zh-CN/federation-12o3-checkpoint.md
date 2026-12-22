# Federation 12O.3 — CellClass / OverlayGrid identity 修复与 Gate A 复验

## 进度与基线

本轮以本地 Agent 实机 12O.2 报告、缺陷清单和原始证据为准。12O.2 patch 应用后 HEAD = `8cebc9e511`；已验证的额外修复 HEAD = `c0f8cb721d`。此前 11 个唯一失败通过 10 个；最终 native_lifecycle 24/24、native_region 5/5、native_server 7/7、native_cohort 8/9。生产 check、fast binary 与其它 Gate A 专项均通过（仅 12O.2 实机结果）。唯一未解为 `native_cohort_two_active_workers_match_serial_parallel_and_single_world_control`，Gate A 仍未通过。

累计补丁精确纳入 evidence 的 `24_extra_diff.patch`：receiver 的 House power census、test-only planning order pin 与 opposed fixture 的 pin 调用。12O.3 增量以已经含这些三处修改的 `c0f8cb721d` 为 pre-image，**不要重复应用额外修复**。

## 证据和根因

原始证据 `17_diag_ticks.log`：serial tick 3，worker0 的 Dummy coord 从原状态变为 (7,8)，cell_word=524295=0x80007，worker1 未发生相同写入。原判定为「真实 native fallback」尚未有 stamp 具体调用栈。源码揭示更直接的错误：

- `src/sim/world/native_residency.rs::native_worker_tests::bootstrap_at` 使用 `arena_fixture::flat_arena`，安装 32×32 全分配 terrain 与 navigation，不安装 OverlayGrid；`native_cohort::two_active` 左 Foot 从 (6,8) 向 (9,8) 移动，(7,8) 是真实已分配 Cell，不是 native table miss。
- `src/sim/movement/parallel_pass.rs` 的 Foot movement planning 在候选 head 查询 `crate_pickup_due`，它调用 `read_crate_mark_fields`。旧 `resolve_crate_mark_cell` 无条件要求 OverlayGrid 存在且覆盖，缺失即调用 `SharedCellDummy::stamp_coord`。因此实际存在的 Cell 可以被 overlay 投影缺失错误地重定向为全局 Dummy；甚至会把 Dummy 上残留的 crate 误认为真实格的 crate。
- `world/cell_content.rs::cell_overlay` 明确区分真实 Cell 身份和可选 OverlayGrid：真实 Cell 没有该 projection 时读默认 overlay，而 genuine Dummy 仍读取自己的 +0x44/+0x11E。直接给 fixture 补 OverlayGrid 并非纯粹修复：Foot neighbor 源会更新 retained counters、触发 overlay mutation_epoch，涉及真实写入，不应靠补 plane 后缩减审计。

本轮据此修正 `src/sim/crates.rs`。真实格身份只由 native canonical lookup 与已分配 terrain cell 确定；真实格无对应 overlay storage 时读取 (None,0)，原始 data 写不重定向到 Dummy（无真实存储可写，正常有 storage 的 raw 写不变）。真实 native table miss 继续 stamp Dummy、读写其保留的 overlay 字段；已有 OverlayGrid 正常行为与原版规则不变。未改动 cohort commit、access.dummy、navigation/mutation epoch 或任何验收断言；未引入 detached run/global Dummy 同步/清零/忽略。

新增 runtime 单测 `sim::crates::tests::crate_mark_real_cell_without_overlay_plane_does_not_stamp_dummy`：以 (7,8) 为真实格，预先给 Dummy 写入不同坐标和真实 crate identity/data，使误读能直接被检测；验证无 overlay plane、plane 不覆盖、实际 overlay 存在、真正未分配/非法 packed Cell 共四类路径。原有 90 tick serial / parallel / single-world 三向一致性测试保持原样。本轮源代码修复的是可独立确定的错误；仍需实机确认它是否解释全部剩余的 runtime 分歧。

## 本环境验证

- Python federation unittest: 222 tests OK。12D inventory：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified，未改变。
- 原始 ZIP 与已交付累计补丁重建 normalized baseline；实机额外 diff pre-image clean，纳入累计。生成增量和累计补丁，均执行 diff --check、reverse/forward 和逐文件 normalized byte checks。
- Rust runner 尝试运行新增单测：ZIP 工作树缺真实 Git metadata，preflight exit 128；此环境无 rustc/cargo。Rust 编译、单测、剩余 cohort 测试、生产构建在 12O.3 **NOT VERIFIED**。不能宣称 Gate A PASS。

## 本地 Agent — 仅复验 12O.3 Gate A

1. 在干净的 `c0f8cb721d` 工作树应用增量 `vera20k-federation-12o3.patch`。若从原始 12G3 开始恢复，则只使用累计 `vera20k-federation-12g3-to-12o3.patch`。二选一。记录实际 HEAD/status/SHA-256，先 `git apply --check` 后 `git apply`；禁止 --3way/--reject/reset/强制覆盖。保留上一轮 evidence。

2. 先进行现有项目 runner 预检并精准复验：

```sh
python -m unittest discover -s tools -p "test_federation*.py"
python tools/federation_12d_inventory.py --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib sim::crates::tests::crate_mark_real_cell_without_overlay_plane_does_not_stamp_dummy -- --exact --nocapture
python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort::tests::native_cohort_two_active_workers_match_serial_parallel_and_single_world_control -- --exact --nocapture
```

若新的直接回归或原 90 tick cohort 未通过，先停止后续 Gate A 扩大测试。抓取第一条真实 native condition：在 `SharedCellDummy::stamp_coord` test-only 诊断中仅对当前 worker Dummy 目标坐标 (7,8) 记录调用栈，并记录发生 tick、线程、canonical identity、terrain 是否 allocated、overlay 是否覆盖、Dummy before/after，以及 journal.access flags。不要长期保留诊断代码，不要只给 unwrap backtrace。若 stamp 来源不是 crate resolver 或出现真正 native miss，遵循现有全局 custody/reconciliation 设计，不能静默吞掉、脱离、统一或重写 Dummy；返回最小复现与真实栈，必要时再划定独立 12J 子目标。同时不把已知失败改成预期结果。

3. 精准测试通过后，完成受影响 crate 回归与全部 Gate A：

```sh
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib sim::crates::
python -m tools.cargo_run -- check -p vera20k-sim-runtime
python -m tools.cargo_run -- check -p vera20k-sim-runtime --features region-authority
python -m tools.cargo_run -- check -p vera20k-core --features region-authority
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_planning_token_order_survives_split_merge_and_rejects_unproven_custody
python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort
python -m tools.cargo_run -- test -p vera20k-authority --lib native_lifecycle
python -m tools.cargo_run -- test -p vera20k-authority --lib native_region
python -m tools.cargo_run -- test -p vera20k-authority --lib native_server
python -m tools.cargo_run -- test -p vera20k-authority --lib native_acceptance
python -m tools.cargo_run -- test -p vera20k-sim-bridge --lib --features region-authority region_authority_overlay_epoch_tracks_mutators_and_sync
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_map
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_region_combat
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_region_effects
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority canonical_animation_plans
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_superweapon_audit
python -m tools.cargo_run -- test -p vera20k-sim-radiation --lib --features region-authority regional_radiation_decay
python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-native-server
python -m tools.cargo_run --resolve vera20k-native-server --profile fast
```

每条测试必须实际命中（0 tests 不算 PASS）。期望 native_cohort 9/9，native_lifecycle 24/24，native_region 5/5，native_server 7/7；目标是既有 11 项全部通过且没有新增失败。记录 stdout/stderr、exit code、实测测试数量、实际 binary 路径和 SHA-256、额外修改 diff 和新 HEAD。Gate A 未全通过时禁止 Gate B–E 与 120 席压测；Gate A 全通过后返回证据，下一轮才推进 Gate B smoke。
