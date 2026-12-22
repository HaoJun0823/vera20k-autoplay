# 12J.2 — 原生区块实体计算与全局帧单写者的交接

## 已接入的执行路径

延续 12J 的 `NativeLifecycleBridge`，新增显式 **advance_regional_global_turn**（单世界独占模式也可调用 **advance_regional**）。12H.5 的真实行迁移仍先取得独占 custody。只执行一次 `advance_app_frame`；House、Factory、Team、Original Hard AI、外交、时钟、所有 RNG 与世界写入仍在原生 Simulation，不在区块 worker 中复刻。其他 creation lanes 保持真实冻结，不伪造 clock/cursor。

- **实体准入**：在原生 `prepare_actor_pass`，复用已有 `Batch/RegionJob`、路径搜索和扫描 worker；按实体当时的物理 Cell 在 canonical allocated map 中查询 owner，不按创建 lane、目标 Cell、halo 或本地坐标猜测。每个区块拆分为最多 128 条 Logic entry 的任务，包括等待路径、非实体与查不到真实 owner 的显式 None 桶。后两者仍按原生入口判定，不能作为区域所有权证据。回传完全沿用 `finish_region_jobs` 的 Logic 顺序 scatter、路径重启和扫描安装。原生 resident mission-page 模式及阈值不变；显式 federation 请求不依赖该缓存是否启用。
- **移动决策**：在 `run_movement_phase` 的只读 `ParallelMoveView` 中以同一 canonical owner 分类；区块任务最多 192 条候选，使用现有持久线程池。每条候选沿用 `compute_one_mover`、车辆排队判断和私有 detached Dummy scope。Dummy stamp 仍转为原生 Deferred。实际返回结果带原始候选 index，检查无重复/遗漏后重建普通 decision pages；原生 `MovementScratch::commit` 以及 deferred locomotor、Cell claim、占位跨界、路径与 world follow-up 顺序不变。不允许 region job 自行写实体或全局状态。
- **帧级 receipt**：`FrameEffects` 借用本帧 owner lookup 和观察回调。必须收到一次 Begin、一次 AdmissionComputed、可选一次 MovementComputed、一次 End；没有移动候选允许空 movement。每条 Logic entry 必须产生一条计划或等待记录；候选决策也必须恰好一次。发布前验证真实 job 计数、owner 范围与 phase 顺序，`LifecyclePublication.regional_phase` 随既有 map/lifecycle/global frontier 一次发布。非区域调用没有该 receipt。失败后仍遵循 12J sticky terminal，不进行重放。
- **模式门槛**：显式区域模式只允许原生 separate turn streams 且关闭 sleep-check 诊断；错误模式在 coalescence 及 numeric grant 前拒绝，不擅自启用不同 RNG 模式。原有 `advance_global_turn` 保持兼容。

## 验证

新增 Rust 检查：
1. 真实原生四 House（含两个 Original Hard AI）跨两个 canonical regions 的准入与移动，向对区下达 Move 和外交命令，比较普通 native frame 与 regional frame 的全局审计、全局/生命周期快照、delta、admitted commands 和 canonical Cell/Halo 内容；要求真实 job 至少覆盖两个区域。
2. 页宽边界、交错区域、None 桶、零候选、复用 scratch、候选 exactly-once、Dummy stamp fallback 与原本顺序页结果一致。
3. receipt 缺失/重复/乱序、foreign owner、计数不完整拒绝，空 movement 合法。
4. bridge 的共享 RNG 模式拒绝与真实 parked workers 保持冻结；禁止非零独占帧后的无证明 worker resume。

运行：
- `python -m unittest discover -s tools -p 'test_federation_*.py'`：206 个 Python 测试通过。
- `python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json`：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified；持久 owner 声明未变化，不是迁移验收。
- `python -m tools.cargo_run -- test -p vera20k-authority --lib native_region_phase` 和 `python -m tools.cargo_run -- test -p vera20k-core --features region-authority --lib native_region_phase`：当前输入 ZIP 无真实 Git checkout，且环境无 rustc/cargo，runner 在 git rev-parse 前置检查退出。Rust 测试已编写但未编译/运行，不声称 Rust 通过。
- 增量补丁和 12G3 累计补丁在规范化 LF 的独立合成 baseline 上检查 apply/reverse/逐文件内容一致。

## 仍未开放的边界

本轮是同一原生世界内真实区块 compute + 原生 ordered commit，并不是两个完整 Simulation 或跨进程区块在同一 tick 各自写入。全局 snapshot 在已提交 frontier 对外不可变；原生同帧 compute 读的是当前阶段原生只读视图，而不是把上一帧 House snapshot 强塞到 gameplay。完整 Foot AI 副作用、攻击、弹丸、trigger、生产、队列、House/AI 与跨区生命周期写入仍由 native owner 执行；本轮没有重写它们，也没有恢复 parked lane 的全局状态。没有真实多线程/零串行开销证明、retail 场景或 120-seat 压测。下一步应扩大可分离对象阶段与明确 ordered effect receipts，再处理 12K 战斗，不放松 12D/12H/12I gate。
