"""Verify the S18 pointer proposal and historical Git bytes without changing files."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
REGISTER = "docs/completion/execution/register-v1.json"
BASE = "73bbc76801636477ba9f01fb50a83ba83a2bea99"


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def historical_hashes(revision, paths):
    """Read blobs from the named commit, never from the current checkout."""
    paths = sorted(set(paths))
    query = "".join(f"{revision}:{p}\n" for p in paths).encode()
    raw = subprocess.check_output(["git", "cat-file", "--batch"], cwd=ROOT, input=query)
    result = {}
    offset = 0
    for path in paths:
        end = raw.index(b"\n", offset)
        header = raw[offset:end].split()
        require(len(header) == 3 and header[1] == b"blob", f"Missing {revision}:{path}")
        offset = end + 1
        size = int(header[2])
        result[path] = digest(raw[offset:offset+size])
        offset += size + 1
    require(offset == len(raw), "Unexpected Git output")
    return result


def references(value):
    if isinstance(value, list):
        for item in value:
            yield from references(item)
    if isinstance(value, dict):
        if set(value) == {"path", "sha256"}:
            yield value["path"], value["sha256"]
        for item in value.values():
            yield from references(item)


def frozen_packets():
    for path in ("2026-12-20-cycle/proposal-v1.json", "2026-12-20-cycle/verify.py",
                 "2026-12-20-review/packet.json", "2026-12-20-review/check.py"):
        artifact = HERE.parent / path
        require(artifact.read_bytes() == git("show", BASE+":"+str(artifact.relative_to(ROOT))),
                "Historical packet changed")
    # Recompute the historical input manifest, without accepting a newer
    # checkout as a replacement for the original proposal or its verifier.
    cycle = json.loads((HERE.parent / "2026-12-20-cycle/proposal-v1.json").read_bytes())
    source = cycle["source"]
    require(git("rev-parse", source+"^{tree}").decode().strip() == cycle["tree"], "Cycle tree")
    paths = git("ls-tree", "-r", "--name-only", source, "--", *cycle["input_roots"]).decode().splitlines()
    hashes = historical_hashes(source, paths)
    manifest = "".join(f"{h}  {p}\n" for p, h in hashes.items()).encode()
    require(len(hashes) == cycle["input_count"] and digest(manifest) == cycle["input_sha256"], "Cycle inputs")
    require(digest(git("show", source+":"+REGISTER)) == cycle["register_sha256"], "Cycle register")
    print("Historical cycle manifest", source, len(hashes))

    packet = json.loads((HERE.parent / "2026-12-20-review/packet.json").read_bytes())
    paths = {"tools/check_completion_execution.py",
             "docs/completion/execution/evidence/2026-12-20-studio/check-profile-scope.py"}
    paths.update(v["path"] for v in packet["suites"].values())
    for row in packet["gaps"].values():
        paths.update(row["sources"] + row["artifacts"])
    prior = historical_hashes(packet["studio_revision"], paths | {REGISTER})
    review = historical_hashes(packet["review_revision"], paths | {REGISTER})
    require(len(paths) == 35 and prior == review and review[REGISTER] == packet["register_sha256"], "Gap packet")
    print("Historical sixteen-gap sources", packet["studio_revision"], packet["review_revision"], len(paths))


def observations(runs, engine):
    data = json.loads((HERE / "observations.json").read_bytes())
    fixture = json.loads((ROOT / "specimen-studio/conformance/score-work-v1.json").read_bytes())
    expected = {case["name"]: case["expected"] for case in fixture["cases"]}
    require(len(expected) == 11 and fixture["version"] == 1, "Fixture scope")
    require(data["corrected"]["engine_sha256"] == engine, "Wrong current scorer")
    old = data["instrumented_baseline"]["rows"]
    new = data["corrected"]["rows"]
    require(new == expected and set(old) == set(new), "Observation identity mismatch")
    for key, values in new.items():
        prior = old[key]
        require(len(values) == len(prior) == 10 and prior[:2]+prior[3:] == values[:2]+values[3:],
                f"Changed non-scoring observation in {key}")
        require(prior[2] - values[2] in (0, 1), f"Unexpected score delta in {key}")
    for stage, voting in (("instrumented_baseline", 10), ("corrected", 2)):
        case = data[stage]
        totals = [sum(c) for c in zip(*case["rows"].values())]
        require(totals == case["totals"] == [12,12,voting,0,9,3,2,12,12,8], "Observation totals")
        if runs:
            require(set(case["logs"]) == {"native", "wasm"}, "Missing host")
            for receipt in case["logs"].values():
                require(re.fullmatch(r"[0-9]{8}-[0-9]{6}-[0-9]+\.log", receipt["name"]), "Run name")
                raw = (runs / receipt["name"]).read_bytes()
                require(digest(raw) == receipt["sha256"], "Receipt changed")
                rows = re.findall(r"score-work-v1 ([a-z-]+) (\[.*\])", raw.decode())
                require(len(rows) == 11 and {k: json.loads(v) for k, v in rows} == case["rows"],
                        "Receipt and observations differ")
    print("Text score calls 22 -> 14, voting visits 12, votes 8",
          "(four receipts checked)" if runs else "(local receipts omitted)")


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--before", action="store_true", help="Expect the original register during review")
    args.add_argument("--runs", type=Path, help="Check the four local crew logs if available")
    mode = args.parse_args()
    proposal = json.loads((HERE / "reference-delta.json").read_bytes())
    require(proposal["base"] == BASE, "Unexpected base")
    old = git("show", BASE+":"+REGISTER)
    require(digest(old) == proposal["registerBefore"], "Historical register digest")
    prior = json.loads(old)
    refs = set(references(prior["requirements"]))
    originals = historical_hashes(BASE, [p for p, _ in refs])
    require(len(refs) == 332 and set(originals.items()) == refs, "Historical row input mismatch")
    print("Historical row inputs", BASE, len(originals))
    frozen_packets()
    source = proposal["source"]
    require(originals[source] == proposal["before"], "Unexpected previous engine")
    require(digest((ROOT/source).read_bytes()) == proposal["after"], "Unexpected current engine")
    pointers = {}
    for i, row in enumerate(prior["requirements"]):
        for prefix, section in (("implementation", row["implementation"]),
                                ("reconciliation/inspected", row["reconciliation"]["inspected"])):
            for j, ref in enumerate(section["references"]):
                if ref["path"] == source:
                    pointers[f"/requirements/{i}/{prefix}/references/{j}/sha256"] = row["id"]
    require(len(pointers) == 69 and len(set(pointers.values())) == 47 and
            pointers == proposal["pointers"], "Unexpected pointer set")
    actual = (ROOT / REGISTER).read_bytes()
    if mode.before:
        require(actual == old, "Register changed before review")
    else:
        require(digest(actual) == proposal["registerAfter"], "Unexpected register digest")
        after = proposal["after"].encode()
        require(actual.count(after) == len(pointers) and
                actual.replace(after, proposal["before"].encode()) == old,
                "Unexpected bytes outside reviewed identities")
    print("Engine references", len(pointers), "original" if mode.before else "refreshed", "no promotion")
    observations(mode.runs, proposal["after"])


if __name__ == "__main__":
    main()
