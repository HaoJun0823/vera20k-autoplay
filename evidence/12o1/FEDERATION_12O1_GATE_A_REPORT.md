# Federation 12O.1 — Gate A 编译修复复验报告

日期：2026-12-22 (GMT+8)
工作树：`E:/Projects/vera20k-federation-12g3`
基线 HEAD：`e06b56f8fd34c2f3a2ed8c1a37bb65fa8ecbba35`（已应用 12G3→12N 累计补丁）
12O.1 补丁：`G:/Downloads/vera20k-federation-12o1.patch`，SHA-256 `e9d9f20679934c8f2b28bf9b332f159e26b36abd649abeb3b3bcfdfeb1fc7f79`
应用后 HEAD：`af24d5adc0`（14 文件，+184/-45）
checkpoint：`G:/Downloads/federation-12o1-checkpoint.md`

## 总体结论

**12O.1 编译阻塞已彻底解决。** 上一轮报告的 16 个生产编译错误全部消失，三条不启用 dev test-support 的生产 check 路径全部 0 错误，`vera20k-native-server` 生产 binary 构建成功。新增 3 项直接回归全部命中并通过。

**Gate A 未完全 PASS**：既有原生专项测试中有 13 个失败实例（11 个唯一测试），全部位于 12O.1 补丁未触及的文件，是 12D–12N 遗留的运行时逻辑缺陷（12J 协调等）。按用户要求第 6 条，**未进入 120 席压力测试**。

## 一、补丁应用核验

- `git apply --check`：exit 0，干净；未使用 `--3way`、`--reject`、`reset` 或强制覆盖。
- 抽样 pre-image blob 与基线逐一一致（`actor_pass.rs f0fc105`、`native_map.rs ab5679d`、`overlay_grid.rs 181c2dd`、`native_cell.rs 182416b`）。
- 仅提交补丁涉及的 14 个文件，未纳入上一轮 evidence 未跟踪文件；未碰其他 worktree、未推送、未改 main。

## 二、Gate A 逐项结果

### 2.1 Python 与预检（全部 PASS）

| 命令 | 退出码 | 结果 |
| --- | ---: | --- |
| `python -m unittest discover -s tools -p "test_federation*.py"` | 0 | 222 tests，OK（skipped=1） |
| `python tools/federation_12d_inventory.py --check ...` | 0 | 44 owners / 853 members / 436 unclassified / 10 hooks / 853 unverified |
| `python -m tools.cargo_run --trim-cache --dry-run --if-low-space` | 0 | `reserve_met`，80.65 GB 空闲 |

### 2.2 生产编译路径（不带 dev test-support，全部 PASS，0 错误）

| 命令 | 退出码 | 错误数 |
| --- | ---: | ---: |
| `check -p vera20k-sim-runtime` | 0 | 0 |
| `check -p vera20k-sim-runtime --features region-authority` | 0 | 0 |
| `check -p vera20k-core --features region-authority` | 0 | 0 |

**旧 16 个编译错误确认全部消失**：E0425/E0433（FrameEffects、native_region_phase、native_region_combat）、E0116/E0599（validated_counts）、E0599（state_words ×4、native_unique_id、mutation_epoch、zone_at ×2）均无复现。新编译错误：0。

工具链：rustc 1.99.1 (58cf8f9c3 2026-10-13)、cargo 1.99.1 (5f94df478 2026-08-27)、Python 3.13.14。

### 2.3 新增直接回归（全部 PASS，均实际命中）

| 测试 | 结果 |
| --- | --- |
| `sim-bridge ... region_authority_overlay_epoch_tracks_mutators_and_sync` | 1 passed（56 filtered） |
| `sim-runtime ... native_map`（含 `native_map_reduced_zones_use_normal_row_and_preserve_missing_grid`） | 2 passed（5088 filtered） |
| `sim-runtime ... native_region_combat`（含 `native_region_combat_receipt_counts_reject_bad_external_receipts`） | 7 passed（5083 filtered） |

### 2.4 既有原生专项测试（4 组 PASS，5 组有失败）

| 命令 | 退出码 | 结果 |
| --- | ---: | --- |
| authority `native_acceptance` | 0 | 2 passed |
| authority `native_server` | 101 | 6 passed / **1 FAILED** |
| authority `native_lifecycle` | 101 | 15 passed / **9 FAILED** |
| authority `native_cohort` | 101 | 7 passed / **2 FAILED** |
| authority `native_region` | 101 | 4 passed / **1 FAILED** |
| sim-runtime `native_region_effects` | 0 | 4 passed |
| sim-runtime `canonical_animation_plans` | 0 | 1 passed |
| sim-runtime `native_superweapon_audit` | 0 | 1 passed |
| sim-radiation `regional_radiation_decay` | 0 | 1 passed |

失败明细、panic 文本、因果隔离证据见 `12o1-defects.md`。3 个代表失败用 `--exact` 完整路径单独重跑均稳定复现，排除并行干扰。

### 2.5 生产 binary（PASS）

| 命令 | 退出码 | 结果 |
| --- | ---: | --- |
| `build --profile fast -p vera20k-authority --bin vera20k-native-server` | 0 | 0 错误，3m35s |
| `--resolve vera20k-native-server --profile fast` | 0 | 路径已解析 |

- 实际 binary：`E:/Projects/vera20k-autoplay/target/owned-worktrees/3820cf828dec7d9d/fast/vera20k-native-server.exe`
- 大小：41,707,008 字节；SHA-256：`696e7e29c31d29577d5e286ea5412cacfb5aeb08f0b5576ae4e8b7a4a3e076af`

## 三、额外修改的 diff

**本轮未做任何超出 12O.1 补丁的代码修改。** `git diff af24d5adc0` 为空（除未跟踪的 evidence 目录）。所有修复均来自用户提供的补丁，无手工改动、无关闭校验、无改原版规则、无放宽门槛。

## 四、Gate B–E

未进入。13 个既有原生测试失败属于 12J 等后续子目标，按用户要求第 6 条在 Gate A 未完全 PASS 前不执行 120 席压力矩阵。

## 五、证据索引

- `00_baseline.txt`：基线、补丁 SHA、应用方式、工具链
- `01_python_federation.log` / `02_12d_inventory.log` / `03_trim_dryrun.log`：Python 预检
- `04_check_runtime_base.log` / `05_check_runtime_region.log` / `06_check_core_region.log`：生产 check
- `07_test_bridge_epoch.log` / `08_test_native_map.log` / `09_test_native_region_combat.log`：新增回归
- `10_...log` – `18_...log`：既有专项测试
- `19_retry_handoff.log` / `20_retry_server.log` / `21_retry_cohort.log`：失败项隔离重跑
- `22_build_native_server.log` / `23_resolve.log`：生产 binary
- `24_commands_and_exitcodes.txt`：全部命令与退出码
- `12o1-defects.md`：完整缺陷清单
