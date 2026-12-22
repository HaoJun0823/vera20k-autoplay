# Federation 12O — Gate B / C / E 实机报告（小规模，未压测）

时间：2026-12-22（GMT+8 15:13–15:22）
工作树：`E:/Projects/vera20k-federation-12g3`，HEAD `42fa54ba4d`（12O.3 修复提交）
上一阶段：Gate A 已全通过（见 `../12o3/FEDERATION_12O3_REPORT.md`）。本报告只推进 B→C→E；**Gate D 120 席压力测试按要求未运行**。

## 1. 环境与真实输入

| 项 | 实测值 |
| --- | --- |
| OS | Windows 11 10.0.26300-SP0 |
| CPU | AMD Ryzen 9 7950X3D，16 核 / 32 逻辑线程；使用逻辑 CPU 24–31（matrix launcher affinity 已记录） |
| RAM | 64,009,965,568 bytes |
| 磁盘 | E: 空闲 43,224,043,520；I: 空闲 1,708,122,058,752 |
| Rust / Python / Git | rustc 1.99.1 / cargo 1.99.1 / Python 3.13.14 / Git 2.55.0.windows.3 |
| Server | `E:/Projects/vera20k-autoplay/target/owned-worktrees/3820cf828dec7d9d/fast/vera20k-native-server.exe`，SHA-256 `b7a710fe80ee70ab653680d384050f6758f8180d21c54d2546ca5e17955a4552` |
| Retail | `I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II`（未打包原始资产） |
| Map | `E:/Projects/vera20k-federation-12g3/tests/maps/battle.map`，SHA-256 `902c88d68cd99b7eb70a1a7eb545bbd67b20d9cc410611d891eba665a38293cb` |
| 固定参数 | 1 本地玩家 + 3 Original Hard AI（difficulty=0 已由 `HouseDifficulty::Hard = 0` 证实），seed 24301，tick_ms 66，numeric_demand 4096，cols 2 / rows 1 / halo 2，workers 3 |

## 2. Gate B — 启动、规则加载与短跑

| 场景 | 案例 | 请求/提交帧 | 停止原因 | 实测活动 / 结论 |
| --- | --- | --- | --- | --- |
| Battle (mode 1) | 30 帧 smoke，ordinary，workers 1 | 30/30 | Limit | exit 0；COMPLETE 存在；trace 30 commits + start + finish |
| Battle | 同上 `--resume --inspect` | 0（只验证恢复） | Paused | exit 0；journal 逐帧重放通过 |
| FFA (mode 2) | 30 帧 smoke，ordinary，workers 1 | 30/30 | Limit | exit 0；COMPLETE 存在 |
| FFA | 同上 `--resume --inspect` | 0 | Paused | exit 0 |
| Battle | 600 帧 ordinary，workers 3 | 600/600 | Limit，terminal=null | strategy 18 / production 209 / wallet 253 / team_changed 461 / born 1443 / cells 16312 |
| FFA | 600 帧 ordinary，workers 3 | 600/600 | Limit，terminal=null | 同上计数；原生 End 未提前触发 |

真实 roster（两种模式一致）：`Player` human、difficulty 1；`Computer1/2/3` difficulty 0、profile `Original`、非 passive；`Neutral`/`Special` passive。起始 manifest、boundary proof、schedule（空）哈希均写入各自 trace。

## 3. Gate C — 确定性、指令及重启

### 3.1 主矩阵（`matrix-battle-600`）

命令先 `--plan`（`07_matrix_plan.log`，7 case / 8 进程段）核对，再实际执行（`08_matrix_run.log`，exit 0）。`report.json` 的 `complete=true`，8 个进程退出码全 0，launcher affinity `[24..31]`。

| 比较项 | 结果 |
| --- | --- |
| ordinary-audit vs serial-audit | equivalent，逐帧，600/600，Limit |
| ordinary-audit vs parallel-audit | equivalent，逐帧 |
| ordinary-audit vs restart-audit（300+300） | equivalent，逐帧；两个段在同一 native/book boundary 衔接 |
| serial-audit vs parallel-audit | equivalent |
| parallel-audit vs restart-audit | equivalent |
| 三组 timing vs 各自 audit | equivalent（`allow-timing-pair`） |
| timing-parity / serial-timing-parity | equivalent |

比较覆盖所有提交帧的 native boundary、各 owner hash（含 interner）、admissions、map/Halo、ID 游标、RNG/global/book proof、区域 receipts 与结束状态；不是只比终态 hash。`check_activity` 要求真实 AI strategy completion，实测 18 > 0。

### 3.2 管理指令与跨重启预约（`mgmt/matrix-schedule2`）

- 探针：`--frames 0` 建 journal（不带 acceptance-dir），`--resume --inspect` 读取真实 seat owner 0 与 actor id 676 等，未发明 ID；日志 `09b/10b`。
- schedule SHA-256 `c505c8da00834ca19b532ada3b35eacfdaf4ea44649547bf9ce2e142f303c176`，内容：tick 0 下单 seq1、tick 1 取消、tick 298 下单 seq2（C+2，目标 frame 300，跨重启）、tick 302 下单 seq3、tick 303 取消。
- 先 `--plan`（`13_mgmt_matrix_plan2.log`），再执行（`14_mgmt_matrix_run2.log`，exit 0）。矩阵 10 项比较全 equivalent，`complete=true`。
- 实测 receipt：`restart-audit-a` 在 tick 299 保留 seq2 的 `Reserved(frame=300)`；`restart-audit-b` 在 tick 303 `Reserved(frame=304)`、tick 304 `Cancelled`；两段与非重启 parallel 逐帧一致。比较器拒绝两运行同时漏执行计划，schedule 字节跨运行一致。
- Rust 原生持久化故障注入已在 Gate A 实测 7/7：torn tail、corrupt record、ACK 歧义、非法重放、pending 保留、receipt eviction、terminal no-commit（见 `../12o3/14_native_server.log`）。

## 4. Gate E — 性能统计与定位

只采用上述两组通过逐帧正确性对照的矩阵。统计为 `matched durable advance`（从 `NativeServer.advance` 调用到返回，含原生模拟、区块验证、journal write/sync；不含 bootstrap、恢复重放、额外 census、管理计划与 console 输出），进程 wall time 另列。

| 场景 | 案例 | 请求/提交帧 | 停止原因 | 逐帧一致性 | 实际跨区活动 | mean / p95 / p99 / max (ms) | 进程 wall |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Baseline | ordinary | 600/600 | Limit | 三组 timing 与 audit 全匹配 | foot_crossings 峰值 2；cross_receivers 0 | 16.574 / 17.977 / 19.011 / 21.001 | 10.67s |
| Baseline | serial | 600/600 | Limit | equivalent | 同上 | 17.443 / 19.003 / 20.944 / 27.061 | 11.15s |
| Baseline | parallel | 600/600 | Limit | equivalent | 同上 | 15.836 / 17.883 / 18.039 / 18.942 | 10.22s |
| Management | ordinary | 600/600 | Limit | 全匹配 | foot_crossings 峰值 2；cross_receivers 0 | 16.184 / 17.947 / 19.849 / 24.854 | 10.43s |
| Management | serial | 600/600 | Limit | equivalent | 同上 | 15.483 / 16.961 / 17.038 / 17.926 | 9.98s |
| Management | parallel | 600/600 | Limit | equivalent | 同上 | 14.527 / 15.945 / 16.064 / 18.070 | 9.44s |

mean 加速比（parallel 为分母）：baseline ordinary 1.047× / serial 1.101×；management ordinary 1.114× / serial 1.066×。完整 mean/p50/p95/p99/max、wall time、checks 见 `gate_e_stats.txt` 与两份 `report.json`。

解释：这是 4 席、600 帧、2 区域的小规模 native authority 对照；`ordinary` 是同一 12M authority 关闭区域调度，仍带审计与 journal，不是经典游戏或无 authority 的 sim-bench。加速比小且两组顺序不同，不能据此宣称 120 席性能、也不能归因为某一热点；本轮未做 profiler 定位，不猜测修改。journal 与 trace 写入路径均在各自 `out/*-audit` 目录，同步写开销包含在 advance 内。

## 5. 缺陷与命令级修正

详见 `gates-bc-e-defects.md`。两条失败均为命令级、非源码语义缺陷，原始日志保留：

1. checkpoint 示例的 `--resume --inspect` 漏了 `--ordinary`，与 journal 的 `config.regional` 不符导致 manifest mismatch；补上后 exit 0。
2. 第一版 schedule 在 frame 300 已 `FrameCommitted` 后仍尝试 cancel seq2，服务器正确拒绝；改为重启后新下 seq3 再取消，矩阵 exit 0。

没有出现需要找上游的源码/运行时缺陷；未修改任何源码，未降低门槛，未把失败改成预期结果。

## 6. 覆盖缺口与下一步

- **未运行 Gate D**：120 席、8T/16T 18k、36k 长稳、`--require-cross 1 --require-balanced 100` 全部未做；按用户要求本轮不压测。
- 小规模自然负载 `cross_receivers=0`，foot_crossings 峰值仅 2；不能宣称有负载跨区压力通过。
- 未覆盖 FFA 的 regional/parallel 矩阵（FFA 只做 ordinary smoke + 600 帧）；未做 12H–12L 全家族 `--require-state/activity/rule` 门槛矩阵。
- 下一轮若推进 Gate D，需先确认 120 席地图、session/seed、CPU 预算与 18k/36k 时间预算，再从真实 120 席短跑开始，不得把本报告的 4 席结果外推。

## 7. 证据

- `commands_and_exitcodes.txt`：每条命令、真实退出码。
- `01_…`–`14_…`：完整 stdout/stderr 日志（含原始失败）。
- `matrix-battle-600/report.json`、`mgmt/matrix-schedule2/report.json`：完整 8 段运行、逐帧比较与统计。
- `battle-b/*/trace.jsonl`、`COMPLETE`、`catalog.csv`：真实 roster、manifest、boundary、receipts、activity。
- `mgmt/schedule2.txt`、`mgmt/probe2.journal`：schedule 与真实 tick-zero 探针。
- `gate_e_stats.txt`、`gates-bc-e-defects.md`、本报告。
- 打包：`evidence/12o3-gates-evidence.zip`。
