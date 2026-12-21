# 12G.1 / 12G.2 — Native occupancy turn ledger and two real Simulation workers

基线：12G `32bb235`。本次交付将原生占位写入的 journal 和两个真实 Simulation 的原型接通。它是**窄场景 correctness gate 的实现及测试代码，未验收为可运行完整 regional match**。不使用 11G 分数，不运行新的性能 benchmark，不减少 Hard AI 玩法承诺。普通非 region-authority 构建不包含新增访问日志、turn admission 或交接入口。专用 server 现有启动方式不变。

## 12G.1：真实原生读写，而不是事后全地图差分

- 在实际 RawCellOccupationGrid / OccupancyGrid 的 EntryCellTouchLog 接入独立、有界访问日志：原版 Mark/Clear（含 destructive OR/AND、拒绝的 raw reservation claim）、读取 raw 字节/owner、增删 ordered Cell list、邻近占位查询等产生 read/write 坐标。原有 EntryFacts 缓存 dirty drain 不消耗这份日志。批量 raw claim 在拆分冲突组件前保守记录候选所有坐标；原有 dirty 写路径记录真正写入。
- 每次 `Simulation::federation_advance_occupancy_audited_frame` 运行原生 `advance_app_frame`，将日志和实际变化坐标的最终 raw/list 值返回（**不从 Foot 位置推导 bits，也不扫描全部地图**）。日志 bounded，超容量或未覆盖的 dense presence 查询标 incomplete；Shared Dummy 查写/前后状态变化标 dummy；检测已有/期末 hidden/air 时标 incomplete。诊断日志使用每次 turn 独立 Arc/Mutex，非 feature 编译无额外字段；只在显式启用时锁，不能作为正式性能实现。
- server 的 `NativeMapPartition::issue_occupancy_turn` 发放只读 owned/halo 版本输入；`verify_installed_occupancy` 逐输入检查实际 worker 原生 occupancy、所属 lane 和 tick，而非仅比较 DTO。未验证 ticket、重复 owner、缺 owner、过期 revision、未授权访问、重复/缺失 delta、foreign write、读写相邻 owner 冲突，均拒绝整批。只发布 Cell owner 的真实 raw/list 写值；无变化写不增加 Cell revision。已有全批预检更新实 Cell 和 halo 版本，确定性排序依据 native storage index。
- 这是 **occupancy-only** 子事务，而不是完整全局帧提交。冲突发生时没有运行中的 Sim rollback；不能把已前进的错误 worker 当作有效状态，也不能无条件执行第二次。后续需要 scheduler 的预执行 lease / boundary ordering 与失败隔离，或对有争用的 actor 按原版 Logic 顺序串行。
- 未接通的原生路径：FootCoordinate / MotionQuery 的全部 terrain/zone/path/cache 路径、远处路径读取、全局 Dummy 操作顺序、hidden/air/bridge/tube/overlay、reservation 的完整 read/write 集合。当前 raw/list 审计不保证覆盖整个 frame；其他 map plane 必须另有不变证明才能接受 occupancy-only publication。full NativeMapFrame diff 保留为 correctness oracle。当前不把投影 Cell storage 当作完整可运行 WorldMap。

## 12G.2：两真实 Simulation、两持久 OS worker、实际跨区 attach

新增 runtime unit-test fixture（不是 selectable match mode 或速度测试）：
1. 只加载一个 32×32 合成平坦原生地图，lane 0 走 native constructor 创建两个无武器 Foot，然后封存 numeric bootstrap；第二个 Simulation 从同一 native 字典、numeric fence 和静态地图输入初始化。**不会先 clone 一整个 live Simulation 或重复创建对方的实体**。fixture 暂时复制 House 状态作为本地 frame 输入，并给各自独立 Dummy；故不能用于证明全局 House / RNG / Dummy 语义一致。
2. 在 frame 0 分配实际右区 actor 到右 worker。严格限定 fixture：Ground、live、Logic/Display 成员、无共享 Cell、无未知 raw marks、无 bridge/tube/air/hidden/base reservation、无 manager 或指向该 actor 的引用以及非 Foot registry store。可能存在 ahead reservation 时，只在单 actor 可归属情况下搬运真实 raw record；多 actor 情况归属不清直接拒绝。无单位型名白名单，但这个 fixture **不是**任意原版 Foot/Manager 的完整迁移实现。
3. 两个持续 OS 线程接收命令，分别在自己的 Simulation 上调用原版 `advance_app_frame`。在各自 native frame 期间只持有自身世界；协调器等两个报告同 tick 后才处理 crossing。Mutex 仅用于整世界 barrier custody，不按 Cell 或实体加跨 worker 锁。可串行发命令（相同分区 control）或同时发命令（parallel）。
4. 左侧真实 Move 的物理 x/256 进入右区（x >= 16）后，永久搬运 cold GameEntity/HotRow、raw occupation bytes/retained owner/count、整个实际独占 Cell list（保留 order）、Logic 与 Display membership。目的地 slot hint 重新绑定、派生 path-batch cache 失效；源端不再持有该实体。不是重新生成、snap、仅存储 lease 往返或仅位置投影。交接前后比较完整 NativeFootState，然后接收方必须继续推进实际 pose。
5. 断言 240 帧内真实越区、至少观察到 native writer、两 actor 全局唯一、越区后继续移动、same-partition serial/parallel 完整 NativeFootState 历史一致。单 owner control 从同一 native constructor 起点通过相同命令比较每帧 ID、native numeric ID、物理坐标与 NavCom。全部判断失败即测试失败，不能将没有越区算为成功。不宣称单 owner 全状态哈希相等。
6. 当前交接方法仅存在 test fixture，使用 core 的原生 move-only storage/Cell primitives。全局 Logic/Display 顺序、House tracking/生产/经济、事件、RNG、触发、命令排队、对象创建 grant 与关系图仍未联邦化；局部 append 顺序不等价于全局原版。Fixture 的两个行进路线相距较远，不能证明 seam 战斗、拥堵、双向交互。路径和 global Dummy 也未正式接入唯一地图 authority。故 worker correctness fixture 和 occupancy-only publisher **还没有组成可运行的通用 regional game coordinator**，禁止用其证明 120 AI speedup 或对接客户端。

## 验收与后续

本环境执行：
- `python -m unittest discover -s tools -p 'test_federation*.py'`：206 项全部通过（旧 Python evidence 检查器，与新增 Rust 测试不同）。
- `python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json`：检查原有分类 inventory 漂移（44 owners / 853 members / 436 unclassified / 10 lifecycle hooks / 853 transfer-unverified）。
- `git diff --check`：通过。
- 当前无 cargo/rustc 和零售资产；新增 Rust 测试、编译、实际 crossing、单 owner/control 比较均**未执行**。本 checkpoint 不提供新增性能数据，不要求用户立即实机测试。

12O 合批命令（在装有 Rust 的环境）：

```sh
python -m tools.cargo_run -- test -p vera20k-sim-world --features region-authority native_occupancy_audit_tests
python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_worker_tests
python -m tools.cargo_run -- test -p vera20k-authority --lib native_dirty_turns
```

下轮优先关闭仍开放的 12G gate：实际 halo materialization（不复制 active remote EntityStore）、native path/zone/FootCoordinate/hidden/air 日志，worker ticket 绑定 native frame 与同一 committed frontier 的实际 delta，Cell-owner ordered seam lease，单 owner 严格等价及双向争用测试。之后 12H 完成跨区引用/manager 迁移，12I 全局 lifecycle，再向 12O 原版 Hard 120 人、相同地图/规则/对象、8T/16T、18k/36k ticks、monolithic vs same-partition serial vs parallel 性能验收推进。保留上游 legacy 行为，所有实验 feature 默认关闭。
