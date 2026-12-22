# VERA20k Federation 12O 集中实机集成验收报告

验收日期：2026-12-22
执行：本机真实 Git checkout + 真实 Rust 工具链（非合成环境）
工作树：`E:/Projects/vera20k-federation-12g3`，分支 `feature/regional-sim-runtime-12g3`
基线：12A.3 `058c4945` → 12B…12G3 补丁链 → 12D–12N 累计补丁
最终 HEAD：`e06b56f8fd34c2f3a2ed8c1a37bb65fa8ecbba35`（12D-12N integrate cumulative patch）
累计补丁：`vera20k-federation-12g3-to-12n.patch`，SHA-256 `121a975a08444b0060f92f36d6725bccb5960eb78b3c386b31b9c4cced60e348`（校验通过）
累计 diff：146 files, +21740 / -197

原则遵守：正确性优先；未关闭任何校验、未删减 AI、未修改原版规则、未放宽测试门槛、未伪造 COMPLETE、未打包游戏原始资产。

---

## 结论摘要

**Gate A 编译门 FAIL → 12O.1 阻塞，Gate B/C/D/E 全部未进入。**

补丁 SHA、基线、资源、Python 回归全部通过；但首次真实 Rust 编译即失败：`vera20k-sim-runtime` 有 16 个编译错误，生产 binary `vera20k-native-server` 无法构建。所有可用编译路径收敛到同一批错误。这印证了 12H–12N checkpoint 的自述——该批源码在无 rustc 环境开发，Rust 部分从未被编译验证。

按指令"Gate A 失败不进入耗时矩阵"及"12O.0 首先是测试和缺陷定位"，本轮停止在 Gate A，形成完整缺陷清单和证据包。**需要你授权进入 12O.1 修复周期**（单独最小 diff，不改规则、不降门槛），修复后重新编译，再继续 Gate B→E。

---

## Gate A — 环境与构建预检

### A1. 环境（PASS）
| 项 | 实测值 |
|---|---|
| OS | Microsoft Windows 11 专业工作站版 10.0.26300 |
| CPU | AMD Ryzen 9 7950X3D，16 物理核 / 32 逻辑线程，AM5 |
| 拓扑 | CCD0 = V-Cache 逻辑 0–15；CCD1 = 非 V-Cache 逻辑 16–31（沿用已核验拓扑） |
| RAM | 59.61 GB 总量，采集时 14.68 GB 空闲 |
| 磁盘 | C: 112GB / E: 86.5GB / G: 395GB 空闲；journal/trace 落 E: 工作树 |
| Rust | rustc 1.99.1 (58cf8f9c3)，cargo 1.99.1 |
| Python | 3.13.14 |
| Git | 2.55.0.windows.3 |
| Retail 资源 | `I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II`（Steam YR，expand02/langmd/maps*.mix 齐备） |
| 120 席 fixture | `federation-120-source.map`（8,540,042 B）+ `federation-120-regions/layout.json`（24,890 B），均在临时目录且可读 |

证据：`00_environment.txt`

### A2. 基线核验（PASS）
- 补丁 SHA-256 与指令给定值完全一致。
- `git apply --check` 干净通过；无 `--reject`/`--3way`/`reset --hard`/强制覆盖。
- 补丁 pre-image blob 与 12G3 基线逐一核对一致（`Cargo.lock bccf61e`、`world/mod.rs 565e606`、`actor_pass.rs 63d27ad`、`sim-server/Cargo.toml 94664cf`），**确认无基线错位**。
- 提交前 12G3 worktree 干净、无残留编译进程；未触碰其他任务 worktree/分支/进程。

### A3. Python 与清单检查（PASS）
| 命令 | 结果 |
|---|---|
| `python -m unittest discover -s tools -p "test_federation*.py"` | 222 项，OK（skipped=1），27.8s |
| `python tools/federation_12d_inventory.py --check ...` | 44 owners / 853 members / 436 unclassified / 10 hooks / 853 transfer-unverified |
| `python -m unittest tools.test_federation_12n` | 16 项，OK |
| `python -m tools.federation_12n --help` | OK（compare/matrix 子命令可用） |
| `python -m tools.cargo_run --trim-cache --dry-run --if-low-space` | reserve_met，92.9GB 空闲 |

证据：`01_python_federation.log`、`02_12d_inventory.log`、`06_federation_12n_help.txt`、`07_test_12n.log`

### A4. Rust 构建（FAIL — 12O.1）
 runner 强制 `--lib`（指令示例省略）：首条命令 `test -p vera20k-authority native_acceptance` 返回 `Repository tests must select --lib`，加 `--lib` 后进入实际编译。

| 命令 | 结果 |
|---|---|
| `test -p vera20k-authority --lib native_acceptance -- --list` | FAIL exit 101，10 编译错误 |
| `check -p vera20k-sim-runtime --features region-authority` | FAIL exit 101，16 编译错误 |
| `check -p vera20k-core --features region-authority` | FAIL exit 101，16 编译错误 |
| `build --profile fast -p vera20k-authority --bin vera20k-native-server` | FAIL exit 101，16 编译错误 |

全部收敛到 `vera20k-sim-runtime` 的 16 个错误。分两类：
1. **feature gate 不一致**（4）：`FrameEffects`/`native_region_phase`/`native_region_combat` 在 `super` 中找不到。
2. **跨 crate 类型身份 / 方法缺失**（12）：`impl` 放错 crate（E0116）、`validated_counts`/`state_words`/`native_unique_id`/`mutation_epoch`/`zone_at` 方法在调用 crate 的类型上不可见。

证据：`03_test_native_acceptance.log`、`04_list_acceptance.txt`、`05_check_runtime_with_feature.log`、`08_build_native_server.log`、`09_check_core.log`

---

## Gate B–E 状态

| Gate | 状态 | 原因 |
|---|---|---|
| B 启动/规则加载/短跑 | BLOCKED | 无可用 binary（12O.1） |
| C 确定性/指令/重启 | BLOCKED | 同上 |
| D 120 席 8T/16T 压力 | BLOCKED | 同上 |
| E 性能统计 | BLOCKED | 同上 |

**未执行即不报告任何性能数字或"通过"结论**；无 COMPLETE 伪造。

---

## 场景结果表（模板，本轮无实测行）

| 场景 | 案例 | Workers/affinity | 请求/提交帧 | 停止原因 | 逐帧一致性 | 实际跨区活动 | mean/p95/p99/max | 结论 |
|---|---|---|---|---|---|---|---|---|
| （无） | — | — | — | — | — | — | — | Gate B 未进入，12O.1 阻断 |

---

## 缺口与下一步

1. **授权 12O.1 修复周期**：针对 16 个编译错误提交最小 diff（A 类统一 feature gate；B 类统一类型来源/移动 impl 到权威 crate），不改规则、不降门槛。修复后重新编译。
2. 编译通过后，从 Gate B 恢复：Battle/FFA smoke → 300–1000 帧活动 → Gate C 确定性矩阵 → Gate D 120 席 8T/16T 18k/36k → Gate E 性能。
3. `zone_at`（12F 引入）此轮再次确认仍在，需在 12O.1 一并处理。

## 证据包

`12o-evidence.zip`（本目录打包），含全部日志、缺陷清单、环境与命令记录。
