# SkyLyn AP117–AP120 合并与编译记录

## 1. 合并基线与应用

补丁包：`G:/Downloads/vera20k-autoplay-ap120-patch.zip`。

本地 HEAD 为 `c558f66c3d`，即在官方 AP116（`b16440334c`，树 `08c84013263d…`）
之上保留两个本地提交：

- `671f0c448f`：修复 `src/sim/mod.rs` 缺失 `slave_manager_state` 导出（AP116 首次真实编译所必需）
- `c558f66c3d`：AP116 合并、编译与 13 局验证报告

因此选用增量 mbox `skylyn-ap117-120.mbox` 而非从 AP106 起的累计包，
避免重复合入 AP107–116。`git am --3way` 4 个提交全部干净应用，无冲突：

| 提交 | 说明 |
|---|---|
| `2de6f8c45f` | SkyLyn AP117: account for operation changes and preserve production purpose |
| `3c8561c26d` | SkyLyn AP118: invest cash and time into production, expansion and productive field work |
| `dfc2d9d12b` | AP119: value neutral options and observe capital service latency |
| `b6d3ef51c1` | AP120: allocate distinct engineers to authored and observed capture projects |

最终 HEAD `b6d3ef51c1`，树 `87a7bab9d666b161ca6864f45613b4e10002e519`。
与补丁包 `patch-verification.json` 声明的目标树 `fc81690044…` 的差异仅为上述两个本地额外提交
（1 行模块导出 + 1 份文档），按 README 要求不强行重置；源码 stamp 为 `SKYLYN_REVISION = "AP-120"`。

## 2. 工程门

```sh
python tools/skylyn_review/ap090_gate.py --report target/ap120-engineering-gate.json
```

| 阶段 | 结果 |
|---|---|
| `python_review` | PASS（README 声明 304 项） |
| `test_group_manifest` | PASS |
| `benchmark_tests` | PASS（32 项） |
| `native_check` | **PASS**（AP116 的 `slave_manager_state` 导出修复继续生效，AP117–120 未引入新的生产代码编译错误） |
| `core_tests` | PASS（397 passed） |
| `host_assist_tests` / `host_cohort_tests` / `host_withdrawal_tests` | FAIL（`vera20k-sim-runtime` lib test 12 个历史编译错误） |
| `source_stable` | PASS |

工程门总体 `FAIL`，原因是 `lib test` 中的历史签名漂移：
`crate::sim::miner::miner_state` 未导出、`control/perception.rs:165/168` 的 `last_sighting`
少第 3 个 `u64` 参数、`production/manual_primary_tests.rs:45/58` 的 `find_factory`
使用旧 7 参数签名（现为 15 参数）等。这些文件在 AP106 基线 `f298062f4e` 中完全相同，
属基线遗留，未删测试或忽略断言；与 AP116 报告中的未修项一致。

## 3. 编译产物

```sh
python -m tools.cargo_run --label ap120-match -- build --locked --profile fast -p vera20k-core --bin autoplay-match
python -m tools.cargo_run --label ap120-final -- build --locked --profile fast -p vera20k --bin vera20k
```

| 项 | 值 |
|---|---|
| benchmark 二进制 | `target/owned-worktrees/ae136fdc2a7d7d58/fast/autoplay-match.exe` |
| benchmark SHA-256 | `434b4035481adb3b3bee74df38406ab057a7237703cfc0bd2eb1abe8fb64f61e` |
| 主程序（固定路径） | `target/owned-worktrees/ae136fdc2a7d7d58/fast/vera20k.exe` |
| 主程序 SHA-256 | `475f0822c285144c844e1466efc4a44501853062d6d1027822b2494f71e347ad` |

两次编译均 EXIT=0；`cargo_run` 收尾调用 `reg.exe` 被沙箱安全策略拦截，
与 AP116 相同，不影响编译产物。本次仅合并编译，未运行 13/120 局对局验证。
