"""Check the CH26 cross-reference and, optionally, matching local output."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
STUDIO = ROOT / "specimen-studio"
REVISION = "cf07006b59132770169a75faf25ad3010e7549da"
REPORT = "86365acd0d1318fba4121283cd1dc72a651134f2a0e386ece2fb4cadf0961b25"
CASE = "ch26_s43_pins_survive_rolling_overwrite_refusal_and_reopen"
MARKER = "history-window-v1 "


def require(ok, detail):
    if not ok:
        raise ValueError(detail)


def verify_sources():
    # Refuse drift instead of implicitly transferring these results to newer hosts.
    paths = ["specimen-studio", "Cargo.toml", "Cargo.lock", "crates",
             "docs/completion/sources/studio.md",
             "docs/completion/execution/register-v1.json"]
    git = ["git", "-C", str(ROOT)]
    changed = subprocess.check_output(git + ["diff", "--name-only", REVISION, "--", *paths])
    extra = subprocess.check_output(git + ["ls-files", "-o", "--exclude-standard", "--", *paths])
    require(not changed and not extra, f"source differs from {REVISION}: {changed + extra!r}")
    frozen = ROOT / "docs/completion/sources/studio.md"
    live = STUDIO / "public/WDBX-Specimen-Architecture-Specification.md"
    require(frozen.read_bytes() == live.read_bytes(), "Studio specification drift")
    section = frozen.read_text().split("## 26. Source coverage map\n", 1)[1]
    rows = re.findall(r"^\| (.+?) \| (.+?) \|$", section, re.M)[1:]
    require(len(rows) == 29, "wrong CH26 source table")
    return rows


def crosswalk(report, rows):
    narrative, index = report.split("\n## Test index\n")
    references = {}
    for line in index.splitlines():
        if not line.startswith("| `"):
            continue
        match = re.fullmatch(
            r"\| `(\w+)` \| \[(specimen-(?:core|kernel|wasm)/(?:src|tests)/[\w/]+\.rs)\]"
            r"\(\.\./\.\./\.\./\.\./\.\./specimen-studio/native/\2#L(\d+)\) \| `([\w:]+)` \|",
            line,
        )
        require(match, f"invalid link: {line}")
        key, path, number, test = match.groups()
        lines = (STUDIO / "native" / path).read_text().splitlines()
        function = test.split("::")[-1]
        i = int(number) - 1
        require(0 < i < len(lines) and lines[i - 1].strip() == "#[test]"
                and lines[i].strip() == f"fn {function}() {{", f"wrong test target for {key}")
        crate, kind, name = path.split("/", 2)
        suite = crate.replace("-", "_") if kind == "src" else Path(name).stem
        require(key not in references and (suite, test) not in references.values(),
                f"duplicate reference: {key}")
        references[key] = (suite, test)

    blocks = narrative.split("\n### ")[1:]
    require(len(blocks) == len(rows), "missing or extra block")
    used = set()
    for n, (block, (title, place)) in enumerate(zip(blocks, rows), 1):
        heading, location, checks = block.strip().split("\n\n")
        require(heading == f"{n}. {title}" and location.startswith(place + " · "),
                f"source block {n} differs")
        names = location.split(" · ")[1].split(", ")
        require(all(re.fullmatch(r"`\w+`", alias) for alias in names),
                f"missing test reference for {n}")
        used.update(alias[1:-1] for alias in names)
        fields = checks.splitlines()
        labels = ["Observed", "Boundary", "Negative", "Open"]
        require(len(fields) == 4 and all(
            line.startswith(f"- **{label}** ") and line.split("** ")[-1].strip()
            for label, line in zip(labels, fields)
        ), f"incomplete evidence or omitted limitation in block {n}")
    require(used == references.keys(), f"unresolved test index: {used ^ references.keys()}")
    require(hashlib.sha256(report.encode()).hexdigest() == REPORT,
            "reviewed narrative or test association changed")
    return references


def suites(log):
    require("test result: FAILED" not in log, "failed native suite")
    result = {}
    for chunk in re.split(r"(?m)^\s*Running ", log)[1:]:
        header, _, body = chunk.partition("\n")
        heading = re.fullmatch(
            r"(tests/\w+\.rs|unittests src/\w+\.rs) \(.*/deps/(\w+)-[0-9a-f]+\)", header
        )
        if not heading:
            continue
        file, suite = heading.groups()
        if file.startswith("tests/"):
            require(Path(file).stem == suite, "cargo suite and executable differ")
        if file == "unittests src/main.rs":
            continue
        require(suite not in result, "duplicate native suite")
        section, separator, _ = body.partition("\ntest result: ok.")
        require(separator and "; 0 failed;" in body, f"incomplete native suite: {suite}")
        result[suite] = section
    return result


def verify_native(references, log):
    found = suites(log)
    for alias, (suite, test) in references.items():
        passes = found.get(suite, "").splitlines().count(f"test {test} ... ok")
        require(passes == 1, f"missing or duplicate exact pass: {alias} ({suite}::{test})")


def verify_history(native, chrome):
    fixture = json.loads((STUDIO / "conformance/history-window-v1.json").read_text())
    expected = [step[2] for session in fixture["sessions"] for step in session]
    result = MARKER + json.dumps(expected, separators=(",", ":"))
    suite = suites(native).get("history_window", "")
    require(native.count(MARKER) == 1 and f"test {CASE} ... {result}\nok\n" in suite,
            "wrong native history output")
    lines = chrome.splitlines()
    require(len(lines) == 4 and lines[-1] == result, "wrong Chrome history output")
    for n, line in enumerate(lines[:-1]):
        require(re.fullmatch(rf"cold-studio-v1 window {n} [\d.]+", line),
                "missing or reordered Chrome session")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipts", nargs=3, type=Path, metavar=("SUITE", "HISTORY", "CHROME"))
    args = parser.parse_args()
    rows = verify_sources()
    report = (HERE / "README.md").read_text().split("\n## Reproduce\n")[0]
    index = crosswalk(report, rows)
    print(f"{REVISION}: {len(rows)} source blocks and {len(index)} named native checks")
    if args.receipts:
        full, history, chrome = [path.read_text() for path in args.receipts]
        verify_native(index, full)
        verify_history(history, chrome)
        print("Named passes and both 13-step history sequences matched. C0 unchanged.")
    else:
        print("Source cross-reference only. No test receipts supplied.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
