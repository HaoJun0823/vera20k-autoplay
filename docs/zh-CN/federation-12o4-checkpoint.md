# Federation 12O.4 — 验收链补强、跨区负载与 Gate B–E 补齐

## 基线与实机结论

本轮基线是真实 HEAD `42fa54ba4d`（含 12O.3 的 `runtime.rs` 两处漏改调用点修正）。12O.3 实机 Gate A **PASS**：crates 68 passed/1 ignored、cohort 9/9、lifecycle 24/24、region 5/5、server 7/7；生产 fast binary SHA-256 `b7a710fe80ee70ab653680d384050f6758f8180d21c54d2546ca5e17955a4552`。旧 11 项失败已全部解决。两条 E0061 是上轮交付漏改，已由本地 Agent 修正，现累计补丁将精确纳入；不要再重复应用。

实机 B/C/E 两份矩阵原始 trace、catalog、COMPLETE 与 schedule 使用 12O.4 新 verifier 重新离线核验，每份 10 个比较全部 equivalent，600/600，Limit，seq2 预约及 commit、seq1/seq3 cancel 和 pending census 正确；但实际 restart frontier=300，seq2 已提交，未覆盖跨重启 pending（见下）。不是重新运行 Rust。原错误 schedule 在 frontier 301 取消已于 300 提交的 seq2，12O.4 在启动任何进程之前就会拒绝。

| 项目 | 已有证据 | 尚缺 |
|---|---|---|
| A | 实机 PASS | 本轮没有新增 Rust 变更（实际 HEAD 已含 runtime 两行修复） |
| B | Battle/FFA 30 + 600 帧启动、恢复及 activity | 真正无 map rule overrides 的 natural match 对照 |
| C | Battle 600 两矩阵及 restart 管理逐帧等价 | FFA regional/parallel/restart、跨区战斗及 12H–12L 家族 |
| D | NOT RUN（此前禁止压力测试） | 120 席实际 roster 开局、短矩阵、8T/16T 18k、36k、真实 balanced seam |
| E | 4 席的 matched durable advance 统计 | 多场景重复、profile 热点、120 席性能；未定义/改变性能门槛 |

具体两份 parallel-audit 均为：movement candidates 149495、admission logic entries 186043、AI strategy 18、production changed frames 209、wallet changes 253、factory occupied frames 547、Foot crossings **累计 34**（实机报告峰值 2/帧）、second-region Foot 峰值 **141**、impact 1190、receiver calls **1225**、cross flight/impact/receiver 均 0，实际跨区 attacker/target pair 空。即有活动、有足够第二大区域 Foot 的短时峰值，但没有交界战斗调用和两端独立参与 ID。不能声称 --require-cross / --require-balanced 通过，不能仅扩大区内单位数量或改变审计计数。已观察到 deployed 6、disguised 2、active teams 63（状态峰值）；miner、passenger、garrison、mind_control、parasite、fully_cloaked、enslaved、spawn_manager、tethered、bomb 尚未观察；superweapon 0/12、radiation sites 0。其它 observed/registered：object 32/561、weapon 23/204、warhead 18/118、projectile 6/39。注册与状态见证不是完整玩法语义。

另一个关键发现：本地实际 `tests/maps/battle.map` 是仓库的 Scale Battle 脚本压力场景，有 [General] AINearestEnemy=yes、部分类型 Immune=yes/LegalTarget=no、[TaskForces]/[TeamTypes]/[Triggers]。这是合法原生 loader + Original AI + **地图自带覆盖规则**的验证，不是纯 stock natural baseline。保留该证据并正确标记，不能删除地图规则或谎称 vanilla。仓库 `tests/maps/match.map` 有 4 个独立出生点且没有上述 override/trigger sections，可做 natural Battle/FFA 控制。

## 本轮源码改动（仅 Python 验收链，不修改 engine）

1. `tools/federation_12n.py` 新增独立 ScheduleLedger：真实 C+2、逐 owner 序列、不允许取消已提交/过期预约、幂等 retry 状态、取消/提交/终止、4096 finished receipt 保留和 pending 数量；每个 commit 必须提供**所有且仅有**到期未取消 reservation 的 FrameCommitted receipts，跨 restart 不清空 ledger。终止帧核对实际尝试的 order_keys 且不伪造 commit。payload/actor 合法性、原生 order admission/玩法及 journal 仍由真实 server 验证。本轮发现旧 comparator 核对已出现的 commit receipts 与 native order_keys，却没有反向要求全部到期预约都兑现：两 sides 同时漏掉 due receipt/order_keys 可被相等掩盖。现新增对抗用例拒绝这种情况。Ledger 不把 FrameCommitted 说成 gameplay 成功。
2. matrix 的 --plan 和执行模式都在启动前静态校验计划。原错 schedule 在 frontier 301 立即拒绝，不必等第一个 case 跑到 300 帧之后。真实 seat/payload/actor 仍须实际探针、native 校验。
3. roster 校验外加非 passive 非 bot Original Hard AI，准确的 Computer1..N 非人类活动席集合，tick-zero pending=0，禁止伪造 120 席。
4. 新增 `audit --run DIR [DIR...]`：独立验证已有完整证据的序列、预约、结束和活动，输出统计并标注 equivalence_checked=false；不作为 parity PASS。加 --require-cross/--require-balanced/--require-state/--require-activity/--require-rule 时必须实际满足，否则非零退出。
5. 新增 matrix `--require-restart-pending`：静态预检要求 split 已提交边界仍保留预约（不计入 split 时刻尚未 dispatch 的操作），真实比较报告逐段 start/finish tick 和 pending，并要求两侧 pending 与计划一致且大于零。旧 schedule 的 split=300 preflight pending=0，正确 split=299 pending=1。新增 matrix `--coverage-first`：先执行真实 parallel-audit，按完全相同的门槛独立验证；不满足便保留 report.complete=false 和 parallel_preflight 实测数据，停止其余耗时进程。满足才继续其余普通/serial/restart/timing 全部对照，仍需原来的全部等价检查。report 记录 required_coverage、schedule_plan、coverage_first。
6. Python 聚焦 22 tests PASS（原 16 + 6）、全套 228 tests PASS、12D inventory 44/853/436/10/853 未变。两份实机原始矩阵各 10 比较重新核验通过；原错 schedule 和 cross gate 如预期由新工具拒绝。未运行新的 Rust 仿真。

## 本地 Agent 执行（12O.4）

先检查实际 HEAD/status 和证据保留；在干净 `42fa54ba4d` 上仅应用 `vera20k-federation-12o4.patch`。若正从原始 12G3 恢复，才使用累计 `vera20k-federation-12g3-to-12o4.patch`，二选一。记录 SHA256，git apply --check 后应用，不用 --3way/--reject/强制覆盖。增量只有 Python 工具、回归和 checkpoint；不重复 runtime.rs 修复。运行：

```sh
python -m unittest tools.test_federation_12n
python -m unittest discover -s tools -p "test_federation*.py"
python tools/federation_12d_inventory.py --check tools/fixtures/federation-12d-state-inventory.json
```

若 Rust 源或构建输入未改并验证 binary SHA 匹配，可以复用已通过 Gate A 的实机 binary，记录证明；不必为纯 Python 改动重新编译。若不能证明 binary 对应当前 engine 源，按 AGENTS 用 cargo_run 重建并复验。需要复验 12O.3 精确测试的正确命令是：

```sh
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features test-focus,tests-sim-c-g sim::crates::tests::crate_mark_real_cell_without_overlay_plane_does_not_stamp_dummy -- --exact --nocapture
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority sim::world::native_residency::native_worker_tests::native_planning_token_order_survives_split_merge_and_rejects_unproven_custody -- --exact
```

以下 SERVER/RETAIL/MAP/OUT/CPUS 为占位，换成真实路径/CPU mask（原本 24..31 mask 已验证 8T；16T 需实际可用 mask）。每个 journal/out 都是新路径。不要重复使用失败 directory、修改老证据或改变玩家数/gates。先 --plan 后执行，超预算停止。

### B/C.1 纠正命令和 natural 负载

- Resume/inspect 必须复制首次启动的全部 startup identity，尤其普通模式的 --ordinary、session、seed、mode、geometry、halo、tick_ms、numeric_demand、map/rules。worker 数允许按已验证的 restart 逻辑调整。先用 --frames 0 创建独立 probe journal **不带 --acceptance-dir**，随后 --resume --inspect（如果创建时 ordinary，仍加 --ordinary）。不能把 probe 作为测试 PASS；真实 acceptance 必须有限非零 frame。
- 使用 `tests/maps/match.map` 进行 4 席 natural Battle/FFA（30 帧 smoke/inspect，再 600 帧）。两种模式各进行相同 seed 24301 / 2×1 / halo 2 / 66ms / numeric 4096 的矩阵。将原 600 帧 scripted Battle 保留为独立场景，不将 map hash 不同的两场直接比较等价。
- 示例 FFA；Battle 另用 --mode 1 与单独 session/out。若实际 native MatchEnded 提前发生，可独立对照 --allow-early-end 作为终止正确性证据，不当作 600 帧或长稳 PASS。

```sh
python -m tools.federation_12n matrix --server SERVER --ra2-dir RETAIL --map tests/maps/match.map --out OUT/natural-ffa --cpus CPUS --workers 3 --computers 3 --mode 2 --session 81 --seed 24301 --cols 2 --rows 1 --halo 2 --tick-ms 66 --numeric-demand 4096 --frames 600 --split 300 --coverage-first --plan
```

如有需要，在同一 map/mode/seed 下选真实探针 owner/actor，管理计划在 frontier 0 order seq1，1 cancel seq1；298 order seq2（due 300，与 split=300 前的 pending 边界相关，**若要确保跨段 pending，请将 split=299**）；302 order seq3、303 cancel seq3。不要 301 cancel seq2。特别注意原实机报告的 split=300：seq2 于 frame300 已提交，不能称为“跨重启 pending”；独立 trace 可以看到 tick299 pending 但段 A finish tick300 pending=0。本轮新增精确要求 `--split 299 --schedule SCHEDULE --require-restart-pending` 再跑该项，并验证 restart-audit-a finish / restart-audit-b start pending=1、frame300 唯一 commit receipt 后 pending=0。实际 ID 必须来自相同启动输入的 probe，不复用其他 map 的 ID。

### C.2 交界和 12H–12L 场景

原 600 帧实际接收调用 1225 但 cross=0，且 141 Foot 峰值不能证明交界负载。原生 `native_lifecycle` Gate A 已有跨切面 projectile/receiver 单元测试，保留，不当作实机 100v100。现先试有原生脚本的现有 `tests/maps/battle.map`，FFA 模式 2×2 区域，增加到 1800 帧（不是保证能通过的方案；需实际观察），在未达到门槛时仅执行 parallel audit，定位场景而不是假定 engine 故障：

```sh
python -m tools.federation_12n matrix --server SERVER --ra2-dir RETAIL --map tests/maps/battle.map --out OUT/seam-ffa --cpus CPUS --workers 3 --computers 3 --mode 2 --session 82 --seed 24301 --cols 2 --rows 2 --halo 2 --frames 1800 --split 900 --coverage-first --audit-only --require-cross 1 --require-balanced 100 --require-activity impacts --require-activity receivers --plan
```

若先行 audit 未达标，保留完整 trace 与 report，记录几何、各 region Foot、实际同区 receiver 和跨区 routes/participants。注意 source owner 的定义：nested impact 下 receiver cross 以 impact center owner 作 source；participants 以实际 attacker/target canonical owner 为准，不能将跨区 Foot 或远程命令等价为 receiver。可按实际前线位置选 1×2 或 2×1/2×2 切面、真实有敌对目标的原生测试场图/合法计划，保证同一矩阵各 case 几何一致；必要时用仓库既有 scale_battle 程序生成专用场景（明确有规则覆盖），保留场景参数，**不降低 --require-balanced 100**。若仍未覆盖，返回具体缺失与场景/触发条件；不能把缺乏活动误报为运行时 bug。若已有真实 cross receiver 但不一致，最早 frame、native owner、actual route/receiver 证据才用于源码定位。

用各现有合法专项 fixture（采矿/工厂、运输/关联、超武/Trigger、雾/辐射），分别以实际 observed state/rule 名称制定 --require-state / --require-activity / --require-rule，使用 --coverage-first。先验证是否兼容 native stock bootstrap；Phobos/其他扩展测试图不能直接冒充原版规则。12H–12L 的详细门槛见 12N checkpoint。一个场景不必承担全部家族，汇总每个实际 witness、未覆盖列表、unsupported 原因与对照结果。

### D 120 席准备：先合法地图，不直接上 18k/36k

仓库已有确定性程序化自然地图生成器，避免等待不明确的 120 席资产：
```sh
python -m tools.scale_map OUT/natural-120.map --size 450 --starts 120
```
本环境已实际生成并解析验证：Size=0,0,450,450、MaxPlayers=120、120 unique starts、无 General/Triggers/TeamTypes/TaskForces 覆盖；源生成文件 SHA-256（本环境 LF）4d627b2ae2da5008ffdc76853abd7d9958d725949a104b790c6f15a56d9d364a，6,958,895 bytes。不同系统换行可能改变 byte hash，记录本机实际值。450 是本轮选择（pitch 57.85 >= MIN_PITCH 52，400 的 51.43 不足）；使用 extended 1024 Cell array。未在 Rust loader 实测，不能预判必然成功。

先确认资源、CPU mask、空间和时间预算，不默认发起任何长时 120 席压力测试（此前用户要求不压测）。可先向用户展示计划、收集 120 席合法开局授权；若允许短验收，先 --frames 0 不带 acceptance-dir 的独立 probe + 同 config inspect，确认 exact 1 human + 119 nonpassive Original Hard；再 30–60 frame standalone smoke 和 300–1000-frame correctness-only matrix。实际启动拒绝必须保留第一处 native loader/waypoint/house/extended-map 条件，不减少 seats。任何失败停止后续长跑。
在用户批准长跑预算且短矩阵完整通过后，才按原 12O 8T/16T 18k（同 map/mode/seed/geometry）、成对 compare、36k 长稳及独立 balanced seam；完整 matrix 7 个 case、8 个进程段约为 7×目标帧数，先根据实际 120 席短跑估算时间和 journal/trace 空间。候选 18k/36k 命令可 --plan 安全生成不启动。不得将 4 席运行时外推至 120，也不得使既有 user 限制失效。

### E 公平性能复核

原短矩阵 parallel 平均相对 ordinary 1.047×/1.114×，相对 serial 1.101×/1.066×。这是真实 4 席同 authority 含 journal sync 的 durable-advance，只说明该规模，不能据此直接选优化点。需同输入、build、affinity、磁盘重复至少 3 次完整 timing/parity；保留所有样本和执行顺序，统计 p50/p95/p99/max/mean 和 wall-time，注明是否换成 --coverage-first 的新 case 顺序。用本机可用采样 profiler/系统 CPU-IO trace（若无工具记录 unavailable），独立 profiling session，不把 profiling 耗时计入 matched timing：采集 NativeServer.advance、native execute/region phase/ordered commit、global/map/hash/census、journal append/sync、CPU utilization/worker wait 的实际栈与占比。只有可归因热点后才做 12O.5 性能补丁。禁止减少 AI、关闭 journal/hash/校验、修改玩法或把未匹配 timing 当成成绩。

### 回传

返回新 HEAD、实际 commands/exit、每个 Gate 和每项 coverage 门槛的真实 PASS/FAIL/BLOCKED/NOT RUN；C split=299 的前后边界证据；map 实际 hash / roster；首次失败现场；profile（如有）与性能统计；独立 evidence archive，保留实际原先失败，不打包零售资源。用户未批准长压则 D 明确 NOT RUN。12O 不宣称完成，12P 不冻结，直至约定范围真实过关。
