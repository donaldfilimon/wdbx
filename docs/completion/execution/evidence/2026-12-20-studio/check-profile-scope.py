"""Read-only G01/G02/G12 checks for this specific local review. Python 3.11+."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[5]
BASE = "ba4eca78145938510fed1266e9b3d2f3e4e1b057"
PARENT = "cd64bae61bd43b485d13d542f6737516e5c40b3e"
EVIDENCE = "docs/completion/execution/evidence/2026-12-20-studio/"
STUDIO = "specimen-studio/"
CORE = STUDIO + "native/specimen-core/"
KERNEL = STUDIO + "native/specimen-kernel/"
FINAL = {
    CORE + "src/personal.rs", CORE + "src/personal/search.rs", CORE + "tests/personal_search.rs",
    EVIDENCE + "profile-isolation.md", EVIDENCE + "check-profile-scope.py",
}
REVIEWED = FINAL | {
    "crates/abi-wdbx/examples/paired_retrieval.rs",
    "tools/profile_retrieval.py", "tools/tests/test_profile_retrieval.py",
    "docs/completion/execution/register-v1.json",
    EVIDENCE + "acceptance.md", EVIDENCE + "node-boundary.md", EVIDENCE + "personal-memory.md",
    EVIDENCE + "retrieval.json", EVIDENCE + "retrieval.md",
    STUDIO + "Cargo.lock", STUDIO + "conformance/node-boundary.json",
    STUDIO + "app/state/idle-maintenance.ts", STUDIO + "app/state/use-studio.ts",
    STUDIO + "lib/specimen/types.ts", STUDIO + "tests/idle-maintenance.test.js",
    STUDIO + "tests/resource-trace.test.js", STUDIO + "tests/node-boundary.test.js",
    CORE + "src/lib.rs", CORE + "src/persistence.rs", CORE + "src/persistence/canonical.rs",
    CORE + "tests/node_boundary.rs", CORE + "tests/personal.rs",
    KERNEL + "Cargo.toml", KERNEL + "src/engine.rs", KERNEL + "src/mutate.rs",
    KERNEL + "src/engine/alignment.rs", KERNEL + "src/engine/resources.rs",
    KERNEL + "src/identity/mod.rs", KERNEL + "src/identity/sandbox.rs",
    KERNEL + "tests/cycle_acceptance.rs", KERNEL + "tests/growth_acceptance.rs",
    KERNEL + "tests/lookup_sandbox.rs",
}
EDGES = [(CORE, "abi-wdbx"), (CORE, "abi-compute"), (KERNEL, "abi-compute")]


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def changed(*revisions):
    return set(git("diff", "--no-renames", "--name-only", "-z", *revisions).decode().split("\0")) - {""}


def check_paths(paths, latest):
    require(paths == REVIEWED and latest == FINAL, "Path review required")


def check_workspaces(manifests):
    workspace = manifests["Cargo.toml"]["workspace"]
    require(workspace["members"] == ["crates/*"] and "specimen-studio" in workspace["exclude"],
            "Studio must remain separate")
    members = manifests[STUDIO + "Cargo.toml"]["workspace"]["members"]
    for base, name in EDGES:
        require(base[len(STUDIO):].rstrip("/") in members, "Missing Studio member")
        edge = manifests[base + "Cargo.toml"]["dependencies"][name]
        require("path" in edge and not ({"git", "rev", "branch", "registry"} & edge.keys()),
                "Unexpected external dependency")
        require((ROOT / base / edge["path"]).resolve(strict=True) == ROOT / "crates" / name,
                "Wrong local package")
        packages = [p for p in manifests[STUDIO + "Cargo.lock"]["package"] if p["name"] == name]
        require(len(packages) == 1 and "source" not in packages[0], "Unexpected dependency pin")


def must_refuse(check, *args):
    try:
        check(*args)
    except ValueError:
        return
    raise AssertionError("Negative control was accepted")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("revision", help="Full externally reviewed commit ID")
    parser.add_argument("--staged", action="store_true", help="Inspect proposed index over the named parent")
    args = parser.parse_args()
    head = git("rev-parse", "HEAD").decode().strip()
    require(head == args.revision, "Review revision changed")
    require(git("branch", "--show-current").strip() == b"main", "Unexpected branch")
    require(Path(git("rev-parse", "--show-toplevel").decode().strip()).resolve() == ROOT,
            "Wrong checkout")
    require(git("worktree", "list", "--porcelain").count(b"worktree ") == 1,
            "Worktree inventory changed")
    require(not git("diff", "--name-only") and not git("ls-files", "--others", "--exclude-standard"),
            "Unreviewed worktree changes")
    if args.staged:
        require(head == PARENT, "Wrong staged base")
        check_paths(changed("--cached", BASE), changed("--cached", PARENT))
    else:
        require(git("show", "-s", "--format=%P", "HEAD").decode().strip() == PARENT,
                "Unexpected revision ancestry")
        require(not git("diff", "--cached", "--name-only"), "Outstanding staged change")
        check_paths(changed(BASE, head), changed(PARENT, head))
    require(all((ROOT / path).is_file() and not (ROOT / path).is_symlink() for path in REVIEWED),
            "Unexpected delivery format")
    cpu = hashlib.sha256((ROOT / "crates/abi-compute/src/cpu.rs").read_bytes()).hexdigest()
    require(cpu == "ed8c872ca71dbf097ae42e020310d0f0123a516257c7b66c63e7bb6809a48ca6",
            "Protected CPU source changed")
    manifests = {path: tomllib.loads((ROOT / path).read_text()) for path in (
        "Cargo.toml", STUDIO + "Cargo.toml", CORE + "Cargo.toml", KERNEL + "Cargo.toml",
        STUDIO + "Cargo.lock",
    )}
    check_workspaces(manifests)
    # Deliberate in-memory counterexamples. No file, Git or store mutation.
    must_refuse(check_paths, REVIEWED | {"unexpected/runtime.db"}, FINAL)
    must_refuse(check_paths, REVIEWED, FINAL - {CORE + "src/personal.rs"})
    must_refuse(check_workspaces, {**manifests, "Cargo.toml": {"workspace": {"members": [], "exclude": []}}})
    lock = manifests[STUDIO + "Cargo.lock"]
    package = next(p for p in lock["package"] if p["name"] == "abi-wdbx")
    package["source"] = "unexpected"
    must_refuse(check_workspaces, manifests)
    del package["source"]
    manifests[KERNEL + "Cargo.toml"]["dependencies"]["abi-compute"] = {"git": "unexpected"}
    must_refuse(check_workspaces, manifests)
    require(git("rev-parse", "HEAD").decode().strip() == head, "Revision moved during review")
    print(json.dumps({"revision": head, "staged": args.staged, "reviewed_paths": len(REVIEWED),
                      "latest_paths": len(FINAL), "cpu_sha256": cpu, "local_edges": len(EDGES),
                      "negative_controls": 5}))


if __name__ == "__main__":
    main()
