#!/usr/bin/env python3
"""Compare S27 native and WASM observations with an independent arithmetic replay."""

import argparse
import hashlib
import json
from pathlib import Path
import sys

LAYOUTS = ("CC", "CCCC", "CG", "GC", "CCG", "CGC", "GCC", "GCG", "CGCG", "GCCC")
SEEDS = (1, 2, 17, 42)
RULES = ("legacy", "current")
MARKER = b"s27-v1 "


def expected(rule, layout, seed):
    """Derive the expected sequence without using either kernel or its result table."""
    state = seed
    voters = "".join(dict.fromkeys(layout))
    before = [6, 5, 5]  # Calculate, Greeting, unselected Repeat
    after = before.copy()
    for voter in voters:
        # Use Python's unbounded integers, truncating at each 64-bit word.
        state ^= (state * 8192) % (2 ** 64)
        state ^= state // 128
        state ^= (state * 131072) % (2 ** 64)
        bit = 63 if rule == "legacy" else 31
        if (state // (2 ** bit)) % 2 == 0:
            after["CG".index(voter)] += 1
    hits = sum(after) - sum(before)
    return {
        "version": rule, "layout": layout, "seed": seed,
        "spans": 6 * len(layout) - 5, "green": layout, "order": voters,
        "from": before, "to": after, "next": max(1, state % (2 ** 32 - 1)),
        "message": f"{hits} of {len(voters)} contributors changed strength after independent coin flips.",
        "event": "feedback", "feedback": ["green"], "retries": ["Invalid"] * 3,
    }


def unique_fields(fields):
    value = dict(fields)
    if len(value) != len(fields):
        raise ValueError("Repeated field in S27 observation")
    return value


def canonical(value):
    return json.dumps(value, ensure_ascii=True, sort_keys=True, separators=(",", ":"), allow_nan=False)


def verify(rows):
    cases = {(rule, layout, seed): expected(rule, layout, seed)
             for rule in RULES for layout in LAYOUTS for seed in SEEDS}
    if not isinstance(rows, list) or len(rows) != len(cases):
        raise ValueError("S27 requires exactly 80 observations per host")
    seen = set()
    for index, row in enumerate(rows):
        if not isinstance(row, dict):
            raise ValueError(f"Invalid S27 observation at index {index}")
        key = row.get("version"), row.get("layout"), row.get("seed")
        if (type(key[0]) is not str or type(key[1]) is not str or type(key[2]) is not int
                or key not in cases or key in seen):
            raise ValueError(f"Unexpected or repeated S27 case at index {index}")
        if canonical(row) != canonical(cases[key]):
            raise ValueError(f"Unexpected S27 outcome for {key}")
        seen.add(key)
    ordered = sorted(rows, key=lambda r: (r["version"], r["layout"], r["seed"]))
    return hashlib.sha256(canonical(ordered).encode()).hexdigest()


def replay(path, host):
    raw = path.read_bytes()
    lines = raw.splitlines()
    positions = [i for i, line in enumerate(lines) if line.startswith(MARKER)]
    tag = b"s27-host " + host.encode()
    if (len(positions) != 1 or not positions[0] or lines[positions[0] - 1] != tag
            or [line for line in lines if line.startswith(b"s27-host ")] != [tag]):
        raise ValueError(f"Expected a single marked {host} observation")
    tail = lines[positions[0] + 1:]
    # A truncated export is not an observation of a completed test.
    if host == "native":
        ok = (any(b"green_repetition_uses_one_draw_per_distinct_voter_across_reopen" in line
                  for line in lines[:positions[0]]) and
              any(line.startswith(b"test result: ok. 1 passed; 0 failed; 0 ignored;") for line in tail))
    else:
        ok = (any(line.startswith(b"(pass) S27 green repetitions ") for line in tail)
              and any(line.strip() == b"0 fail" for line in tail))
    if not ok:
        raise ValueError(f"No successful {host} S27 test result after observations")
    rows = json.loads(lines[positions[0]][len(MARKER):], object_pairs_hook=unique_fields)
    digest = verify(rows)
    return {
        "log_sha256": hashlib.sha256(raw).hexdigest(),
        "projection_sha256": digest,
        "trials": len(rows),
        "selected_spans": sum(len(row["green"]) for row in rows),
        "contributors": sum(len(row["order"]) for row in rows),
        "refusals": sum(len(row["retries"]) for row in rows),
        "strength_changes": {
            rule: sum(sum(row["to"]) - sum(row["from"]) for row in rows if row["version"] == rule)
            for rule in RULES
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", required=True, type=Path)
    parser.add_argument("--wasm", required=True, type=Path)
    parser.add_argument("--profile", required=True, type=Path, help="New output directory")
    args = parser.parse_args()
    if args.profile.exists() or args.profile.is_symlink():
        parser.error("Choose a new --profile to preserve earlier results.")
    try:
        if args.native.samefile(args.wasm):
            parser.error("Supply separate native and WASM runs.")
        native = replay(args.native, "native")
        wasm = replay(args.wasm, "wasm")
    except (OSError, ValueError) as error:
        sys.exit(f"S27 verification failed. {error}")
    if native["projection_sha256"] != wasm["projection_sha256"]:
        sys.exit("S27 host observations disagree.")
    receipt = {
        "requirement": "S27", "scope": "local observations only",
        "verifier_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "native": native, "wasm": wasm,
    }
    args.profile.mkdir(mode=0o700)
    with (args.profile / "s27.json").open("x", encoding="utf-8") as stream:
        json.dump(receipt, stream, indent=2)
        stream.write("\n")
    print("S27 observations verified on both hosts.", canonical(receipt))


if __name__ == "__main__":
    main()
