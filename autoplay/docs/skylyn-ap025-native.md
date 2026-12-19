# SkyLyn AP-025：从开局能力到可验证的经济优势

父版本 AP-024；不合并上游、不修改原生引擎规则、不启动 WASM 重写。AP023 的战略协同与 AP024 的优势研究继续生效。AP025 是一个完整的研究候选，不是已验证的胜率结论。

## 本次实际变更

| 层 | 职责 / 实现 |
|---|---|
| L0 | `opening.rs` 把本方合法生产类型、真实报价、已探明公共资产、地图初始公共情报、合法路径和风险转成输入；`advantage.rs` 记录同一批矿车连续货量变化；`strategic_board.rs` 区分直接威胁与正在接近的核心威胁。 |
| L1 | 沿用现有战略 Director，新增首次收入建立与失去既有收入的区分；基于唯一核心目标的早期风险进入已有 CoreRisk。 |
| L2 | `skylyn-core::opportunity` 提供独立、整数、无引擎依赖的开局报价、局部截击、采矿停滞、威胁前兆判断。复用唯一的 Budget，先扣已承诺生产和现有保护金额，营房与首支工程师必须可负担矿厂、矿厂同价应急储备、所需电力、替补/护卫。 |
| L3 | 任务继续使用现有 TaskLedger（EconomicRaid、Engineer 等）；无新订单所有者、无第二钱包、无第二生产队列；任务 ID 把压力提议、实际入队和后续目标生命变化连接起来。 |
| L4 | 沿用原生队列、授权、路径、移动/攻击和撤退。早期机会在保护基地之后、空闲预备队分配之前；普通战斗单位只做近处工程师截击或当前武器可用的矿车射击。蜘蛛等原有远袭仍需真实安全路线、完整收入链与至少两个可用家防单位。 |

- 首次营房机会：仅在尚未有完整收入链的真开局，非战时补建。公共资产有可见合法捕获证据优先；初始公共地图情报只允许侦察，不允许对未揭示对象下捕获命令。没有可用机会、价格或路径，就沿用原有建设顺序。
- 首个矿厂恢复全额储备期间，在同一预算内允许有真实机会的第一名工程师；若实际已有工程师且没有战斗单位，可用安全剩余购买一名廉价地面护卫。其他采购继续被原有保护冻结。不会用预期的占领收入抵扣成本。
- 早期截击只在本地距离、兼容武器、已有授权与安全的条件下；敌工程师自身的告警不是禁止截击的理由，其他武装威胁/核心警报仍优先。低血、目标丢失、安全失败或租约到期退出；取消仍匹配的旧攻击，回归现有微操与归队决策。暂不新增独立撤退寻路系统。
- 矿业：15 tick 采样，600 tick 窗口中至少两台连续可见矿车且无货量变化才提示停滞；样本断档、新矿车/离场或货量改变不当成持续停滞。只阻止若干可选额外矿车投资，不压制第一、第二矿车及紧急恢复。货量下降与可能卸矿不是实际到账；原有净现金和毛流入统计继续记录。
- 单一建造厂、矿厂、地面工厂：必须是实际可见敌方持有明确攻击对象、能伤害且兼容真实射程的前兆，判定范围是有效射程额外 6 个格距；已有直接威胁仍按原规则。前兆不等于命令受理或已受伤，也不为 L4 授权新目标。
- 命名：新跨层策略集中到 opportunity，适配集中到 opening；旧实验标签保留用于历史日志兼容，不做大范围无关重命名或删除。
- AP024 已有矿场短往返、桥梁按通路需求决策、本地微操和跨区域作战逻辑保留。尚未重新设计矿车主动重定位、远端联合攻势和交战时机全局优化。后者应依人工复盘具体反例推进，不用尚未验证的录像规则硬编码地图或阵营。

## 对照和证据

`AUTOPLAY_SKYLYN_AP025=0` 关闭新决策，保留 AP-025 版本标记（这不是 AP-024 旧二进制）；`=1` 默认开启。明确设置 AP023=1 与 AP024=1；分别新启进程，因为策略读取一次。手动验证建议固定 binary SHA256、规则、地图、种子、阵营和对手 profile。历史 AP022 对手 AI profile 未证实相同。

日志：
- `skylyn_revision` / `skylyn_opportunity_policy`：候选和开关。
- `skylyn_opening_choice`：机会类型、报价与结果；`skylyn_opening_barracks_proposed`、`skylyn_opening_detail_proposed`、`skylyn_opening_screen_proposed`：本地提议，不等于生产完成。使用原生队列、建造和 capture 日志进一步确认。
- `skylyn_opportunity_budget`：钱、债务、可用钱、生产线、矿工、唯一核心告警。remaining_free 已包含预算保护，并不等于现金余额。
- `skylyn_pressure_proposed` / `skylyn_pressure_admitted` / `skylyn_pressure_target_health`：任务 ID、单位和目标对齐，最后一种归因未知，不计作击杀、不续租。原 AP024 活动 / effect / unconfirmed 继续保留。
- `skylyn_mining_window`：持续矿车及货量进展；静止窗口是诊断证据，不等于车真的卡住。
- `skylyn_core_lead`：接近威胁证据，以本方损失/实际保护响应核验。

`tools/skylyn_review/skylyn_review.py` 是短局单例采集器，不是 120 基准：
```
python tools/skylyn_review/skylyn_review.py --list
python tools/skylyn_review/skylyn_review.py --case 20568 --binary PATH_TO_AUTOPLAY_MATCH --ra2-dir PATH_TO_RA2 --profile default --ap025 0 --run-dir review/20568-off --replay
python tools/skylyn_review/skylyn_review.py --case 20568 --binary PATH_TO_AUTOPLAY_MATCH --ra2-dir PATH_TO_RA2 --profile default --ap025 1 --run-dir review/20568-on --replay
```
用 `--ticks` 延长到观察事件刚结束；用同一 profile，Original 不能同时请求 native replay。未到自然终局的 probe_limit 是观察前缀，不是平局、胜局或败局。先看 20568、20744、20155 与对应保护性胜例 20553、20679、20150；随后 Arena 20422。按照 review_observation_template.md 记录第一处可解释的失利、钱/产能状态、任务行为及时间。用 `--source-head` 记录本地编译 commit。

日后正式实验：benchmark 支持 `--require-candidate AP-025` 及比较 `--skylyn-ap025-ab`，严格同二进制、同规则、同来源、AP023/AP024 固定 on、AP025 0→1。不能以短局代替正式 dev 120。原历史 AP022 逐局数据是诊断索引，不是同配置对照。

## 验证边界

候选检查计划已纳入 5 个纯策略 Rust 测试和 1 个原生 Director 测试；当前环境无 Rust/Cargo，尚未运行这些测试/编译/实际对局，需本地完成。Python 基准工具和人工复盘脚本测试不证明 Rust 能编译或胜率提升。
