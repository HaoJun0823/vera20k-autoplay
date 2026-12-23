# CAP-001 × FERRY-001：实际宿主版本对齐与双证据验收

日期：2026-12-23。领域项目本地记录，不修改研究仓库、Skill、冻结 v2.0、原生机制、授权或历史参考。当前为功能恢复实验，非强度优化。

## 已验证的输入与问题

- 旧基线：`5cfadb040357b5928cdc144a3b322c3c35b2f6af`。
- 用户实际宿主 HEAD：`2bc31aed01723033d34b11ca61637d27fe644410`，Tree：`eb9e8f851ee4dca0d411d207bf552872c0e17434`。
- 将用户提交的基线至 HEAD 的 Git 差异应用到旧树，重建 Tree 与测试回执完全一致。重建使用的本地 Git commit 仅是该树的代理身份，非原始宿主 commit。
- 实际版本含 FERRY-001、10 个固定资本/运输测试、宿主编译兼容修复，缺少 CAP-001；候选名称/编译成功并不足以证明预期功能已合并。
- 旧宿主证据 `skylyn-daily-transport-evidence.zip`（SHA-256 `a3dcb9196a0a2797afe4754eddd5005ac55bc9590fe20cb0360112a980d8bba6`）重新解析 24 局已校验原始日志：18 胜/5 负/1 超时、终局 tick 与立即前一版本逐局相同，运输 schema 24/24、trace errors 0、资本机会 schema 0/24（缺测）。资本机会未验证，不是零次机会或功能失败。
- 476 个运输预约、1321 个乘员-预约组合、586 个实际登载、74 个落地、12 个占领交接、62 个作战交接。383 个预约进入返航，252 个返航前未确认登载；230 drop_unsafe、132 target_invalid、20 stalled、1 unsafe_control_route。459 个已关闭预约中 420 个未观察到落地。其余终局 open 不是证实失败。计数不是唯一 Actor 或成功率。安全失败原因是合并理由，不直接证明路线、威胁、容量哪项是瓶颈。
- 旧 `receipt.smoke_gate_passed=false` 与 `smoke-gate.json.gate_pass=true` 不一致：实际源码的 observe-only 分支无条件覆写了历史胜场门槛结果。不是宿主失败。

## 对齐实现

新候选：`skylyn-native-capital-opportunity-reconciled`，parent 为实际已测的 `skylyn-native-capital-transport-evidence`。

恢复既有 CAP-001 代码（本地原候选 44af3a6acb413c7b36c96c45373c210e450dbbb0 与组合后的 38fdc65dc3b464adcbd2a4933254b8f07cd3105d 所含实现），不回退 FERRY-001 或宿主兼容修复：

- L2 的 `asset_ops::Director` 管理有限机会窗口；仅在可见、合法类别、局部战力和现有授权约束内保留机会（3600 ticks，同时最多 3 个，均为实验参数）。与真实任务分派/Actor 预约/原生执行分开，过期不按每次观测续期。
- `orders::active_capture_prize` 使多个已有决策路径一致处理同一目标。潜在机会仅保护资产自身/脚印，不冻结周围威胁清除。生产准备竞争原有预算、有安全出厂口和合法生产者要求；实际 Capture 与运输仍需原生合法性和风险检查。
- `joint_ops` 可按实时条件废弃已过时破障阶段，并参考同一目标运输的可观察进度；不把运输预约/命令当作交付或所有权。仍有硬期限。原 `SpecialistShuttle` 是运输预约唯一所有者；不新建池、不改变容量策略或运输安全阈值。
- 验证工具从经过 SHA 核对的真实日志重新投影两个能力族。新候选必须同时观察 CAP 机会指标与 FERRY 生命周期；有效零事件允许，未记录 schema 或不一致的运输 trace 阻止 evidence complete。历史强度 gate 独立记录，observe-only 不要求历史胜数，但不会覆写真实 gate bool，也不能把既有严格试验在 resume 中改为观察模式。
- 固定原生测试必需名由 10 增至 11；新增 `capital_opportunity_window_is_finite_and_not_renewed_by_observation`；原有直接保护/授权测试扩展、FERRY 原生测试保留。

## 查表回执与复验

- routes: AUTH-04, LIFE-01, EXEC-01, VALUE-01, ENG-02；研究源为维护者此前指定的本地 SkyLyn 导出版本（v2.0）。
- 实际阅读：INVARIANTS TASK-01/02/03/04/05、RES-01/03/04/05/06/07、ACTOR-02/04/05、EFFECT-01/02、ASYNC-02；RM-013 §§3.2–3.4/4，RM-014 §§1–2，RM-018 §§2/5/7（研究参考而非新 MUST）；Skill workflow、testing、maintenance。
- 局部 owner: L2 `asset_ops`、原 `tracked/tasks` 与 `specialist_shuttles`；现有 L1/Player 目的、ControlBoard 和原生准入不变。
- Python：`python -m unittest tools.tests.test_skylyn_regression_gate tools.tests.test_autoplay_benchmark tools.tests.test_autoplay_candidate_check tools.tests.test_autoplay_recovery_report tools.tests.test_skylyn_daily tools.tests.test_skylyn_ferry_service`，67/67 PASS。初次工作树 checkout 将固定 manifest 转为 CRLF，导致 hash 不符及 3 项失败；恢复 Git blob 原始 LF 后复验 PASS，没有改变 manifest 的已跟踪内容。真实旧 24 局报告重算 PASS（新能力缺测如实标明）。
- Rust 编译/原生测试/新候选实战：当前环境无 cargo/rustc，BLOCKED/UNTESTED，须由用户宿主运行；不声称 CAP 功能已恢复。独立跨宿主迁移 UNTESTED。
- 可迁移发现：交付时锁定实际 Tree，不仅依赖候选名；固定测试集合与强制观测协议共同防止错基线；区分缺测、零、真实效果与历史强度门槛。该发现仅作本地记录，待研究仓库维护者独立评估。

## 下一轮宿主操作

在与实际宿主基准相同的 clean tree 应用增量、核验新 Tree 并提交，再使用新输出目录运行（不要 resume 旧二进制）：

```
python -m tools.skylyn_daily --observe-only --ra2-dir "RETAIL_PATH" --jobs 8 --out target/skylyn-daily/capital-opportunity-reconciled
```

检查 Python/原生测试与构建、11 个必需测试名、候选及源树/二进制身份、24/24 的两个 schema 和 FERRY trace 校验。胜数只记录；CAP 事件为零仍有研究意义。返回 receipt、smoke-gate、原生测试及 24 个原始日志和结果。优先分析机会打开→准备采购→实际任务/登载→交接→所有权→真实利用链。无机会先查入口；有机会无准备查预算/授权/现有工程师；有交付无所有权查原生准入和任务时效。若记录有 CAP 事件却无利用，按真实资产类别和可用时间判断。之后再单独拆分卸载安全条件或做准备服务容量试验，避免把多个策略变更混在一起。
