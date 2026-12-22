# 12I.2 — 12H.5 → 独占 native lifecycle custody barrier

基线：上轮 12I 增量（实际单世界 native lifecycle authority），原始 12G.3 ZIP。无真实上游 Git 工作树或 Rust 工具链，未提交/推送上游。此阶段是原型的明确接管 API，不是默认 sim-server/netcode 的上线开关。

## 实现

1. `NativeMovementCustody` 交给 `NativeLifecycleBridge` 保存真实 `NativeCohortCoordinator`、所有现存 `Simulation`、`RuleSet` 和原 `NumericAuthority`，movement 状态沿用既有 12H.5 plan/relocate/admit/advance_worker/commit。无需复制世界或从 save 创建一个新世界。接管前所有 lane 必须位于同一已提交 frontier；in-flight、poisoned、不同 session、缺失 lane、稳定 identity 无源 cursor 证明、重复 actor/numeric identity 均拒绝。
2. `federation_handoff_shared_state` 比较实际 state-hash owner（仅排除由独立迁移/allocator 证明负责的组）、精确序列化 House/session/production、三个 RNG 逻辑状态及 Dummy。object_lifecycle 中去除 lane cursor 后保留 next_air_tracker_order/load_objects；拒绝未处理 command、Factory、非 EntityStore registry、未闭合的关系、非 ground plane、未提交 path/scan batch、pending delete/temporal refresh 和未消费 frame outputs。共享非 actor 数值 ID census 在各 lane 必须相等。这个 **bounded equality gate** 是保守入场条件，不是把局部 House/AI/fog 合并的算法，也不是 436 个未分类状态 owner 的全面迁移证书。
3. 用真实 12H.5 reference-closed multi-source relocation 把所有 Foot、Cold/Hot rows、manager slots、Logic/Display 与 ordered Cell list/raw occupation 汇聚进 canonical leader 0，仍保留所有 Cell 的原 region owner。迁移零帧：不推进 frontier/revision。再次核实全部 actor/registry/native numeric census、每个源 lane 的 ordinal 与 grant receipt、共享状态及全量 map/halos；非 leader 实际 world 必须无 actor/动态 Cell，保留原 lane 和时钟。Leader Dummy 用新私有 binding 接管原值；重新执行完整 map verification。原 canonical NativeMapPartition 移交，而非 bootstrap 新分区。迁移前拒绝保持旧 mode；lower 层 terminal failure、迁移后验证失败、commit 中 unwind 都阻止再次执行。
4. 原 NumericAuthority 继续使用既有 session/lanes/high-water/allocated grants；新增闭合已消费 grant prefix 证明，废弃未消费的 suffix 永远不作为 live ID 证据。交接时仅确认实际收到的 committed-frontier receipt；连续已授予帧允许确认实际消费，不连续闲置 frontier 只能在 receipt 完全无变化时对齐。独占帧只给 lane 0 分配，所有 parked grant receipts 参与同一账本验证但不更新游标或时钟、不获新 grant。已有 foreign-origin stable ID 由交接源 lane cursor 证明；可继续存活/退休，禁止在 exclusive 中从 parked lane 新出生或复现旧 ID。沿用 12I Delta/Factory/footprint/native turn/map atomic publication。
5. 仅支持 **零独占帧的反向切换**：检查 leader、parked、Cell/halo，无损返回原实际 workers 与 canonical map；新 plan/ticket identity 作废旧计划，但保留 session、actor pairing、Dummy/navigation 证书。随后可用原 12H.5 重新规划和拆分。若 exclusive 已执行任意一帧（包括空命令），直接拒绝恢复，仍允许健康 exclusive 继续执行。不伪造 follower clock，不复制 House/RNG/trigger 状态，不回放已执行帧。

## 验证与证据

新增 7 项 Rust 专项测试（6 项 lifecycle、1 项 allocator，未编译运行）：真实双 lane split→merge、停驻与独占推进；零帧 reverse 后旧计划无效及真实双 Worker Move frame；House 分歧无迁移拒绝；接管后以已有 native lifecycle ingress 实际创建 Structure，证明原 creation lane/grant；真实非零 frontier 空驻区交接；foreign stable ID 继承/非法新生；closed spent prefix / burned suffix / nonzero 数值账本对齐。所有 fixture 用已有原生入口及合成 rules/geometry，无游戏资产；没有用复制 native state 代替执行。启动 receiver 的共享测试输入只在首次 barrier 之前建立。

- `python -m unittest discover -s tools -p 'test_federation*.py'`：206 passed。
- `python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json`：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified（无清单回归，但不推导 owner 已验收）。
- `python -m tools.cargo_run -- test -p vera20k-authority --lib native_lifecycle`：在 Git worktree discovery 阶段失败；无 Cargo/rustc。Rust 编译、实际 runtime、真实持续运行多 lane 非零 frontier 成功切换均尚未得到执行证据。
- 增量与累计补丁在标准化 LF 的实际上一版/原始 ZIP 合成 Git 基线执行前向/反向 apply 检查、diff --check 与文件内容对比；该合成基线不等于真实 upstream commit。

## 后续 gate

12I.2 的实际入口已经写入，非零 frontier 允许在共有状态完全相符且其他守恒证明成立时接管，但一般独立运行过的 workers 可能有 House/fog/RNG 等分歧，并因此拒绝。返回 movement after exclusive advance 依赖 12J 全局单写者/状态分发与确认；同时需要针对建筑/非 Foot/Factory/non-Entity registry、navigation/terrain 更新的可拆分证书，不能只同步时钟。未接入生产服务器 scheduler、无 crash recovery/worker IPC/性能测试，本轮不声称升级默认或可进行 120-seat gameplay；保持 12O 的集中 Rust 与 8T/16T 测试计划。
