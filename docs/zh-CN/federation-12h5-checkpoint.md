# 12H.5 — Closed residency at the execution barrier

基于上轮 12H patch 的继续开发，仍在 12H reference/associated-state 阶段。`12H.5` 是本轮为便于交接采用的增量编号。12G.3 输入是无 Git 历史的源码 ZIP，真实 upstream HEAD 暂不可核验；无 PR、无 push，也未改变正式服务器默认执行路径。

## Changes

- 公共 `federation_residency_registry_gate`：规划、真实零帧迁移、执行准入、执行回执共同使用已知的全局 owner gate（非 EntityStore identity、TeamRoster、sound/auto-death/wave、hidden/air/reservation）、本地 Cell pointer 与外部 manager owner 守恒检查；未消费的本地或同步命令队列也明确禁止跨驻留。没有伪造全局 registry 或复制其调度逻辑。未知全局 owner 仍待分类。
- `NativeCohortCoordinator`：允许 reference-aware plan 中与活跃实体存在传递闭包的 suspended Foot。悬置行的旧物理坐标不是一个独立地理 home；要求无 Logic/Display、无实际 Cell list、Ground、非 pending-delete；整个连通分量必须有活跃本地 anchor。两侧 frame 不允许 liveness 变更，不允许直接给 suspended member 发 Move，不允许悬置行独立执行或丢失引用闭包。
- `CohortPlan`：地理 plan 绑定原始有序 Move 命令与完整原生 Foot 观测（与 lane 无关）；relocation/admit 检查同前沿状态没有变化。命令必须属于下一帧，禁止未来队列。低层显式 DynamicReach plan 仍由 fixture caller 提供完整 reach，但 wrapper 也遵守 next-frame/live-owner gate。`CohortTicket` 绑定实际 lane Foot frame、关系清单及路由过的命令；worker 开始前验证，不接受迟到替换或省略。
- 重驻留前针对 committed frontier 额外检查 session、stable/numeric census、native PathGrid/Zone、将要活跃的全局 Dummy 和完整 Cell plane。预检失败不移动实际行、不污染 coordinator；首次成功迁移或 admission 才固定初始 identity/session/static-navigation/dummy certificate。迁移后要求本地 reference kind 确实解析为 Entity，no-op 不可伪报 Cell route；receipt 重验本地闭包与活跃 anchor 后才可原子 publication。

## Validation targets

新增 Rust tests（未运行）：

- `suspended_relationship_follows_live_anchor_without_leasing_stale_location`: 未锚定、直接 Move 拒绝；真实 native suspended+active row 迁至目标 lane，期望经过真实 audited frame 及 publication。
- `queued_input_and_preflight_census_mismatch_reject_before_relocation`: stale identity/Foot certificate 与待消费命令拒绝，且实际行、前沿及 poison 不变。
- `native_cohort_two_active_workers_match_serial_parallel_and_single_world_control`: 同 2 区切分，两个实际 worker 各有一个实体，90 帧分别串行调度与并行 dispatch；每个 worker 必须实际移动并产生 native Cell writes，比较每帧真实 Foot/双区 canonical raw/list、以及单世界 pose/nav/raw/list 对照。未放宽既有 native occupancy audit gate；若 audit 发现不可证明的全图依赖，测试应失败，不能静默退化为一个 cohort 后宣称并行成功。
- `native_cohort_late_receipt_failure_poisoned_without_partial_publication` 增加实际 receipt 缺失 relationship row 的注入，期望拒绝整帧且 sticky poison。原跨 seam 测试保留。

已执行 `python -m unittest discover -s tools -p 'test_federation*.py'`：206 通过；`python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json`：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified。Python 不是此次新 Rust 逻辑的运行证明。`python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort`：因 ZIP 无 `.git` 在发现 worktree 阶段失败，环境内也无 `cargo`/`rustc` 可执行文件。无 Rust 编译、运行、吞吐或延迟结论。

## Open gates

12H 尚未整体验收：需要真实 Git checkout 与 toolchain 验证 `native_worker_tests` / `native_cohort`，若双活跃组出现跨域/unbounded occupancy read、全局 Dummy 变更或 retained queue，定位实际 read/write source 并建立确定性 contract（不能跳过审计）。悬置支持仅为 reference-closed、ground、liveness 静止 fixture；unlimbo、死亡、新生、建筑、air/bridge/hidden 与非 EntityStore object、TeamRoster/全局 registry writer 仍无迁移/执行契约。House/AI、全局 Command queue / IDs 的完整 authority 仍按原计划留到后续阶段。完整地图和 Foot census 是 correctness oracle，不是生产热路径或性能证据。

继续收口剩余 12H 分类 / registry 屏障，再推进 12I、12J 等。保留 12O 集中 Rust 回归、120-seat 8T/16T serial/parallel 同分区与单世界对照的原始安排。
