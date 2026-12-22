# 12O.2 — Gate A 原生运行时缺陷修复

## 基线

本机 12O.1 实机报告、缺陷清单与 28 个 evidence archive 条目表明：
- HEAD `af24d5adc0`（12N `e06b56f8fd` + 12O.1 增量补丁），附件内实际应用补丁 SHA-256 与交付一致：`e9d9f20679934c8f2b28bf9b332f159e26b36abd649abeb3b3bcfdfeb1fc7f79`。
- 三条生产 check、12O.1 直接回归、native server fast build 均实机 PASS。原 16 个编译错误全部消失。
- 13 个失败实例（11 个唯一测试）：6 个交接测试（8 个失败实例）、其余 5 个测试各失败一次。Gate A 整体仍 FAIL，Gate B–E 未运行。
- 保留全部 12O.1 校验。此轮修复运行时缺陷；没有启用无条件 test-support、移除失败断言、伪造成功、改写原版 gameplay 规则或调整压力验收门槛。

## A. PlanningToken 原生归属 (6 unique / 8 reports)

实际根因：`PlanningState::register_token` 由 Techno 构造的原生所有者创建；这些 token 不是跨 worker 的共享复制数据。`federation_relocate_related_foot` 原先迁移了实体、外部 manager、Cell、Logic、Display，却遗漏了 PlanningToken 注册表。源 worker 留下悬空 token，目标 worker 缺少自己的 token；直接把完整 planning hash 当成共享 owner 比较导致 handoff 报 planning diverged。

修复：
1. 在 PlanningState 所有者中增加 idle-token 审核与 preflighted local subsequence 安装。活动 node/path、charge、待发布命令以及暂态编辑必须拒绝，不清理、不忽略。这不是活动 Planning 图的迁移实现。
2. 观察真正 constructor token order；初始 order 必须有单一来源，若已分布在多个 worker 且没有先前证书则拒绝，绝不按 stable-ID 或 worker 顺序猜测。检查 slots/positions/count、重复 token 与真实 resident actor。
3. Coordinator 维护唯一的原始 order 证书；按真实 actor assignment 分配该全局序列的子序列。处理前确认原序列覆盖全部 token 且每个 lane 顺序正确，处理后验证本地归属/顺序，跨 frame 验证未改变。零 turn resume 从唯一 leader 的真实 order 恢复证书。
4. Handoff 保留所有其他 shared digests、House/session/production/global/RNG/Dummy 比对；planning 原 digest 仅替换为 **idle-only shared cursor digest**，token membership/order 另用完整证书在 handoff 前、合并后严格比对。普通全世界 state hash 仍包含完整 planning 原始数据。Parked workers 必须没有 token，原全快照不变校验仍保留。
5. 测试专用单 Foot receiver 也转移该行的 token，避免 fixture 自己制造悬空记录。

新增 `native_planning_token_order_survives_split_merge_and_rejects_unproven_custody`：真实构造两个 token，把首个 token 迁到另一 lane，验证合并恢复原注册顺序（append 或 stable-ID 重建不作为契约）；拒绝无证书的 split、重复/丢失 token，且拒绝 active graph，不改变失败前 hash。现有 6 个 handoff 测试原断言全部保留。

## B. 五个剩余失败

| 测试 | 修复及实际依据 |
| --- | --- |
| native_cohort_two_active_workers_match_serial_parallel_and_single_world_control | Fixture receiver 只复制 WorldMap，不复制 Simulation 自身 playfield_bounds/size_height。Foot precheck 明确需要这两个合法输入；receiver 在 bootstrap 时继承实际值，同时 bootstrap 绑定独立 Dummy。 |
| native_global_hard_ai_and_diplomacy_match_direct_native_frame | synthetic Americans 未定义 Side：native civilian 判定将缺 country_side 与缺 Civilian side 的 None 等同。加入真实 Allied=Americans / Side=Allied；fixture 的唯一 Foot 是可部署 MCV，给 Rules General 配置 BaseUnit=TESTM，使 stock short-game survival 正常，仍启用真实 defeat/ALLY/AI gate。 |
| native_server_restart_retains_exact_native_commit_and_pending_reservations | 同一个 global_fixture 的短局 BaseUnit 缺失，MCV-only House 被原版 elimination gate 判负；修正真实 fixture 的 BaseUnit，而非解除 server 的 active-seat 限制或重放检查。 |
| native_lifecycle_mobile_output_retains_begin_identity | TESTF 原来只是 Factory=UnitType，缺 WeaponsFactory=yes 和合法 ExitCoord，走 generic dock/失败清理而不是 land factory exit。配置真实测试工厂出口（640,128,0 leptons，离开 2x2 基座），继续断言同一 Begin ID 真实 Unlimbo；仅使缺失 token 错误给出更明确的诊断，不允许重造 ID。 |
| native_lifecycle_sale_releases_both_cell_owners_before_id_retirement | 无零售 SHP 的资产测试没有绑定 TESTB 的 Buildup；SellBack 无 Buildup 时不会启动普通建筑出售。使用仓库既有 test-only asset catalog seam 设置 [0,25,2] control，断言 Buildup 存在，原实际销售/退休/两区占用检查不变。 |

其中 A 组和 playfield 缺陷可由源码直接确定；其余 fixture 原因是根据原生 gate/exit/refund/sale 路径与 panic 的一致性做出的修复判断，仍必须在本机实测确认。全部 11 个旧失败测试保留，不允许更改期望为失败结果。

## 当前环境验证

- 12O.1 附件的实际应用补丁 SHA-256 与当前上一轮交付完全相同。
- Python `python -m unittest discover -s tools -p "test_federation*.py"`：222 tests OK。
- 12D inventory：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified，原基线未改变。
- Rust runner 尝试 check 时因 ZIP 派生源码缺真实 Git metadata preflight exit 128；环境无 rustc/cargo。新增及修复后的 Rust 行为均 NOT VERIFIED；不能把 11 项旧失败视为已消失，可能需要根据真实后续诊断再迭代。
- 12O.1 实机 PASS 的构建和既有回归需要重新复测（源已变更），Gate A 不提前标为通过。

## 本地 Agent 复验

只应用 12O.2 增量于干净的 `af24d5adc0` 本地工作树，或用累计补丁于原始 12G3；不要叠加两份。保留当前 12O.1 的 evidence，记录 HEAD、status、补丁 hash。先 `git apply --check` 再 `git apply`，不用 --3way/--reject/reset/强制覆盖。

按原 AGENTS 的 cargo runner 和共享 build lock，先做预检与 compile：

```sh
python -m unittest discover -s tools -p "test_federation*.py"
python tools/federation_12d_inventory.py --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- check -p vera20k-sim-runtime
python -m tools.cargo_run -- check -p vera20k-sim-runtime --features region-authority
python -m tools.cargo_run -- check -p vera20k-core --features region-authority
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_planning_token_order_survives_split_merge_and_rejects_unproven_custody
```

优先复验当前 11 个唯一失败：
```sh
python -m tools.cargo_run -- test -p vera20k-authority --lib native_lifecycle
python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort
python -m tools.cargo_run -- test -p vera20k-authority --lib native_region
python -m tools.cargo_run -- test -p vera20k-authority --lib native_server
```

对剩余失败用完整 test path + `-- --exact --nocapture` 单独重跑，记录第一条不满足的实际 native condition（不要只返回最终 unwrap panic）。若全通过，再执行 12O.1 checkpoint 中其余所有 Gate A 命令，尤其 native_acceptance、native_map、native_region_combat、native_region_effects、canonical_animation_plans、native_superweapon_audit、regional_radiation_decay、bridge epoch 和生产 `build --profile fast -p vera20k-authority --bin vera20k-native-server`。每个测试必须实际命中；0 tests 不算 PASS。

若新出现 owner 分歧，保留该 owner 的实际 state/census，不许从 shared 比对中直接删除：明确其 owner、归属与独立守恒证明。若 active Planning 图出现，仍拒绝进入仅支持 idle tokens 的 12H；不要清空图。若 fixture 仍发生 seat defeat、mobile refund 或 sale 不推进，采集实际 HouseTracking/Factory/ExitArm/Mission、admitted outcome 与 ID 变化，不跳过原生 gate。允许在 12O.2 范围内修复新的已证实阻塞，但报告额外 diff 和复验结果，保留原失败测试。

返回完整 stdout/stderr、exit code、旧失败对照、真实测试数量、额外 diff、binary 路径/SHA 及 12O.2 缺陷清单。Gate A 未全部通过时严禁 Gate B–E/120 席压力。Gate A 全通过后，下一轮才进入真实资源的 Gate B smoke。
