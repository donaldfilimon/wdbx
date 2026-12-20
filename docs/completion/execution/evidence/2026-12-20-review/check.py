"""Verify one historical local evidence packet. No product execution or claim changes."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import subprocess
import tomllib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
REVIEW = "8e280ff2cff8d3a301f3e8b67419cdf438df1988"
STUDIO = "d4de4b90b238d0298561ba7323442486e0f0829f"
PACKET_SHA256 = "b468aca74d50b8228522c2c72e7af6d312b70f88749f832042fbde0926e64953"
REGISTER = "docs/completion/execution/register-v1.json"
PROFILE = "docs/completion/execution/evidence/2026-12-20-studio/check-profile-scope.py"
CHECKER = "tools/check_completion_execution.py"
OVERLAY = {
    (HERE / name).relative_to(ROOT).as_posix() for name in ("README.md", "packet.json", "check.py")
} | {"tools/tests/test_local_gap_review.py"}
SUBSTRATE = {"crates/abi-wdbx/" + name for name in (
    "src/hnsw.rs", "src/v2/index.rs", "src/versioned.rs", "tests/search_eligible.rs",
)}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def packet(raw):
    require(digest(raw) == PACKET_SHA256, "Packet bytes differ from the reviewed mapping")
    data = json.loads(raw)
    require(data["scope"] == "local observations only", "Qualification is outside this review")
    require((data["review_revision"], data["studio_revision"]) == (REVIEW, STUDIO), "Wrong revisions")
    return data


def changed(*args):
    return set(git("diff", "--no-renames", "--name-only", "-z", *args).decode().split("\0")) - {""}


def provenance(revision):
    require(revision == REVIEW, "Supply the exact reviewed substrate revision")
    require(git("rev-parse", "HEAD:" + REGISTER) == git("rev-parse", REVIEW + ":" + REGISTER),
            "The frozen register moved")
    require(git("rev-parse", REVIEW + "^").decode().strip() == STUDIO, "Unexpected review parent")
    require(changed(STUDIO, REVIEW) == SUBSTRATE, "Unexpected substrate change")
    head = git("rev-parse", "HEAD").decode().strip()
    require(git("branch", "--show-current").strip() == b"main", "Wrong branch")
    require(Path(git("rev-parse", "--show-toplevel").decode().strip()).resolve() == ROOT,
            "Wrong checkout")
    require(git("worktree", "list", "--porcelain").count(b"worktree ") == 1, "Worktree drift")
    require(git("merge-base", REVIEW, head).decode().strip() == REVIEW, "Unrelated revision")
    extra = set(git("ls-files", "--others", "--exclude-standard", "-z").decode().split("\0")) - {""}
    require((changed(REVIEW, head) | changed("--cached", head) | changed() | extra) <= OVERLAY,
            "Unreviewed paths outside the evidence packet")
    return head


def source(path):
    """The expected trees are immutable. Never load a changed helper or follow a symlink."""
    require(isinstance(path, str) and path and not path.startswith("/") and "\\" not in path
            and all(p not in ("", ".", "..") for p in path.split("/")), "Invalid source path")
    location = ROOT
    for part in path.split("/"):
        location = location / part
        require(not location.is_symlink(), "Symlink in source path")
    raw = location.read_bytes()
    require(raw == git("show", STUDIO + ":" + path) == git("show", REVIEW + ":" + path),
            "Source differs from the reviewed versions: " + path)
    return raw


def scope_review(scope):
    scope["check_paths"](changed(scope["BASE"], STUDIO), changed(scope["PARENT"], STUDIO))
    require(git("rev-parse", STUDIO + "^").decode().strip() == scope["PARENT"],
            "Unexpected Studio parent")
    manifests = {p: tomllib.loads(source(p).decode()) for p in (
        "Cargo.toml", "specimen-studio/Cargo.toml", "specimen-studio/Cargo.lock",
        "specimen-studio/native/specimen-core/Cargo.toml",
        "specimen-studio/native/specimen-kernel/Cargo.toml",
    )}
    scope["check_workspaces"](manifests)


def validate_mapping(data, register):
    rows = register["requirements"]
    require(len(rows) == 163 and all(
        (r["status"], r["evidence_level"], r["test_result"]) == ("open", "C0", "unknown")
        for r in rows), "Qualification drift")
    local = {r["id"] for r in rows if r["reconciliation"]["disposition"] == "local_gap"}
    require(len(local) == 16 and local == set(data["gaps"]), "Wrong local gap coverage")
    aliases = [key for suite in data["suites"].values() for key in suite["tests"]]
    require(len(set(aliases)) == len(aliases) == 44, "Duplicate or missing check")
    used = set()
    paths = {suite["path"] for suite in data["suites"].values()}
    for row in data["gaps"].values():
        require(set(row) == {"sources", "artifacts", "success", "boundary", "negative", "remaining"}
                and row["sources"] and row["artifacts"] and row["remaining"].strip(),
                "Missing evidence, open question or unexpected claim")
        paths.update(row["sources"])
        paths.update(row["artifacts"])
        for kind in ("success", "boundary", "negative"):
            value = row[kind]
            require(set(value) == {"checks", "observation"} and value["checks"]
                    and value["observation"].strip(), "Missing case")
            used.update(value["checks"])
    require(used == set(aliases), "Unmapped test identity")
    return paths


def declarations(suite, text):
    names = list(suite["tests"].values())
    require(len(set(names)) == len(names), "Duplicate test name")
    kind = suite["receipt"]
    if kind == "native":
        found = re.findall(r"(?m)^\s*#\[test\]\s*fn (\w+)\(", text)
        require(found == [name.split("::")[-1] for name in names], "Rust test declaration mismatch")
    elif kind == "browser":
        require(re.findall(r"(?m)^test\('([^']+)'", text) == names, "Bun test declaration mismatch")
    elif kind == "scope":
        require(all(text.count("def " + name + "(") == 1 for name in names), "Missing scope control")
    else:
        require(kind == "size" and names == ["bash tools/check_rust_sizes.sh"] and
                "limit=1000" in text and ":(exclude)specimen-studio/" in text, "Wrong size gate")


def passed(suite, text):
    """Require an exact passing test in its own suite, never a substring or an ignored test."""
    path = suite["path"]
    if suite["receipt"] == "native":
        label = ("tests/" + Path(path).name + " (" if "/tests/" in path else
                 "unittests src/lib.rs (target/debug/deps/specimen_core-")
        groups = re.split(r"(?m)^\s*Running ", text)
        matches = [group for group in groups if group.startswith(label)]
        require(len(matches) == 1, "Wrong native suite")
        lines = matches[0].splitlines()
        for name in suite["tests"].values():
            require(lines.count("test " + name + " ... ok") == 1, "Missing native pass: " + name)
    elif suite["receipt"] == "browser":
        header = path.removeprefix("specimen-studio/") + ":"
        groups = re.split(r"(?m)^(?=[^\s:]+\.test\.[jt]sx?:$)", text)
        matches = [group for group in groups if group.startswith(header + "\n")]
        require(len(matches) == 1, "Wrong browser suite")
        for name in suite["tests"].values():
            pattern = r"(?m)^\(pass\) " + re.escape(name) + r"(?: \[[^\n]+\])?$"
            require(len(re.findall(pattern, matches[0])) == 1, "Missing browser pass: " + name)


def receipts(data, directory):
    logs = {}
    for kind, ref in data["receipts"].items():
        name = ref["file"]
        require(re.fullmatch(r"[0-9-]+\.log", name), "Wrong receipt filename")
        path = directory / name
        require(path.is_file() and not path.is_symlink(), "Missing or linked receipt: " + name)
        raw = path.read_bytes()
        require(digest(raw) == ref["sha256"], "Receipt changed: " + name)
        logs[kind] = raw.decode()
    for suite in data["suites"].values():
        passed(suite, logs[suite["receipt"]])
    audit = json.loads(logs["scope"])
    require(audit["revision"] == STUDIO and audit["staged"] is False and
            (audit["reviewed_paths"], audit["latest_paths"], audit["local_edges"],
             audit["negative_controls"]) == (37, 5, 3, 5), "Wrong historical scope receipt")
    require(logs["size"].strip() == "Rust source sizes: all within limits", "Wrong size receipt")


def verify(revision, runs):
    data = packet((HERE / "packet.json").read_bytes())
    head = provenance(revision)
    raw = source(REGISTER)
    require(digest(raw) == data["register_sha256"], "Wrong frozen register")
    paths = validate_mapping(data, json.loads(raw))
    sources = {path: source(path) for path in sorted(paths | {PROFILE, CHECKER})}
    checker = runpy.run_path(str(ROOT / CHECKER))
    require(not checker["validate"](ROOT), "Execution register verifier refused the checkout")
    scope_review(runpy.run_path(str(ROOT / PROFILE)))
    for suite in data["suites"].values():
        declarations(suite, sources[suite["path"]].decode())
    if runs is not None:
        receipts(data, runs)
    require(git("rev-parse", "HEAD").decode().strip() == head, "Revision moved during review")
    return {"review_revision": REVIEW, "studio_revision": STUDIO, "checkout": head,
            "gaps": len(data["gaps"]), "source_paths": len(sources), "status": "open/C0/unknown",
            "receipts": "4 historical receipts checked" if runs else "not inspected",
            "product_tests_executed": False}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("revision", help="Full externally reviewed substrate commit")
    parser.add_argument("--runs", type=Path, help="Directory holding the original four local crew receipts")
    args = parser.parse_args()
    try:
        print(json.dumps(verify(args.revision, args.runs), sort_keys=True))
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
