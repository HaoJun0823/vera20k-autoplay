# 12M — 独立服务器生命周期、持久化、恢复与指令管理

## 12M.1 独立运行期

新增 opt-in 二进制 `vera20k-native-server`，不替换普通单机、旧 6b server 或 experimental playable/proxy backend。以现有 stock Battle/FFA loader 创建真正的完整 Simulation，保留 Original Hard AI、唯一稳定 ID 创建 lane 0/1、NumericAuthority、canonical map/Halo、12J–12L 区域计算与原生有序提交。不是独立 cropped worlds 的并行模拟，也不重启 parked lane。共享 worker pool 一次初始化，默认 regional，`--ordinary` 供对照。服务器自己推进 tick，无需客户端 poll/ACK；可限制提交帧数、限速、连续运行。正常有界退出写入 Pause；显式 Resume，永久 Shutdown（撤销未决预约），及原生 match end 与 Fault 分开处理。

原生结束可能修改世界而未提交新 tick。只在实际 native 终止、未挂起、无 network failure、frontier 未前移且有真实 terminal hash 时记独立 End；不发布虚构帧。失败的 native owner 不再使用。

## 12M.2 持久化与恢复

普通 GameSnapshot 仍拒绝 authority creation lane。本轮使用独立 journal schema V20KM001，而非绕过该限制、直接保存 Simulation 或复制 region。Start 封存 executable SHA-256（库嵌入者提供 artifact identity）、map、seed、mode、AI 数、rules/config/file-input hash、真实 owner rects/Halo、席位及 tick-zero proof。每个 Commit 绑定实际 tick/binary frame、native state hash、stable ordinal、numeric grant/consumed/high-water、Dummy、map revision、registry/数值 ID census、dictionary/House/Alliance/Power/Session/Production/Team/命令队列/RNG 记录的 digest、native 实际 admission 和 map/Halo publication 证据。不是把 hash 当成可安装状态。

- 单一 OS 文件锁，create_new 不覆盖；记录由 magic、长度/反码、原生 save codec payload 和链式 SHA-256 组成；单记录最多 2 MiB、文件最多 512 MiB。同步写入后才返回 reservation、cancel、mode 或 DurableFrame；Unix 也同步新建文件所在目录。达到保守容量上限时拒绝启动下一帧。
- 有完整 Commit 才能重建对应已提交帧。重启重新调用真实 native tick-zero loader，匹配 Start，按日志顺序恢复预约及管理状态，以原生执行重放每条已提交记录，再比对全部 proof。已验证的中间帧不对外发布。已提交 End 单独验证其未提交终止尝试；未提交的普通帧与 Fault 不予重放。
- 末尾部分写入（仅支持符合 schema/magic 的不完整记录）在前缀全部语义验证成功后截断；完整错误记录、错误输入、错误 build 或任何语义分歧拒绝恢复，不改 journal。完整有效记录即使上次未发送成功 ACK，也会恢复并同步，避免重复发出已处理预约。
- 任何不可确定的写入、执行后未落盘或 panic 都停止原 live writer；用新 authority 恢复确定前缀，不能继续利用 speculative world。Known native failure 记 Fault 并撤销剩余预约。恢复后的 terminal session 只读管理，需要新 session 才能开始另一局。

本版不是通用快照/增量压缩：恢复成本 O(历史帧及管理操作)，没有滚动 checkpoint、跨版本恢复、独立多世界 checkpoint 或历史回收，需要相同 build 与原始输入。文件锁/同步针对遵守约定的本地文件系统；不保证所有文件系统的断电语义。链式 SHA-256 检测损坏和乱序，非签名认证；整个有效后缀被删除不能由本文件单独识别。只接受可信本地文件，不提供恶意客户端反序列化边界。

## 12M.3 管理和命令

真实 active human seats 拥有各自从 1 起的连续 client sequence，预约帧 C+2（C 为 committed frontier）。相同 seat/sequence/payload 在保留期内返回相同 ticket 的当前状态；不同 payload、已淘汰 sequence、跳号、AI/非席位、无效 interned ID 或越界 backlog 被拒绝。每帧最多 128 pending，最多 4096 pending，另保留最近 4096 个完成/撤销 receipts；watermark 保留，不重新开放淘汰序号。Reserve 只在 Running，Cancel 在 Running/Paused。满足原生 action ingress 的 payload 从既有 native receiver 授权和执行，而非直接修改世界；`FrameCommitted` 只代表预约所在帧成功提交，**不等价于命令被原生接纳、实际成功或命中**。Native admissions 另有实际全帧证据。

通过 CLI 参数和 `--stdin-control`（有界 128 消息、每行最多 4096 bytes、帧边界每轮最多 128 条）管理。信任本地操作员，不声称为远程认证、多玩家协议或 Fog 权限隔离。异步读取者不写 Simulation；主线程串行处理，不等待客户端 ACK。运行中 EOF 不停止模拟，暂停中 EOF 保持 durable pause 并退出。输出 status、seat、actor、type 与 receipt 是内部诊断；不会读取 native poisoned world。

示例（需要 Original retail 数据、足够 spawn slots 和 Retail build）：

```sh
python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-native-server
server=$(python -m tools.cargo_run --resolve vera20k-native-server --profile fast)
"$server" --ra2-dir /path/to/retail --map /path/to/map --session-id 71 \
    --journal ./match-71.journal --workers 6 --frames 30
"$server" --ra2-dir /path/to/retail --map /path/to/map --session-id 71 \
    --journal ./match-71.journal --resume --frames 20
"$server" --ra2-dir /path/to/retail --map /path/to/map --session-id 71 \
    --journal ./match-71.journal --resume --inspect
"$server" --ra2-dir /path/to/retail --map /path/to/map --session-id 71 \
    --journal ./match-71.journal --resume --continuous --paced --stdin-control
```

实际 seats/actors 用 `--inspect` 或 `actors` 查；type 名字通过 `--type NAME` 或 `type NAME` 查。提供一致 seed/computers/stock-mode/cols/rows/halo/tick-ms/numeric-demand/ordinary；worker 数、运行长度和 pacing 可以调整，但不同 worker 数的确定性尚待实机验收。在线行格式为 `order OWNER:SEQ:move:ACTOR:X:Y`、attack/force/ally/launch/queue/sell/deploy、`cancel OWNER:SEQ`、`receipt OWNER:SEQ`、`status`、`pause`、`resume`、`quit`（保存 Pause）或 `shutdown`（永久停止）。普通退出不依赖自动 snapshot；异常终止后以日志恢复。

## 12M.4 新增回归与实际验证

新增 Rust 测试覆盖真实 12L 两区 native owner 在重启前后与 uninterrupted 控制组一致；预约、取消、跨 seat sequence、AI/invalid type；journal 独占、尾部部分写、完整写但 ACK 丢失、hash 损坏；正确 checksum 的错误 native proof、build mismatch；暂停恢复、终止及 receipt 淘汰不复用；native 无提交 match-end；CLI bounds 和管理语法。测试并未被当前环境运行。

- Python federation regression：206 通过。
- 12D inventory：44 owners / 853 members / 436 unclassified / 10 lifecycle hooks / 853 transfer-unverified；未添加 Simulation 或 GameSnapshot 持久字段。
- Rust runner 在 ZIP 恢复工作区缺少真实 Git checkout 的前置检查失败；当前环境无 rustc/cargo。待真实仓库执行：
  - `python -m tools.cargo_run -- test -p vera20k-authority --lib native_server`
  - `python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-native-server`
- 增量与累计补丁按 LF 规范化的独立合成 baseline 检查及双向应用，未推送真实仓库。

12N 继续原版规则覆盖与确定性、压力验收；12O 统一真实资产/原版 build/长跑集成与编译运行修复。12M 未完成真实性能或断电实机验证，不能将源代码检查当作通过该门槛。
