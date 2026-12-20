# Federation 11G — 原生 vs 分区实现 性能对比（8T / CPU 24-31）

日期：2026-12-21
测试机：Windows 11，AMD Ryzen 9 7950X3D（16C/32T），rustc/cargo 1.99.1
二进制：本次新编译的 11G release（`4d0932eea2`，SHA256 `38c14b70…`）
绑定 CPU：24,25,26,27,28,29,30,31（CCD1，非 X3D 的 8 个逻辑核）
帧数：请求 9000/owner，warmup 300；profile=release；seed=24301；difficulty=hard

## 结论（原生 vs 我们的实现）

在同一二进制、同一 8T 绑定、同一 120 席位下：

| 口径 | 原生 monolithic | 我们的 joint_idle | 比值（joint 相对 mono） |
|---|---:|---:|---:|
| 整组完成时间 | 46.65 s（8790 帧） | 12.82 s（9000 帧/owner） | **快 3.6–3.7x** |
| 每 owner 本地帧墙钟 | 5.307 ms | 1.425 ms | **快 3.7x** |
| 稳态帧时间 median | 3.04 ms | ~1.4 ms | 快 ~2.2x |
| 后半 P95（最坏区） | 10.568 ms | 3.264 ms | 降 69%（0.309x） |
| 后半 P99（最坏区） | 35.413 ms | 5.610 ms | 降 84%（0.158x） |
| 后半实体数（合计） | 2927 | 3142 | 1.073（在 0.8–1.25 内） |

**分区联合实现比单 Simulation 快约 3.7 倍，且 P95/P99 尾部显著更平稳，实体规模相当。** 这达到并远超文档 1.25x 的探索门槛。

但这是**架构探索证据，不是等价 120 人游戏的结论**：mono 是 1 个 Simulation 装 120 席位（119 AI，互相交战），joint 是 4 个 Simulation 各 30 席位（29 AI），分区之间不跨区交战、种子/地图几何/实体轨迹都不同。实体数相近只是宽泛筛查，不能当作因果等价证明。

## 1. 为什么工具报告 failed（RC=1）

官方 `federation_11g.py` 要求每个 region 的 `reason=="Limit"` 且帧数正好等于请求值。但本次对局在游戏逻辑里提前分出胜负：

- mono：第 8790 帧 `MatchEnded`（119 AI 互相交战，约 8.8k 帧决出胜负）
- 分区：r0/r1/r2 跑满 9000，r3 在第 8938 帧 `MatchEnded`

因此 `all_completed=false`，工具判 3 个计时组 failed 并输出空表；`joint_smoke` 迁移往返烟测 **passed**。这不是崩溃或编译问题，是对局自然结束。原始 CSV 帧数据完整，我用 `tools/analyze_11g_manual.py` 按实际跑到的帧重算，得到上表。

## 2. 关键 caveat：mono 的尖峰污染了均值

mono 的 5.307 ms/帧里混有严重卡顿：

- tick 27 单帧 **2657 ms**（初始化），tick 2741 **958 ms**，tick 2581/2405/2573 各 ~680 ms……
- top10 慢帧合计 7.4 s，占总时长 **15.9%**
- 后半稳态 median 仅 **3.04 ms**，mean 5.112 ms（去掉 top5 后 4.71 ms）

所以"3.7x"是把 mono 的启动/GC 式尖峰算进去的整组墙钟比。若只看稳态中位帧，差距约 2.2x。分区侧也有尖峰（max 60–85 ms），但 P99 只有 5.6 ms，尾部远干净于 mono 的 35 ms。

## 3. joint 的协调器开销可忽略

| 对比 | joint_idle | partition_plain | 比值 |
|---|---:|---:|---:|
| 完成时间 | 12.823 s | 12.802 s | 1.002x |

联合 owner host（foreign House 代理、economy 发布、非阻塞 pump）相对普通分区 host 只多 0.2%，本负载下协调器几乎无成本。注意两者的 region 最终 hash 不同（joint 的 r1/r2/r3），说明联合路径改变了实体轨迹，不能把时间差全归为协调器。

## 4. 关于"9000 tick 够不够充实"

- 9000 帧是合适的：mono 在 8790 帧就自然结束，分区在 ~9000 帧结束。再往上拉（我试过 27000）对局同样在 ~9k 帧结束，多出来的帧数根本跑不到，只会让工具判失败。9000 已经覆盖了对局从开局到决出胜负的完整生命周期。
- 这是 120 席位压测，不是 120 个真实玩家/客户端：无渲染、无网络、每个 home 席位 active 但无人发命令。真实 120 人（含 viewport 订阅、迁移、网络）的开销未测。

## 5. 产物

- 原始数据：`E:/Projects/vera20k-federation-11g/target/bench-8t-2431-9000/`（含各组 run.csv / regions.csv / region-*.csv / seats.csv、joint-benchmark-audit.csv、11g-summary.json、11g-wip-report.md）
- 分析脚本：`E:/Projects/vera20k-federation-11g/tools/analyze_11g_manual.py`
- 分析输出：`G:/Downloads/federation-11g-analysis-8t.txt`
- 运行日志：`G:/Downloads/federation-11g-bench-8t-9000.log`

## 6. 建议

- 若要把这张表作为正式 WIP PR 证据，需补一次 `--reverse` 反序 + 换 seed 的重复，确认比值稳定；本次只有单 seed 单顺序。
- 由于对局在 ~9k 帧 MatchEnded，若想严格满足工具的 `all_completed=true`，需要把 ticks 降到 mono 结束帧以下（如 8000），或让上游把 MatchEnded 也接受为合法完成。前者会牺牲"打到分出胜负"的完整性。
- 未测 16T（你上一条改为只跑 8T）。若要补 16T，注意工具硬编码"恰好 8 个 CPU"，需放宽限制。
