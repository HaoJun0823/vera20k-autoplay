# AP072：`vera20k-sim-runtime --lib capture` 编译错误报告

日期：2026-12-21
关联候选：AP072（`AP072-native-runtime-evidence.patch`，基线 AP071 `e44d2b9`）

## 结论（先看这个）

`python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib capture` 编译失败（10 个错误），
但**这不是 AP072 引入的，也不是 AP072 补丁代码的问题**：

- 全部 10 个错误所在文件（`factory_world.rs`、`observation.rs`、`perception.rs`、
  `manual_primary_tests.rs`、`build/tests.rs`）**都不在 AP072 改动的 8 个文件里**。
- 在 **AP071 干净克隆**（`E:/Projects/vera20k-autoplay-ap071`，HEAD `e44d2b9`）上跑同一条命令，
  **同样 10 个错误，错误集合逐行完全一致**（已用 `diff` 比对）。
- 这是 AP071 基线就存在的历史遗留问题：**部分测试代码未跟上 API 签名变更**。
- 按项目契约「find the cause of a failure in a file you didn't touch」，本次未改动这些文件。

## 验证过的事实

| 项目 | 结果 |
|---|---|
| 主程序 `cargo build --profile fast -p vera20k --bin vera20k` | 成功（`Finished fast profile`） |
| `cargo test -p vera20k-skylyn-core --lib` | 271 passed, 0 failed |
| `python -m unittest ... test_audit_ap072_runtime.py` | 6 项通过 |
| `cargo test -p vera20k-sim-runtime --lib capture --no-run` | 编译失败（10 错误），AP071 基线同样失败 |
| exe 产物哈希 | `d27a40918a3fbd25469a490cdd87b9e67d67a0f0500f6056e4ef6c137a65e592` |

## 10 个错误明细

测试命令实际带特性：`--features dev-overlays,test-support`。

1. **E0252 重复定义** `src/sim/production/factory_world.rs:290`
   `PRODUCTION_STEPS` 在第 21 行已导入，第 290 行 `use super::{PRODUCTION_STEPS, ...}` 再次导入。
2. **E0308 类型不匹配** `src/sim/control/observation.rs:5439`
   `rules.overlay_registry().flags(*id)` 期望 `u16`，实际传入 `u8`。
3. **E0308 类型不匹配** `src/sim/control/observation.rs:5448`
   `place_overlay(10, 10, crate_id, 0)` 的 `overlay_id` 期望 `u16`，实际 `u8`。
4–7. **E0061 参数不足** `src/sim/control/perception.rs:162/163/165/168`
   `last_sighting(viewer, actor, now)` 现需 3 个参数（定义在第 113 行），测试只传了 2 个。
8–9. **E0061 参数不足** `src/sim/production/manual_primary_tests.rs:45/58`
   `can_build`（定义在 `can_build.rs:1658`）现需 15 个参数，测试只传 7 个；且第 1 个参数期望
   `&EntityStore`，实际传入 `&Simulation`。
10. **E0061 参数不足** `src/sim/strategy/assist/build/tests.rs:434`
    `build` 辅助函数（定义在 `build.rs:1226`）现需 5 个参数，测试只传 3 个。

## 建议（后续独立任务，未执行）

这些属于 `vera20k-sim-runtime` 测试代码与当前 API 的对齐工作，与 AP072 无关，应单独开任务处理：

- 删除 `factory_world.rs:290` 的重复 `PRODUCTION_STEPS` 导入。
- `observation.rs` 两处 `OverlayId` 参数把 `u8` 提升为 `u16`（或修正测试用的 id 类型）。
- `perception.rs` 四处 `last_sighting` 调用补上第 3 个参数 `now` 的值。
- `manual_primary_tests.rs` 两处 `can_build` 调用补齐 15 个参数，并把 `&Simulation` 换成 `&EntityStore`。
- `build/tests.rs:434` 的辅助函数调用补齐 5 个参数。

修完后重跑：`python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib capture`。

## 复现命令

```sh
# AP072 工作树（当前）
cd E:/Projects/vera20k-autoplay
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib capture --no-run > E:/Projects/_ap072_capture_test.log 2>&1

# AP071 干净基线对照
cd E:/Projects/vera20k-autoplay-ap071
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib capture --no-run > E:/Projects/_ap071_capture_test.log 2>&1

# 比对错误集合
grep '^error\[' E:/Projects/_ap072_capture_test.log | diff - <(grep '^error\[' E:/Projects/_ap071_capture_test.log)
# 结果：无差异（IDENTICAL_ERROR_SETS）
```
