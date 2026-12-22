# 12I — Exclusive native production/lifecycle authority

基线：上一轮 12H.5 已交付补丁；原始 12G.3 ZIP 无真实 Git 元数据，当前增量没有上游 commit、PR 或 push。12I 的既定目标是全图建造、部署、生产、建筑占地及身份生命周期。本轮实现其独占权威 correctness 原型；不宣称已经把 12H 活跃多 Worker 动态切换成该模式，也不改变默认服务器模式。

## Native state and authority

- `src/sim/world/native_lifecycle.rs`（region-authority feature）：从本来就存在的 EntityStore、native stable/numeric allocator、save identity inventory、FactoryRegistry、Logic/Display、pending-delete、Dummy 和 state hash 提取实际已提交观测。实体 census 保留所有类别、held limbo、死亡等待 finalization 的真实记录；不会由 Foot 投影是否存在来推断出生或退休。实际 Factory holder、owner/category、construction order、held stable ID/type、进度、complete/on-hold/suspended、queue count 均来自 native owner；禁止重复或失去 native product/holder 的观测。
- `services/sim-server/src/native_lifecycle.rs`：独占接管真实 `Simulation`/`RuleSet` 与单 lane 启动 fence，绑定私有、值守恒的 native Dummy。地图仍可多区划分；actor/Factory 的生命周期 owner 唯一。继续使用已有 `NumericAuthority` 的确定性 grant，不另写 constructor、House 支付、生产、部署、建造、卖出规则。仅 admission 允许本帧受限命令（Move / queue、suspend、cancel、place building/mobile、deploy、sell），完整 native `advance_app_frame` 执行一次。合法性、完成与退款均由原本 owner 决定，而非服务器重新判定游戏规则。
- stable ID 由真实 creation lane/ordinal 审核；numeric ID 由 grant 实际消费区间审核。保留身份不得改 numeric ID；新可见 stable/numeric pair 不得引用旧 cursor 范围或其他 registry 已有 ID。两个 census 之间出生并消失的不可见 ID 通过实际 cursor 被永久烧掉，不伪造出生/死亡事件。普通 held->live、alive->pending、owner/class 状态变化与真 registry removal 分开；全局 registry 转类采用保守拒绝，已知 particle child->detached 除外。
- 建筑的 member 清单由真实 ordered native Cell list 生成，保留 coord、canonical cell owner、native ordinal/layer 和单独 actor owner。不同区域的占地指向同一 stable ID，不会创建多个建筑或重新生成 raw bytes。完整 NativeMapFrame 的 raw/list、native PathGrid/Zone、reservation 等现有可观察 planes 使用原有 NativeMapPartition 全批前置验证与发布；不存在第二份矩形占地/放置规则。拒绝 dangling list/air、重复 member、limbo list、建筑 fringe。Factory/identity/footprint/Dummy/native output 与 map 共用同一提交帧。执行后任何异常为 sticky poison，旧 map 和 committed projections 不会部分发布；不支持对已经执行的 native frame 回退重放。声明的 constructor 上界目前是 fixture caller 提供的，不是已证明的任意原版对局预算。
- 12H `federation_residency_registry_gate` 补上真实 FactoryRegistry：即使暂时无持有产品，非空 Factory registry 也不允许进入/迁移/继续运行 movement-only cohort。12I 独占模式不调用 12H ground-only registry gate。House 生产队列不被复制或并发运行。

## Tests and verification

新增 8 项 Rust tests（尚未编译/运行）：真实 Begin/Cancel/重新 Begin（不同稳定与 numeric ID）；等待同一建筑 product 完成、占地冲突拒绝/retry、跨切分线成功 placed（同 ID）；真实移动产品 Begin/完成/Place（同 ID）；原生建筑 Sale 两区占用清理与实质退休；Deploy 原生替换和 allocator receipts；20 帧同原生直接控制（完整可见状态、state hash、Dummy、输出顺序与原生 map）；未来命令、旧 stable ID 复现、retained numeric relabel 拒绝；执行后故障拒绝 publication/sticky poison。测试确实调用原生普通帧，未把直接 fixture 出生代替运行期生产测试。所有 synthetic rules 和地图为诊断 fixture，不依赖零售资产。

执行：`python -m unittest discover -s tools -p 'test_federation*.py'`：206 通过；`python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json`：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified。`python -m tools.cargo_run -- test -p vera20k-authority --lib native_lifecycle`：源码 ZIP 无 Git，在工作树发现阶段失败；本环境也无 Cargo/rustc。未有 Rust 编译或运行结论，Python 测试仅覆盖已有证据工具。补丁与 12H.5 LF 基线前向/反向应用、git diff --check 及文件内容一致性独立验证。

## Remaining gates / next safe action

- 12I 仍未完整验收。当前可执行边界是 **tick-0 单 creation lane 的独占全世界 authority + 多区 canonical Cell publication**；尚无从已运行 12H 多 lane/多 Worker 的无损 merge / switch / split 协议。建筑、非 Foot 关联、factory ownership、House global authority 和非 EntityStore registry 不可直接跨 Worker 迁移；未实现动态并行施工，也未测量任何提速。必须保留 12H 的 blocker，而不是让两个 House 副本分别跑生产。
- 下一步是把独占生命周期屏障接入真实 12H scheduler：所有 Worker 停在同一 frontier、核实全局对象/House/Factory refs 与 grants、独占阶段后恢复完整地图/navigation/registry 权威，只有通过全量验证才重新放行安全的分区。全局 House/AI 的独立 owner 仍按 12J 设计；不能把单世界对照当成区域并行证据。
- 真实 Rust fixture 运行可能暴露未分类的 factory holder、产品 limbo 状态、建筑 native unlimbo/exit 语义或 numeric inventory 缺口；必须定位而非放宽验证来让测试过。未覆盖出生并在同帧销毁的完整因果日志、全部 native numeric type/cell/tube ID、全部 stock factory lifecycle、建筑 fringe、网络 pause/resume 或崩溃恢复。12O 集中 native 编译/语义/120-seat 8T/16T 长测安排不变。
