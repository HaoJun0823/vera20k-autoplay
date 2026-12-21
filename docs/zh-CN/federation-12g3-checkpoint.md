# 12G.3 — Native exclusive execution cohorts

基线：12G.1/2 `57a849b`。本轮为原生地面移动的窄场景 correctness 原型，不是完整 regional match，也不是新的性能证据。

## 变更

- `native_cohort.rs`：协调器根据预先声明的动态访问范围合并可能争用的区块，按最小 lane 确定 cohort leader；传递性冲突合并，其他独立组可以分别执行。未知范围保守地合为全图。地面 fixture 可根据真实 Foot 位置、保留占位、NavCom 和新 Move 目标预估范围。此估计不是所有原版寻路、AI、武器和 manager 的严格访问上界。
- 地图 canonical Cell ownership 不变。执行前，组内原生 actor 必须已经共同驻留于 leader；不复制远端活动实体或构造假的 blocker。当前由 fixture 调用已有窄范围 native relocation helper 实现，尚无自动合组搬迁、拆组和重新均衡的 runtime。
- `NativeNavigationInput` 验证实际静态 terrain、PathGrid、zone history/revision；另外检查原生 Cell 各平面及 raw/list、实体 numeric identity 与 worker session/frontier。每张 ticket 绑定本协调器和当次 turn，并检查实际 worker 状态。
- Worker 通过原生 audited app frame 返回实际 Cell 写值、访问日志、Foot census 与 Dummy。缓存命中的入格查询也记录访问，实际取到的 mover/blocker 对进入有界日志。即使同组，不凭位置推导占位 bits。
- 同一 frontier 的所有 worker receipt 完整预检后，统一提交 canonical Cell 与 halo 版本。leader 只能使用已授权的组范围；部分组的未知动态读、越界读写、不完整日志、Dummy 状态变化、未经记录的 Cell 变化或错误 turn receipt 均拒绝。失败已执行的 frame 不能重放；协调器 poison 后禁止继续。尚未实现整世界 rollback/recovery。
- 仅整图单活跃组可保守执行无法分区的动态读。其余组必须证明访问隔离。全图扫描、诊断哈希、日志锁均为 correctness oracle 而非正式性能路径。普通 legacy game 启动与玩法不变，未将此 coordinator 接入现有 playable match。

## 测试代码

- 确定性合组及独立 cohort 保留；真实 Foot 局部路线和跨区路线的计划区别。
- 两个真实 Simulation、持久 OS worker；对向 Move 进入同一交界目标，要求实际 native blocker 读取、移动及占位变化。将 seam 争用 actor 提前 co-locate，并对比同分区 serial/parallel 的 Foot 与占位历史及单世界 native control。此争用 case 中 follower 空闲；不能当作两个活跃交战区域的并行性能证据。
- 拒绝未正确物理驻留的 ticket；晚到错误 tick、非法 follower 写与错误 turn token 的 fault injection；验证未部分发布、frontier 不前进及 sticky poison。
- 新增 Rust 测试未执行：当前环境没有 cargo/rustc。206 项已有 Python federation 测试通过；12D inventory check 通过（44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified）。没有新的实测性能数字。

12O 合批验证可包含：

```sh
python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort
python -m tools.cargo_run -- test -p vera20k-sim-world --features region-authority native_occupancy_audit_tests
python -m tools.cargo_run -- test -p vera20k-sim-runtime --features region-authority native_worker_tests
```

## 仍开放的 gate

实际多个活跃 cohort 通过新协调器独立推进的 correctness；完整动态地图 plane 及 native 访问上界；任意原版 Foot 及 manager 引用迁移、原生顺序、跨组 path/zone/halo 一致性；自动驻留调整及拆组；House/AI/combat/global lifecycle 的统一权威；故障恢复。跨区密集交互可能让大的连通组退化到串行，必须在后续真实负载下测量合组大小、持续时间、worker busy/idle、barrier 和搬迁代价，不能提前承诺倍率。12H/12I 继续 native 引用与全局 lifecycle，最终 12O 以同地图、规则、对象、帧数的 monolithic / same-partition serial / parallel，Hard 120 AI、8T/16T、至少 18k ticks 的证据验收。
