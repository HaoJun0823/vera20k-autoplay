# 12O.1 — Gate A 编译阻塞修复

## 基线和范围

来自真实 Windows 工作树的 12O 报告、`12o-defects.md` 与 `12o-evidence.zip` 确认：12G3→12N 累计补丁已完整应用，HEAD `e06b56f8fd34c2f3a2ed8c1a37bb65fa8ecbba35`，累计补丁 SHA-256 `121a975a08444b0060f92f36d6725bccb5960eb78b3c386b31b9c4cced60e348`。生产 build 和 region-authority check 卡在 runtime lib 的 16 个错误，authority lib 测试编译卡在 10 个错误（dev feature 掩盖 6 个）。Gate B–E 尚未执行。本补丁只修复报告已定位的编译根因和直接回归；不新增 gameplay 功能，不关闭校验、不启用生产 test-support、不降低验收条件。

## 修复对应表

| 报告错误 | 数量 | 源级修复 |
| --- | ---: | --- |
| E0425 / E0433：FrameEffects、native_region_phase、native_region_combat | 4 | 这些调用位于 object_turn 子模块（rustc 显示 live_object_pass），`super` 不是 world；用 `crate::sim::world::...` 指向已有公开 re-export / feature-gated 模块，保留原 cfg；同时修正测试中的同类路径。 |
| E0116 / E0599：NativeCombatPlans::validated_counts | 4 | NativeCombatPlans 是 sim-base 的 RegionComputeReceipt 类型别名，runtime 无权 inherent impl；本地只读自由函数接收真实 receipt，所有 production/test 调用改用该函数。原非零批次、region 范围、checked_add、候选覆盖校验完全保留。 |
| E0599：SharedCellDummy::state_words | 4 | map crate 既有 region-authority feature 启用原有 8-word getter；不复制 Dummy、不改写其字段或 stamp。 |
| E0599：SmudgeObject::native_unique_id | 1 | sim-world crate 既有 region-authority feature 开放原始 ID 只读 getter；其他测试 API 不开放。 |
| E0599：OverlayGrid::mutation_epoch | 1 | 类型属于 sim-bridge；新增独立 region-authority feature，经 sim-world feature 传入，覆盖真实 epoch 字段、两个构造入口、getter、原 mutator bump 与 sync_into 全部条件编译点；仍 serde(skip)，不使用常量替代。 |
| E0599：ZoneGrid::zone_at | 2 | ZoneGrid 不是 ZoneMap；先取实际 `map_for(MovementZone::Normal)` 行，分别读取 Ground / Bridge。无 ZoneGrid 时保持 None；有 grid 但缺 Normal 行时报错，不吞掉缺失。13 个 native nonbridge rows 完全不变。 |

总计 16 条原始 production 诊断均有明确对应修复。该计数不等于已完成 Rust 编译验证，编译继续深入后可能出现后续诊断。

## 新增直接回归

- `native_region_combat_receipt_counts_reject_bad_external_receipts`：合法合计、global owner、非法 owner、零决策批次、覆盖缺失、溢出。
- `region_authority_overlay_epoch_tracks_mutators_and_sync`：真实 place/data/clear 各推进 epoch，sync_into 保持真实 epoch 和 cell。
- `native_map_reduced_zones_use_normal_row_and_preserve_missing_grid`：缺 grid 保持 None，实际 Normal 地面/桥面行和 map capture 逐 Cell 对比。

保留原有 Rust 测试及 gate；新增和既有 Rust 测试均需本地实际执行。修正文档中的 cargo runner 测试命令为显式 `--lib`。

## 验证结果（当前源码环境）

- Python federation：`python -m unittest discover -s tools -p "test_federation*.py"`，222 项，OK。
- 12D inventory：44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified，未修改基线。
- 静态 Cargo manifest feature closure：core → sim → snapshot → runtime → world → map、bridge；同时 runtime → radiation；生产 region-authority 不启用 test-support。
- Rust check 已尝试，当前源码仅是 ZIP 派生工作树，无真实 Git metadata，cargo_run preflight exit 128；环境没有可用 rustc/cargo。**Rust 编译/测试仍是 NOT VERIFIED**，不能宣称 Gate A PASS。
- 12O 的 Gate B–E 保持 BLOCKED，直到本地 Gate A 通过；不提前执行 120 席压力矩阵。

## 本地 Agent：下一次只复验 Gate A（12O.1）

在已经应用 12N 的干净真实工作树上使用增量 `vera20k-federation-12o1.patch`，或在原始 12G3 基线上使用累计 `vera20k-federation-12g3-to-12o1.patch`，**两者二选一**。先记录 HEAD/status、补丁 SHA-256，使用 `git apply --check` 后再 `git apply`，不采用 --3way、--reject、reset 或强制覆盖。按项目 runner 与共享 build lock 执行：

```sh
python -m unittest discover -s tools -p "test_federation*.py"
python tools/federation_12d_inventory.py --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.cargo_run --trim-cache --dry-run --if-low-space

# 先检查真正不带 dev test-support 的基础和区域生产路径
python -m tools.cargo_run -- check -p vera20k-sim-runtime
python -m tools.cargo_run -- check -p vera20k-sim-runtime --features region-authority
python -m tools.cargo_run -- check -p vera20k-core --features region-authority

# 直接修复回归；确认实际命中测试，不能把 0 tests 当 PASS
python -m tools.cargo_run -- test -p vera20k-sim-bridge --lib --features region-authority region_authority_overlay_epoch_tracks_mutators_and_sync
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_map
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_region_combat

# authority 集成，按原 12O Gate A 清单补齐其它已有 Rust 专项
python -m tools.cargo_run -- test -p vera20k-authority --lib native_acceptance
python -m tools.cargo_run -- test -p vera20k-authority --lib native_server
python -m tools.cargo_run -- test -p vera20k-authority --lib native_lifecycle
python -m tools.cargo_run -- test -p vera20k-authority --lib native_cohort
python -m tools.cargo_run -- test -p vera20k-authority --lib native_region
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_region_effects
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority canonical_animation_plans
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority native_superweapon_audit
python -m tools.cargo_run -- test -p vera20k-sim-radiation --lib --features region-authority regional_radiation_decay

# 生产 binary 是 Gate A 的必要条件，不能以 test build 替代
python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-native-server
python -m tools.cargo_run --resolve vera20k-native-server --profile fast
```

按编译反馈继续定位最早的新错误；若需修改，限制在 12O.1 编译、API/feature 和直接测试修复，不混入其他子目标。保存完整 stdout/stderr、exit code、Rust/工具链版本、测试数量、diff 与实际 binary 路径；报告旧 16 个错误是否消失、新错误（若有）、每个命令结果和剩余 blocker。若 Gate A 失败，停止在 12O.1；如果通过，返回 Gate A PASS 证据，下一轮按既定 12O 计划进入 Gate B smoke，之后再决定 C/D/E。禁止标记未运行的测试为 PASS。
