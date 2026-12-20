# 11G.1 / 11H observer precursor — 实机联合战况观察与录像

基线为用户上传且包含原始 11G 实测证据的 `57bcf5967decc8f5646706a0a99f3f16d57f153b`。
独立实验分支 `feature/regional-sim-runtime-11h-spectator`。本轮优先提供看得见的真实
区域计算证据，尚未实现 11H 的多实体跨区迁移，也没有修改原版客户端渲染器。

## 一次编译，直接看并录像

应用本包增量补丁或取同基线的 bundle，不要同时重复应用。将
federation-120-regions/ 和 federation-120-source.map 保持在仓库根目录或使用实际路径。

PowerShell:

```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation 2>&1 | Tee-Object 11h-observer-build.log
if ($LASTEXITCODE -ne 0) { throw "Build failed: return 11h-observer-build.log" }
$exe = (python -m tools.cargo_run --resolve vera20k-federation --profile release).Trim()
python -m tools.federation_observer --exe "$exe" --ra2-dir "E:/RA2" --layout federation-120-regions/layout.json --out 11h-observer-demo --cpus 24,25,26,27,28,29,30,31 --workers 3 --ticks 9000
```

RA2 路径按实机修改；CPU 使用同一台 7950X3D 上次非 V-Cache CCD1 的相同掩码。
脚本只依赖 Python 标准库和浏览器。自动启动真正的 `--joint-observe` 服务器，
由本地浏览器打开只绑定到 127.0.0.1 的随机端口页面；不开放外部端口。浏览器
未自动打开则复制命令行显示的 URL。可加 `--no-open` 手动打开。Rust 进程和
Python 继承8逻辑核限制；浏览器可能使用自己的 CPU/GPU 资源，故不是定量性能 benchmark。

### 观察与录制

- 用 OBS 或系统录屏选择浏览器窗口即可（本工具不需要额外媒体编解码器）。
- 0：全战场，1–4：聚焦各自区域，F：全屏。滚轮缩放、拖动平移，点击标记检查
  原生实体 ID、所属区域、全局家园席位、兵种分类和实际生命值。
- 矩形为建筑、长方形为车辆、圆点为步兵、三角形为飞机。颜色是席位，不代表联盟。
- 可见绿色/棕色背景为真实编译地图的**初始**地形/矿点/树木位置示意，不是实时地图
  tile 或原版美术；采矿后背景不更新。生命值来自 native HotCore，strength 是规则表
  标称值，非必然包括所有个体修正。
- 四区独立帧计数。区域结束后标为 STOPPED，保留最后一个真实样本，其他区继续。
- 每份 bounded live-on-map 样本有采集帧和 partial 标志。缺失对象不一定死亡。
  0 个显示对象也不能单独证明区域无实体。观察器不插值或伪造战斗/单位。
- 9000 帧约 198 秒模拟时间（22ms 每帧的默认 pacing；实际时间可能更长）。
  结束后网页保持最后状态用于截图/录像。Ctrl+C 停止工具，向子进程发送 stop。
- 输出目录：inputs.json、native.log、native/observer-summary.csv、native/observer.jsonl。
  原始流保留完整 JSON 行用于之后复查，限制512 MiB，达到上限显式停止。无需回传
  零售文件；编译失败只回传 build log。如果数据量较大，优先发 summary、log 和视频，
  JSONL 压缩后按需要提供。

**不是原版 SHP/VXL 画面，不是一个完整的四区同局可玩客户端。**
此观察器显示同一个联合专用服务器中四个真实 30 席位 native Simulation 的局部战争。
它尚不发玩家指令、不做跨区战斗、不进行多实体迁移、没有全局 fog/胜负/UI。最后
真实可玩目标必须等 11H/11I 后的本地客户端接入，不要把本轮录像作为原版游戏画面、
完整共享四区战争或有渲染时的 3.7x 性能证明。

## 实现与维护边界

- joint owner 仍由同一 `launch_inner` 启动并由普通 AuthorityHost 推进。
- 观察模式增加有界 paced 配置、operator-only LiveStored scope；每6个提交帧通过
  原 mailbox 发布最多2048个标记、最多扫描16384个物理 slot。只读当前 live-on-map
  实体，未发布/裁剪的实体不被客户端假定死亡。
- 样本数据包含本地 ID 字符串（防 JavaScript u64 精度丢失）、全局格点、home seat、
  原生 category、当前/标称生命值、本地 type index；无身份猜测。未绑定 owner 为灰色。
- 每约140ms coordinator 拉最新各区样本、按各区帧号去重，记录文件；无 owner 阻塞
  写盘、无逐帧全局同步、无客户端推进许可。浏览器只读本机 Python HTTP 进程的
  最近完整记录。网络接口不是远程玩家协议，不要暴露在公网。
- 独立相机、独立 HTML/JS 观察器；无 Cargo 新依赖、无传统游戏 UI/协议路径更改。
  真正原生渲染器当前依赖单 SimRuntime 与 presentation copy 等上下文；需后续专门
  重构视图数据接口。大型视图当前是有界物理扫描而非低开销原生摄像机，因此单独测试。

## 11G.1 已修复自然对局结束的采集误判

原 strict fixed-work collector 仍保持严格。11G runner 仅在明确非零返回、
native finished manifest 和自然结束错误标记都匹配时，解析完整 CSV 并区分
natural_end，而非失败或伪造请求帧数。验证座位、帧数、理由、哈希、末样本和
joint economy audit。自然结束单独报告，不能拿作相同帧数完成时间。若存在有效
自然结束样本，自动提供所有成功阶段共有的本地帧前缀统计；旧 CSV 缺少精确
完成时间戳，因此不推算共同前缀的 wall-clock 速度比。不需重做旧 benchmark。

已用上传的新基线中的原始证据重新解析：

| Case | Actual frames | Final stored object count | Common late P95/P99 (ms) | Common late mean objects |
|---|---|---:|---:|---:|
| Monolithic | 8790 | 4147 | 11.940 / 34.190 | 3519.1 |
| Partition plain | 9000/9000/9000/8938 | 4886 | 3.562 / 5.384 | 3855.0 |
| Joint idle | 9000/9000/9000/8938 | 4886 | 3.523 / 5.602 | 3855.0 |

共同窗口第4396–8790帧，nearest-rank percentiles。此前手工分析的2927/3142
是去掉前300帧后各区**平均**对象数的和，不是末帧对象数；原来的 P95/P99 也按
去掉前300帧的各自窗口与插值百分位算。纠正 Issue 标签并明确新统计窗口。
任一口径均非等价 gameplay 性能证明，不撤回 11G 架构探索成果。

## 验证范围 / 追踪下一步

80 项 federation + 3 项 authority Python 测试通过（含新增 observer feed 和
natural-end 校验）。实际上传地图的 120 起点、13080 矿点和11503 树木解析通过。
Node 检查观察器 JavaScript 语法通过。git diff --check 通过。增加 Rust 数据
编码测试，但此处无 Rust 工具链或零售资产，未能原生构建、显示真实运行画面或
独立确认 OBS 录像效果。请以用户实机画面、log 和 summary 为准。

下一阶段：11H 正式一般实体接入与多实体并发迁移，此观察视图保留用来复盘。
11I 全局状态/边界战斗。11J 图形客户端的正式接入（native SHP/VXL rendering，
semantic commands 和 camera state），保持默认游戏路径不变。先迭代核心，
不要为了录像而要求上游客户端今日重写全部渲染。若需优先原生画面，则单独启动
11J 的只读渲染接口前置工作，而不是伪装诊断视图为原版游戏。

