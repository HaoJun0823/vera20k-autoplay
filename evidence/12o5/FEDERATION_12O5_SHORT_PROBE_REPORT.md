# Federation 12O.5 — 任务1：三组 90 帧 timing-only 短探针结果

日期：2026-12-22（UTC+8）
性质：短时诊断探针，**不是 Gate D**，不替代长压、不替代完整矩阵。
执行脚本：`G:/Downloads/12o5_fast_probe.py`（仓库根目录运行，未改源码）
任务来源：`G:/Downloads/federation-12o5-upstream-minimal.md`

---

## 1. 环境与固定输入（全部实测校验）

| 项 | 值 |
|---|---|
| HEAD | `722d96914a2c0c7fa2e17753000e3ca0e9945717`（12O.4，未改源码） |
| server | `vera20k-native-server.exe`，SHA-256 `b7a710fe80ee70ab653680d384050f6758f8180d21c54d2546ca5e17955a4552`（与旧 600 帧完全一致） |
| map | `natural-120.map`，SHA-256 `4d627b2ae2da5008ffdc76853abd7d9958d725949a104b790c6f15a56d9d364a` |
| ra2-dir | `I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II` |
| reference | `evidence/12o5/120/correctness`（600 帧，ordinary-audit / parallel-audit） |
| CPU affinity | 24,25,26,27,28,29,30,31（8T；CCD0 0–7 未碰） |
| 固定参数 | session 92 / seed 24301 / computers 119 / mode 1 / cols 8 × rows 1 / halo 2 / tick-ms 66 / numeric-demand 4096 / frames 90 / timing-only |
| 出目录 | `evidence/12o5/short-120`（新建、fresh） |
| 预算 | 600 s；实际 total_wall 257.996 s，未超时 |

执行前确认：无 native-server / probe 残留进程（8T 18k 已取消）。

---

## 2. 三组真实结果（全部 exit 0、status Verified、COMPLETE 落盘）

advance 逐帧耗时来自各组 `trace.jsonl` 的 `elapsed_ns`，全部 90 帧 Limit 正常结束。

| case | workers | wall (s) | mean (ms) | p50 (ms) | p95 (ms) | p99 (ms) | max (ms) | 21帧起 mean (ms) | 非 advance wall (s) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| ordinary-8-r1 | 8 | 106.67 | 1134.04 | 1139.95 | 2139.83 | 3304.26 | 3304.26 | 1179.25 | 4.61 |
| regional-1-r1 | 1 | 107.41 | 1151.85 | 494.08 | 2598.67 | 4069.81 | 4069.81 | 1251.27 | 3.74 |
| regional-8-r1 | 8 | 43.50 | 443.86 | 399.98 | 468.10 | 3043.46 | 3043.46 | 439.03 | 3.55 |

每帧样本、catalog、journal、日志、COMPLETE 均保留在 `evidence/12o5/short-120/<case>/`。

### 2.1 前缀校验（新 90 帧 vs 旧 600 帧 trace 的前 90 帧）

| case | equivalent | compared_frames | reference_frames | both_diagnostic |
|---|---|---:|---:|---|
| ordinary-8-r1 | true | 90 | 600 | false |
| regional-1-r1 | true | 90 | 600 | false |
| regional-8-r1 | true | 90 | 600 | false |

`both_diagnostic=false`：新探针为 timing-only，按脚本设计跳过 diagnostic census 比较，
但逐帧 tick / boundary / native / management / receipts / common+regional activity 全部比较通过。
旧 reference 为完整 600 帧、未被截断，未伪造 COMPLETE。

### 2.2 三组 90 帧之间逐帧等价（严格同长度比较器）

| left | right | equivalent | frames |
|---|---|---|---:|
| ordinary-8-r1 | regional-1-r1 | true | 90 |
| ordinary-8-r1 | regional-8-r1 | true | 90 |

`report.complete = true`，`total_wall_s = 257.996`，无 error 字段。

---

## 3. 实测性能观察（只陈述数据，不做未验证归因）

1. **regional-8 明显快于另外两组**：mean 443.86 ms，相对 ordinary-8 1134.04 ms 为 **2.56×**，相对 regional-1 1151.85 ms 为 2.59×。这与旧 600 帧 audit-only 的 parallel 420 ms 量级一致。
2. **ordinary-8 与 regional-1 的均值被少数尖峰抬高**：regional-1 p50 仅 494 ms，但 p95 2598 ms、max 4070 ms，说明稳态帧快、周期性尖峰显著；ordinary-8 p50 1139 ms 更接近其均值，分布形态不同。
3. **三组 p99/max 都出现 3–4 s 级尖峰**，且分布不一致；90 帧样本不足以判定尖峰周期或稳态。
4. **阶段耗时未测**：本次只拿到整帧 advance 的 elapsed_ns，未拆分 hash/global preflight、native advance、全图 capture、prepare_observation 差分、journal sync 等阶段。不能把慢归因到某一热点。
5. 运行期间机器上存在另一项目（skylyn-sc2）的 python 进程；affinity 已锁定 24–31，但未做独占隔离，这属于潜在干扰因素而非已确认影响。

---

## 4. 明确边界

**已证明**：在指定输入（120 席、natural-120.map、session92/seed24301、8×1、halo2）下，
三组 90 帧 timing-only 全部真实完成并与旧 600 帧前 90 帧一致、三组彼此逐帧等价。

**实测收益**：regional-8 相对 ordinary-8 逐帧 mean 2.56×（90 帧短样本，非 Gate D）。

**尚未证明**：阶段瓶颈归因、长时稳定性、18k/36k、16T、跨区高负载（cross_receiver=0）、
完整独立世界迁移、生产 pending 跨重启（split=299 未补测）、完整游戏规则家族。

**任务2（阶段耗时拆分）**：未执行。文档要求在独立诊断分支加 opt-in 计时并重编 binary；
本次按“先返回任务1”的停止条件处理，阶段表记为 unknown，不猜测、不改生产实现。

---

## 5. 原始证据路径

- 报告：`evidence/12o5/short-120/probe-report.json`
- 三组日志：`evidence/12o5/short-120/<case>.log`
- 三组 journal：`evidence/12o5/short-120/<case>.journal`
- 三组 trace / catalog / COMPLETE：`evidence/12o5/short-120/<case>/`
- 旧 600 帧正确性：`evidence/12o5/120/correctness/report.json`
- 阶段性汇总：`evidence/12o5/FEDERATION_12O5_INTERIM_REPORT.md`
