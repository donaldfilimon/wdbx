"""Measure two isolated local workers on the frozen synthetic WDBX fixture.

Build the worker first. No network, user database, mutable oracle or regeneration
mode is supported. The full deterministic evaluation runs separately. Each worker
must reproduce its prefilter and eligible lists, top choice and disposition.
"""
from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CRATE = ROOT / "crates/abi-wdbx"
FIXTURES = CRATE / "tests/fixtures/retrieval-baseline"
CORPUS = FIXTURES / "corpus-v1.json"
EXPECTED = FIXTURES / "expected-metrics-v1.json"
PIN = "3e9e483d8e064c517590dde03af5a6e576f8b394d6458b86eb0b64567fb8b14b"
ARMS = {"vector": "baseline_output", "evidence": "candidate_output"}
FIELDS = ("family_id", "candidates_before_filter", "candidates", "top1", "disposition")
ROUNDS = 4


def require(condition: bool, why: str) -> None:
    if not condition:
        raise ValueError(why)


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def command(*args: str) -> str:
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def load_sample() -> dict:
    # Report aggregate contention only. Never save process names or arguments.
    compiler_count = 0
    compiler_cpu = 0.0
    for row in command("ps", "-A", "-o", "comm=", "-o", "%cpu=").splitlines():
        process, percent = row.rsplit(maxsplit=1)
        if Path(process.strip()).name in {"rustc", "clang", "clang++", "swift-frontend", "cc1", "lld"}:
            compiler_count += 1
            compiler_cpu += float(percent)
    return {
        "load_1m_5m_15m": list(os.getloadavg()),
        "compiler_processes": compiler_count,
        "compiler_cpu_percent": round(compiler_cpu, 1),
    }


def peak_bytes(maxrss: int, system: str) -> int:
    require(system in ("Darwin", "Linux") and maxrss > 0, "Unsupported peak RSS units")
    return maxrss if system == "Darwin" else maxrss * 1024


def worker(binary: Path, mode: str, profile: str) -> tuple[dict, int]:
    # wait4 returns resource usage for this child alone, avoiding a running
    # maximum of previously executed arms. Never combine the reference with it.
    with tempfile.TemporaryDirectory(prefix=profile + "-") as root:
        with tempfile.TemporaryFile(dir=root) as output:
            pid = os.posix_spawn(
                str(binary),
                [str(binary), mode],
                {"TMPDIR": root, "LC_ALL": "C"},
                file_actions=[(os.POSIX_SPAWN_DUP2, output.fileno(), 1)],
            )
            try:
                _, status, usage = os.wait4(pid, 0)
            except BaseException:
                # Reap this run's child before disposing its private store.
                try:
                    os.kill(pid, 15)
                    os.wait4(pid, 0)
                except (ProcessLookupError, ChildProcessError):
                    pass
                raise
            require(os.waitstatus_to_exitcode(status) == 0, f"{mode} worker failed")
            output.seek(0)
            reply = json.load(output)
            require(reply["mode"] == mode and not reply["debug_assertions"], "Wrong worker or build")
            return reply["result"], peak_bytes(usage.ru_maxrss, platform.system())


def distribution(values: list[int]) -> dict:
    """Nearest ranks on observed integers. No interpolation."""
    require(values and all(type(x) is int and x > 0 for x in values), "No valid samples")
    ordered = sorted(values)
    return {
        "count": len(values),
        "min": ordered[0],
        **{f"p{q}": ordered[math.ceil(len(values) * q / 100) - 1] for q in (50, 95, 99)},
        "max": ordered[-1],
    }


def check_reference(reference: dict, expected: dict) -> None:
    require(reference["measurement"] == expected["measurement"], "Frozen measurement changed")
    require(reference["outcome"] == expected["outcome"], "Frozen outcome changed")
    require(reference["state_hash_before"] == reference["state_hash_after"], "Reference mutated ledger")
    require(reference["protocol_digest"] == expected["corpus_sha256"], "Different corpus")
    baseline = reference["baseline_output"]
    candidate = reference["candidate_output"]
    require(len(baseline) == len(candidate) == 12, "Incomplete family list")
    require(len({row["family_id"] for row in baseline}) == len(baseline), "Repeated family")
    for a, b in zip(baseline, candidate):
        require(a["family_id"] == b["family_id"], "Different query family")
        for key, size in (("candidates_before_filter", 12), ("candidates", 11)):
            require(len(a[key]) == len(set(a[key])) == size and a[key] == b[key], "Different eligible records")


def check_trial(trial: dict, mode: str, reference: dict) -> None:
    require(trial["ledger"] == reference["state_hash_before"], "Different ledger")
    require(trial["corpus"] == reference["protocol_digest"], "Different corpus")
    require(trial["warmups"] == 2 and trial["repetitions"] == 20, "Unexpected sample count")
    expected = [{k: row[k] for k in FIELDS} for row in reference[ARMS[mode]]]
    require(trial["answers"] == expected, f"{mode} result differs from evaluation::run")
    require(len(trial["samples_ns"]) == len(expected), "Missing samples")
    for samples in trial["samples_ns"]:
        require(len(samples) == trial["repetitions"], "Incomplete repetitions")
        distribution(samples)
    require(set(trial["setup"]) == {"load_ns", "ledger_ns", "projection_ns", "index_ns"}, "Missing phase")
    distribution(list(trial["setup"].values()))


def summarize(trials: list[dict], mode: str) -> dict:
    arm = [trial for trial in trials if trial["arm"] == mode]
    require(len(arm) == ROUNDS, "Missing matched trial")
    return {
        "query_ns": distribution([x for t in arm for family in t["samples_ns"] for x in family]),
        "setup_ns": {
            key: distribution([t["setup"][key] for t in arm])
            for key in arm[0]["setup"]
        },
        "worker_peak_rss_bytes": distribution([t["peak_rss_bytes"] for t in arm]),
    }


def measure(binary: Path, profile: str) -> dict:
    require(platform.system() in ("Darwin", "Linux"), "Requires macOS or Linux wait4")
    require(re.fullmatch(r"[a-z0-9_-]{1,40}", profile) is not None, "Use a disposable profile label")
    require(digest(EXPECTED) == PIN, "Frozen expectation changed")
    expected = json.loads(EXPECTED.read_bytes())
    require(digest(CORPUS) == expected["corpus_sha256"], "Frozen corpus changed")
    paths = [
        Path(__file__).resolve(), CRATE / "examples/paired_retrieval.rs",
        CRATE / "src/evaluation/harness.rs", CRATE / "src/evaluation/constitution.rs",
        CRATE / "src/index.rs", CORPUS, EXPECTED, ROOT / "Cargo.lock",
    ]
    inputs = {str(p.relative_to(ROOT)): digest(p) for p in paths}
    identity = digest(binary)
    reference, _ = worker(binary, "reference", profile)
    check_reference(reference, expected)
    trials = []
    for pair in range(ROUNDS):
        order = list(ARMS) if pair % 2 == 0 else list(reversed(ARMS))
        for mode in order:
            before = load_sample()
            trial, peak = worker(binary, mode, profile)
            after = load_sample()
            check_trial(trial, mode, reference)
            trials.append({
                "pair": pair + 1, "arm": mode, "setup": trial["setup"],
                "peak_rss_bytes": peak, "load_before": before, "load_after": after,
                "samples_ns": trial["samples_ns"],
            })
    require(identity == digest(binary), "Worker changed during run")
    require(all(digest(ROOT / key) == value for key, value in inputs.items()), "Input changed during run")
    return {
        "schema": "wdbx.local-paired-retrieval.v1",
        "provenance": "measured",
        "utc": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "source_base": command("git", "rev-parse", "HEAD"),
        "inputs_sha256": inputs,
        "release_binary_sha256": identity,
        "host": {
            "system": platform.system(), "release": platform.release(),
            "machine": platform.machine(), "cpus": os.cpu_count(),
            "cpu": command("sysctl", "-n", "machdep.cpu.brand_string")
            if platform.system() == "Darwin" else platform.processor(),
            "rustc": command("rustc", "--version"), "python": platform.python_version(),
        },
        "method": {
            "quality": "evaluation::run exactly matched the pinned synthetic measurement",
            "arms": {"vector": "highest cosine after the shared filter", "evidence": "eligible canonical tier then cosine and record ID"},
            "setup": "Both workers materialize the same canonical projection once, including the vector baseline for shared eligibility.",
            "parity": "each family, prefilter and eligible IDs in order, top1, disposition, corpus and ledger identity",
            "timed": "query conversion, ExactIndex search, common receipt and scope filtering, top-1 selection and result allocation",
            "excluded": "startup, loading, ledger construction, canonical projection, index construction, IPC, serialization and comparison",
            "peak": "wait4 whole worker peak RSS including setup, queries and output; excludes Python and reference processes",
            "sample_order": "two warm passes then twenty measured passes rotating family order; fresh process per arm; alternating pair order",
            "quantiles": "nearest rank; raw arrays grouped by family in family_ids order",
            "limits": "Synthetic small local corpus on shared hardware. No throughput, production, training or efficacy claim.",
        },
        "ledger_digest": reference["state_hash_before"],
        "family_ids": [row["family_id"] for row in reference["baseline_output"]],
        "quality": reference["measurement"]["arms"],
        "summary": {mode: summarize(trials, mode) for mode in ARMS},
        "trials": trials,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", required=True, help="Disposable profile label")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/examples/paired_retrieval")
    parser.add_argument("--output", type=Path, help="New JSON file, refuses to overwrite")
    args = parser.parse_args()
    if args.output and args.output.exists():
        parser.error("Choose a new output file")
    result = measure(args.binary.resolve(strict=True), args.profile)
    if args.output:
        with args.output.open("x", encoding="utf-8") as dest:
            json.dump(result, dest, indent=2, allow_nan=False)
            dest.write("\n")
        print(json.dumps(result["summary"], sort_keys=True))
    else:
        json.dump(result, sys.stdout, indent=2, allow_nan=False)
        print()


if __name__ == "__main__":
    main()
