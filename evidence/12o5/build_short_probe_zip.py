#!/usr/bin/env python3
"""Package the 12O.5 task-1 short probes plus the prior 600-frame correctness evidence.

Read-only over the evidence tree; writes one zip and a .sha256 sidecar.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import zipfile

BASE = Path(__file__).resolve().parent          # evidence/12o5
EVIDENCE = BASE.parent                          # evidence/
OUT = EVIDENCE / "12o5-short-probe-evidence.zip"

SERVER_SHA = "b7a710fe80ee70ab653680d384050f6758f8180d21c54d2546ca5e17955a4552"
MAP_SHA = "4d627b2ae2da5008ffdc76853abd7d9958d725949a104b790c6f15a56d9d364a"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


README = """# Federation 12O.5 — 上游评估包（任务1短探针）

生成时间：2026-12-22（UTC+8）
性质：短时诊断探针 + 既有正确性证据，**不是 Gate D**，不替代长压/完整矩阵。
源码未修改、binary 未重编（HEAD 722d96914a，server SHA-256 见 MANIFEST.json）。

## 本包回答的问题

1. 已有区域并行原型是否具备可评价的正确性证据？——见 §A。
2. 短样本下实际并行收益是多少？——见 §B。
3. 性能成本集中在哪里？——**任务2未执行，阶段归因 unknown**，见 §D。

## A. 已有 120 席 600 帧正确性（evidence/120/correctness/）

- 1 local human + 119 nonpassive Original Hard AI + 2 passive，actors 1628。
- 5 项逐帧等价比较全部 `equivalent=true`，`report.complete=true`，affinity 24–31。
- 覆盖 ordinary / serial / parallel / restart(300+300) 及其相互比较；
  逐帧比较 owner hash、boundary、admissions、map/Halo、ID、RNG/global、receipts、结束状态。
- report.json 内 server_sha256 = """ + SERVER_SHA + """（与本包短探针同一 binary）。
- 边界：不外推为完整游戏规则、真实跨区高负载、完整独立世界迁移或长时稳定性证明。

## B. 新三组 90 帧 timing-only（evidence/short-120/）

| case | workers | wall (s) | mean (ms) | p50 (ms) | p95 (ms) | p99 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| ordinary-8-r1  | 8 | 106.67 | 1134.04 | 1139.95 | 2139.83 | 3304.26 |
| regional-1-r1  | 1 | 107.41 | 1151.85 |  494.08 | 2598.67 | 4069.81 |
| regional-8-r1  | 8 |  43.50 |  443.86 |  399.98 |  468.10 | 3043.46 |

- 三组全部 exit 0 / status=Verified / COMPLETE 落盘，90/90 帧 Limit 正常结束。
- 对旧 600 帧 trace 前 90 帧的前缀校验：3/3 equivalent（compared 90 / reference 600）。
- 三组 90 帧之间严格同长度逐帧等价：2/2 equivalent。
- `probe-report.json` 的 `complete=true`，无 error。
- 固定输入：session 92 / seed 24301 / 119 AI / mode 1 / 8列1行 / halo 2 /
  tick-ms 66 / numeric-demand 4096 / frames 90 / timing-only；CPU 24–31 锁定。
- 预算 600 s，实际 total_wall 257.996 s，未超时。

## C. 观察（陈述数据，不臆测）

- regional-8 mean 443.86ms 与旧 600 帧 audit 的 420.34ms 同量级；
  ordinary-8 这次 1134ms 与旧报告 461ms 差约 2.5×，条件不同（timing-only vs audit-only，
  且运行期间机器上有另一项目 python 进程），不能据此判定回归。
- 三组 p99/max 均出现 3–4 秒级尖峰，分布形态不同；90 帧不足以归因。
- 阶段耗时未拆分；不能把慢归因到某一热点。

## D. 未做 / 未知（明确 NOT RUN）

- 任务2（阶段耗时拆分）：**未执行**。仓库无现成 frame_profile 阶段计时；
  需在独立诊断分支加 opt-in 计时并重编 binary。phase 表 = unknown，不猜测。
- 18k/36k 长稳、16T、CCD0、跨区高负载门槛、完整独立世界迁移、生产 pending 跨重启：未在本包内。
- 本包不含零售资源、不含 binary 本体（SHA 见 MANIFEST.json）。

## E. 目录

- `README.md` — 本说明
- `MANIFEST.json` — 每个文件的大小与 SHA-256、输入指纹
- `reports/` — 任务1短探针报告、12O.5 阶段性汇总
- `task/` — 用户提供的任务文档与探针脚本（上游可复现）
- `evidence/commands_and_exitcodes.txt` — 12O.5 全轮命令与退出码
- `evidence/short-120/` — 新三组 90 帧全部原始证据（journal/log/trace/catalog/COMPLETE）
- `evidence/120/correctness/` — 旧 600 帧五组全部原始证据
"""


def main() -> None:
    items: list[tuple[Path, str]] = []
    items.append((BASE / "FEDERATION_12O5_SHORT_PROBE_REPORT.md", "reports/FEDERATION_12O5_SHORT_PROBE_REPORT.md"))
    items.append((BASE / "FEDERATION_12O5_INTERIM_REPORT.md", "reports/FEDERATION_12O5_INTERIM_REPORT.md"))
    items.append((BASE / "commands_and_exitcodes.txt", "evidence/commands_and_exitcodes.txt"))
    for src, arc in [
        (Path("G:/Downloads/federation-12o5-upstream-minimal.md"), "task/federation-12o5-upstream-minimal.md"),
        (Path("G:/Downloads/12o5_fast_probe.py"), "task/12o5_fast_probe.py"),
    ]:
        if src.is_file():
            items.append((src, arc))
    for d, arcprefix in [(BASE / "short-120", "evidence/short-120"),
                         (BASE / "120/correctness", "evidence/120/correctness")]:
        for f in sorted(d.rglob("*")):
            if f.is_file():
                items.append((f, arcprefix + "/" + f.relative_to(d).as_posix()))

    for src, _ in items:
        if not src.is_file():
            raise SystemExit(f"missing source: {src}")

    manifest = {
        "purpose": "12O.5 task-1 short probes + prior 600-frame correctness; not Gate D",
        "head": "722d96914a2c0c7fa2e17753000e3ca0e9945717",
        "server_sha256": SERVER_SHA,
        "map_sha256": MAP_SHA,
        "map": "natural-120.map (120 waypoints, 6,958,895 bytes)",
        "ra2_dir": "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II (not packaged)",
        "cpu_affinity": [24, 25, 26, 27, 28, 29, 30, 31],
        "task2_phase_timing": "NOT RUN / unknown",
        "files": [
            {"path": arc, "size": src.stat().st_size, "sha256": sha256(src)}
            for src, arc in items
        ],
    }

    if OUT.exists():
        raise SystemExit(f"refuse to overwrite: {OUT}")

    with zipfile.ZipFile(OUT, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
        z.writestr("README.md", README.encode("utf-8"))
        z.writestr("MANIFEST.json", json.dumps(manifest, indent=2, ensure_ascii=False).encode("utf-8"))
        for src, arc in items:
            z.write(src, arc)

    digest = sha256(OUT)
    OUT.with_suffix(".zip.sha256").write_text(digest + "  " + OUT.name + "\n", encoding="utf-8")
    print(json.dumps({
        "zip": str(OUT), "zip_sha256": digest, "zip_bytes": OUT.stat().st_size,
        "files": len(items) + 2, "payload_bytes": sum(s.stat().st_size for s, _ in items),
    }, indent=2))


if __name__ == "__main__":
    main()
