# Federation 12O.2 — Gate A 原生运行时缺陷修复复验报告

日期：2026-12-22 (GMT+8)
工作树：`E:/Projects/vera20k-federation-12g3`
基线 HEAD：`af24d5adc03bce9c4b31baa01a0d4567ff664e09`（12N + 12O.1）
12O.2 补丁：`G:/Downloads/vera20k-federation-12o2.patch`，SHA-256 `0f41ee1f28790b58cb7938dd4bfe98f8b6453cb676b11632c4f928721392367e`
应用后 HEAD：`8cebc9e511`（6 文件，+292/−16）；额外修复 HEAD：`c0f8cb721d`（+15，3 处）
checkpoint：`G:/Downloads/federation-12o2-checkpoint.md`

## 总体结论

上一轮 11 个唯一失败测试中 **10 个已修复并通过**，剩余 1 个（并行 cohort 的 Dummy stamp 分歧）经诊断为 12J 协调缺陷，超出 12O.2 安全修复范围，未伪造通过。12O.2 补丁 + 3 处额外修复引入 0 个新编译错误，生产编译与 binary 构建 PASS。**Gate A 未全通过，按用户要求未进入 120 席压力测试。**

## 一、补丁应用

- `git apply --check` exit 0，干净；未用 `--3way`/`--reject`/`reset`/强制覆盖。
- pre-image 基线正确；仅提交补丁涉及的 6 个文件；保留 12O.1 证据。
- 额外修复单独提交 `c0f8cb721d`，diff 见 `12o2-defects.md` 与 `24_extra_diff.patch`。

## 二、预检与生产编译（全部 PASS）

| 项 | 结果 |
| --- | --- |
| Python federation 回归 | 222 tests OK（skipped=1） |
| 12D inventory | 44/853/436/10/853，未改基线 |
| 清理 dry-run | `reserve_met` |
| `check -p vera20k-sim-runtime` | 0 错误 |
| `check -p vera20k-sim-runtime --features region-authority` | 0 错误 |
| `check -p vera20k-core --features region-authority` | 0 错误 |

无新编译错误。`native_planning_token_order_survives_split_merge_and_rejects_unproven_custody` 新增回归：1 passed（真实构造两 token、迁移首个 token、合并恢复原顺序、拒绝无证书 split、拒绝重复/丢失、拒绝 active graph 且 hash 不变）。

## 三、11 个旧失败对照

| 测试 | 结果 |
| --- | --- |
| 6× handoff planning-token 分歧 | PASS（native_lifecycle 24/24） |
| native_server_restart_retains... | PASS（native_server 7/7） |
| native_global_hard_ai_and_diplomacy... | PASS |
| native_lifecycle_mobile_output_retains_begin_identity | PASS |
| native_lifecycle_sale_releases_both_cell_owners... | PASS |
| native_cohort_opposed_moves...（12O.2 新暴露） | PASS（pin 证书修复） |
| **native_cohort_two_active_workers...** | **FAIL（剩余，12J 类）** |

四组最终：`native_lifecycle` 24/24、`native_region` 5/5、`native_server` 7/7、`native_cohort` 8/9。

## 四、剩余缺陷（1）

`native_cohort_two_active_workers_match_serial_parallel_and_single_world_control`：
`global Dummy changed in parallel cohort`（native_cohort.rs:1022）。

诊断证据链：serial tick=3，worker0 的 audited frame stamp 共享 Dummy coord (7,8)=0x80007，worker1 未 stamp；commit 要求并行 leader 的 Dummy 一致故拒绝。Detached-run 方案被 `master_frame.rs:324` debug_assert 禁止（frame 的 Dummy stamp 是真实模拟状态），忽略/同步 Dummy 分歧等于放宽全局校验——两者均被排除。这是 12J reconciliation 缺陷，需后续周期处理。详见 `12o2-defects.md`。

## 五、其余 Gate A 专项（全部 PASS，无回归）

native_map 2 / native_region_combat 7 / native_region_effects 4 / canonical_animation_plans 1 / native_superweapon_audit 1 / regional_radiation_decay 1 / bridge epoch 1 / native_acceptance 2。

## 六、生产 binary（PASS）

- `build --profile fast -p vera20k-authority --bin vera20k-native-server`：exit 0，0 错误。
- 路径：`E:/Projects/vera20k-autoplay/target/owned-worktrees/3820cf828dec7d9d/fast/vera20k-native-server.exe`
- 大小 41,709,568 字节；SHA-256 `2cbff86972ab916c3dfb972941ce50b26f3a3862538344aa1d99a26c4fd71d58`（12O.1 为 `696e7e29...`，源已变更故不同）。

## 七、额外修改与合规声明

额外修改 3 处（commit `c0f8cb721d`）：receiver power census、planning-order pin helper、opposed fixture pin 调用。均为已证实根因的最小修复。**未删除任何测试断言、未放宽原生所有权校验、未清空活动规划图、未改原版玩法规则、未伪造测试成功。**

## 八、Gate B–E

未进入。Gate A 因 1 个 12J 缺陷未全通过，按用户要求第 6 条禁止 120 席压力测试。

## 九、证据索引

`00_baseline.txt`、`01`–`03` Python 预检、`04`–`06` 生产 check、`07` planning token 回归、`08` 四组 authority、`09`–`17` 失败重跑与诊断、`18_final_*` 四组最终、`19_*` 其他专项、`20_build`/`21_resolve`、`22_commands_and_exitcodes.txt`、`24_extra_diff.patch`、`12o2-defects.md`。
