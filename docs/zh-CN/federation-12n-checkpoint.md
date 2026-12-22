# 12N — 原版规则覆盖、确定性及压力验收工具

按原始 12D–12P 计划，本阶段完成验收链及回归门槛的签入准备，12O 集中进行真实 Retail 资产、原版 Hard AI、长时间和 8T/16T 实机验证。不能把源码检查、合成 evidence 或相同终态 hash 当成真实原版规则完整性通过。

## 12N.1 真实原生证据

`vera20k-native-server --acceptance-dir NEW_DIR` 是 12M 的 opt-in 诊断输出，不改变原生 gameplay、普通对局入口、创生 lane、单写者交易、存档 schema 或 region 的 mutable owner。在真实 native stock loader 后封存 build SHA-256、map/rules/file-input hash、seed、Battle/FFA mode、实际 House registry / Original Hard AI、geometry/Halo、tick_ms、numeric demand 及 tick-zero proof。重用 12D 按原生 registry 顺序导出的五种 catalog（object/weapon/warhead/projectile/superweapon，registration 仍为 unverified）。

每个同步落盘 Commit 后输出 `trace.jsonl` 一条记录：

- 12M 完整 native boundary/ID/RNG/Dummy/global/identity proof、实际 admitted commands 和 canonical Cell/Halo receipt；管理 book 的 sequence、pending 和 retained receipts 证据；预约/取消的实际 receipt，绝不把 FrameCommitted 当作 gameplay success。
- 额外 diagnostic census 读取所有现有 state_hash owners（含 interner），真实 committed alive/live actor types/categories、Foot canonical owned Cell 数、相邻已提交边界间真实 Foot owner 变化、实际持有产品的 factory、已存在的关联状态。关联包括采矿、炸弹、spawn manager、slave、乘员、garrison、心控、寄生、完全隐形、伪装、tether、部署和 active teams；这些是**状态见证**，不伪造本帧 attach/detach 或矿石收入事件。Limbo 乘员可出现在关联状态，但不计为地图上的 Foot。
- 原生 House/AI Strategy/Team driver completion、全局 wallet/production/alliance/team 变更、生命周期、建筑 footprint、Cell 和 Halo 更新。
- 区域模式的实际 admission/movement、Dummy defer、combat flight/impact/receiver、跨 owner flight/impact/receiver、21 个已验证全局 stages、Anim dispatch、radiation sweep、实际 SW ClickFire called_launch。来自实际 impact/receiver 的武器/弹体/弹头和 actual launch 的超武记录分别计入 catalog observed。未发生的路径保持未覆盖。
- 已知 attacker 与 entity receiver 位于不同 canonical region 的真实调用记录两端 ID；不将预测 mailbox、命令请求或近邻当作交战。此计数不等价于成功命中、敌我关系或伤害值，仍需场景专门验证。
- `finish` 区分完整预算 Limit 与真实 native MatchEnded（无新提交）；只有同步 trace、完整结尾及 COMPLETE marker 才允许读。失败/中断的目录保留作诊断，不自动删除或补齐；每段使用新目录。

普通路径也输出相同的 native boundary、各 state hash owner 和共用活动证据；不要求 ordinary 产生区域专属 receipts。Diagnostic 模式额外 hash/census 成本不纳入独立 performance 结论。

## 12N.2 确定性与恢复

`tools/federation_12n.py` 流式严格验证 schema、顺序、完整性、catalog/实际 seats、C+2 管理 receipts、native proof/ID monotonicity、21 stages 和终止结果，不忽略中间帧不匹配，即使两边最后 hash 相同。相同配置 ordinary native authority、regional 1 worker、regional N workers 三组在不同进程，各自初始化全局 worker pool；geometry 固定，使 map receipt 可逐帧比对。ordinary 是 12M **同一 native authority + 关闭区域调度**，仍执行原生 lifecycle/map/global audits 和 journal；不是无 authority 的经典 game/sim-bench、真正多个 Simulation 分区的比较，不能由此宣称生产性能胜于普通游戏。

支持 `--schedule FILE`：可信本地文本，按 committed frontier 升序，一行 `FRONTIER order OWNER:SEQ:OP:ARGS` 或 `FRONTIER cancel OWNER:SEQ`。例如从实际 `--inspect` 获得 OWNER/ACTOR 后预约 move/attack/queue 等 12M 已支持指令。空行及 # 注释可忽略，文件不超过 1 MiB、每个 frontier 不超过 128 操作；schedule SHA-256 写入证据。比较器要求提供确切 schedule，独立复核每个 frontier 管理 receipt、C+2 及 committed receipt关联，拒绝两个运行都遗漏相同计划的情况。只允许有限 unpaced acceptance 运行，排除实时 stdin 与非确定性管理入口。

`--split C`：regional 1 worker 完成 C 帧、Pause，再由 regional N workers `--resume` 验证整个持久前缀，执行剩余帧；两个 trace segment 必须在同一 native/book boundary 无缝衔接（不把重放帧计入新提交或测量）。与 uninterrupted ordinary/parallel 逐帧一致性检查，最终 End 也需匹配；早退默认失败，compare 的 `--allow-early-end` 只允许明确的短对局正确性比较。12M 的 torn-tail/ACK-loss 故障注入 Rust 测试仍保留。

## 12N.3 原版覆盖与压力门槛

报告区分 registered、observed、unobserved、not_in_catalog；活跃类型在 committed census 被看见、武器/弹头/弹体在已到达的原生事件被看见、超武确实到达 native Launch，不自动宣称完整语义。每个家族还需特定 scenario、普通/区域等价并结合 12D–12M 专项回归。Region 内部阶段走过（含零活动）也不是玩法覆盖。

| 家族 | 可用证据/建议门槛 | 尚不能证明 |
|---|---|---|
| Foot / 建筑 / 地图 | types/categories、foot_crossings、footprint、cells、halo、对象/Cell/occupancy owners | 每种 locomotor、terrain、部署、跨独立世界迁移 |
| 采矿 / 生产 / 经济 | require-state miner/deployed、require-activity wallet/production/factory_occupied_frames | 单次矿石交易和全部生产规则 |
| 关联 / 运输 / 特殊状态 | require-state passenger/garrison/mind_control/parasite/fully_cloaked/disguised/enslaved/tethered/spawn_manager/bomb | 关联原子迁移和每种 attach/detach 路径 |
| AI / 外交 / 队伍 | 实际 Hard controller、strategy、team、alliances、team_changed、active_teams | 所有 AI 计划/外交组合 |
| 战斗 / 武器 | actual impacts/receivers、cross_receivers、require-rule weapon:NAME/warhead:NAME/projectile:NAME | 全部攻击判定、实际杀伤、原版 exe 黄金判据 |
| 超武 / Trigger / Fog / effects | require-rule superweapon:NAME、radiation_sites、animations、owner_changed:trigger_live / fog_alliances 等 | Trigger 事件分支、每种超武、每个 viewer 的语义 |

`--require-cross N` 要求区域候选实际 cross_receiver count >= N；`--require-balanced 100` 要求存在同一个 region pair，在真实跨区 receiver 调用帧中两侧提交态各至少 100 个 Foot，且整个测试窗口两侧各有至少 100 个互不重复归属的实际 attacker/receiver 参与 ID。它比只统计全图单位数量或跨区预测严格，但**不是**“100 个敌对单位同时互相命中”的证明，需要指定交界场景、敌我及实际交战条件。没有真实跨区活动的 natural run 仅是 natural workload，不作为有负载跨区验收。

`--require-state NAME`、`--require-activity NAME`、`--require-rule REGISTRY:NAME` 可重复指定每个 scenario 的真实活动门槛。owner_changed:* 是原生 owner digest 变化次数，不是动作次数。未满足门槛即失败；矩阵要求至少实际 AI strategy completion。

## 12N.4 12O 矩阵与验收命令

使用已有工作区约定的 cargo runner。先完成真实 Git checkout 编译及基础测试；使用与 stock loader 相容的 Retail build（按项目要求关闭扩展/修正），真实合法原始资源与具备足够出生点的地图。（一 local human + 119 Original Hard AI = 120 席；不能将其描述为 120 AI。）

```sh
python -m tools.cargo_run -- test -p vera20k-authority --lib native_acceptance
python -m tools.cargo_run -- test -p vera20k-authority --lib native_server
python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-native-server
server=$(python -m tools.cargo_run --resolve vera20k-native-server --profile fast)
```

示例：先用 `--plan` 生成命令，不启动进程。真实运行去掉 `--plan`，每次给新 out 目录，CPU ID 替换为机器上实际可用同 affinity group 的 logical CPU（Windows/Linux 复用已有 verified launcher pin，子进程继承；不是对每个 worker 单独测量）。

```sh
python -m tools.federation_12n matrix --server "$server" --ra2-dir /path/to/retail \
  --map /path/to/120-player.map --out 12o-8t-18k --cpus 0,1,2,3,4,5,6,7 \
  --workers 8 --computers 119 --frames 18000 --split 9000 --plan

python -m tools.federation_12n matrix --server "$server" --ra2-dir /path/to/retail \
  --map /path/to/120-player.map --out 12o-16t-36k --cpus 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15 \
  --workers 16 --computers 119 --frames 36000 --split 18000 --plan
```

专项交界地图/计划：增加 `--schedule path/to/orders.txt --require-cross 1 --require-balanced 100`，观察真实活动后才能通过门槛；先通过小规模 smoke，再扩至长跑。分别在 Battle 与 FFA（--mode 1/2）适用的 native solo roster 运行；不默认所有模式、地图和扩展行为已实现。8T、16T、各 seed/场景的目录可以再用 compare 交叉复核，例如：

```sh
python -m tools.federation_12n compare --left 12o-8t-18k/parallel-audit \
  --right 12o-16t-18k/parallel-audit
python -m tools.federation_12n compare --left 12o-8t-18k/parallel-audit \
  --right 12o-8t-18k/restart-audit-a 12o-8t-18k/restart-audit-b
```

（第一条要求另外得到匹配同长度的 16T 18k trace；不同帧预算不能直接对比。）

矩阵默认另外执行三组独立 timing-only 运行，跳过额外诊断 hash/census，再与各自 diagnostic 及其他 timing 运行逐帧比较基线证据。每帧 elapsed_ns 从调用 NativeServer.advance 到返回，包含真实 native 帧、region/order/全局/map/lifecycle 验证、journal write/sync；不包含 bootstrap, recovery replay、额外 trace/census、预约管理、pause 和 console 输出。报告 process wall time（含上述耗时）、平均/p50/p95/p99/max、相同 authority 路径的 matched speedup；非无诊断生产基准，trace 写入仍存在，磁盘与诊断影响必须说明。不以未运行或缺少活动的数据计算通过率。可显式加 `--max-p95-ms` / `--max-p99-ms` 门槛；不擅自设定当前机器性能目标。

## 实际验证与限制

- 合成 Python 检查新增 16 项，覆盖中间帧分歧、缺 owner、伪造 map/receipt、缺帧、缺完成标记/尾部、AI/build、计划重启、正常未提交终止、诊断/计时隔离、空活动、重复 JSON、schedule 漏执行以及 mock 矩阵报告；不代表运行过原生游戏。
- Federation Python 全套回归 222 项通过。12D inventory 仍为 44 owners / 853 members / 436 unclassified / 10 lifecycle hooks / 853 transfer-unverified。
- 新增 Rust 原生两区实际 ordinary/regional 三帧证据以及 no-commit terminal 测试。当前 ZIP 恢复环境没有真实 Git checkout、cargo/rustc、Retail 资产；cargo runner 的 Git preflight 失败，Rust 新增及此前积累的测试尚未编译运行。
- 仍未证明完整原版规则/原始可执行文件逐动作等价、完整独立世界迁移或 120 席压力通过。12N 交付的是严格可执行的原生验收合约、可复核运行矩阵和失败诊断路径；12O.x 集中修复编译/启动/功能/确定性/性能缺陷，12P 才进行冻结。
