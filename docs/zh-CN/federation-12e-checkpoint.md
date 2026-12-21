# 12E.1：通用原生行、外部管理器与组事务（12E 首批）

基线：`1a8be73`。此次交付是 12E 首批，**并未完成整个 12E 的跨 Simulation 原子交接**。不要求用户在 12O 之前重复实机编译。现有 12C 的五坦克接驳仍是实验路径，不冒充任意原版对象迁移。

## 改动

### 1. 实际 native row 的取出、暂存和复原

`region-authority` 编译条件下新增 `EntityStore::residency_row`：闭合、move-only 的 `NativeRowLease`，在独占访问源 store 时把完整 GameEntity（Seldom、Attachments、所有稀疏状态一起）取出，在一个独立的真实 EntityStore 中用原生 column/index insertion 暂存，保存完整 HotRow（包括 mission、timer、health、selection 等），再把原 cold 值还回原槽。源 SoA 行在独占借用期间保留、不可被其它逻辑访问；没有重复可执行的 actor。源 slot 版本、Logic/Display/occupancy 序列、休眠状态、生命周期和 dirty logs 不发生原生 detach/Unlimbo/insertion 事件。目标只是隔离的 quarantine store，不参与 native turn。

`Simulation::federation_residency_roundtrip` 同时真实移出该 actor 的 Miner、Bomb、SpawnManager、SlaveManager 外部表记录。CaptureManager 和 Cloak 在 cold entity 内，本身随 cold row 移走。保留源 Bomb carrier index 在独占访问期间的预约。RAII guard 在正常成功或错误返回时恢复原记录；尚未实现异常进程 crash recovery。不重构对象，不重播 constructor，不用 GameEntityWire decode，不重新抽取 RNG。实际载荷由 typed native value 持有而非字段截断。不能将此宣称为任意两个独立 Simulation 的热迁移。

全部指定 ID 在 mutation 前预检。审计检查原生 42 owner digests、aggregate state hash、三个完整 RNG logical states、tick、slot layout version、ID 顺序、lifecycle output count、每行完整 HotRow、实际 manager presence 与 reference evidence 前后相同。支持任意存量 native entity category（包括 limbo）；没有单位 type 白名单。原生 actor、manager 在隔离阶段移出并复原，而非直接调用旧 tank adapter。

### 2. 原生参考及全局 reference contract

从真实 native pointer-expiry walker `Simulation::entity_expiry_holds` 获取其实际读取的 reference 名称，并补 Miner reserved refinery、Bomb planter、SlaveManager node 的 reference。通过 native object store lookup 分辨目标 kind。未知目标明确标为 unresolved；native_expiry ordinal 只是 native walker 的第 N 个名称，不是完整的语义引用 slot。不能用它代替 12H 的完整引用图。

`residency_contract::resolve_entity_references` 通过 `Directory` 的 region + native ID 反查 GlobalId，验证源 player house 和 epoch；解析不了的/非 Entity/广播 expiry reference 显式拒绝，不把碰巧相同的另一 owner 本地 ID 当成目标。此 resolver 不会改变原生对象中的指针，也未接入旧 tank adapter。

### 3. 多对象原子路由事务

`Directory` 新增 group ticket 和同组 begin/stage/activation/finalize/rollback 操作。每阶段整组预检，再修改目录；不复制全局目录。拒绝重复 ID、native slot 冲突、错误 epoch、缺少 House binding、不同源区域、缺失/顺序错误的 receipt。pending group member 不接受旧单对象事务 API。Group source/dest 在全部明确 native receipt 到达之前都不可路由。成功后全局身份不变、每 actor epoch +1。激活前 rollback 必须以每成员的明确 discard/restore receipt 为依据；激活后不允许自动回滚，timeout 不是证据。

这部分是**目录层**的组事务合同，不会自行发现 cargo/transport 关系，也不能替代真正 world 层的 group 原生 detach/attach。现有 worker 尚未使用 native group activation receipts。

### 4. 12E correctness runner

原版独立服务器 opt-in `--stock-roundtrip-at N` 在第 N 个已提交 frontier、下一 native 帧前，对实际存在的全部 entity 执行 residency audit。N 必须小于 finite frame budget；未到达所请求 frontier 则报错，不伪造成功。Boot 可取 N=0；对发展后的复杂状态，可选 900、3000 或其他采样帧。

在既有 12D oracle 目录额外生成：
- `residency-summary.csv`：tick、actor/stage/rollback 数、前后 aggregate hash、owner/RNG equality、lifecycle count。
- `residency-actors.csv`：所有 actor identity、category、六个 manager presence、reference count。
- `residency-refs.csv`：source、native role/slot、目标 ID、resolved kind。

文件在 COMPLETE marker 前写入。不影响未启用的普通服务器或旧区域跑分。工具 `python -m tools.federation_12e AUDIT --control CONTROL --frame N` 验证证据，并使用 12D 比较器检查真实 native 对局与同条件无 audit 对照的 sampled owner hashes、命令 receipt、终态等是否一致。它不读取或比较 performance elapsed。

## 仍然阻断跨 Simulation 的事项

12D 的 44 owner/853 成员已经全部按**存储范围**归类：cold native row 157、hot native row 40、外部 native records 32、retained world authority 278、retained global authority 241、save format 105。**语义 436 项仍未分类、853 项仍未完成迁移验证。** 一项成员属于 typed whole row 并不能保证其内部坐标、跨引用、slot、clock 或 native key 已解释。新增 fields/schema 改动仍通过 inventory check 阻断。 `--require-cross-owner-ready` 必须失败（当前未具备 live cross-Simulation attach）。

下一批（12E.2）必须关闭以下架构缺口，再允许真正 runnable owner 交接：

- 优先统一实际 native stable ID namespace（跨 worker 全局唯一），共享一致的 InternedId/type/house 字典，以及完整世界坐标空间。现有 12C 局部坐标和 per-Simulation ID 分配均无法直接把整个 native row 交给另一 owner；GlobalId 路由稳定不等于所有 native pointers 已全局化。保留 native ID 优于手写几百个引用字段逐个转换。全局 stable ID 和用于原版 pointer identity 的 native_unique_id 必须分别审计，不擅自混用。全局 ID allocation 采用可重现的确定性 owner allocation，不能借 atomic race 改变原版可观察行为。
- 真实 source/dest world memberships、House 统计、定位/占地、Logic/Display/air tracker、expiry、队列以及 pending effects 必须以事务方式退出/接入，保证不触发删除、售卖、建造、死亡或重复事件。当前保持这些源 world 状态不变恰好只适合同 owner zero-turn roundtrip。
- 真实两 runnable owner 的 commit/rollback 和 reference graph、Projectile/Anim/terrain/global events 等生命周期阶段仍须完成。不能把 quarantine store 叫作独立 worker 或 full native Simulation。
- 把所有 436 未分类成员递归审计，不明白的状态 fail closed；不能把整份 payload 搬运当作跨 owner 的完整性证明。12E 未正式验收，12F 地图与共享世界坐标基础需与 12E.2 namespace 设计衔接。

## 12O 集中测试方式

本地开发环境无 cargo/rustc，以下实际 Rust tests/retail tests 尚未运行，不能宣称编译通过：

```sh
python -m unittest tools.test_federation_12d tools.test_federation_12e
python -m tools.federation_12d_inventory --check tools/fixtures/federation-12d-state-inventory.json
python -m tools.federation_12e --require-cross-owner-ready  # 当前预期失败
python -m tools.cargo_run -- test -p vera20k-authority --lib --bin vera20k-server
python -m tools.cargo_run -- test -p vera20k-sim-world --features region-authority staged_native_row_is_restored_by_drop
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-server
```

用同一个 SERVER release artifact、同一 retail asset/map/seed，先做小型 Hard Battle，以下仅 correctness，不使用 elapsed：

```sh
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --workers 7 --seed 24301 --ticks 600 --stock-session control --oracle-interval 15
SERVER --ra2-dir RA2_DIR --map MAP --computers 3 --difficulty hard --workers 7 --seed 24301 --ticks 600 --stock-session audit --oracle-interval 15 --stock-roundtrip-at 300
python -m tools.federation_12e audit --control control --frame 300
```

同一 map 再选择 boot 与发展阶段的更复杂 frontier，先验证原版行为。真实跨 owner 以及 18k+ 帧/8T/16T 得分仍以 12O 集中测试为准。

本次已通过 56 项无资产 Python regression（8 项新增 12E，包括丢失引用、错误状态、错误 frontier、未达完整对象数、RNG 改变、与自然对照不同）。Rust 新增原生四类构造、NativeRowLease fail/drop 复原、group 事务及引用解析测试待实际工具链运行。

后续实现：见 [12E.2 命名空间与原生坐标 checkpoint](federation-12e2-checkpoint.md)。
