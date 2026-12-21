# 12E.2：全局稳定身份、统一字典、原生坐标所有权

基线：`f5b5a03`（12E.1）。本批次建立实际 native constructor/allocator 的新的可选命名空间，不更改正常对局、旧 12C cropped-map benchmark 或客户端/帧同步协议。不发布、不合入 upstream。暂时仍不允许跨 Simulation 激活；12O 集中实机验证安排保持不变。

## 实现与约束

### 全局 stable ID，不是 Scenario native numeric ID

原来的稳定 ID 分配集中在 `StableIdCursor::allocate`。本轮通过 `region-authority` 增加 `StableIdLane`，在创建首个原生对象之前由 authority 分配不可变 creation lane。lane 是创建来源，不是对象当前区域、玩家或 OS 线程。逻辑 lane 数固定在对局内（最多 1024 是编码/布局上限，不是已验证的玩家/worker 并发能力）。

每 lane 使用 1-based ordinal；每 256 个 ID 为一块，按 lane 交错分配：
`id = ((ordinal-1)//256 * lanes + lane)*256 + ((ordinal-1)%256) + 1`。
无需互斥锁、atomic fetch_add、等待另一 worker 发 ID。原生 cursor 中带模式标记，但实际对象 ID 小于 2^53，避开引擎 presentation particle/animation 的高位保留区间。不采用每 owner 巨大高位 ID 前缀，减少直接落入 PagedIndex 高 ID sparse fallback 的风险；仍需在 12O 测量稀疏页/缓存成本，不假定零开销。lane 内单调；全局时序不再由数值顺序表示。到编码极限必须停止分配，不能跨入相邻 lane 或复用 ID。

旧默认 cursor 仍是原先 transparent u64、1 开始逐次加 1。实验 cursor 不可写入普通 player-save，也不可通过普通快照恢复入口（明确拒绝）；以后需 authority session checkpoint 包含 matched lane count、字典 epoch、全局 ID directory、world memberships 等。旧 snapshot schema 没有新增 serialized 成员。本轮不启用实验世界的持久化存档。

已有 snapshot object-index 的真正 registry/embedded ID 检验作为审计数据源，涵盖 entity/anim/terrain/projectile/wave/particle/spotlight/smudge/disk laser/retained overlay 等真实 store，不另维护一份易漂移的列表。probe 要求所有现存对象的 stable ID 解码到正确的 creation lane 和已发行 ordinal。该检查适用于尚未接受外来对象的创建验证；迁移后要用正式目录检查外来 origin。

**重要区别**：`NativeUniqueIdCursor` 是原版 Scenario numeric ID（i32）；用于 vehicle theft tie-break、powered-unit 更新以及 superweapon 去重等真实逻辑（见 `vehicle_theft.rs`、`powered_unit.rs`、`superweapon/protect.rs`），不是单纯的 Rust 对象索引。不能把新的 stable ID 截断为 i32，也不能为使测试通过而重写 native numeric ID。probe 刻意保留 native prefix/RNG，报告同名数值的重复（当前两份全图 copy 预期重复），阻断跨 Simulation 激活。

### 同一份有序字典，而非运行时全局锁

`NativeDictionary` 是 coordinator 持有的 immutable Arc admission table。每个 owner 继续使用原生快速 StringInterner / type handle cache，初始化阶段使用完全一致的原始 index/name 顺序；仅允许 append，不得重排 live handles。规范化重复、长度漂移、raw handle 名字不一致时拒绝。新的名字按规范化名称确定性排序，已有名字保留原 casing。

`admit_dictionary_epoch` 是在已提交边界拥有整个 cohort 的 in-process 预检/append API：要求 lane 数、参与者、帧、规则配置 hash 和文件输入 hash 一致，先验证全体再追加，刷新本地 derived type handles。没有每次 intern 的全局锁，也没有每帧扫描开销。生产 threaded protocol 尚需把它接入 prepare/ack/append/ack，并在真正消费新名字之前 admission；目前不自动拦截普通 native interner 在 frame 中动态插入名字。probe 在边界拒绝任何未入表/不一致名字，不能用运行时别名猜测或重写。

### 原生完整地图坐标

`WorldOwnership` 从原版 `NativeStartBounds` 构建共享 native CellStruct rectangle，按半开矩形划分（支持奇数尺寸、不规则等宽余数）；保留 world x/y leptons、height、subcell、原始 cell，不做旧 cropped-grid 的坐标平移。多区块 footprint 返回有序的覆盖 owner 列表，超界明确拒绝；可处理四角交界中的矩形交集。原生 CellStore 的 playable diamond、水域、悬崖、桥等地形裁决**未**由 rectangle 取代。limbo/运输对象不依据 stale pose 决定 owner。

Directory 新增区分 cropped/new native layout 的构造路径：同一全局 House name 预期绑定到所有 owner；注册 birth 时用 creation ordinal 构造 GlobalId，route 所有权改变时稳定 native ID 不变。native group/single stage receipt 强制同一 ID，跨 owner lookup 直接从 creation lane+ordinal 解码 GlobalId，再取当前 route。pending/busy 状态仍拒绝路由，拒绝 late/reused/foreign birth；birth 注册必须按每 lane 递增 ordinal 全量登记。原生 world-coordinate command 在 directory 中保留原坐标，返回原 owner route 以及目标区块；非相邻区块也可以进行 *事务申请*（Chrono 等），但真实 placement/gameplay 准入在以后完成。本轮没有给 command 做跨 owner 执行，也没有创建/复制真正 House。新路径不改变旧 region-local ID adapter。

引用 resolver 可使用全局 stable ID 查找已确认 Entity 的当前 route，不再误向 creation lane 或源区检索；未解析、非 Entity、广播 expiry 仍 fail closed（完整跨 owner 类型证明/引用图尚未实现）。

## 真实加载路径正确性实验

新 CLI opt-in `--stock-namespace-probe DIR` 使用和 12D stock session 完全相同的 Battle/FFA/Hard/retail admission checks。authority 先加载一份普通原版全图（control），推进至指定有限 frontier，记录 control 发现的有序字典。释放 control 之后依次加载两份相同的完整地图，在原版 staged Simulation -> terrain/objects 之前安装不同 creation lane 与同一字典，通过普通原版 frame 执行推进相同帧数。顺序加载减少峰值内存；这里**不是**两个同时运行的区块，也不是 partitioned benchmark。

预先加入 control 稍晚用到的名字有可能影响 native `get` 存在性分支，不能认定原版语义无条件相同。probe 在 boot/end 比较实际 stock control 的：
- 按 creation ordinal 归一化的完整真实 registry ID inventory（不把不同的稳定 ID 数值直接比较）及实际 allocated cursor。
- Entity name/category/owner、numeric native ID、原始 cell、固定点 subcell、native world coordinate、血量、limbo/live 状态、region anchor。
- 实际 House handle 顺序、每个时点的 raw dictionary、三个完整 RNG logical states（每个包含 250 words）、native Scenario numeric cursor。
- 两 lane 的稳定 ID 交集必须为空，另计算 numeric native ID 交集，不作假的 numeric uniqueness claim。

输出 manifest、dict、三实例 raw summary/object/entity/House/dictionary/RNG CSV 及 comparison。COMPLETE 在全部比较通过才写入；故障/提前终止/不匹配不宣称 success。Python verifier 独立重算 ID 公式、全部 registry/actor、anchor、字典、三套完整 RNG 状态和 numeric duplicate count；拒绝不完整报告及将本实验标记成 partitioned match。这里只检查 sampled projections 和 RNG，不是完整逐帧原版行为等价证明。

## 12O 验收（当前不用用户另行测试）

使用小型真实零售地图和少量 Original Hard AI，先完成旧 12D/12E.1 的 ordinary oracle 与同 owner roundtrip，再执行：

```sh
python -m unittest tools.test_federation_12d tools.test_federation_12e tools.test_federation_12e2
python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run -- test -p vera20k-sim-world --features region-authority federation_tests
python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_namespace
python -m tools.cargo_run -- test -p vera20k-authority --lib --bin vera20k-server
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-server
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --workers 7 --ticks 60 --stock-namespace-probe ns-60
python -m tools.federation_12e2 ns-60
```

同一小图可在 300 或 900 ticks 再试，交给 12O.x 处理任何编译/原版加载/semantic projection divergence。8T/16T、18000+ 帧基准要等真实区域 authority 实现；严禁将 probe 的数据用于 speedup。

本地检查：67 项无资产 Python tests 通过（56 既有 + 11 新增）；12D schema inventory 精确通过（44 owners/853 fields，不改 schema），cross-owner-ready gate 仍有意失败。Rust tests 已加入，但环境没有 Cargo/rustc，无法验证编译/运行；无新 native scores。

## 下一阶段 12E.3 与 12F 的决定门

- **一次真实 stock bootstrap** 产生完整 map、全部 House/触发器/原版 numeric identity prefix。切勿以每个 owner 各自加载一张完整原版地图作为正式架构（probe 仅隔离命名空间实验）。真正世界切割要划分保存/构造的实际状态，不复制全局脚本或中立实体。
- 先审计并实现 **native numeric ID** 的 coordinator admission。保留一次原版 bootstrap 的实际 numeric IDs；后续 runtime constructor 需要确定性独占 numeric range/统一有序 grant（32 位限制、wrap、顺序敏感玩法必须正面测试）。不应引入全局 atomic race，也不能把原版 numeric IDs 简单替换为新 stable ID。分配额度耗尽以 phase boundary 处理；native prefix、原版 gameplay effects、构造和删除日志需核对。
- 继续实现真正跨 Simulation 的 source/destination world memberships 交接，须处理实际 occupancy/Logic/Display/air/House 统计、pending effect 和 manager 稀疏状态。先真实双 owner rollback，再打开可执行 attach；一个兼容字典不等于完整 native reference graph。12F 负责完整 retail map 地形/边界所有权。
- 仍有 436 成员语义未分类、853 成员未验证迁移；保持 `--require-cross-owner-ready` 失败。此次没有解决 arbitrary stock unit migration，也没有证明可替代普通 lockstep。
