# FERRY-001：运输协作服务的可观测生命周期

- 候选：`skylyn-vera20k:transport-service-observation@1`（PROPOSED）。
- 规范：SkyLyn v2.0；研究方向 RM-018、RM-019 和 RM-017，非规范修订。
- 宿主：vera20k-autoplay；代码基线 `2983480dc52d9307271bd7c299d8838ea863b2db`；候选 `e39dc9bab8cb82a2ffbbea30a8a6ee658f4015d6`（tree `b5990de6549a0f934819cc0579b11aa1f30048ba`）。
- 研究输入：维护者提供的 `skylyn (2).zip`，SHA-256 `373ab2cf9dcef0d61957e738d832719cdc6833f0f0d04d8e0071b63b9ed32f0b`，Skill 0.1.0；工作树归档不等于远端干净提交。
- 范围：原生运输任务的观测、统计与诊断。只供授权研发者评价；许可未审，未公开发布私有日志或源码，无跨项目认证。

## 1. 问题与实际证据

设计者当前优先恢复能力、积累可迁移经验，暂不以胜率验收。CAP-001 已完成候选修改但未收到新实战证据；本切片只增加诊断及验证，不再叠加采购、战术、资源池容量政策。

旧实战：`5cfadb040357b5928cdc144a3b322c3c35b2f6af`，`20261223T094556730580Z.zip`（SHA-256 `b3a792cd45892b05cf96263b5ba191c87a214469e1456a39e7a2cb580fc93507`），Smoke24，100000 ticks，18胜/5负/1超时。原始24局日志哈希经报告入口再次检查；新协议缺失，所有新指标标未测量，保持胜负结果。旧日志实际标记：475 计划记录（16局）；586 登载记录（15局）；74 落地交付记录（14局）；12 占领任务交接（6局）；62 战斗交接（11局）；7 未确认下车（3局）。计划可包含多乘员、重试和重规划；这些简单计数不能算作独立任务成功率。

最小复查案例：20024（已有观察到实际运输交付和所有权）；20145（联合任务退出与运输交付时间不一致，见 CAP-001）；20551、20679、21099（下车未确认）。这些现象不证明池化一定解决问题。

代码审阅：`composition.rs::expedition_carrier` 是条件响应式采购；`orders.rs::SpecialistShuttle`、`specialist_transports` 已管理预约、登载、落地和移交，`tasks.rs::yield_engineer_to_ferry` 支持同目标走路到运输的事务交接；`mod.rs` 的反馈及玩家接管和 `safety.rs` 的清理是额外释放入口。原生身份/预约必须保持唯一所有者。不能为统计另建分配器，也不能只记录正常流程忽略其他释放入口。

## 2. 修改与边界

| 分工 | 实际修改或保持 |
|---|---|
| L1 目的及授权 | 继续原有策略和 ControlBoard；没有启用新池容量政策 |
| L2 组织事实 | AssistBrain 原有 shuttle map 仍为唯一所有者，附加仅诊断的 house+单调 trip 号，不参与决策、匹配、预算或执行 |
| L3/L4 工作 | 原有登载、下车、返回、重试、移交和移除分支保持；在实际进入分支时记录事件，不凭命令猜测效果 |
| Host | 原生 inside_transport、已观察的位置、连通核验及实际准入来源不变 |
| 研发验证 | Python 重放事件，区分独立预约与预约内乘员，校验同一资源排他、身份、顺序、缺测；按原因聚合，数据矛盾只标证据不一致，不直接认定行为缺陷 |

真实代码：`src/sim/strategy/assist/{mod,orders,safety}.rs`、`tools/autoplay_benchmark.py`、`tools/skylyn_regression_gate.py`、`tools/skylyn_daily.py`。新候选标识 `skylyn-native-capital-transport-evidence`，延续9项资本测试，新增2项原生 Rust 测试（11个固定必需发现名）。

## 3. 证据协议 schema=1

- `skylyn_ferry_service_metrics`：当前 house 实际进入运输例程的协议标志。
- `skylyn_ferry_service`：tick、house、trip、carrier、target、event、actor、reason。标识只在当前 house 的 brain 生命周期和本局日志内使用；同 house 重启的重复 schema 标记视为身份歧义，不强行合并。
- created/reserved：组织预约（包括 provisional_capture）；transfer_admitted/refused：原生准入/显式拒绝，未准入的关闭原因单列。boarded：观察到原生乘载；landed：区分 connected 与 proximity_only（旧策略配置仅验证下车附近位置）。capture_handoff：实际任务交接，不等于建筑易主；combat_handoff：交付记录写入，不等于取得战斗效果。
- boarding_refused/handoff_refused：原生拒绝，不能计为终局失败。departed：选择出发阶段，不等于位移；returning：返回阶段选择；released/closed：预约及账本结束，不声称载具已卸载、可立即再用或完成回池。主动释放、阶段丢失、接管、返回、过期、落地不连通等按当前分支理由记录；合并理由不伪造死亡/撤权具体根因。
- `skylyn_ferry_capacity`：已经执行的完整候选筛选，非 taxi-only，记录 eligible 与 active。跳过安全/战事门槛的评审不计为零。eligible 是当时过滤条件下候选数，不是确立的池成员、就绪服务量或实际可分配席位。后续仍有配对/路线/防空等筛选。
- `skylyn_ferry_objectives`：仅已有载具时，实际求得的采样目标数量；没有查目标时不填零，不将候选目标数当作请求数。
- 关闭前尚未交付的预约在账本结束后计为释放；终局仍有活预约属于右删失，记录 open，不强制认定失败。重复登载观察以预约+乘员去重。同一乘员的新预约允许独立计数。延时为预约到首次登载/落地的模拟 ticks；不含预约前等待，不是总请求延迟或速度收益。
- 报告：逐局与 CSV 的标量字段、逐局及汇总的关闭/释放/返回原因字典、证据覆盖 seed、各局中位时延的中位值（不是跨局所有乘员合并中位）均与胜负分开。原始日志入口再次核对解析字节的哈希。未知协议/错误、身份冲突、迟到及孤立事件不产生假零；不一致 trace 仅为复查线索，不等于已证明原生状态违反契约。

观察模式：当前候选完整实战胜负（即使超过旧16胜门槛）但本协议缺失/不一致，保留实际结果，标记 `observation_evidence_incomplete`；不以强度门槛阻断有效采集。旧候选不强制具备新协议。空预约的有效观察与缺测严格区分。

## 4. 可复用工程经验（候选，不是已证实跨宿主实现）

1. **诊断标识与正式执行身份分离。** 相同执行者/目标可能发生多个服务预约；用独立生命周期身份把日志关联起来，避免分析时假定相同对象就是同一任务。诊断编号不能给任何主体授权。
2. **组织预约、原生准入、实际效果及资源释放分别核验。** 释放关系不能取代宿主真实状态；如合法接管后实际货物仍在途，任务结束不等于服务成功或回池。
3. **预备资源池的价值首先需要可比的响应式基线。** 在尚无载具时，原程序不计算完整需求目标，因此不能从零载具样本推断需求率或缺口；下一步应以低成本方式显式记录实际服务请求和合法可用容量，再实验预备服务政策。
4. **失效路径是正式的观测入口。** 外部撤权、安全退出、拒绝、正常完成分别观察，未结束的任务不作为失败样本。
5. **只在实证后提炼经验。** 原始过程记录可由 L2 保存，开发/测试阶段确定条件与成熟度，未来有证据才发布 L0 工具级知识，当前不引入自动在线学习。

迁移只共享语义及验证方法；各宿主使用自身合法对象、时间、容量、任务和结果，不能复制 VERA20K 的阈值、载具分类或原始统计作为共同标准。

## 5. 场景设计与验证结果

| 研究场景 | 本轮实际证据 | 待做宿主验证 |
|---|---|---|
| C05 / RM-018:R18-S02 | 合成日志已证明统计器区分预约、登载、连通/邻近落地和交接 | 一个已有合法载具的真实请求及可再次分配 |
| R18-S03 | 合成冲突、同载具/乘员重复分派拒绝出具有效统计；代码沿用原排他分派 | 两个真实竞争请求、重试及并发 |
| R18-S04 / R18-S06 | 合成完整候选评审与未执行目标评审区分 | 真实需求、无闲置/不可召回与条件政策 |
| R18-S09/10/11 | 合成移交、撤权关闭、晚回执、旧/新预约重用；新增原生 wrapper 测试待运行 | 原生控制权、死亡、接管、实际回收和重启 |
| RM-019:R19-S08/10 | 旧24局日志重读与完整性验证，离线报告保留原真实战绩；新指标为缺测 | 新二进制采集、作用及开销、原生测试 |

实际命令：
- `python -m tools.skylyn_daily --stage tests --observe-only --out <新目录>`：66/66 Python PASS；退出码2，`blocked_toolchain`（cargo、rustc 缺失），11项必需原生测试尚未执行。
- 以上日常6个 Python 模块加 `tools.tests.test_autoplay_p3_transport`：72/72 PASS（包含9项新合成协议测试及6项原有运输解析与政策收据测试）。
- `tools.skylyn_regression_gate.report` 读取旧24局实际日志，哈希核验通过，18/5/1 与历史相同，新增生命周期证据全部不可测，不升级为新实现证据。
- Native build BLOCKED；新真机对局 UNTESTED；独立宿主 TRANSFER UNTESTED。日志吞吐、运行时成本和容量机会成本未测量。实际完整功能恢复未认证。

## 6. Skill 查表回执与下一阶段

routes: ORG-04/05/06, LIFE-01/02/03, CAP-02, EXEC-01, ENG-01/02；C05，RM-018:R18-S02/03/04/06/09/10/11。
sources: v2.0 INVARIANTS RES-01/06、ACTOR-02/05、EFFECT-01、ASYNC-02；CONTRACTS §§1/3/5/7/11；RM-018 §§1–8、RM-017/019，DR-001，Skill quick-reference/workflow/testing/maintenance。
owner: L2 existing shuttle map; Host native effects; local observer and offline report do not allocate.
tests: 上述实际命令、结果和限制。
finding: FERRY-001，待维护者检查许可、登记共享候选；没有修改主仓库、Reference 或其他实现。

下一步在独立输出目录运行 `python -m tools.skylyn_daily --observe-only --ra2-dir "<游戏目录>" --jobs 8 --out target/skylyn-daily/transport-evidence`。返回 receipt.json、smoke-gate.json、smoke/results.csv 及24个原始日志和 receipts。先检查 CAP-001 资本恢复效果及运输诊断覆盖/失效原因，再设计最小允许的预备容量、真实请求及排他服务闭环，采用合理对照（RM-018 §7），不将本轮观测机制冒充资源池。
