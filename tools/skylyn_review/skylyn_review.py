"""One short, repeatable, evidence-preserving manual review run (not a benchmark).

Default: print a plan; --run-dir NEW_DIRECTORY explicitly runs the native binary.
Uses the native match CLI; does not change game policy, engine or benchmark files.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time

CASES = Path(__file__).with_name("review_cases.json")
HEADER = re.compile(r"^autoplay-match: .+? on (.+?), seed (0x[0-9a-fA-F]+|\d+), (\d+) ticks, (\d+) per frame\s*$", re.M)
END = re.compile(r"^autoplay-match: (won|lost|timeout) at tick (\d+)\s*$", re.M)
CENSUS = re.compile(r"^\s*(\d+)\s+(\d+)\s+(\d+)\s+(-?\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s*$", re.M)


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def write_json(path, obj):
    with path.open("x", encoding="utf-8") as f:
        json.dump(obj, f, ensure_ascii=False, indent=2)
        f.write("\n")


def command(binary, ra2, case, config, ticks, progress, profile, replay_path=None):
    if profile == "original" and replay_path is not None:
        raise ValueError("native --original-ai cannot be combined with --replay-out")
    cmd = [str(binary), "--ra2-dir", str(ra2), "--map", case["map"],
           "--country", case["local"], "--opponent", case["opponent"],
           "--seed", str(case["seed"]), "--ticks", str(ticks), "--progress", str(progress)]
    for key in ("credits", "difficulty", "opponents", "per_frame", "units"):
        cmd.extend(["--" + key.replace("_", "-"), str(config[key])])
    cmd.extend(["--profile-receipt", "--economy-receipt"])
    if profile == "original":
        cmd += ["--original-ai", "1"]
    if replay_path is not None:
        cmd += ["--replay-out", str(replay_path)]
    return cmd


def assess(text, plan, exit_code, wall_limit=False, launch_error=None):
    # A capped observation prefix is NOT a draw or defeat. Log protocol and
    # native candidate identity are kept separate from outcome.
    headers = HEADER.findall(text)
    case, ticks = plan["case"], plan["ticks"]
    header_ok = len(headers) == 1 and (
        headers[0][0], int(headers[0][1], 0), int(headers[0][2]), int(headers[0][3])
    ) == (case["map"], case["seed"], ticks, plan["config"]["per_frame"])
    candidates = sorted(set(re.findall(r"auto play: skylyn_revision tick=\d+ candidate=(AP-\d+)\b", text)))
    profiles = re.findall(r"^autoplay-match: ai_profile house=\S+ human=false profile=(Original|Vera) difficulty=(\w+)\b", text, re.M)
    rules = sorted(set(re.findall(r"^autoplay-match: profile_rules rules_hash=([0-9a-fA-F]{16})\b", text, re.M)))
    # The historical AP022 profile is unknown. "default" is an explicit
    # selection of the binary default, NOT asserted to be the older profile.
    profile_ok = len(profiles) == 1 and profiles[0][1].lower() == plan["config"]["difficulty"]
    if plan["profile"] == "original":
        profile_ok = profile_ok and profiles[0][0] == "Original"
    expected = plan["environment"]
    flag_checks = {}
    for key, pat in [
        ("AUTOPLAY_SKYLYN_AP023", r"auto play: skylyn_policy tick=\d+ strategic_projects=(true|false)\b"),
        ("AUTOPLAY_SKYLYN_AP024", r"auto play: skylyn_advantage_policy tick=\d+ enabled=(true|false)\b"),
        ("AUTOPLAY_SKYLYN_AP028", r"auto play: skylyn_tempo_policy tick=\d+ enabled=(true|false)\b"),
        ("AUTOPLAY_SKYLYN_AP027", r"auto play: skylyn_combat_value_policy tick=\d+ enabled=(true|false)\b"),
        ("AUTOPLAY_SKYLYN_AP026", r"auto play: skylyn_commitment_policy tick=\d+ enabled=(true|false)\b"),
        ("AUTOPLAY_SKYLYN_AP025", r"auto play: skylyn_opportunity_policy tick=\d+ enabled=(true|false)\b"),
        ("AUTOPLAY_BARRACKS_FIRST", r"auto play: ap020_revision [^\n]*\bbarracks_first=(true|false)\b"),
    ]:
        if key == "AUTOPLAY_SKYLYN_AP028" and plan["candidate"] != "AP-028":
            continue
        if key == "AUTOPLAY_SKYLYN_AP027" and plan["candidate"] not in ("AP-027", "AP-028"):
            continue
        if key == "AUTOPLAY_SKYLYN_AP026" and plan["candidate"] not in ("AP-026", "AP-027", "AP-028"):
            continue
        if key == "AUTOPLAY_SKYLYN_AP025" and plan["candidate"] == "AP-024":
            continue
        values = set(re.findall(pat, text))
        enabled = expected.get(key) == "1" and (key != "AUTOPLAY_SKYLYN_AP027" or expected.get("AUTOPLAY_SKYLYN_AP026") != "0")
        if key == "AUTOPLAY_SKYLYN_AP028":
            enabled = enabled and expected.get("AUTOPLAY_SKYLYN_AP027") != "0" and expected.get("AUTOPLAY_SKYLYN_AP026") != "0"
        flag_checks[key] = expected.get(key) in ("0", "1") and values == {"true" if enabled else "false"}
    ends = END.findall(text)
    terminal_tick = int(ends[0][1]) if len(ends) == 1 else None
    native_terminal = ends[0][0] if len(ends) == 1 else None
    if launch_error:
        status = "launch_error"
    elif wall_limit:
        status = "wall_limit"
    elif exit_code != 0:
        status = "process_error"
    elif not header_ok or len(ends) != 1 or terminal_tick is None or not 0 <= terminal_tick <= ticks:
        status = "protocol_error"
    elif native_terminal == "timeout":
        status = "probe_limit" if terminal_tick == ticks else "protocol_error"
    else:
        status = native_terminal
    samples = []
    malformed_samples = 0
    for line in text.splitlines():
        if line.startswith("autoplay-match: economy_sample "):
            try:
                sample = json.loads(line[len("autoplay-match: economy_sample "):])
                tick = sample["tick"]
                if type(tick) is not int or tick < 0:
                    raise ValueError("invalid tick")
                samples.append(tick)
            except (ValueError, KeyError, TypeError):
                malformed_samples += 1
    opening = next((list(map(int, row)) for row in CENSUS.findall(text) if row[0] == "0"), None)
    sample_ok = (bool(samples) and samples[0] == 0 and samples[-1] == terminal_tick
                 and all(b > a for a, b in zip(samples, samples[1:]))
                 and malformed_samples == 0)
    valid = (header_ok and candidates == [plan["candidate"]] and profile_ok and len(rules) == 1
             and all(flag_checks.values()) and opening is not None and sample_ok)
    return dict(status=status, eligible_for_review=bool(valid and status in {"probe_limit", "won", "lost"}),
                opening_census=opening, economy_sample_ticks=samples, economy_sample_ticks_ok=sample_ok,
                native_terminal=native_terminal, terminal_tick=terminal_tick, header_ok=header_ok,
                observed_candidate=candidates, expected_candidate=plan["candidate"],
                observed_profile=profiles, profile_ok=bool(profile_ok), observed_rules_hash=rules,
                policy_checks=flag_checks, exit_code=exit_code, launch_error=launch_error,
                note="probe_limit is an observed prefix and is not a loss, draw, or win")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="list checked historical cases")
    parser.add_argument("--case", type=int, help="one seed from --list")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--ra2-dir", type=Path)
    parser.add_argument("--profile", choices=["default", "original"], help="explicitly choose profile; default is not historical identity")
    parser.add_argument("--candidate", default="AP-028")
    parser.add_argument("--ticks", type=int, help="short review cap; omitting uses per-case suggestion")
    parser.add_argument("--progress", type=int, default=300)
    parser.add_argument("--barracks-first", choices=["0", "1"], default="0")
    parser.add_argument("--ap028", choices=["0", "1"], default="1")
    parser.add_argument("--ap027", choices=["0", "1"], default="1")
    parser.add_argument("--ap026", choices=["0", "1"], default="1")
    parser.add_argument("--ap025", choices=["0", "1"], default="1")
    parser.add_argument("--ap024", choices=["0", "1"], default="1")
    parser.add_argument("--run-dir", type=Path, help="execute; new directory only; omit to print plan")
    parser.add_argument("--wall-seconds", type=int, default=600)
    parser.add_argument("--replay", action="store_true", help="native default only; explicit Original is incompatible")
    parser.add_argument("--source-head", default=None, help="optional self-reported exact source commit")
    a = parser.parse_args(argv)
    data = json.loads(CASES.read_text(encoding="utf-8"))
    cases = {c["seed"]: c for c in data["cases"]}
    if a.list:
        for c in cases.values():
            print(f'{c["seed"]}: {c["map"]} {c["local"]}/{c["opponent"]} {c["group"]} probe={c["suggested_probe_ticks"]} prior={c["historical_outcome"]}@{c["historical_terminal_tick"]}')
        return 0
    if a.case not in cases or a.binary is None or a.ra2_dir is None or a.profile is None:
        parser.error("provide --case from --list, --binary, --ra2-dir and --profile")
    case = cases[a.case]
    ticks = case["suggested_probe_ticks"] if a.ticks is None else a.ticks
    if min(ticks, a.progress, a.wall_seconds) <= 0:
        parser.error("ticks, progress and wall-seconds must be positive")
    if not re.fullmatch(r"AP-\d+", a.candidate):
        parser.error("candidate must match AP-<number>")
    if a.replay and (a.run_dir is None or a.profile == "original"):
        parser.error("--replay requires --run-dir and --profile default")
    run_dir = a.run_dir.resolve() if a.run_dir else None
    binary, ra2 = a.binary.resolve(), a.ra2_dir.resolve()
    env = {**os.environ, "RUST_LOG": "info", "AUTOPLAY_SKYLYN_AP023": "1",
           "AUTOPLAY_SKYLYN_AP025": a.ap025, "AUTOPLAY_SKYLYN_AP024": a.ap024, "AUTOPLAY_BARRACKS_FIRST": a.barracks_first}
    if a.candidate == "AP-028":
        env["AUTOPLAY_SKYLYN_AP028"] = a.ap028
    else:
        env.pop("AUTOPLAY_SKYLYN_AP028", None)
    if a.candidate in ("AP-027", "AP-028"):
        env["AUTOPLAY_SKYLYN_AP027"] = a.ap027
    else:
        env.pop("AUTOPLAY_SKYLYN_AP027", None)
    if a.candidate in ("AP-026", "AP-027", "AP-028"):
        env["AUTOPLAY_SKYLYN_AP026"] = a.ap026
    else:
        env.pop("AUTOPLAY_SKYLYN_AP026", None)
    env.pop("VERA20K_TRACE", None)
    cmd = command(binary, ra2, case, data["config"], ticks, a.progress, a.profile,
                  run_dir / "replay.json" if a.replay else None)
    plan = dict(case=case, config=data["config"], candidate=a.candidate, profile=a.profile,
                ticks=ticks, progress=a.progress, wall_seconds=a.wall_seconds, command=cmd,
                source_head_reported=a.source_head,
                environment={k: v for k, v in sorted(env.items()) if k.startswith(("AUTOPLAY_", "VERA20K_")) or k == "RUST_LOG"},
                evidence_scope="manual diagnosis; no benchmark win-rate inference")
    if run_dir is None:
        print(json.dumps(plan, ensure_ascii=False, indent=2))
        return 0
    if not binary.is_file() or not ra2.is_dir():
        parser.error("binary and retail directory must exist")
    run_dir.mkdir(parents=True, exist_ok=False)
    plan["binary_sha256"] = sha(binary)
    write_json(run_dir / "run.json", plan)
    log = run_dir / "match.log"
    start = time.monotonic()
    code, capped, error = None, False, None
    with log.open("xb") as f:
        try:
            proc = subprocess.run(cmd, env=env, stdout=f, stderr=subprocess.STDOUT, timeout=a.wall_seconds)
            code = proc.returncode
        except subprocess.TimeoutExpired:
            capped = True
        except OSError as e:
            error = str(e)
    result = assess(log.read_text(encoding="utf-8", errors="replace"), plan, code, capped, error)
    result.update(seconds=round(time.monotonic()-start,3), log_sha256=sha(log))
    replay = run_dir / "replay.json"
    result["replay_sha256"] = sha(replay) if replay.is_file() else None
    # No claim of actual determinism verification just because a replay exists.
    write_json(run_dir / "result.json", result)
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0 if result["eligible_for_review"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
