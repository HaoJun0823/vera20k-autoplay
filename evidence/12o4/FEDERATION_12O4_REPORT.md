# Federation 12O.4 — 工具链复验、split=299、natural 矩阵与压测准备

时间：2026-12-22（GMT+8 15:36–15:46）
工作树：`E:/Projects/vera20k-federation-12g3`
基线 HEAD：`42fa54ba4d` → 新 HEAD：`722d96914a`（`12O.4 strengthen acceptance verifier and restart-pending coverage gates`）
上一轮：Gate A PASS，B/C/E 小规模实机 PASS（见 `../12o3/` 与 `../12o3-gates/`）。

## 结论先行

**代码没有问题，可以决定压测方案。** 12O.4 只改 Python 验收工具/回归/文档，未改 Rust；Python 22/22、全套 228/228、inventory 未变，两条 12O.3 精确 Rust 回归各 1/1，生产 binary SHA 与 Gate A 完全一致。split=299 的跨重启 Pending 已真实验证；natural Battle/FFA 600 帧矩阵全等价。跨区战斗门槛两次尝试未达标，属于场景/切面缺少跨区 receiver 调用，不是引擎缺陷；门槛未降低。120 席只生成地图与 `--plan`，未启动长跑或短跑；一次 `frames 0` probe 因输出目录不存在在 journal I/O 处失败，未进入模拟。

## 1. 补丁与代码验证

| 项 | 结果 |
| --- | --- |
| 补丁 | `G:/Downloads/vera20k-federation-12o4.patch`，SHA-256 `7b45a130facf23777cfbe0cffe509e5ce49cb53064514e17bf5abc84cefacec8`，3 个文件（docs + tools/federation_12n.py + tools/test_federation_12n.py） |
| 应用 | `git apply --check` → 0，`git apply` → 0，`git diff --check` → 0；无 `--3way/--reject/reset/强制`；未重复应用 runtime.rs 修复 |
| Python 聚焦 | `python -m unittest tools.test_federation_12n` → 0，22 tests OK |
| Python 全套 | `python -m unittest discover -s tools -p "test_federation*.py"` → 0，228 tests OK（skipped=1） |
| Inventory | 44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified，未变 |
| Rust 源 | 未改；`src/` 与 `services/` 无 diff |
| Binary | `E:/Projects/vera20k-autoplay/target/owned-worktrees/3820cf828dec7d9d/fast/vera20k-native-server.exe`，SHA-256 `b7a710fe80ee70ab653680d384050f6758f8180d21c54d2546ca5e17955a4552`，与 Gate A 一致 |
| Rust 回归 | `crate_mark_real_cell_without_overlay_plane_does_not_stamp_dummy` 1/1；`native_planning_token_order_survives_split_merge_and_rejects_unproven_custody` 1/1 |

## 2. split=299 跨重启 Pending（PASS）

- 真实探针：battle.map，session 83，seed 24301，mode 1，2×1，halo 2，tick 66，numeric 4096，3 台 Hard AI；`--frames 0` 不带 acceptance-dir，`--resume --inspect` 得到 seat owner 0 / actor 676。probe 只用于发现 ID，不作 PASS。
- schedule SHA-256 `cdb7067cfed947741a6fb0e16430c22a14f8772a0837662030a98032f6a4bf18`：tick 0 下单 seq1、tick 1 取消、tick 298 下单 seq2（due frame 300）、tick 302 下单 seq3、tick 303 取消。
- `--split 299 --require-restart-pending` 先 `--plan` 再执行，matrix exit 0，`complete=true`，10 项比较全 equivalent。
- 边界证据：`restart-audit-a` finish tick 299、`boundary.pending=1`；`restart-audit-b` start `boundary.pending=1`；frame300 `receipts=[FrameCommitted(seq2)]`，此后 pending=0；tick303 `Reserved(seq3,frame304)`，tick304 `Cancelled`。这是真正的跨重启 pending，不再把 frame300 已提交的 seq2 误称为 pending。

## 3. natural Battle / FFA（PASS）

- `tests/maps/match.map`，SHA-256 `ebdd099295aa38396e540904870a0c08bb8b57c60c562aad01075a6cd59a3261`；4 个独立出生点，无 scripted override/trigger。
- 两模式各 30 帧 smoke + inspect + 600 帧矩阵，seed 24301、2×1、halo 2、66ms、numeric 4096、workers 3、CPU 24–31；FFA session 81，Battle session 84。
- roster 均为 1 human + 3 Original Hard AI（difficulty 0）+ Neutral/Special passive；`--coverage-first` 通过，两份 `report.json` 均 `complete=true`，各 10 项比较 equivalent，600/600，Limit。
- 实际活动：strategy 18、production 209、wallet 253；impacts/receivers/cross 均为 0，说明 natural 图在这 600 帧内没有战斗 receiver，不能据此覆盖战斗家族。
- 原 scripted `battle.map` 600 帧证据保留为独立场景，不与 natural 图直接比较（map hash 不同）。

## 4. 跨区战斗门槛（BLOCKED，未降低门槛）

| 场景 | 几何 / 帧 | 实测 | 结果 |
| --- | --- | --- | --- |
| battle.map FFA session 82 | 2×2、1800 帧、coverage-first audit-only | foot_crossings 274、receivers 4594、impacts 4364、cross_receivers 0、cross_flights 0、cross_impacts 0、第二区 Foot 峰值 93、participants 空 | 早停：`insufficient actual cross-region receiver calls`，`complete=false`，只跑 parallel-audit |
| battle.map FFA session 86 | 1×2、1800 帧、同门槛 | foot_crossings 124、receivers 4594、impacts 4364、cross_receivers 0、第二区 Foot 峰值 159、participants 空 | 早停：同样缺 cross receiver；balanced 100 这一项已满足 |

说明：两场景都有真实跨区 Foot 移动和大量区内 receiver，但没有任何一次 receiver 的 source/target canonical owner 分属不同区域；`cross_receiver_participants` 为空。按 12N 定义，foot crossing 或区内 receiver 都不等价于跨区 receiver。这不是 engine 报错，也不是 audit 计数问题；没有把 `--require-cross 1` 或 `--require-balanced 100` 放宽。下一步需要真实的敌对双方分处切面两侧的原生场景（必要时用仓库既有 scale_battle 程序生成，保留参数并明确规则覆盖），再重跑门槛。

## 5. 120 席准备（未启动长跑/短跑）

- 已生成 `evidence/12o4/prep/natural-120.map`：`python -m tools.scale_map ... --size 450 --starts 120`，SHA-256 `4d627b2ae2da5008ffdc76853abd7d9958d725949a104b790c6f15a56d9d364a`，6,958,895 bytes，`MaxPlayers=120`、`Size=0,0,450,450`、Waypoints 段 120 条；无 General/Triggers/TeamTypes/TaskForces 覆盖。与 checkpoint 记录一致。
- 已安全生成 `--plan`：`23_120_correctness_matrix_plan.log`（600 帧 correctness-only，workers 8，CPU 24–31）与 `24_120_18k_matrix_plan.log`（18000 帧 / split 9000 候选）。**均未执行。**
- 一次 `frames 0` probe 命令误在 `plan-out` 目录不存在时执行，exit 1，首错 `authority journal I/O: 系统找不到指定的路径 (os error 3)`；未创建 journal、未启动模拟。原始日志 `22_120_probe_plan.log` 保留，不隐藏。
- 需要你决定：CPU mask（8T 已验证 24–31；16T 需确认可用 mask）、session/seed、是否允许 120 席 probe + 30–60 帧 smoke + 300–1000 帧 correctness-only，以及 18k/36k 长跑的时间与磁盘预算。任何原生启动失败都必须保留第一现场，不能减少 seats。

## 6. 性能 profile 准备

- 本机可用：`wpr`、`xperf`；不可用：`perf`、`procdump`、`py-spy`、`dotnet-trace`。
- checkpoint 要求同输入/build/affinity/磁盘重复至少 3 次完整 timing/parity，并另开独立 profiling session 采集 NativeServer.advance、native execute/region/ordered commit、global/map/hash/census、journal append/sync、CPU utilization/worker wait 的栈与占比。此轮未执行重复计时与 profile 采集，避免与你的资源安排冲突；profile 耗时不得计入 matched timing。
- 已有 4 席 matched advance 只说明该规模，不能外推 120 席，也不能直接选 12O.5 优化点。

## 7. 证据与授权请求

- `commands_and_exitcodes.txt`、`01_…`–`24_…` 完整日志（含失败）、`00_baseline.txt`、`00_applied_12o4.patch`。
- `split299/`（probe、schedule、matrix report 与 trace）、`natural/`（两模式 smoke/inspect/matrix）、`seam-ffa/` 与 `seam-ffa-1x2/`（coverage-first 失败现场）、`prep/`（120 席地图与 plan）。
- `12o4-defects.md`、本报告；打包 `evidence/12o4-evidence.zip`。

**请决定**：(1) 是否授权 120 席 probe/smoke/短矩阵；(2) 8T/16T 18k 与 36k 是否启动及预算；(3) 跨区场景是否走 scale_battle 专用图；(4) 是否现在做 3 次重复 timing 与 wpr/xperf profile。收到授权前不推进任何长压测试。
