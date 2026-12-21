# 12F — Native map 所有权、只读 halo 与提交边界

基线：12E.3 `8c37df8`。本轮实现的是**从真实原版地图生成区域 Cell 权威投影，并验证增量发布语义**。它不再以合成平坦地图的 splitter 来描述空间。此阶段仍然不切换正常游戏的 native reader/writer，不运行独立的区域 Simulation，不接入客户端，不生成性能分数。

## 1. 一次原版加载，完整连续世界坐标

`--stock-map-probe` 使用现有 Stock/Original Hard loader，仅加载一局原版地图；保留唯一的源 Simulation（包括 House、对象、脚本、触发器、原版 RNG），而不是为每个 owner 初始化地图。

- 区域使用 12E.2 的 `WorldOwnership` 原生坐标切分；不会移动地标、目标、Cell 或对象坐标。所有真实 allocated Cell 仅有一个投影 owner，保留菱形稀疏分配及 storage index。四个矩形是 ownership 范围，不是四张 playable 地图。
- 保留 512/1024 固定步长的 native Cell alias；无效地址区别于跨区真实 Cell。全局 mutable Dummy 不能由各 worker 分别 stamp 或从边界生成虚拟 Cell。诊断只调用不修改 Dummy 的 native index 接口；真正的 Dummy 有序请求仍待实现。
- 每个 Cell 保留完整 resolved terrain record（坡度、高差、土地类型、水与桥等）、持久桥 flags、动态地形状态、overlay/smudge、signed raw Tube index、地面/桥面的独立 raw occupation bits/owner、实际有序 occupancy 的 stable ID、layer、亚格和建筑标志、hidden occupation 数量、air slot、base reservation、PathCell、reduced zone labels 及 13 个 native nonbridge movement-zone labels。
- 单一只读 global snapshot 保留真实 Tube registry/数值 ID/方向和步进路径、桥梁端点、terrain animation descriptor、waypoint slot 和名称字典。原生未分配 Cell 位置上仍可能有 raw map-plane 数据；这些作为全局 fringe 保存，不伪造 real Cell，也不丢弃。未支持的动态地形形状或分配变化先拒绝。
- native triggers、初始对象、全局 Houses 等仍由源 Simulation 持有；probe 额外记录原版对象 anchor/占用跨区情况及触发器哈希，但未执行实体或关系迁移。

## 2. Owner / Halo / Remote / GlobalDummy

每区 dense slot index 对应 packed real Cell rows，稀疏 halo 中只保存外国权威 Cell 的版本值；全体共享只读 allocation geometry 和 global snapshot（Arc）。

| 查找结果 | 意义 |
|---|---|
| Owned | 所属 owner 的权威投影 |
| Halo | 已发布的邻区只读版本 |
| Remote | 真实 Cell 位于 halo 之外，返回实际 owner，不当作空地 |
| GlobalDummy | 原版 native lookup 确实无法解析为 real Cell |

halo 宽度 0–32，可覆盖拐角、多个较窄区块，发布范围按坐标反求相交区块而非向所有 owner 广播。geo/halo lookup 不依赖每次跨 worker 加锁；当前对象借用仍由单一调用者控制，这不是无锁区域执行结果。

例如四区交点的 Cell 归 owner 3；如果其可见范围与另外三个区块重叠，owner 0/1/2 都只能读取同一已提交版本。原版地面/桥面占用不会合并为一个布尔值，同一 stable ID 可表现出跨区 footprint，不意味着对象被复制。

## 3. 版本提交和拒绝策略

投影更新使用 MapBatch：source frontier、destination frontier、global revision、逐 Cell expected revision、owner 与真实值。先预检整个 batch（包括所有 halo 的版本、唯一性、storage identity、有效字典 handle、append-only 字典、全局 fringe 等）再提交。拒绝 stale、重复、错 owner、非法 allocation 和无效 revision 等输入；拒绝时不允许先写一部分区域。成功后每个变化 Cell revision +1，更新所有 halo subscriber；global snapshot 变化与该批次同时提交。未变化 Cell 不增加 revision。

原版 map probe 在 boot 与指定采样 frontier 从唯一真实 stock Sim 提取全量快照，差分后提交，和源帧逐项比较 typed data。还逐格验证原版坐标及别名查找，并检查提取/查询前后 source state hash 与 Dummy snapshot 未变。当前采样可以跳过中间帧，没有实现生产环境逐 committed turn 的 dirty publication。全量扫描、typed compare、CSV 序列化的开销不能纳入生产性能比较。

## 4. 验收与证据

本地无 cargo/rustc、无零售资产；仅执行 Python 测试与静态检查。全部 federation Python 测试 186 项通过（其中 12F 新增 15 项）；12D inventory 检查仍匹配 44 owners / 853 members、436 未语义分类、853 transfer-unverified、10 lifecycle hooks，cross-owner-ready gate 按设计不通过。加入 Rust 稀疏地图/原生 overlay、smudge、raw occupancy、Dummy 不变验证，以及四区 alias、corner halo 发布、错误批次无部分提交、无变化批次和非法 allocation tests；尚未编译运行。

12O 合批时首先执行（SERVER 为已构建的 vera20k-server）：

```sh
python -m unittest tools.test_federation_12f
python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_map
python -m tools.cargo_run -- test -p vera20k-authority --lib --bin vera20k-server
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-server
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --workers 7 --ticks 60 --stock-map-probe native-map60 --map-probe-cols 2 --map-probe-rows 2 --map-probe-halo 2 --map-probe-interval 15
python -m tools.federation_12f native-map60
```

新目录才可启动；manifest 明确记录 stock_bootstraps=1、partitioned_match=false、performance_evidence=false。默认 2×2、halo=2、只采 boot/end；支持每 1–900 帧的小型 correctness probe。输出 source/owner/halo Cells、revision/publication、frontier、query、原版 occupant/anchor、dictionary、waypoint、Tube、bridge、animation、fringe CSV。全部验证且 flush 成功才产生 COMPLETE。Python 从原始 CSV 重算 ownership、应订阅范围、revision 与 delta 计数、固定步长 alias、Dummy、全局表与 actor anchor/occupant 约束，并检查报告的 typed debug digest；不从摘要重建完整 native state hash。

优先选择实际包含非平坦地形、水、桥梁、隧道的原版地图，补充奇数切分与 halo 0/1/2/4 对照。必须真实触发跨区动态变化（如桥破坏、墙损伤、占用变化等），仅静态一致不足以证明地图变更正确。实图支持取决于现有上游 loader 与实际验证，而非宣称所有原版地图已通过。

## 5. 下一步与仍未解决的依赖

12F 是 12G 的地图前置条件，而非完整地图引擎切换。后续必须将 native movement/placement/occupancy writer 接到唯一 owner 的实际存储；拆解 path/zone hierarchy（含 high-bridge traversal、任意距离查询和 invalidation），共享只读资产 catalog，协调跨 owner footprint、桥、隧道和有序 Dummy 操作；不得仅以 halo 中旧值判定本帧占位。需要精确 dirty journal、共同 frame barrier、失败阻断以及实体/引用/House membership 发布，才能让各 worker 真正执行独立 Simulation。这些尚未实现；跨区寻路和交战、原版大型对局性能均无新增结论。

保持 12O 集中评估：相同 stock 地图、相同 120 Original Hard AI、相同原版规则；native 单 owner、同分区 serial、同分区 parallel；8T/16T、18k+ ticks，包含长期发展、区域热点与 seam 交战。严格语义未通过时不发布可比加速分数。

维护边界：新增代码位于独立 authority server 与 opt-in region-authority feature 的读取接口。默认普通游戏不需要这些投影，也不执行全量诊断。
