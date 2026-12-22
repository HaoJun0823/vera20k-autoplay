# 12H — Reference-closed native residency batches

基线：用户提供的 12G.3 ZIP（历史报告为 `0f18ae0`，归档无 .git，不能核验真实 Git commit）。
本轮推进 12H 四项子目标，不开启新的生产服务器模式。以下是受限的 correctness 原型，不是完整实体/全局 registry 支持，也不是新的性能证据。

## Changes

- `native_residency.rs`：扩展 native expiry visitor 的诊断引用清单，补充 tether、controller、association、attached host/actor、bunker、drain、aux navigation、temporal chain、airstrike 等真实已有对象引用；保留未知 ID、非实体目标及全局 listener/team blockers。按无向传递闭包确定必须共同驻留的实体集合。闭包不是重复的游戏规则，也不改变普通 expiry 行为。
- `federation_relocate_related_foot`：所有 worker 同 session/帧前沿、不同 lane、共享精确 interner、完整且唯一的稳定和 numeric ID、原生 Cell geometry/plane、实际 Logic/Display membership、目标 entity/manager slots 预检。构造暂存的 Logic/Display 顺序后搬运真正 cold actor + HotRow、Miner、SpawnManager、SlaveManager、Bomb 记录；不调用构造、销毁、重新放置等游戏生命周期。BombList 索引与可见性时钟相容性单独检查；本地派生 path/expiry 缓存失效。检查真实行、manager record、引用 slot/ID、Cell census、allocator、RNG、tick 与生命周期输出守恒。
- `occupancy.rs`：完整 ordered Cell list 和 raw state envelope 一起移动；共享 Cell 涉及多个目的 worker、部分迁移时不明归属的 raw Cell、重复目标 Cell、与 coordinator 的 Cell leader lease 冲突等一律拒绝。不会推测或重建原生占位 bits。
- `native_cohort.rs`：基于实际引用闭包扩展已有地理 reach 预判；无中途 tick 的物理合组/拆组重驻留；前置 canonical Cell plane proof；在 admit 与 turn receipt 阶段检查实际本地关系闭包。旧 ground fixture 争用测试改用自动 handoff。
- 事务预检错误不改变 actual stores，可重新计划。进入执行阶段之后的守恒失败为 Terminal，coordinator sticky poison；不是跨整世界的快照回滚/崩溃恢复。内部逻辑不变量的断言失败也不允许继续使用已变更的世界。

## Verification

新增 Rust 测试（未编译运行）：传递入边、缺失 ID 和重复 ID；拆分引用闭包及错误 Cell 租约拒绝；4 种世界 Manager 记录、Bomb carrier index、往返与悬置实体守恒；动态真实合组-拆组及现有跨界原生 worker 测试接入。
验证命令：

```sh
python -m unittest discover -s tools -p 'test_federation*.py'
python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_worker_tests
python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort
```

206 Python regression tests passed (existing evidence tools, not new native implementation); inventory matched (44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified). Cargo/rustc unavailable: Rust compile/test state remains unverified. No new measured performance result.

## Open gates / next safe action

- Reference inventory is conservative, not yet an exhaustive role-classified graph: global TeamRoster, all-listener dependencies, non-EntityStore references, additional world-level registries, buildings, bridge/air/hidden/reservations, independent House/lifecycle/cross-owner AI semantics remain blocked or unclassified. Suspended rows can be moved by the bounded zero-turn batch but native cohort execution still rejects them. We have not certified every manager/object/category or advanced a full connected match.
- Fixture-only relocation currently requires identical static map state, distinct assigned lanes, and bounded ground-plane permissions. Full plane materialization, high-contact workload, additional native state and independent active cohort execution evidence remain open. No load-sensitive scheduling policy or whole-world rollback.
- Source code performs correctness-focused scans and Debug comparisons; no production performance claim. Logic/Display insertion for moving members is deterministic in source lane and registration order, not an assertion of monolithic global intra-tick ordering.
- Continue close 12H residuals before marking it complete, then 12I global lifecycle/production, 12J global House/AI, and the original 12K–12P plan. 12O is still the concentrated Rust/runtime/120-seat test stage. Do not claim a pass in Rust or equivalence with the monolith from the Python suite.

Handoff: source archive has no Git history; delivered patch is against the supplied 12G.3 source, not an independently verified upstream commit. No PR/push.
