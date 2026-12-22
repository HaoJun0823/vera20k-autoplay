# 12K — canonical 区块战斗计算、弹体终端邮箱与原生接收者

## 目标与边界

沿用 12J.2 的单世界 canonical region compute + native ordered commit 合约。当前实现不在区块中重写 FireAt、BulletClass、Warhead 或 ReceiveDamage，也不复制原版规则或资产。真实 Simulation 保有所有原生武器类型、弹头、伤害、归属、RNG、Team、House、击杀积分、生命周期与动态地图。既有独占 rendezvous、数字 ID grant、parked lane 检查和 sticky terminal 不变。

1. **射击计划**：Phase 2/3 中按移动后的射手物理 Cell canonical owner 分桶，复用原生 `post_planner`，每任务最多 128 个原始候选。用 detached Dummy scope 和既有 FireAnswer/PreparedShot 决策，恢复原始 Logic index 后构建原来的 Page masks；原生声音、炮塔、Gattling、Team latch、deferred FireAt、弹体注册及 FireAnswer 失效检查不变。没有区域 worker 执行 FireAt 或修改另一实体。
2. **弹体 flight**：Phase 4a 对实际已登记 Projectile 按当时 Location（native signed lepton → packed Cell，canonical allocated owner）分桶，每任务最多 128 条决策。原生 `compute_bullet_at` / `compute_bullet_one`、目标解析、碰撞、Dummy stamp 和 module-flight fallback 共用同一实现；纯飞行仍走原生 `apply_pure_bullet_batch`。独立于实验性的 64x64 projectile lease regions；非 canonical 调用维持原来的模式选择。
3. **真实终端邮箱**：将原生的 Prepared/Deferred terminal row 放入预测 impact center 的 canonical mailbox；只有所有预测中心都落在同一已知 owner 才用该 owner，未知、多个 owner、expiry 或 Deferred 走全局 None。随后严格按原始 Logic ordinal 合并。邮箱仅承载原生计划，不提前爆炸，也不分发计算过的伤害。旧有 geometry/target/stored-projectile 校验仍决定 ReusePrepared / ReplanPrepared / Removed / Deferred。实际重算可能与预测命中区不同。
4. **真实 receiver**：在 `commit_projectiles` 原生 cluster continuation 观察实际 detonation 的起始/结束、真实 launch 和 impact owner；在 `commit_entity`、`commit_terrain` 记录实际接收者调用及返回、调用时的 owner、输入伤害、返回 damage 字、前后 health（不存在 = None）。原生 receiver 决定免疫、护甲、AOE、死亡、触发、清理以及 House 奖励，不能根据请求伤害或预测推断死亡。允许原生嵌套 receiver，验证 LIFO 边界。两处原本 empty-effects 的弹头尾部 follow-up 仅透传 combat audit，不新增客户端回调。并非对所有未传入 FrameEffects 的调用路径进行全量审计。
5. **同一 frontier**：沿用 `advance_regional_global_turn` / `advance_regional`，同时发布 `regional_phase` 与 `regional_combat`。后者验证 fire candidate 与原生 movement receipt 数量一致，flight 每条原始 index exactly once、实际 mailbox 覆盖、终端 dispatch 顺序和类型、原生 receiver/impact 的成对边界与 owner 范围。实际跨区 flight/impact/receiver 计数只统计两侧已知 canonical owner，None 不虚构。跨区 receiver 按所在 impact scope 的中心（无 enclosing impact 时按已知攻击者）分类；包含原生嵌套调用，不等于唯一受害者数。非区域入口不生成这些 receipts。错误发生在发布前即 terminal，不重放。
6. **原生命令**：独占/区域入口放开 Attack 和 ForceAttackCell。仍由已有原生 command admission 判定战术控制权、目标、执行时机，不绕过原生命令门槛；12H.5 independent-world 入口不放行这些战斗命令。

## 验证证据与待验证

待在真实 Rust checkout 执行新增测试：canonical worker 1/4-thread 与普通原生 45 帧状态 hash；两份预案针对同一低 HP 目标的失效、移除与 receiver 一次性；实际两个区块的 Attack/ForceAttackCell（人工 fixture 规则）及跨区 splash，比较每帧 native global/lifecycle delta 和 canonical Cell/Halo；分组宽度、Dummy 隔离、无/多预测中心、未知 owner、遗漏/重复/错序/错误类型、mailbox mismatch、receiver scope 错误拒绝。未将预测命中当作实际伤害。

- `python -m unittest discover -s tools -p 'test_federation_*.py'`：206 通过。
- `python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json`：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified，持久 schema 不变，不是迁移验收。
- `python -m tools.cargo_run -- test -p vera20k-authority --lib native_region_combat` 及 `python -m tools.cargo_run -- test -p vera20k-core --features region-authority --lib native_region_combat`：环境无真实 Git checkout 与 rustc/cargo，runner 在 git rev-parse 前置检查退出，新增 Rust 测试不能编译/运行。
- 增量及 12G3 累计补丁：独立 LF 规范化合成 baseline 的 apply/reverse/逐文件对比。

**尚未开放**：没有把完整 Simulation 的可变 receiver/House 状态交给独立进程或 parked lane，没有跨权威网络伤害重放、全面惟一 receiver 迁移或全新全局 RNG 合约；不声称所有武器/Ares/Phobos/原版地图已验证，也未做 120-seat 性能测试。现有全局唯一 native receiver 仍是正确性边界；12L 继续处理 Anim、全图效果、Trigger、辐射、超武等全局/局部耦合。不要放松 12D/12H/12I/12J 的迁移门槛。
