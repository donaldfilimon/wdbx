"""Read-only S37 identity check. Optional replay logs are local observations."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
BASE = "ca89b66fd59f6211651f879107cfd710951ba9bd"
REGISTER = "docs/completion/execution/register-v1.json"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def prior(path):
    return subprocess.check_output(["git", "show", BASE + ":" + path], cwd=ROOT)


def check_sources():
    # Check the preceding packet against its own commit before reading its
    # Git input manifest functions. Keep its revision-specific gate intact.
    packet = HERE.parent / "2026-12-20-s18"
    for name in ("README.md", "check_sources.py", "observations.json", "reference-delta.json"):
        p = packet / name
        require(prior(str(p.relative_to(ROOT))) == p.read_bytes(), f"Changed S18 file {name}")
    old = runpy.run_path(str(packet / "check_sources.py"))
    old["frozen_packets"]()
    delta = json.loads((HERE / "reference-delta.json").read_bytes())
    original = prior(REGISTER)
    current = (ROOT / REGISTER).read_bytes()
    require(delta["base"] == BASE and sha(original) == delta["registerBefore"], "Unexpected base")
    require(sha(current) == "8c36805bb7101af58bfec3c63505655c44451174b2f45eb5e9530c57b6190ee1"
            == delta["registerAfter"], "Unexpected current register")
    refs = set(old["references"](json.loads(original)["requirements"]))
    historical = old["historical_hashes"](BASE, [path for path, _ in refs])
    require(len(refs) == 332 and refs == set(historical.items()), "Historical row inputs")
    path = delta["source"]
    require(historical[path] == delta["before"] and sha((ROOT / path).read_bytes()) == delta["after"],
            "Unexpected engine bytes")
    previous = json.loads((packet / "reference-delta.json").read_bytes())
    require(previous["pointers"] == delta["pointers"] and len(delta["pointers"]) == 69,
            "Unexpected pointer set")
    require(current.count(delta["after"].encode()) == 69 and
            current.replace(delta["after"].encode(), delta["before"].encode()) == original,
            "Changes outside the reviewed identities")
    print("S18 packet unchanged. Historical row inputs 332. Current engine references 69.")


def compare(receipts):
    fixture = json.loads((ROOT / "specimen-studio/conformance/idle-sample-v1.json").read_bytes())
    require(fixture["version"] == 1 and len(fixture["expected"]) == 4, "Fixture shape")
    for path, marker in zip(receipts, ("test result: ok.", "2 pass", "cold-studio-v1 seeded maintenance 4")):
        text = path.read_text()
        rows = re.findall(r"s37-replay-v1 (\[.*\])", text)
        require(marker in text and len(rows) == 1 and json.loads(rows[0]) == fixture["expected"],
                f"Unexpected observations in {path.name}")
    print("Desktop, WASM and Chrome each matched all four committed seed and lineage rows.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipts", nargs=3, type=Path, metavar=("DESKTOP", "WASM", "CHROME"))
    args = parser.parse_args()
    check_sources()
    if args.receipts:
        compare(args.receipts)
