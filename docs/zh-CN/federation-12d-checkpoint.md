# 12D：原版权威服务器合同、原生覆盖清单与正确性 oracle

状态：12D.1–12D.3 实现与无资产测试已完成；Rust 编译、零扩展 retail 资产启动及原生对局验证待 12O/12O.x 集中进行。基线为 `894ed31`（12O 集成备忘录），不改变上游客户端默认入口。本轮不是性能发布，也不是完整跨区迁移的声明。

## 12D.1 — 原版 native session

- 在既有独立 `vera20k-server` 二进制增加 opt-in `--stock-session DIR`。复用 `headless_scenario::load_session` → `SimRuntime` → `AuthorityHost/Engine` 的普通 native 帧循环；整张地图仍只有唯一 native Simulation。
- `SessionAuthority` 合同统一 native 与实验区域后端的 backend 标识、已提交帧和带序号的命令预约；两者共用 C+2 规则（下一帧可能已在执行）。但两者的指令类型仍各自独立：native 是可信进程内 `Command` 与 native ID，区域实验为带全局 ID/epoch 的 `Intent`。绝不声称现有客户端协议或区域对象引用已经可以任意转换。
- 服务器在边界接纳命令、在真实提交后发布 native receipt。NativeQueued 只是 native receiver 接纳，不能等同于实际移动/攻击/建造成功；NativeRefused 与 NotCommitted 有不同状态。有限队列（128 命令/帧、4096 outstanding）满时显式拒绝新命令，不影响 Simulation 推进。没有客户端 ACK 等待，不在 native 帧内做网络 I/O 或持有 admission lock。
- 保留 native Battle（默认）外交配置，亦可显式选择原生 FreeForAll 模式（mode ID 2）；不调用实验固定 FFA 逻辑。其他模式以及 team/co-op roster、launch options UI 绑定、多人席位/认证/reconnect 尚未处理。
- 只允许 Original Hard，检查实际创建的每个 Computer House 的 controller 和 difficulty index，而不是只信任参数名称。当前基线 Normal/Easy 默认可能选择 VERA controller。
- 验证 Retail build compatibility 和实际 Ares/Phobos/NPatch 及原始游戏 bug 修正开关均关闭；如生效则拒绝启动，绝不静默修改 rules。该条件仅表示 stock policy，不自动证明所有输入资产与原版发行文件逐字节一致。原版地图、规则、资源由 native loader 接纳或明确拒绝。
- API 可以设置无期限 RunConfig 并运行独立 native 实例；本轮 CLI oracle 专门限制有限帧数，不实现作为长期服务器的监听、管理端或持久化控制。

## 12D.2 — 内容及状态清单

`catalog.csv` 从实际加载的 RuleSet 依 native registry 顺序导出 object（包括 category、locomotor）、weapon、warhead、projectile、superweapon。所有 regional_support 暂为 unverified，不根据 12C 五坦克白名单标记其他单位已支持。Native catalog 注册不能替代单位行为验收；terrain、overlay、animation、AI team、trigger 等额外内容及其 registry/运行时覆盖仍需按后续里程碑补充。

`tools/federation_12d_inventory.py` 生成 `tools/fixtures/federation-12d-state-inventory.json`：

- 44 个明确的 native 结构/枚举，853 项字段或枚举成员（包括 cfg 备选项），10 个生命周期/接入入口；其中 436 项未分类，853 项迁移未验证。
- 包括 GameEntityWire、GameEntity、Seldom、Attachments、HotRow 及 HotCore/HotAux/EventState、MissionCom、ObjectSubstrate、有序 Logic/Display/occupancy、raw occupation、air slot、base reservation、manager stores、子控制器、projectiles、expiry listeners、HouseState、ScenarioSession、global owner、trigger/team 等。
- 明确候选策略：identity 分配/重映射、世界坐标变换、native lifecycle、可能可携带字段、递归引用审计、外部 manager、全局 authority、ordered spatial authority、legacy decode、扩展审计、派生/诊断审计等。未分类和未验证都是阻断标志。
- 即便字段属于 portable_candidate，也不能把它视为可直接 memcpy；例如列存储、interned type、native ID、引用图、局部坐标、空间列表插入次序、时间基准必须另做验证。GameSnapshot 在反序列化后会 reseed RNG，旧存档 wire 还有兼容转换，不是无损迁移格式。
- 内容清单由实际引擎动态产生；源码清单是针对指定声明的词法扫描和 review 候选表，不是完整 Rust 类型系统/引用图分析器，也不声明覆盖整仓库。后续增加 nested owners、真实引用枚举和验收证据，才允许调整 transfer verdict。一旦字段、类型或 cfg 发生变化，`--check` 非零退出，避免维护时悄悄漏项。当前 `--migration-gate` 必须失败。

## 12D.3 — 原生 oracle 与迁移守恒合同

正确性和性能 evidence 分开。oracle 不输出 timing CSV。

`manifest.csv` 保存 map/rules/file inputs hash、native mode、AlliesAllowed、rule policy、seed、实际 worker 数、tick_ms、帧预算/提交量、结束原因等。 `houses.csv` 保存 native House 顺序与实际 AI profile；`objects-start.csv`、`objects-end.csv` 保存 native ID、所属 House、类型与坐标；`hash-owners.csv` 使用 production StateHashOwners 在初始时刻与已提交采样帧计算 41 个 native owner + interner 的 state digest，非伪造或仅 tick % 15 的缓存值。Native hash 不是未来区域化 normalized canonical state：异 ID/分区布局不能直接比较。 `identity-deltas.csv` 验证采样间隔内 ID 净增/净减与对象数量，但不证明间隔内每个生命周期事件皆可见。`terminal-hash-owners.csv` 明确保存终态；若 native advance 未提交而 MatchEnded，不把终态标成最后一个已提交样本。 `receipts.csv` 保存指令预约与 native disposition。

`--stock-probe-stop` 可在初始真实本地移动实体上预约一条 native Stop（第 2 帧）。它检查原生接纳链路而不声称已完成某次实际动作。默认无额外指令，用自然对局。所有文件在 owner 结束后写入新目录，COMPLETE 标记最后写入；未完成 evidence 拒绝比较。

`tools/federation_12d_oracle.py` 检查完整证据、同模式/seed/规则/帧预算、实际 Hard profile、完整 42 owner 列表、每个已提交采样帧和 ID 数量守恒、native 队列 receipt。不同 worker 数可比，其他关键输入不同即拒绝；输出首个证据差异，默认要求相同且完整的帧预算。早结束必须显式 `--allow-early-end`，仅比较同样结束的正确性 evidence，不外推性能。

`tools/federation_12d_transfer_contract.py` 是 12E+ 零 native-turn handoff 事务的可执行合同（人工构造 fixture，非当前引擎导出结果）：
1. 初始集合对全局 ID 唯一，每 ID 恰有一个真正 owner（包括 limbo、乘员、子实体；远端只读 ghost 不计为 owner）。
2. 单次事务内不允许游戏规则推进。在规范化世界坐标、全局 ID/语义引用、原生 timer/mission 和外部 manager payload 后，迁移前后状态摘要必须完全一致；对象所有权迁移时 epoch +1，未迁移对象保持 owner 和 epoch。
3. 语义引用保留 role/ordered slot/目标 global ID。跨区、组迁移以及双向引用仍需解析；无悬空引用、不丢经理状态、不复制或遗漏实体。实际 transport、team、projectile 等需要各自真实 producer。
4. 事件序列连续、每次所有权变化恰有一条 transfer event，无静默丢弃。真实 gameplay phase 的 creation/destruction、combat、economy、trigger 等不是迁移事务，另做事件分类、守恒和 native differential。

12E 的前置条件是以真实 native 状态和完整引用图驱动上述合同，先明确未分类字段的归属和 fail-closed 策略，不能跳到“所有原版单位已可迁移”或开放客户端。

## 12O 集中验证（本轮不要求用户运行）

开发机当前没有 Rust 工具链，也无零扩展零售资源，不能提前声明编译或游戏测试通过。

在仓库根先运行（Python 无资产）：

```sh
python -m unittest tools.test_federation_12d
python tools/federation_12d_inventory.py --check tools/fixtures/federation-12d-state-inventory.json
# 下条此版本预期失败：它是未来完整迁移 gate，不是本轮 regression 失败。
python tools/federation_12d_inventory.py --migration-gate
```

12O 有 Rust 的开发机一次构建验证，继续使用项目 cargo owner：

```sh
python -m tools.cargo_run -- test -p vera20k-authority --lib --bin vera20k-server
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-server
```

用同一个 build artifact（将 `SERVER` 替换为 Cargo owner 记录的 release 可执行文件，Windows 为 .exe），同 map/seed/帧长、相同本地资产（`RA2_DIR`，输出父目录已创建），先小型真实 retail Battle：

```sh
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --seed 24301 --ticks 600 --workers 1 --stock-session oracle-1 --oracle-interval 15 --stock-probe-stop
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --seed 24301 --ticks 600 --workers 7 --stock-session oracle-7 --oracle-interval 15 --stock-probe-stop
python tools/federation_12d_oracle.py oracle-1 oracle-7
```

再测不含 probe 的同地图、同成对配置。选择真实可开 120 席的大图且完整性门通过后，12O 的 1/8/16T 或用户选定 CPU mask 长测至少 18,000 帧、按自然胜负停止；与 `12O` 备忘录的 regional serial/parallel、真实边界压力、P95/P99 等套件合并。本 oracle 开销包含完整 native state hash，仅用于 correctness；不要把其 elapsed 当作优化得分或与无诊断 sim-bench 直接比较。

## 本轮验证结果

- 48 项 Python 回归测试（其中 19 项为新增 12D source/fixture/contract tests；同时涵盖现有 12A/B/C、可玩、身份、迁移传输）全部通过，无 retail 资产。
- `--check` 符合当前源码；`--migration-gate` 预期失败。Rust 单元测试已加入源代码，未在本机运行。
- 不改变 core Simulation 实现、不接入客户端、不强制旧 server 使用 stock oracle、不将 RegionalExperimental 标成 NativeStock。12E–12N 仍须实现并验证任意原版单位及对象图、边界逻辑、全局原版权威，随后才比较有意义的 120 人长期性能。
