# 11G — 120 席位性能证据与 WIP PR 验收

基线：11F.6 e7ac59a。先证明架构是否有值得继续的性能潜力，而非声称
已有完整的跨区120人对战。默认游戏路径、协议、地图格式不变。
本轮仅增加独立 authority 二进制的采样入口和测试工具。

## 一次构建，三组长跑 + 一次正确性烟测

| 组 | Simulation | AI / home 席位 | Pool worker | 用途 |
|---|---:|---:|---:|---|
| monolithic | 1 | 119 / 1 | 7 | 同分支、同一二进制，传统单 Simulation，区块开关全关 |
| partition_plain | 4 | 116 / 4 | 3 | 实际独立区域，普通 owner host |
| joint_idle | 4 | 116 / 4 | 3 | 真正11F.6联合 host、foreign House、非阻塞 pump、周期 economy |
| joint_smoke | 4 | 116 / 4 | 3 | 跨区、目的区继续移动、返回、旧 epoch 拒绝 |
| partition_serial (可选) | 4 | 116 / 4 | 3 | 完全相同的分区世界串行执行，检查 hash/对象轨迹并量化并行收益 |

三组长跑均不渲染、不限速、无网络客户端，所有 home 均为 active 但
没有人发命令；真实 120 home 席位不是 120 AI 或 120 个真实客户端。
4区比单区少3个AI；编译地图切掉少量透明缝、地形边界、分区种子与
AI 交战对象也不同。因此单图/分区的速度比只是架构探索证据。
joint_idle 走11F.6实际启动、代理和 Host 循环，包含已有控制组件
空闲时的成本，但没有进行迁移，不订阅 viewport。
joint_smoke 是短暂、paced、逐实体正确性测量，不能混入速度比。

所有进程继承同一个8逻辑CPU的经过验证的 affinity。4 owner + 3 pool
+ 1 协调者，mono 1 owner + 7 pool（调用线程等待），并不等于进程恰好
8 个软件线程，也不保证不同硬件拓扑上等效。继续使用上次实机同一
CCD0 4C8T 掩码（若机器不同按实际拓扑选择）。本轮无需再构建 sim-bench：
monolithic 复用同一发布二进制中的普通 Simulation，避免跨版本/feature
噪声；它不是此前商业版或旧 commit 的 sim-bench 成绩。10B 那批旧成绩
用的是不同地图和 passive home，不可直接纳入本表。

## 操作（PowerShell）

将本包中的地图与 layout.json 放在同一个目录结构下，例如仓库根目录。
已有11F.6 e7ac59a 的 checkout 使用单增量 patch（使用累计补丁时不要重复）。
如果使用 git bundle，fetch 并快进/合并按自己工作树的真实历史处理。

```powershell
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation 2>&1 | Tee-Object 11g-build.log
if ($LASTEXITCODE -ne 0) { throw "11G build failed: send 11g-build.log for 11G.1" }
$exe = (python -m tools.cargo_run --resolve vera20k-federation --profile release).Trim()
python -m tools.federation_11g --exe "$exe" --ra2-dir "E:/RA2" --layout federation-120-regions/layout.json --source-map federation-120-source.map --out 11g-evidence --cpus 0,1,2,3,4,5,6,7
```

调 RA2 路径，保持旧测试同一电源、CPU、后台任务策略、游戏资产和 INI。
默认9000游戏帧、warmup 300、后半4500帧统计；约3.3分钟模拟游戏时间，
实际墙钟时间由硬件决定。若单位规模未达到目标，再考虑27000帧，不必
事先盲目增加测试。只需一条性能命令；需要快参数检查可加 --dry-run，
不启动任何游戏。省时不建议重复编译。若使用 fast，所有组必须共用同一
fast 二进制且 --profile fast（仅探索，正式报告应 release）。
脚本记录声明的 profile、二进制和地图 SHA256、环境和实际 mask。
运行中输出每个阶段的日志，独立阶段失败仍继续，最终状态为非零。
编译失败时只回传 build log；不启动测试。

可选：希望在同样工作负载下展示并行的因果证据时，从第一次起加
--serial-control（增加一个长跑）；必须确认 serial 和 partition_plain 的
每个 region 的 hash/对象轨迹一致才展示 speedup。或者等默认结果后另用
新目录 repeat --serial-control --reverse。若要更强可信度，用同一二进制
第二次换 seed 及反序，不需要重 build。只有用户决定先跳过正确性时才加
--skip-smoke；这种结果不应宣称联合迁移已经验证。

## 指标和判定

- 主指标：相同本地帧数的**整组完成时间**（所有 owner 均已完成），排除
  启动资产加载；计算 mono elapsed / joint elapsed。每个 owner 的本地帧
  数相同，不把四区 aggregate FPS 当作全局游戏 FPS。
- 各 owner 后半窗口 mean/P95/P99/max 和22ms超预算比例；取最坏区域，
  不把各区帧混成一个过度乐观的分布。
- 同时检查每个本地帧序上的实体总量（非同时全局快照）、初/末数量，
  不把对象总数当作等价 gameplay 证明。
- joint audit 检查实际 economy capture 次数和末帧、无 view capture、
  无 ingress 命令。它不测大量迁移时的开销。
- 探索门槛（不保证结果）：默认9000帧以上、joint completion 比 mono
  快至少1.25x（耗时减少20%）、后半最坏区域 P95/P99 不恶化、实体
  数量比例在0.8..1.25。此比例是宽泛筛查，不能校正 AI/规则/地图差别。
  如果没有达标，报告实际数字，先找瓶颈，不把结果作正面证据。
- 报告 joint/plain 完成时间比例，若 hash/对象轨迹不一致，不能简单将
  时间差全部归为协调器开销。

## 回传与 WIP PR

把 11g-evidence 整目录与 11g-build.log、CPU型号/物理核映射一起压缩。
保留失败结果。无需分享零售资料。目录中含本地文件路径，对外报告可脱敏。
工具生成 11g-summary.json（逐阶段检查点）和 11g-wip-report.md（英文
WIP 报告骨架，基于真实测量），原始 CSV 与每阶段 stdout/stderr 日志。
不要改动数字、哈希或只挑最快一组。

建议 WIP PR 标题：
**[WIP] Experimental independent regional simulation owners for large offline battles**
只展示单 Simulation vs 分区的实测潜力及相同分区串行/并行控制（若已运行）；
明确 experimental binary、低侵入、普通模式不变，不请求合并引擎默认路径。
列出真实限制：无全地图共享 AI/跨缝战斗、批量迁移与完整客户端、全球状态及
持久化仍待实现，暂不能证明等价120人游戏、1024客户端或移动端的性能提升。
PR 发布由用户决定，本轮未推送或开 PR。先根据实际报告判断优先级。

## 当前验证

66 项 federation + 3 项 authority Python 测试通过（含7项新的11G证据
校验）；dry-run 验证捆绑地图/哈希及命令；git diff --check 通过。
本执行环境无 Rust/Cargo、无零售资产，无法编译执行或得到真实测量。
所有速度门槛只是验收条件，11G.1 用于真实编译/运行错误修复。
