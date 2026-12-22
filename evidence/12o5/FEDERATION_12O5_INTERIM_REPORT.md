# Federation 12O.5 — 阶段性汇总（供与上游讨论）

日期：2026-12-22（UTC+8）
基线 HEAD：`722d96914a2c0c7fa2e17753000e3ca0e9945717`（12O.4 已提交）
生产 binary：`vera20k-native-server.exe` SHA-256 `b7a710fe80ee70ab653680d384050f6758f8180d21c54d2546ca5e17955a4552`（本轮未改源码，binary 未重编）
地图：`natural-120.map` SHA-256 `4d627b2ae2da5008ffdc76853abd7d9958d725949a104b790c6f15a56d9d364a`（6,958,895 bytes，120 waypoints）
CPU mask：8T = 24–31；16T = 16–31（已生成 plan，未执行）。**CCD0（0–7）未碰。**

> 本轮为 12O.4 checkpoint 授权的 120 席短验收 + 8T/16T 18k + 跨区门槛 + profile。
> 用户在中途因耗时过长取消 8T 长跑，要求汇总现状与上游讨论。所有长压测/重复
> timing/profile 均已停止或未启动，无残留进程。未降低任何门槛，未改源码。

---

## 1. 已通过：120 席真实开局与正确性（Gate D 短验收）

| 步骤 | 结果 | 证据 |
|---|---|---|
| probe（frames 0） | exit 0，committed=0，hash `ef4fa734…` | `01_120_probe.log` |
| inspect roster | 1 human（Player, diff1）+ **119 nonpassive Original Hard AI**（Computer1..119, diff0）+ 2 passive（Neutral/Special） | `02_120_inspect.log` |
| 30 帧 smoke | exit 0，30/30 提交，Limit 结束 | `03_120_smoke30.log` + `120/smoke30-audit/` |
| 600 帧 correctness-only 矩阵 | **complete=true，5 项等价全 True**，affinity 24–31，全部 exit 0 | `05_120_correctness_run.log` + `120/correctness/report.json` |

这是真实的 120 席（1 人 + 119 Hard AI），非伪造。correctness 比较覆盖 serial / parallel /
restart（300+300）三组与彼此等价，逐帧比较 owner hash、boundary、admissions、map/Halo、
ID、RNG/global、receipts 与结束状态。

---

## 2. 核心问题：为什么这么慢（供上游讨论的重点）

### 2.1 实测数据（同一 build、同一 affinity、同 seed、同 map 类型）

| 规模 | actors | 逐帧 advance mean | 逐帧 p50 | 600 帧 wall（parallel-audit） |
|---|---|---|---|---|
| 4 席（battle.map, 1+3 Hard） | 52 | 15.84 ms | 15.99 ms | 10.78 s |
| 120 席（natural-120.map, 1+119 Hard） | 1628 | **420.34 ms** | 411.16 ms | **259.6 s** |
| 放大倍数 | 31.3× | **26.5×** | 25.7× | 24.1× |

120 席逐帧 p95 = 441.97 ms，max = 3187 ms（偶发尖峰，非稳态）。
4 席逐帧 mean 对照来自 `evidence/12o3-gates/gate_e_stats.txt`；
120 席逐帧来自 `120/correctness/parallel-audit/trace.jsonl` 的 `elapsed_ns`。

### 2.2 外推（导致本轮取消的直接原因）

- 8T 18k 单 case：420 ms × 18000 ≈ 7,560 s ≈ **2.1 小时**。
- 完整矩阵 7 case / 8 进程段串行：约 **15 小时/组**，8T + 16T 约 **30 小时**。
- 实测中断点：8T ordinary-audit 在约 12 分钟时仅到 **1672/18000 帧**（`13_8t_18k_run.log`
  + `8t-18k/ordinary-audit/trace.jsonl`），与外推一致。用户据此取消。

### 2.3 上游可讨论的候选方向（未验证，仅是线索）

1. **Audit 诊断开销**：本轮 120 席 correctness 用 `--audit-only`，每帧含完整 diagnostic
   census（owner hash 全量、global snapshot、receipts）。timing case 不做 census，
   可能显著更快——但本轮未跑 120 席 timing case 来量化这一点。
2. **席位数线性放大**：actors 31× 对应逐帧 26×，接近线性，说明单帧成本随对象数
   近似线性增长，没有明显的超线性拐点。慢可能主要是"对象多"而非某热点病态。
3. **parallel 收益很小**：4 席 parallel 对 serial 仅 1.10×；120 席 correctness 中
   parallel wall 259.6s vs serial 281.0s（1.08×）。多 worker 加速有限。
4. **无调用栈 profile**：wpr/xperf 因非管理员不可用（`0xc5585011`），无法定位热点；
   这是本次无法进一步归因的直接限制，需在有管理员权限的环境补采。

> 以上 1–4 是讨论线索，不是结论。本轮没有 CPU 采样 profile，不做热点归因，
> 也不主张 12O.5 性能补丁方向。

---

## 3. BLOCKED：跨区战斗门槛（未降低门槛）

用 `scale_map --battle` 生成专用互攻图 `seam-battle4.map`（SHA `8cc4c45b…b127`，
4 个原生脚本 start，双方在前线持续交战，无外部命令）。FFA 模式 1800 帧 coverage-first：

| 切面 | receivers | impacts | foot_crossings | peak_second_region_foot | cross_receivers | participants |
|---|---|---|---|---|---|---|
| 2×2 | 38105 | 29390 | 1854 | 818 | **0** | 空 |
| 1×2 | 38105 | 29390 | 866 | 1587 | **0** | 空 |

`--require-cross 1 --require-balanced 100` 两次均正确早停（exit 1，report.complete=false），
保留 `parallel_preflight` 全部实测数据。balanced 已达标（818/1587 > 100），
但 cross_receiver 恒为 0。

**根因（源码级确认，非引擎 bug）**：`src/sim/world/native_region_combat.rs` 的
`known_cross(source, receiver_owner)` 要求 source（嵌套 impact 时取 impact center 的
canonical region，否则取 attacker region）与 receiver target 的 canonical region 不同。
原生 skirmish 对局中交火双方总落在同一 region；Gate A 单元测试 `combat_fixture`
（`native_lifecycle.rs:1191`）是靠手工把单位布在边界两侧（x=15/16，2 列 1 行切分）
才触发 cross_receiver。需要"敌对双方分居切面两侧且互相开火"的专用布阵，
当前 native map 生成器与 battle 脚本不满足。记为覆盖缺口，未放宽门槛。

---

## 4. profile 能力（unavailable 记录）

- `wpr -start CPU -start DiskIO` → `Failed to enable the policy to profile system
  performance`，Error `0xc5585011`；`is_admin=False`。ETW 调用栈采样本会话不可用。
- `xperf.exe` 存在但同样需管理员，未尝试。
- `typeperf.exe` 可用，计数器 `\Processor Information(*)\% Processor Time`、
  `\FileSystem Disk Activity(*)\FileSystem Bytes Written` 存在。计划用它采利用率
  （非调用栈），但因 8T 长跑取消未执行。详见 `profile_plan.md`。

---

## 5. 本轮未做（明确 NOT RUN）

- Gate D 8T/16T 18k 完整矩阵：8T 中断于 1672/18000 帧后取消；16T 仅生成 plan 未执行。
- 36k 长稳：未授权，未做。
- 3 次重复 timing：脚本已备（`run_repeat_timing.sh`），因长跑取消未执行。
- typeperf profile：未执行。
- 跨区门槛：两次尝试 BLOCKED。

---

## 6. 命令与退出码

完整逐条命令、退出码、时间戳见 `commands_and_exitcodes.txt`。
摘要：01–09、11 exit 0；10、12（跨区门槛）exit 1（门槛正确早停，非故障）；
13（8T 18k）被用户取消，无 COMPLETE。

## 7. 工作树状态

HEAD 仍 `722d96914a`（12O.4 提交），本轮**未改任何源码**；仅新增 `evidence/12o5/`
（untracked）。生产 binary SHA 与 12O.3/12O.4 一致。
