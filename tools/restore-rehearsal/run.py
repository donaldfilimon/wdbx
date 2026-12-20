"""Run a synthetic restore rehearsal against the reviewed local WDBX library."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SOURCE = "8e280ff2cff8d3a301f3e8b67419cdf438df1988"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, cwd=ROOT, stdin=subprocess.DEVNULL, **kwargs)


def output(*args):
    return run(*args, stdout=subprocess.PIPE, text=True).stdout.strip()


def check_inputs():
    paths = ["Cargo.toml", "Cargo.lock", "crates", "rust-toolchain.toml"]
    run("git", "diff", "--quiet", SOURCE, "--", *paths)
    if output("git", "ls-files", "--others", "--exclude-standard", "--", *paths):
        raise RuntimeError("Unexpected untracked source input")
    pin = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    for tool in ["rustc", "cargo"]:
        if output(tool, "--version").split()[1] != pin:
            raise RuntimeError(f"Use the pinned {tool} {pin}")
    print(f"Reviewed library inputs match {SOURCE}, Rust {pin}", flush=True)


def compile_library(target):
    raw = output("cargo", "build", "--offline", "--locked", "--jobs", "1", "--target-dir",
                 target, "--lib", "-p", "abi-wdbx", "--message-format=json-render-diagnostics")
    artifacts = [json.loads(line) for line in raw.splitlines()]
    libs = [Path(path) for item in artifacts
            if item["reason"] == "compiler-artifact" and item["target"]["name"] == "abi_wdbx"
            for path in item["filenames"] if path.endswith(".rlib")]
    if len(libs) != 1 or not libs[0].resolve().is_relative_to(target.resolve()):
        raise RuntimeError("Expected a single abi-wdbx rlib in the private target")
    return libs[0]


def main():
    check_inputs()
    with tempfile.TemporaryDirectory(prefix="wdbx-restore-") as scratch:
        root = Path(scratch).resolve()
        # A caller may reuse its own isolated build cache, never a store path.
        target = Path(os.environ.get("WDBX_REHEARSAL_TARGET", root / "target")).resolve()
        if target.is_relative_to(ROOT):
            raise RuntimeError("Use a private build cache outside the checkout")
        library = compile_library(target)
        binary = root / "rehearsal"
        run("rustc", "--edition=2024", "--test", "-Dwarnings", HERE / "restore.rs",
            "--extern", f"abi_wdbx={library}", "-L", f"dependency={library.parent / 'deps'}",
            "-o", binary)
        # Supply no caller profile, credential source or service configuration.
        tests = run(binary, "--list", "--format", "terse", stdout=subprocess.PIPE, text=True, env={})
        expected = {
            "origin_scope_and_expiry_survive_interruption_before_consumer_confirmation: test",
            "old_peer_interrupted_then_reconciled_tracks_deletion_without_losing_other_records: test",
        }
        if set(tests.stdout.splitlines()) != expected:
            raise RuntimeError("Unexpected rehearsal test inventory")
        run(binary, "--test-threads=1", "--nocapture", env={"WDBX_SYNTHETIC_PARENT": str(root)})
    check_inputs()


if __name__ == "__main__":
    main()
