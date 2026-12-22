# 12O.4 缺陷与阻塞记录

## D1（BLOCKED，覆盖缺口）跨区 receiver 门槛未达标

- 门槛：`--require-cross 1 --require-balanced 100 --require-activity impacts --require-activity receivers`，未降低。
- 场景 1：battle.map FFA，session 82，2×2，1800 帧，coverage-first audit-only。实测 foot_crossings 274、receivers 4594、impacts 4364、cross_receivers 0、cross_flights 0、cross_impacts 0、第二区 Foot 峰值 93、participants 空。首错 `insufficient actual cross-region receiver calls`；`report.complete=false`，只跑 parallel-audit。
- 场景 2：同 map/mode/seed，session 86，1×2，1800 帧。实测 foot_crossings 124、receivers 4594、impacts 4364、cross_receivers 0、第二区 Foot 峰值 159、participants 空；同样早停。balanced 100 在场景 2 已满足，cross 1 未满足。
- 判定：有真实跨区 Foot 移动和大量区内 receiver，但没有 source/target canonical owner 分属不同区域的 receiver 调用；按 12N 定义不能把 Foot crossing 或区内 receiver 等价为 cross_receiver。没有 native 报错、没有不确定边界、没有 trace 不一致，因此不是 engine 缺陷或审计计数问题。
- 下一步：需要敌对双方分处切面两侧的原生场景；必要时用仓库 scale_battle 程序生成，保留参数并明确规则覆盖，重跑门槛。未降低 `--require-cross 1` 或 `--require-balanced 100`。

## D2（命令级，无害）120 席 probe 误执行且输出目录不存在

- 复现：`22_120_probe_plan.log`，exit 1。
- 现象：`native server: authority journal I/O: 系统找不到指定的路径。 (os error 3)`。
- 原因：该行本应只作为 probe 命令写入计划，实际执行时 `plan-out` 父目录尚未创建；服务器在 journal open 阶段即失败。
- 影响：未创建 journal、未启动 120 席模拟、未产生任何提交帧；原始日志保留。不是引擎或地图缺陷。
- 处置：120 席 probe 仍列为需授权步骤，执行前必须先创建独立输出目录。

## D3（覆盖缺口，非失败）未执行项

- 120 席 probe / 30–60 帧 smoke / 300–1000 帧 correctness-only / 8T-18k / 16T-18k / 36k / balanced seam：全部 NOT RUN，等待用户授权与资源安排。
- 3 次同输入重复 timing 与 wpr/xperf 独立 profile：NOT RUN，等待授权。
- 12H–12L 家族 `--require-state/activity/rule` 全量门槛：未做；natural 图 strategy 18、production 209、wallet 253，但 impacts/receivers/cross 为 0。
- FFA/Battle natural 只做 2×1 600 帧；其它几何未测。

## 未发生项

- 未修改任何 Rust 源码；未降低任何 gate；未把失败改成预期结果。
- 未压缩或删除旧证据；原有失败日志与报告全部保留。
- 未启动任何 120 席长跑或 profile session。
