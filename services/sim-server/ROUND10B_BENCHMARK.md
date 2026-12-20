# Round 10B — 120 席位对照测试

目标：离线 1 个被动本地玩家 + 119 个 AI，以原有 VERA20k 仿真为基准，验证
专用 authority host 和区块 worker 实验是否能降低超大战场的 CPU 帧延迟。
不是原商业版 gamemd.exe 的 120 人测试，也不是 120 个网络客户端的吞吐测试。

## 1. 只需两种二进制，三次实测

| 组 | 二进制 | 区块功能 | 用途 |
|---|---|---|---|
| A classic | 用户提供基线 947de8e 的 sim-bench | 默认传统路径 | 原版仿真基准 |
| B authority-off | 10B vera20k-server | 全关闭 | host 路径及 feature 开销 |
| C authority-on | 同一个 10B vera20k-server | 16 个 region 开关全开 | 区块并行原型 |

A→B 不能单独归因于服务器（基线代码、编译 feature 亦有差异）。B→C
才是相同二进制下区块功能的控制实验；A→C 是总体相对基线。
同一发布配置、同一资产/INI、同一地图文件、种子、难度与 CPU 掩码。三组均不
渲染、不执行用户操作、不限速、不启用帧 profile、不做逐帧全世界 hash。
三组都每 15 个游戏帧进行原引擎定期 hash，结束时另取 state_hash。

建议优先复用**确切基线**已有 release sim-bench，不用重复 build。
没有就从干净的基线 checkout 编译一次。各 build 必须独立调用，避免
Cargo 将区块 feature 合并到 classic 基准。必要时先复制可执行文件到独立路径，
勿依赖共享 target 中同名文件保持不变。

基线 checkout:
```powershell
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- build --release -p vera20k-core --bin sim-bench
python -m tools.cargo_run --resolve sim-bench --profile release
```

10B checkout:
```powershell
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-server
python -m tools.cargo_run --resolve vera20k-server --profile release
```

正式性能数字按仓库约定使用 release（thin LTO）；若只有 fast 缓存，可双方都
使用 `--profile fast` 构建并在脚本传 `--profile fast`，仅作为探索性测试。
不要比较 release 与 fast，或将 Cargo 编译耗时算成游戏帧时间。
脚本记录声明的 profile 与二进制 SHA256，并不能反推真实编译参数。

## 2. 一次命令

从 10B 工作树启动（示例路径均需替换为自己的实际路径）：
```powershell
python tools/authority_bench.py --baseline-exe "D:/bench/bin/sim-bench.exe" --server-exe "D:/bench/bin/vera20k-server.exe" --ra2-dir "D:/RA2" --map "D:/maps/120.map" --out "D:/bench/round10b-120" --cpus 0,1,2,3,4,5,6,7 --workers 6 --ticks 9000 --warmup 300 --seed 24301 --difficulty hard
```

使用之前的实际 120 人地图（应有至少 120 处可用开局席位）；不要换地图。
Linux 同样可用，使用对应二进制和路径。脚本在启动子进程之前设置并验证
启动器 affinity，Windows 限单一处理器组，Linux 在当前允许 CPU 集合内。
CPU 编号 0..7 **只是示例**，不是 4C8T 拓扑保证；请按机器拓扑挑选
4 个同类物理核的 SMT 兄弟，或者重用此前相同的八逻辑核掩码。
六个 pool worker 加 authority 主线程；总进程限制八逻辑 CPU，并非八 worker。
使用固定电源模式，关掉后台重负载，避免三组之间更改 INI 与资产。脚本
要求新输出目录，以免覆盖旧证据。指定 `--dry-run` 可先核对精确 CLI。
默认只跑 A、B、C 各一次，没有额外长跑。如果毋须再次 build 但想验证
热/频率噪声，可另选新目录加 `--repeats 3`，按 ABC/BCA/CAB 轮转。

9000 帧约 3.3 分钟模拟游戏时间（22 ms 引擎步长；真实墙钟视性能而定）。
若后半段还未进入大规模交火，改成 27000 帧，约 9.9 分钟模拟时间。
也可用 `--ticks 60 --warmup 0` 仅作参数烟测，不能评价 120 人晚期性能。

## 3. 手工评估（脚本执行同样的命令）

```powershell
& $classic --scenario skirmish --map $map --ra2-dir $ra2 --computers 119 --seed 24301 --difficulty hard --ticks 9000 --client-timing --threads 6 --frame-hash-every 15 --csv classic.csv
& $server --map $map --ra2-dir $ra2 --computers 119 --seed 24301 --difficulty hard --ticks 9000 --tick-ms 22 --workers 6 --passive-local --csv server-off.csv
& $server --map $map --ra2-dir $ra2 --computers 119 --seed 24301 --difficulty hard --ticks 9000 --tick-ms 22 --workers 6 --passive-local --csv server-on.csv --region-flights --region-events --region-receivers --region-damage --region-volley --region-actors --region-occupancy --region-claims --region-buildings --region-planning --region-post --region-fused --region-anims --region-active --region-joint-crossings --region-joint-claims
```

手工执行前必须自行限制同样的 CPU affinity。原版 CSV `ms` 是原
sim-bench 帧执行耗时（含 tooling 包装，未开启 presentation copy）；服务器
CSV `ms` 仅 runtime step，`host_ms` 加入 ingress 和诊断 projection。
两者近似但不完全同口径；服务器内部 B/C 同口径，另外报告 host_ms 真实
预算，不能将差额直接当作网络或客户端收益。采样在循环中只记录数值，
CSV 的写盘在循环结束后，不在测量区间。没有采样时无额外逐帧计时器。
classic 工具仍有自身计时/统计开销，进程墙钟含地图加载和日志/CSV 输出。

## 4. 判定与回传

- 首看 `summary.json` 的 all_matched；每组完成精确 N 行连续帧，
  119 AI、22ms、6 worker，经由日志验证。比较总 House 数、开始/结束对象数、
  最终 state_hash。系统 House 可能导致总数超过 120。
  仅最终 hash 相等不足以证明每帧确定性；跨版本 hash 不同也不必然是
  游戏规则错误，但此时必须先调查，不可把速度差比作等效工作负载。B/C
  也要求相同 hash；失败退出码 2，原始数据仍保存。进程/采集失败退出码 1。
- 主指标：后半帧的 mean、P95、P99、超过 22ms 比例。其次看排除首
  300 帧的 steady 以及完整 all。百分位采用 nearest rank；FPS 是纯仿真
  吞吐估算 1000/mean，不是客户端画面 FPS。22ms 是约 45Hz 目标预算。
- B/C 的 region jobs、worker_batches、crossings、fallback 计数需要检查：
  开关开启不代表真正走到热路径。如果 10A 新路径没有发生 worker commit，
  不能据此否定或确认它的效果。后期对象数太少，也不能视作大战场结论。
- 建议进入下一轮的门槛（工程目标，非已测结果）：C 相比 B late mean
  至少降低 20%，P95/P99 不退化，超预算比例下降；C 相比 A 也有改善。
  低于此阈值先依据 region counters 定位下一步，不盲目扩展。
- 要回传的文件：把整个新输出目录压成 ZIP 即可（manifest.json、
  summary.json/csv、每次运行的 stdout.log、frames.csv、result.json）。
  附一下 CPU 型号和实际 SMT 拓扑、是否 release、地图与 INI 有无修改。
  不需要重新打包零售资源或项目源码。manifest 有本地文件路径，若涉及隐私
  可在对外分享前脱敏。不要修改帧数据或哈希。

本轮只提供服务器采样和三组离线测试；没有客户端画面、网络 ACK、真正独立
region tick、多进程持久化或 1024 真人并发性能结论。若 10B 通过，下一轮
才根据尾部耗时和活跃区域分布决定扩大哪一类权威状态并行。
