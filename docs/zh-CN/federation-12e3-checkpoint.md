# 12E.3 — 单次 stock bootstrap、native numeric grant、真实 receiver 回滚

基线：12E.2 `def65f5`。本轮完成 12E.3 的**身份分配与双 Simulation 存储交接原型**。仍不打开正常游戏的区域执行，不连接客户端，不生产性能得分。目标是避免旧实验中一张地图被各 owner 完整复制的错误架构。

## 1. 一个原版世界，只初始化一次

`--stock-handoff-probe DIR --ticks 1` 走现有 stock Battle/FFA、Original Hard、Retail 加载路径，实际加载一次地图。在 staged Simulation 尚未构造 stable objects 时安装 lane 0；名称注册按该次真实加载的原始顺序发现，不提前将另一局发现的晚期名字插进去。

加载结束后取得真实字典、stable registry、native numeric cursor。第二个实例通过 `Simulation::with_seed` 建立**无地图、无 House、无对象、无 native turn 的接收方**。向它安装 lane 1 和相同字典/数字分配 fence。未复制原版 map、House/AI、触发器、物体；它尚不具备模拟一个可玩区块的条件。

12E.2 的三实例 namespace probe 保留为对比实验，两者都是 correctness only。

## 2. Native numeric ID 的 coordinator range grant

不能用 stable ID 替换原版 Scenario+214 的 signed i32 ID。12E.3 新增三个最小数据类型：bootstrap certificate、独占 grant、consumption receipt。保留 bootstrap 已分配的 numeric ID 和原始 saved prefix；启动所有 lane 的可用区间都是空的。协调器维护全局 high-water，从 bootstrap 末尾向上分配区间 `(start, end]`。

- 每个 owner 自己的 native constructor 仍调用原来的 `NativeUniqueIdCursor::next_id()`。启用 grant 后，先检查区间再自增；没有共享 atomic、锁或每次 constructor 的协调器 RPC。
- 完整 cohort 按 lane 编号而不是到达顺序确定分配顺序。只有下一共同 committed frontier 才能更新；检查 session、lane、sequence、receipt、单调 consumption 和额度。先计算并预检全体后提交。缺项、重复/错序、过期 receipt、回退和空间不足均无部分提交。
- 已有剩余额度足够就保留；否则向后补充至少 256 个（接近上限改为满足 demand 的最小额度），退役未用尾部，永不回收给其他 lane。这里的高速路径只解决 ID 唯一性及确定性，不等于保持单 Sim 的分配顺序。
- 正数上限 `i32::MAX`，实验路径不会 wrap。必须在 turn 开始前由调用者提供保守构造上界。目前未完成所有原版构造链（含失败构造、动画/粒子、派生事件）的额度预算。若 turn 内耗尽则为 authority 的致命错误，不能重试半执行 turn，不能退回 stock wrap，也不能伪称已实现自动 recovery。
- 普通 game 在默认 feature 下没有这一新 phase；即便 authority feature 启用但未显式安装 grant，仍使用旧 cursor wrap 行为。旧 phase discriminants、cursor 字段及 snapshot gate 保持不变；区域 checkpoint/restart 仍未实现。

### Numeric census 与原版语义约束

诊断捕捉真实 actor、House、SuperWeapon、Terrain、Projectile、Anim、VoxelAnim、ParticleSystem、Particle（含 detached）、Spotlight、LoadOverlay 和 SmudgeObject 的 numeric IDs。所有已观测正值要求不重复且不超过原 bootstrap cursor；非 actor 的空值/非正 sentinel 如 terrain -2 单列，不能当成真实全局唯一 ID。未枚举的 type/cell/tube、已销毁对象与构造 reservation history 等还需原生审计，因此 `numeric_inventory_complete=false`。如果零售地图上原版机制允许某类正 ID 别名或 shadow reservation，probe 先拒绝，不擅自重编号。

必须区分“固定 worker 布局下分配可重现”与“单 Sim 完全等价”：
- `vehicle_theft.rs` 的 numeric ID tie-break 可能随分配顺序而改变；
- `powered_unit.rs` 将 numeric ID 加进更新周期，可能改变 RNG 消费；
- guided projectile 的 UID modulo15、particle cadence 等会受影响；
- `superweapon/protect.rs` 按 numeric ID 去重，碰撞尤其不可接受。

区间方案是可检验的性能方向，不是严格原版行为等价保证。12O 在对比原版时应当先证明规则与状态/事件约束；如果这些具体路径不能在允许的确定性模型下保持预期，须使用协调器按原顺序提交 native constructors，或放弃 range 方案而非改原版玩法。

## 3. 两个真实 Simulation 的零 turn 存储交接

12E.1 的 source-local lease 已经能 move 而非复制完整冷行、HotRow 和四类 manager。新增 receiver roundtrip，真实接收方的 EntityStore 与四个 manager maps 暂时持有这些值：

1. 两个 Simulation 必须同 session、不同 lane、同一 zero-turn fence、共享 exact dictionary，接收方需空且未构造任何 stable object。预检全部 requested native IDs。
2. source side 保留逻辑 membership/index reservation，禁止其 native turn。移动整行及 Miner、Bomb、SpawnManager、SlaveManager 的实际值，接收方也禁止运行。
3. receiver 通过真实列/索引读取 actor，核对 stable/native ID、完整 HotRow、manager presence、CaptureManager/Cloak。回滚后重新读取源区的 native expiry reference evidence 进行比较；未在 receiver 解析引用目标。
4. 每个 actor 执行一次成功校验回滚和一次人为拒绝回滚。RAII guard 将同一 native 值和原始 receiver store 归还；不调用 constructor、Limbo、pointer-expiry、UnInit 或生命周期发布。验证两者 hash、owner hash、RNG、实体 slot 布局版本、lifecycle output count、numeric receipt 未改变，无 receiver registry 残留。

`actors.csv` 额外记录真实 live/limbo、Logic、Display 条目数、锚点单元的 occupancy、deferred delete、manager 和 reference 数量。这些是后续 membership reconciliation 的输入，**不是**真正完成 membership 移交。Bomb carrier index、House lists/stats、整块 Building footprint、AirTracker/deck/hidden occupancy、装载关系、跨对象图、pending effects 等仍留在源区。Receiver quarantine 不包含这些发布。两个实例由同一调用者独占借用，非独立运行 worker；这一步不能用来测 worker 性能。

## 4. 12O 的合批验收

当前保持 12O 集中实机测试，不要求每轮重新编译。用小型实图、3 个 Original Hard AI 先验收 12D/12E.1/12E.2，再执行：

```sh
python -m unittest tools.test_federation_12e3
python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run -- test -p vera20k-sim-world --features region-authority numeric_grant_tests
python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_numeric
python -m tools.cargo_run -- test -p vera20k-authority --lib --bin vera20k-server
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-server
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --workers 7 --ticks 1 --stock-handoff-probe handoff
python -m tools.federation_12e3 handoff
```

`--ticks 1` 只是 CLI 入参 fence；probe 实际推进 0 帧。不能和 timing、stock oracle、namespace probe 或 experimental region flags 混用。输出含 manifest、真实 actor/object registry、numeric census、source/receiver dictionary 和两条 grant receipt；只有通过全部 native 检查才写 COMPLETE。Python 独立重算 creation lane 归属、numeric census、range 边界、退役 fence、零帧消耗、字典和报告计数，并核对双方报告的前后哈希（它不独立重跑 Rust 或从 CSV 生成完整世界哈希）。

- 本轮新增 11 个 verifier tests：通过。总计 78 项无资产 Python tests：通过。
- 12D inventory：44 owners / 853 members、436 未语义分类、853 未验证 migration、10 lifecycle hooks，精确匹配。旧 cross-owner-ready gate 按设计拒绝。
- 加入 Rust cursor overflow/stale receipt、coordinator 保留/补充与 atomic rejection、实际 synthetic native constructor 使用不相交 grant 和 receiver accept/reject、CLI 入参等 tests；本环境无 cargo/rustc 和零售游戏资产，**未进行 Rust 编译或实际运行**。12O.x 处理可能的编译错误、原版 numeric sentinel 或真实地图不变量失败。
- 没有新性能分数；绝不将零 turn 的证据当作 120 人成绩。

## 5. 接下来 12F / 12G 决定门

继续按既定 12D–12P 备忘录推进：
- 12F：以一次真实 bootstrap 的 native map 作为来源，定义可变 Cell/overlay/桥/隧道和 static terrain 的单一 owner / 只读 halo；保留全部原始世界坐标与地形，不复制 triggers 和中立建筑。先使用 native cell/terrain/nav 数据交叉验收（桥、坡、水、隧道、非平地图），再做跨 owner mutation admission。
- 12G：实体和全部原版 Foot/载具、完整 footprint/Logic/Display/House/global registry 的 publication transaction，过渡到实际运行两个 region workers；所有合法跨区路径不依赖 gate-cell。
- 继续补齐 numeric constructor budget、session stop on failure、reference resolution、frame barrier 和 semantic admission；不打开 stock save/client，也不改变普通 lockstep。
- 12O：保留原定 8T/16T、18k+ 帧、120 Original Hard AI，并用同 source 地图/玩家/规则的 native 单 owner、同分区 serial、同分区 parallel 对照。必须先补足实际跨区战斗、迁移、中后期 AI 和原版机制成本，才有上游可用的 benchmark。

维护原则：新增机制由 region-authority feature 与 sim-server 独立编译；新增 core hooks 均为已有 native authority 所需的薄接口。没有额外一套 actor 类、人工单位白名单或新的 playable combat 简化规则。
