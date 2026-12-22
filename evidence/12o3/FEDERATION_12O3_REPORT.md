# Federation 12O.3 — Gate A 复验报告

时间：2026-12-22（GMT+8 14:59–15:09）
工作树：`E:/Projects/vera20k-federation-12g3`，分支 `feature/regional-sim-runtime-12g3`

## 1. 基线与补丁应用

| 项目 | 值 |
| --- | --- |
| 基线 HEAD | `c0f8cb721db461931996280e3d214d3a9eb5d0ed` |
| 基线状态 | tracked 文件干净；仅上一轮 `evidence/12o*` untracked（保留未动） |
| 提供的累计补丁 | `G:/Downloads/vera20k-federation-12g3-to-12o3.patch` |
| 累计补丁 SHA-256 | `8d842f68e96a7abd1ba74b0d73068d313843cece57e7dbcce54df239d43f9221` |
| checkpoint | `G:/Downloads/federation-12o3-checkpoint.md` |

用户要求在当前 `c0f8cb721d` 上应用 12O.3 增量，但提供的是 `g3-to-12o3` 累计补丁，且 G:/Downloads 下没有独立增量文件。处理方式：

1. `git apply --reverse --check` 累计补丁：仅 `src/sim/crates.rs` 与不存在的 `docs/zh-CN/federation-12o3-checkpoint.md` 两处失败，其余全部已应用，证明增量范围就是这两处。
2. 当前 `src/sim/crates.rs` blob `b66bf98fe7...` 与累计补丁 pre-image 完全一致。
3. 从累计补丁按原字节提取这两段，生成 `00_applied_12o3_increment.patch`（SHA-256 `de192360eacf0f03f5c8b24bcf85687ed4e132e4b21a78d7785c9b7a66b5244b`），`git apply --check` 返回 0，随后 `git apply` 成功；未使用 `--3way`、`--reject`、`reset` 或强制覆盖。
4. `git diff --check` 返回 0。应用后 `src/sim/crates.rs` blob 为 `a1996a5cc1...`，与累计补丁 post-image 一致。

## 2. 额外修改（上游补丁不完整）

checkpoint 命令原样运行新增回归时编译失败：`src/sim/crates/runtime.rs` 的 `remove_crate_overlay_from_cell` 与 `remove_pickup_crate` 仍向 `resolve_crate_mark_cell` 传第 5 个 `overlay_grid.as_ref()` 实参，而 12O.3 已将该形参从函数签名中删除（2 × E0061）。这是累计补丁自身的漏改，不是本地状态问题。

最小修复：删除这两行多余实参；`Real` 分支读取 overlay 与 `clear_crate_overlay_fields` 的原有逻辑保持不变，`Dummy` 分支仍读写真实 Dummy 字段。未触碰 cohort commit、`access.dummy`、navigation / mutation epoch、任何验收断言，也未引入 detached run、全局 Dummy 同步/清零/忽略。完整 diff 见 `25_extra_diff.patch`。

另有两条命令级（非源码）修正，原始失败日志均保留：

- `04_new_regression_exact.log`：由上述编译阻塞导致 exit 101；修复后以 `--features test-focus,tests-sim-c-g` 显式启用测试分组（checkpoint 的 `--exact` 会阻止 runner 自动推断分组），见 `04b_new_regression_exact_featured.log`，1 passed。
- `10_planning_token.log`：checkpoint 只给短名且带 `--exact`，libtest 0 tests，runner 正确返回 101。改用完整测试名后见 `10b_planning_token_exact.log`，1 passed。未把 0 tests 计为 PASS。

## 3. Gate A 结果（全部实际命中）

| 步骤 | 命令要点 | exit | 实测结果 |
| --- | --- | --- | --- |
| 01 | unittest discover `test_federation*.py` | 0 | 222 tests OK（skipped=1） |
| 02 | 12D inventory `--check` | 0 | 44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified，未变 |
| 03 | cargo_run `--trim-cache --dry-run --if-low-space` | 0 | `reserve_met` |
| 04b | 新增 `crate_mark_real_cell_without_overlay_plane_does_not_stamp_dummy` | 0 | 1 passed |
| 05 | 上轮唯一失败 `native_cohort_two_active_workers...` | 0 | 1 passed |
| 06 | `sim::crates::` 全模块 | 0 | 68 passed / 1 ignored |
| 07 | `check -p vera20k-sim-runtime` | 0 | 0 errors |
| 08 | `check ... --features region-authority` | 0 | 0 errors |
| 09 | `check -p vera20k-core --features region-authority` | 0 | 0 errors |
| 10b | `native_planning_token_order_survives...`（全名 + exact） | 0 | 1 passed |
| 11 | authority `native_cohort` | 0 | 9 passed / 0 failed |
| 12 | authority `native_lifecycle` | 0 | 24 passed / 0 failed |
| 13 | authority `native_region` | 0 | 5 passed / 0 failed |
| 14 | authority `native_server` | 0 | 7 passed / 0 failed |
| 15 | authority `native_acceptance` | 0 | 2 passed |
| 16 | bridge `region_authority_overlay_epoch...` | 0 | 1 passed |
| 17 | `native_map` | 0 | 2 passed |
| 18 | `native_region_combat` | 0 | 7 passed |
| 19 | `native_region_effects` | 0 | 4 passed |
| 20 | `canonical_animation_plans` | 0 | 1 passed |
| 21 | `native_superweapon_audit` | 0 | 1 passed |
| 22 | `regional_radiation_decay` | 0 | 1 passed |
| 23 | `build --profile fast -p vera20k-authority --bin vera20k-native-server` | 0 | 构建成功 |
| 24 | `--resolve vera20k-native-server --profile fast` | 0 | 路径已验证 |

生产 binary：`E:/Projects/vera20k-autoplay/target/owned-worktrees/3820cf828dec7d9d/fast/vera20k-native-server.exe`
大小 41,710,080 bytes；SHA-256 `b7a710fe80ee70ab653680d384050f6758f8180d21c54d2546ca5e17955a4552`。

## 4. Dummy 分歧与诊断

上一次 12O.2 的唯一失败 `native_cohort_two_active_workers_match_serial_parallel_and_single_world_control` 本轮 1/1 通过，未再出现 `global Dummy changed in parallel cohort`。因此 checkpoint 第 2 步的 `SharedCellDummy::stamp_coord` 调用栈抓取条件未触发，没有加入任何临时诊断代码。新增回归同时覆盖了四类路径：无 overlay plane、plane 不覆盖、真实 overlay 存在、真正 native miss（未分配格与非法 packed 坐标）；后者继续 stamp Dummy 并按原规则读写其保留字段，行为未被放宽。

`native_cohort` 9/9、`native_lifecycle` 24/24、`native_region` 5/5、`native_server` 7/7 均达到 checkpoint 期望；既有 11 项全部通过且无新增失败。

## 5. 提交与范围

最终 HEAD：`42fa54ba4d`（`12O.3 fix CellClass identity resolution without OverlayGrid projection`），包含 `src/sim/crates.rs`、`src/sim/crates/runtime.rs`、`docs/zh-CN/federation-12o3-checkpoint.md`。证据目录 `evidence/12o3/` 保持 untracked，与上一轮做法一致。

`tools.group_tests check` 的 “14 out of step” 是既有 advisory（上一轮同样出现），不影响本轮结果。

Gate B–E 与 120 席压力测试：**未运行**，遵守“Gate A 未全部通过前禁止进入”的要求；本轮 Gate A 全通过，下一轮才可推进 Gate B smoke。

## 6. 证据文件

- `00_baseline.txt`、`00_applied_12o3_increment.patch`、`25_extra_diff.patch`
- `01_python_federation.log` … `24_resolve.log`（每条含完整 stdout/stderr、命令、HEAD 与 exit code）
- `commands_and_exitcodes.txt`、`12o3-defects.md`、`run_step.sh`、`FEDERATION_12O3_REPORT.md`
- 打包：`evidence/12o3-evidence.zip`（内含上述全部文件，含最终版本报告）。
