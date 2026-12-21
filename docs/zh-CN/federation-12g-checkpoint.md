# 12G — Native Foot 实际越区、存储搬运及共同地图/实体提交前沿

基线：12F 49dc543。本轮完成 **12G 的存储和 committed-frontier prototype**：用真实 stock Foot 运动驱动区域权威数据，实际移动 native EntityStore 冷行/HotRow，在源 Sim 恢复并核对后联合发布地图及 Foot residency 投影。新增可实际下达原版 Move 的严格逐帧 correctness probe。**没有让独立 region Simulation 运行原版 actor turn；12G 的跨 owner native 执行 gate 仍未关闭。** 后续须先完成 12G.1/12G.2 的 native read/write/worker 接入，不能把本轮验收解释为已经完整支持跨区游戏。

## 1. Native Foot 分类与完整运动状态

使用现有 EntityCategory::is_foot()（Unit/Infantry/Aircraft），不按型名列 MTNK/HTNK 白名单，也不以 LocomotorKind 或速度大小决定能否搬运。原版类型 registry 中 Drive、Walk、Ship、Fly、Jumpjet、Hover、Teleport、Rocket 等均可进入同一存储通道；Tunnel/Mech 类也不另设拒绝分支，并不代表原版实际有使用它的类型或语义已测试。

- 读取真实 stable ID、native numeric ID、House/type handle、当前 active locomotor（含临时 piggyback）、物理坐标及原始 retained Cell、精确 Z、sub-cell fixed bits、layer、OnBridge、Logic/Display、occupation enable、pending delete、当前 Tube ID/cursor、实际 NavCom、完整 HotRow 与 locomotor/navigation/FootSpeed/Tubestate 的诊断表示。
- ownership 按 physical world lepton 坐标 div_euclid(256) 计算。原版 retained Cell 和物体列表可能仍在旧区，不改写、不 snap 到 seam/gate；原版 CellClass 固定步长 alias 只用于 Cell 查询，不将出图飞机 alias 到世界另一边。
- 每个 Foot 记录属于一个 owner 或显式全局集合：Suspended（非 live 或 limbo）/Outside（live，但物理锚点没有真实 allocated Cell）。这些不是被销毁实体，也不是跨区移动；后续 12H 按载具、驻军等关系决定真正的 suspended owner。
- 全量原生 EntityStore actor census 含 Structure。逐帧核对实际 Foot 子集，防止未支持的单位静默消失。Foot 消失但同 stable ID 仍在非 Foot census 时不视为 native identity 退休；结构化生命周期/重新进入 Foot 的完整全局 epoch 属于 12I。真实退出后不允许已退休 stable ID 重新出现。
- 真实 ordered Cell lists 保留每个 Foot 的全部原版 membership（含 fringe、亚格和 layer）与 AirSlot。Foot owner 与 Cell owner 不必相同。raw ground/deck bits、hidden count 等仍由 12F Cell owner 管理，不由 Foot footprint 数量推导。

## 2. 原生行的实际 move-only storage relocation

EntityStore::relocate_foot_storage 是 feature-gated、storage-only 原语，只允许隔离 store 使用。整个非空有序 ID cohort 先预检：source 存在且为 Foot、无重复、destination 不持有同 ID，然后移动原始 GameEntity 和 HotRow 到实际 destination columns/index，不调用 constructor 或 gameplay Limbo/UnInit，不改 native ID、位置、NavCom、运动 timer 或冷行。使用 store 自身 indexes/dirty bookkeeping；不是完整世界 lifecycle。

NativeRowLease::stage_relocated_foot 在任意 committed frontier 将来自真实 Simulation 的实际冷行放入 origin 隔离 store，再通过上述原语移至 destination store；现有 Lease 移动 Miner/Bomb/SpawnManager/SlaveManager 实际外部 payload。审计逐个核对完整 native cold Debug 表示、HotRow、manager presence、引用 inventory、source membership，随后归还原实际行和 managers。该诊断的 source hash、owner hashes、RNG、native slot/version、lifecycle output 不得改变。未在 destination 解析所有引用或安装 House、Logic、Display、Bomb carrier index 等世界 membership，因此 destination 不运行 native frame。本轮实现实际 storage transfer，而不是永久 live-game transfer。

## 3. 地图及 Foot ownership 的共同事务

NativeFootPartition 封装 12F 的 map store，严格按 tick+1 处理，不允许用 15 帧后的采样跳过往返移动。Foot ownership 投影每个实际行仅存在于一个 region/global store，独立目录只保留路由。每行 value revision 与 route epoch 分开：普通同区运动可改变 revision，但不改变 epoch；跨 owner、Suspended、Outside 转换改变 epoch。比较上个及本个 committed anchor；可直接 0→15 或对角交接，不限定相邻区，也不把同一帧内未观测的多次越界算作多个。

联合提交 preflight 包含完整 actor census、身份/原版 numeric ID、真实 map allocation/字典 handle、所有待更新 Cell/halo、route changes。准备 next Foot snapshot 后，先完成本帧全部 crossing 的 native storage custody audit；如果失败不发布。本地 map publish 再完成全 cohort preflight、提交，随后发布 Foot snapshot；不存在独立提前推进 Foot 前沿的公开入口。未启用真实分布式 mutable storage，生产需要按 dirty set 发布，而不是每帧重建 Foot 投影。

新增 FootTurnTicket（id/owner/frontier/route_epoch/foot_revision）及 CellReadReceipt（原始 Cell token/owner/index/revision/Owned-Halo-Remote），可在未来 native writer admission 前否决 stale owner、stale actor/Cell、错路由。Remote 实际解析到真实 owner，非 Clear 或 seam wall；GlobalDummy 要求将有副作用的操作交给唯一全局 authority，目前显式返回错误。该接口是 coordinator-side 的读取/版本前置检查，不是每次远程寻路 RPC，不自动证明原生读集完整，也不是写冲突解决器。

## 4. 原版主动越区实例及证据

--stock-foot-probe DIR 使用现有唯一 stock loader，仅运行普通完整 Original Hard Sim，保留 AI、House、地图、脚本和全套原生运动，指定 1–900 ticks，**每个已提交 tick** 捕获。默认自动选择最多 4 个本地 live Foot，最近的其他 owner 真实 playable cell（优先相同 reduced zone），通过普通 Engine::submit(Command::Move) 提交。选点只是测试生成器，原版 locomotor/命令 admission 决定拒绝、阻塞、寻路和到达；既不强制成功也不搬运到 gate。显式 CSV 覆盖任意本地 Foot、帧、合法目标，例如：

```csv
frame,id,x,y
1,123,40,41
60,123,20,21
```

ID 是实际 source stable ID，先从 stock oracle 或上一份 probe 的 boot actors/feet 获取，不可将例子 ID 当作真实对象。命令 issued 在该次 native step 前，原版命令队列可能延迟处理，不声称越区由命令唯一因果导致；directed crossing 定义为已接受不同 owner target 的 Move 后，从实际 region anchor 进入目标 owner，且未发生更新命令/limbo/outside 取消。拒绝、同区、未达、自然 AI 越区均保留，不冒充 directed crossing。

Manifest 明确 partitioned_match=false、native_region_turns=0、world_membership_published=false、performance_evidence=false。CSV 包含实际 stock Foot catalog、完整 actors census、feet、foot Cell memberships、air slots、native Cell ownership/逐 Cell map-deltas、routes、orders、staged receipts、frontiers 和 coverage。只有全部 commit/audit 和指定 coverage gate 成功，且 flush 后才写 COMPLETE。默认至少 1 次真实 region-to-region crossing 且至少 1 次 directed crossing。若均为零，不能像 11G 那样算作跨区成功。显式把阈值设 0 可做负对照，不是 readiness；Python CLI 默认仍要求各至少 1。

Verifier 独立重算 geometry、physical ownership、完整原生 Foot 名单、subcell/世界坐标、route epoch、revision、native numeric ID、target-order 分类、真实 occupancy/air membership、每个 Cell publication 版本及应更新 halo 数量、source hash 归还及 coverage。每个 real Cell 的 Foot subset 发生变化必须存在同一 frontier 的 Cell delta；fringe 由 Rust 的全局 snapshot typed check 覆盖。Verifier 核对报告摘要，不在 Python 重跑 native Sim 或重建完整 state hash。列出真正越区的 type、active locomotor、layer、owner pair、峰值，与原版 registry 中未越区的类型分开报告。

## 5. 测试及 12O 合批方法

```sh
python -m unittest tools.test_federation_12g
python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run -- test -p vera20k-sim-world --features region-authority residency_tests
python -m tools.cargo_run -- test -p vera20k-authority --lib --bin vera20k-server
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-server
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --workers 7 --ticks 900 --stock-foot-probe foot900 --map-probe-cols 2 --map-probe-rows 2 --map-probe-halo 2
python -m tools.federation_12g foot900
```

显式命令：追加 --foot-probe-orders orders.csv（默认关闭自动生成）。自然 crossing 对照：--foot-probe-auto-orders 0 --foot-probe-min-command-crossings 0，独立 verifier 也显式使用 --require-command-crossings 0。先用小地图，跨 seam 步兵、车辆、海军、飞行、两栖、桥/隧道、矿车、Chrono、密集对向交通分别建立具体订单表；无实际覆盖的类型不能标为通过。900 ticks 限制是大量 correctness IO 的测试范围，正式长期性能另做 18k/36k。

本轮新增 20 个 Python evidence 测试（全部 federation Python 测试 206 项通过），包含伪造/缺失跨区、同帧 Cell publication、错 Halo 数量、错 owner/epoch、numeric identity、遗漏 Foot、失去 occupancy、精确位置、伪造命令越区等。新增 Rust isolated multi-row move、目的地冲突原子拒绝、non-Foot lease rollback、真实 native constructor 四个 Foot 类型、直接对角/远距离 route、suspended/outside、known-retired ID、版本票据及联合事务故障注入等测试。当前环境没有 cargo/rustc 和零售游戏资产，Rust 编译/运行及实图语义验证仍待 12O 合批；不声称已测得性能提升。

## 6. 12G 剩余 gate 与下一轮

不将用户目标降级为只做投影/日志。12G 的主要未闭合条件是**让实际 native Foot 在其所属 worker 的 Simulation 中推进**，再根据真实位置原子交接。下一轮优先完成以下接入，而不是跳到 12H 假设全局引用已解决：

- **12G.1 — Reader/writer admission：** 把 native MotionQuery、FootCoordinate、path/zone 查询、raw Mark/Clear、ordered Cell insert/remove、Air/hidden occupancy writer 接到唯一 map authority；跨区查询使用明确 read-set/dirty journal（含远处目标、global Dummy、桥/隧道）。全量观察差分只保留作测试 oracle。冲突按确定性排序预检并提交，不能让 halo 过期值直接决定合法占位。
- **12G.2 — Worker residency / turn：** 同源 bootstrap + 真实分区存储，dest worker 持有实际 Foot row/manager，源端不再持有，完整必要的 Logic/Display/Cell membership 与全局 House/registry 保持唯一。先支持最小无外部引用的两区真实 native turn，其他对象/未解析引用须显式阻断而非删减玩法，并用 native 单 owner 与双 owner serial/parallel 同命令验证。关闭无真实 worker frame、无实际 native movement writer、无永久 attach 的 gate 后，才进入 12H 全关系图。
- 目前状态只证明数据结构/事务设计及 Python 检查器；本机未能实测 native probe，不能引用 12G 的新分数。默认普通游戏仍不受影响，继续独立 feature 和 server executable。

12O 性能计划不变：Original Hard、120 席、相同地图/规则/初始对象、8T/16T、至少 18k 帧；完整 native 单 owner、相同分区 serial、相同分区 parallel，同样跨区接触与 AI 对手范围。不可把本 correctness probe 的全量扫描、异构 Debug 或 CSV 成本当成生产 worker 成本。
