# 12J — Native global House / Original AI / diplomacy authority

基线：12I.2 真实 cohort→exclusive 接管。此次完成 12J 第一批 correctness 路径：同一原生世界单次 global turn，实际 House/AI/外交证据和原地 canonical map 同一 frontier 发布，不是第二套玩家账本/AI/外交，也不是全局 rung 已可与独立区域 Logic 同时运行。原始 ZIP 无真实 upstream Git，未 commit/push/PR。

## 1. Native global owner observations and receipts

- 新 `src/sim/world/native_global.rs`（region-authority feature）：读取注册顺序中的真实 House、native numeric identity、实际资金（cash/available/spent）、统计、胜负标记、power、difficulty、AI profile/activation、owner policy。每个完整 persisted House record 与 AI production/choice/activation/strategy timer 诊断子集、power records 都来自真实 owner。保留实际 directed alliance graph 与 native mutation revision；不自动对称化结盟、不重新计数 native holdings。
- 同一 committed observation 还保留整个 House array、session、power、production、team roster、三条 RNG logical states、原生 dictionary、DoList 与 local command stage 记录、待执行队列；记录团队 driver 是否实际 attach，拒绝 attach 后仍 dormant 的异常 roster。拒绝旧 playable 的 foreign House/escrow 与 coordinator-owned FFA defeat 模式，避免混合两种 authority policy。未把此 record 当作 save format 或可写 world clone；非序列化字段仍不是通用迁移证明。
- 在现有 `FrameEffects` 追加仅 region-authority 可用的 scoped observer，而非 Simulation 新的持久状态或游戏规则。原生每个 House body 完成、attached team-driver 实际入口返回、真实 AI strategy timer/control/passive gates 通过并完成原有 strategy 时，记录实际调用的 owner/clock/顺序。仅有 House visit 或配置 Hard 不等于策略执行；team-driver visit 不等于创建了 Team。保留原有 native phase 顺序和生成命令队列，未改变任何 House/AI 决策条件。普通构建无这些 hook。
- 服务端 `NativeGlobalAuthority` 仅从实际 native capture 和该次真实 observer 接收已执行 turn。核实 session、creation lanes、连续逻辑帧/ wrapping binary frame、dictionary prefix、原生 House roster（owner/name/numeric ID/order）未变；每个 House 按注册顺序恰好一次完成，已 attach 的 team driver 必须在对应 body 内实到一次，实际 strategy 至多一次。拒绝 stale/duplicate/foreign/missing/out-of-order receipt，禁止增长/重排 House roster 的未证实变更。

## 2. One writer and one global frame

- `NativeLifecycleBridge::advance_global_turn` 从 movement 使用 12I.2 现有 real relocation barrier 获得唯一 leader 0；输入格式、帧、House index/budget 先检查，错误不搬动实体。已处于 exclusive 则沿用同一 leader/allocator/map。每次只运行一次 `advance_app_frame`（包括空命令，AI 可自动动作），不运行 parked native worlds。接管的新 proof 精确比较每个 Worker 的完整 global evidence（包括 teams/power/diplomacy/queues，不能只凭旧 hash）；保留每个 stopped world 的完整 frozen global evidence 并逐次检查。
- 12I lifecycle ingress 支持既有原生 `Command::Ally`，只验证下一帧、实际 House index 和非自身，真实外交权限/方向/影响仍交给原有 receiver。没有新增外交行为、AI 逻辑、经济公式或 gameplay 资产。仍未接入所有命令或网络/局终 suspension/resume。
- 在 map.prepare/publish 之前准备 global snapshot + audit + delta（House/AI/power changes，实际钱包前后行、native outcome flags 变化、directed alliance added/removed，production/team/RNG/queue changes）。成功提交后同时换 lifecycle census、footprint、global frame 和所有区域只读 Arc replica；读取必须匹配 region 和 committed frontier；旧 Arc 保留旧帧，不能作为 writer 或替代新帧。发出原生 lifecycle effects、actual native sound/外交 announcement 以及 admitted command 序列。实际执行后检查失败 sticky terminal，任何旧 map/实体/global replica 不被部分发布。
- `NativeCohortCoordinator::admit` 与 `advance_worker` 的前后检查新增保守 12J gate：12H 仍仅是单 human/passive House、非全局胜负 policy 的 movement fixture；多 House、活动 AI、native elimination policy 或 legacy proxy/global-outcome 模式必须进入 global rendezvous。禁止在更多区域重复运行整套 House rung，即使无输入。仍允许原先零帧规划/汇聚供 12J 使用。这是刻意在语义优先下的并行度限制；不是 Hard AI 已可在多 region 内独立运行。

## 3. Verification

新增 5 个 Rust tests（编写未编译运行）：四合成 House（两 human、两 Original Hard，由实际 headless driver attach）直接 native control 与 12J 的实际 strategy/House/team-driver receipts、外交 directed edge、全量 global record、native lifecycle/map 对比；既有实际双 lane movement→global rendezvous、禁止独立 AI、无效 House index 不迁移、只读区域 global replica 同源并停驻真实 follower；伪造 missing/duplicate/stale/reordered House receipt、roster 变更拒绝；原生 factory payment 的唯一 wallet before/after 和直接 native control 对照；malformed/self/stale ALLY 拒绝。已有执行后 fault-injection test 同时验证 global replica 不提前提交。使用现有 synthetic rules/geometry，无零售素材。

- `python -m unittest discover -s tools -p 'test_federation*.py'`：206 通过。
- `python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json`：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified（清单保持一致，不证明迁移验收）。
- `python -m tools.cargo_run -- test -p vera20k-authority --lib native_global`：Git worktree discovery 失败；当前没有 cargo/rustc，所有 Rust 专项验证及真实长期 Hard AI 执行待 12O 集中运行。未测量任何性能。
- LF normalized 增量及累计补丁在上一版实际已交付源码、原 ZIP synthetic Git baseline 中正反向 apply、diff --check、实际文件内容一致性检查；不代表真实上游 commit。

## 4. Remaining 12J gates

当前全局单写者 correctness 对照是 coalesced full-world execution；区域获得同一只读全球状态，但 **没有把 global projection 直接安装进 parked Simulation**。House tracking、Factory/Team owning refs、fog/trigger、command queues 和 RNG 等横跨其他阶段；不能用复制 global bytes/时钟代替这些所有者的真实交接，也不能让同步后的多个 worker 再独立跑一次 native House/Factory/AI。12I.2 零帧 reversal 保留，独占推进后的 re-parallelization 仍拒绝。

下一批 12J.2 应聚焦实际 frame authority cut：全局 House/Factory/Team/AI/外交 owner 一次执行的上下文与区域 object-turn 的输入/事件/写入契约，先证明一个全局 native phase 可读取全部已提交区域状态而不直接跨写局部 EntityStore，再设计停驻 lane 的受限原生状态追赶及共同提交，配合 12K/12L 补足跨区战斗/全局事件。并行缩短 global/region turn 尚未证明。真实 match-end/no-commit、driver/network waits、完整 team lifecycle 和 120-seat 原生 AI 长测尚不在 12J 第一批验收范围；保持 12O 集中编译/语义/性能测试安排。
