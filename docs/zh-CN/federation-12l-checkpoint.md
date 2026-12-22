# 12L — canonical 区块效果、辐射与全局机制

## 执行合约

承接 12J.2 / 12K：同一实际 native Simulation 中的区域只读计算与原生有序提交，不是重新启动 parked lane，也不是独立世界间复制超武、触发器、Fog、RNG 或效果对象的状态。保持之前的 lifecycle、numeric、map/Halo、global、combat receipts 和 terminal poison，普通帧不启用 12L receipts。

### 12L.1 原生动画及持续效果

- Phase 4b 的 AnimId 保持原始 LogicVector 顺序。使用实际世界位置（附着对象的存储坐标是相对坐标），由 committed canonical Cell map 分类为 region 或 None；额外坐标读取在 detached Dummy scope 内，不改变共享 Cell。若坐标查询触及 Dummy，归为 None。
- 共用 12K 的有界计算与 index scatter（每批 ≤128），重用现有 ParallelAnimView/AnimPlan。纯时钟决策仍用 apply_pure_anim_batch 写回；CompletePlain 再次读取原生状态；Removed / FullVisit 保留原有顺序、RNG、生命周期、伤害、follow-ups。None 只代表没有已知区块，不是新权威。
- LocalAnims、particles、持续伤害、BombList、Kamikaze、Waves、IonBlast、lighting 等仍按原生路由；不把会影响其他对象的回调移到 worker。实际区域计划、逐项续段及全局阶段有单独 receipts。

### 12L.2 辐射

- RadSiteClass reverse creation-order 是唯一站点写者。保持每站点 remaining、level_timer、light、expiry、Phobos slots 与光源 delta 的原生顺序。创建、合并、移除和实体受辐射伤害仍由已有原生路径执行。
- 只有真实已知中心/Cell 且没有共享 Dummy touch 的 falloff/decay 算术可以被区域纯计划接纳；无 terrain、未知中心或 Cell、有 Dummy stamp（即使 word 不变）的行返回 Ordered，原生写者按 y,x 顺序重新求值。现有 x87 PC53/chop 位精度以及 Phobos 整数步长共用原生函数。Phobos 没有对应 slot 的行保持 Skip。
- 记录实际 timer expiry 的 sweep ID 序列和每站点计划覆盖、纯算术 / skipped / ordered 数量，拒绝重复、遗漏、错序及非 canonical owner。所有字段、灯光和 Dummy 的最终状态仍由 native owner 写入。

### 12L.3 特殊能力和超武

- 独占/区域 ingress 增加 LaunchSuperWeapon，拒绝不存在的 interned ID；原生 admission / Place / ClickFire / charge / payment / target selection / trigger / receiver 不绕开。12H.5 independent-world ingress 不变。
- 显式命令 receipt 是请求坐标、请求 owner 和 native place return；实际共用 ClickFire receipt 是选靶后的坐标、owner、manual/automatic 和 native called_launch。Ares automatic selector 的「已处理」不等于实际 Launch 或命中，二者不混淆。未到达对应原生函数的拒绝不会凭空产生 receipt。触发器/AI 通过带 scoped effects 的现有路径共享该观察；不声明所有脚本、扩展模块的内部事件完整覆盖。
- Paid two-stage 用户 ingress 暂未开放；它需要独立的 selection ownership/payment 生命周期验收。原生内部已支持的路径不改。

### 12L.4 Trigger、Fog/Gap 及全局帧边界

- 从 Triggers 到 Factories 的 21 个真实 Logic 阶段，包含 Trigger follow-ups/ext modules、Shroud、全图资源/地形、Team、SuperweaponEffects、Radiation、LogicVector、Vision、LocalAnims，记录相同 pre-commit tick 和 binary frame 的 Begin/End。验证与 native LOGIC_STEPS 顺序一致、无漏/重/错序、无未完成续段。0 站点也需 RadiationSweep。House / command queue / frame commit / pending-delete 仍由既有 12J native global 与 lifecycle 承担；suspended frame 不发布，不重放。
- 共享 Trigger globals/locals/definitions/live、Team VM、Fog/alliances、map objects（含 radiation）、effects、SW、Anim、particles、ext modules、Scenario RNG、Dummy 的真实原生 hash owner attribution 随 lifecycle/map/global 同一 frontier 发布；复用 lifecycle 的 hash parts 遍历，不额外做一次完整 hash。
- authority.vision_for_region(region, frontier) 只读投影当前 committed canonical owned Cells、实际 Fog planes 的 revealed/visible/enemy-gap/friendly-gap 四位。不存在 plane 不构造，超出 plane 的 Cell 为 None；stale/future、非法 region、poisoned 拒绝。按需读取，不逐帧复制全图所有玩家视野；返回 Arc 可作为不可变历史投影持有。内部权威 API，并非玩家授权后的网络视图。
- Fog/Gap/Discovery、Trigger、House/SW、RNG、light sources 的 mutable owner 始终只有原生世界，不复刻机制，不将 hash 当成可重放状态。

## 新增测试（Rust 待运行）

- 校验全局阶段缺失/重复/旧 clock、动画续段错序、辐射 sweep 缺失、伪造纯算术归属。
- 实际动画纯 planner 多 owner、None、>128 并行批与普通 planner 的 ordered plan/apply 等价；真实原生 20 帧 animation + radiation 的 ordinary / 1-thread / 4-thread 状态 hash 与 receipt 对比。
- stock/Phobos 两个交叠辐射站点的反向顺序、边界缺失 Cell（含错误分类情况下的 Dummy 回退）、binary64 位、site slots、灯光 delta、Dummy words 和到期清理逐帧对比。
- 原生 LaunchSuperWeapon command 安排真实 charged instance；请求与 ClickFire 的实际目标、region 与 charge 消耗一致。
- 两 canonical region 的普通/区域服务整帧等价测试新增 21 阶段与 owner digests；真实 Fog plane projection / canonical Cell 不重不漏与 stale frontier、旧 Arc 生命周期。

## 本轮实际验证

- federation Python regression：206 通过。
- 12D inventory：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified，不引入持久状态 schema 变更。不是独立世界全量迁移验收。
- Rust runner 在恢复包缺少真实 Git checkout 的前置检查失败；环境亦无 cargo/rustc。新增 Rust 源码与测试未编译或执行。待真实仓库执行：
  - `python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_region_effects`
  - `python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority canonical_animation_plans`
  - `python -m tools.cargo_run -- test -p vera20k-sim-radiation --features region-authority regional_radiation_decay`
  - `python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_superweapon_audit`
  - `python -m tools.cargo_run -- test -p vera20k-authority --lib native_region`
- 增量和累计补丁按 LF 规范化的独立合成 baseline 验收，非上游真实 checkout。

## 进入 12M 的边界

本阶段提供真实单写者下的区块效果计算、全局机制完整阶段栅栏与只读已提交视野，未实现独立进程间的全量效果对象迁移、跨世界 Trigger/SW 写入权、每区独立 Fog/Gap 计算、全量脚本/扩展模块事件重放、付费选靶用户 ingress、所有地图/模组组合或 120-seat 压测。优先验收新增 Rust 测试和长跑等价性，保留 12D/12H/12I/12J 的严格迁移门槛。
