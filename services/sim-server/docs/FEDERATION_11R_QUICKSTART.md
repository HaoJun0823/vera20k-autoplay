# 11R 实机性能测试（第一阶段）

> 11R.2：修复第 26 帧原生 AI 结盟与全局 FFA 冲突的问题。两组现改为相同的 Battle 衍生固定 FFA 规则（AlliesAllowed=no），保留同盟校验。先参阅 [FEDERATION_11R2_FIXED_FFA.md](FEDERATION_11R2_FIXED_FFA.md) 运行 120 帧 smoke，再运行 9000 帧性能门控；不可与旧 Battle 测试直接混用。

## 一、准备源码

使用 feature/regional-sim-runtime-11i-native-client 分支。务必在独立工作树处理补丁，先运行 git status 和 git log -1。
按当前基点选择一个补丁（不要重复应用）：

- 已经是 11Q 提交 4038bc1：git am "<测试包路径>/vera20k-federation-11q-11r.git.patch"
- 已经是 11P 提交 d50a7fe：git am "<测试包路径>/vera20k-federation-11p-11r.git.patch"
- 已经是 11G 提交 57bcf59：git am "<测试包路径>/vera20k-federation-11g-11r.git.patch"

如果当前基线与这些提交不同，先不要强制应用。保留原有改动，反馈 Git 状态或冲突。
Bundle 同样以 57bcf59 为先决提交。它不是完整仓库。

## 二、运行（Windows PowerShell，仓库根目录）

下载 ZIP 并解压到独立目录，例如 D:\\11R。以下示例假定 RA2/YR 内容目录为 D:\\RA2，测试输出为 D:\\11R-results。按自己的实际路径修改；输出目录及同名 ZIP 必须不存在。

```powershell
python -m tools.federation_11r_run --fixture-dir "D:\11R" --ra2-dir "D:\RA2" --cpus "16,17,18,19,20,21,22,23" --out "D:\11R-results"
```

CPU IDs 只是示例，务必换成你此前 11G 实测选用的 **非 X3D CCD 上的八个逻辑 CPU ID**，不保证上述 ID 对应任意机器的目标 CCD；若有 SMT，请沿用此前同一组逻辑 CPU。两个 native 测试子进程继承并验证同一 mask；编译本身不受这个 mask 限制。脚本不改变 Windows 系统或其他进程的亲和性。

默认固定参数：9000 ticks、300 warmup（统计后半段且不含预热）、seed 24301、Hard、同一 Release exe。

一键脚本：
1. 校验源地图及四张严格切分地图。
2. 在独立子进程预检 CPU mask。
3. 通过项目 runner 预检编译缓存与磁盘空间、构建 server Release 一次。
4. 用 runner 的 build record 解析二进制，不猜测 target 目录。
5. 顺序执行原版 VERA20k monolithic 120 席位、strict playable 120 席位。
6. 检查实际 tick、120 席位、全局收入一致性和严格提交间隔等，生成报告。任何失败（含编译）也会保留日志，归档结果。

可以先加 --dry-run 检查路径及命令，不会编译或运行。如果参数本身或地图不合法，预检会在创建结果目录之前拒绝。

## 三、反馈

只上传 D:\\11R-results.zip 即可，无需单独打包文件。包括 build.log、affinity.log、performance.log、handoff.json、原始两组 CSV、summary.json 和 report.md（成功生成才存在）。 ZIP 不包含零售游戏文件。若编译失败，不用再跑 native benchmark，直接返回该 ZIP。

第一轮只跑两组 headless 测试。无需启动图形客户端、截图、额外 profiler 或录像。结果足够好并且一致性检查通过再进入客户端测试。GUI 启动步骤见 FEDERATION_11P_LOCAL_LAUNCH.md 和 FEDERATION_11Q_PERFORMANCE.md。

重要：此次对比是普通 VERA20k 原生单 Simulation vs 真正的 strict playable 四 Simulation。源地图、CPU mask、seed 参数和席位预算一致，但切分后 AI 行为和实体发展不完全等价。没有 GUI 开销，不能宣称 2 倍实机渲染性能。所有 9000 帧必须实际完成，提前自然结束记录实际帧数，不外推。

当前源码在开发环境仅完成 Python 自动化和实际地图 dry-run，缺少 Rust toolchain，尚未验证 native 编译。测试包不是已编译二进制。
