# Gate B/C/E 缺陷与处置记录

## D1（命令级，已修正）resume --inspect 漏 `--ordinary`

- 复现：`02_battle_inspect.log` / `04_ffa_inspect.log`，exit 1。
- 现象：`native server: authority startup manifest mismatch; no journal rewrite`。
- 根因：原 smoke 带 `--ordinary`，`ServerConfig.regional=false` 写入 manifest 与 journal；checkpoint 示例的 resume 命令未带该选项，重算得 `regional=true`。`Manifest` 比较整份 startup identity，拒绝重写 journal。
- 处置：resume 命令补齐 `--ordinary`，`02b/04b` exit 0。未改源码、未改断言。
- 归属：验收提示词/命令示例，不是 12O.2/12O.3 原生功能缺陷。

## D2（命令级，已修正）schedule 取消已提交订单

- 复现：`mgmt/matrix-schedule2` 之前的 `mgmt/matrix-schedule`/`12_mgmt_matrix_run.log`，exit 1；`ordinary-audit.log` 显示 seq2 在 frame 300 `FrameCommitted`，随后 `command is not a retained pending reservation`。
- 根因：第一版 schedule 写 `301 cancel 0:2`，此时 C+2 预约已越过重启 frontier并提交，服务器按设计拒绝取消。
- 处置：改为 `302 order 0:3:move:676:40:20` + `303 cancel 0:3`，`14_mgmt_matrix_run2.log` exit 0；receipt 显示 tick303 Reserved、tick304 Cancelled，跨重启 seq2 仍为 Reserved(frame=300) 后 FrameCommitted。未放宽命令校验。
- 归属：schedule 设计错误，不是服务器缺陷。

## D3（验收提示词适配）`--frames 0 --acceptance-dir` 被拒

- 复现：`09_mgmt_probe_frames0.log`，exit 1。
- 现象：`acceptance requires finite unpaced runs with only deterministic schedule management`。
- 根因：acceptance 模式要求有限运行且仅由确定性 schedule 管理；探针阶段没有 schedule，不能用 acceptance-dir 输出 census。
- 处置：探针改为 `--frames 0` 不带 acceptance-dir，用 `--resume --inspect` 输出真实 seat/actor；正式管理测试另开 journal 并带 schedule。`09b/10b` exit 0。
- 归属：验收流程用法，不是服务器缺陷。

## D4（覆盖缺口，非失败）

- Gate D 120 席压力测试、8T/16T 18k、36k 长稳、`--require-cross 1 --require-balanced 100` 未运行（用户明确要求本轮不压测）。
- 4 席小规模自然负载 `cross_receivers=0`，foot_crossings 峰值 2；不能作为有负载跨区验收。
- FFA 只做 ordinary smoke + 600 帧，未做 regional/parallel 矩阵；未跑 12H–12L 全家族规则门槛。
- 性能加速比小且两组顺序不同，本轮无 profiler 证据，未做热点归因或修改。

## 未发生项

- 未遇到需要联系上游的源码或运行时缺陷。
- 未放宽原生所有权、custody、全局状态守恒、journal 或管理 receipt 检查。
- 未把任何失败改成预期结果；原始失败日志全部保留。
