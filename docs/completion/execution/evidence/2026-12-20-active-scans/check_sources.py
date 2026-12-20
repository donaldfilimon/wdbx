"""Check the exact CH26 §20.6 source delta. Never update a reference."""
import hashlib
import json
from pathlib import Path
import runpy
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
BASE = "a77bb606d41ac7d51a625126ac2a58c661f8624a"
REGISTER = "docs/completion/execution/register-v1.json"
OTHER = {
    "native/specimen-core/src/host.rs": "acbf489cbe9bbaecce9913f7a347dd761024ee81683518ac74d95e842b9a9e51",
    "native/specimen-core/src/scheduler/comparisons.rs": "e11c611e35b5ef5546f1fe8c7cb033cdc54357e86cc0238a36fffb6ec635c919",
    "src-tauri/src/main.rs": "4394896d49b680ac3918a9340767e5fe2231f85b846f8085f3db296bdec03356",
    "tests/worker-probe.js": "a751ea7377baa6ab2b7eebc44d41cb91e10e8bb8368ef1fda71b9981d9dcc22a",
    "tests/worker-transport.e2e.mjs": "163514912e1c1bb698cfcd8433183de9908e33fa7c1f16b79673d6547a7aec8a",
}


def check(condition, detail):
    if not condition:
        raise SystemExit(detail)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def main():
    evidence = str(HERE.parent.relative_to(ROOT))
    changed = git("diff", "--name-only", BASE, "--", "crates", "Cargo.toml", "Cargo.lock",
                  evidence, ":(exclude)" + str(HERE.relative_to(ROOT)))
    check(not changed, "Historical packet or substrate drift")
    old = runpy.run_path(str(HERE.parent / "2026-12-20-s18" / "check_sources.py"))
    old["frozen_packets"]()
    before = git("show", BASE + ":" + REGISTER)
    historical = json.loads(before)["requirements"]
    refs = set(old["references"](historical))
    actual = old["historical_hashes"](BASE, [path for path, _ in refs])
    check(len(refs) == 332 and refs == set(actual.items()), "Prior input mismatch")
    raw = (HERE / "reference-delta.json").read_bytes()
    check(sha(raw) == "4cedc9909a338d08fd1a52d0170b0636adbde02c01455e112654fa1535b2cee5",
          "Wrong reviewed pointer list")
    delta = json.loads(raw)
    check(BASE == delta["base"] and sha(before) == delta["registerBefore"], "Wrong prior register")
    after = (ROOT / REGISTER).read_bytes()
    check(sha(after) == delta["registerAfter"], "Current register does not match the approved update")
    restored = after
    count = 0
    for path, entry in delta["sources"].items():
        check(actual[path] == entry["before"], path)
        check(sha((ROOT / path).read_bytes()) == entry["after"], path)
        count += len(entry["pointers"])
        for pointer, claim in entry["pointers"].items():
            _, _, index, *fields, key = pointer.split("/")
            record = historical[int(index)]
            check(record["id"] == claim and key == "sha256", pointer)
            for field in fields:
                record = record[int(field) if field.isnumeric() else field]
            check(record == {"path": path, "sha256": entry["before"]}, pointer)
        check(after.count(entry["after"].encode()) == len(entry["pointers"]), path)
        restored = restored.replace(entry["after"].encode(), entry["before"].encode())
    check(count == 119 and restored == before, "Non-pointer change")
    for path, expected in old["references"](json.loads(after)["requirements"]):
        check(sha((ROOT / path).read_bytes()) == expected, path)
    for path, expected in OTHER.items():
        check(sha((ROOT / "specimen-studio" / path).read_bytes()) == expected, path)
    print("332 historical row files, 119 SHA-only updates, five supporting files. No C0 change.")


if __name__ == "__main__":
    main()
