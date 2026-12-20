"""Check a proposed two-case local replay. No evidence advancement or approval."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
import runpy
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
STUDIO = ROOT / "specimen-studio"
SOURCE = "87fe0ac7cd69f5fb5b8433ba238b1a381e939969"
PIN = "682488201b82b74a07594999be24c0c9b024cfb56290745557c4c59b13c1ca21"
REGISTER = ROOT / "docs/completion/execution/register-v1.json"
CASES = {"S16": 5, "S28": 4}
OVERLAY = {(HERE / name).relative_to(ROOT).as_posix()
           for name in ("README.md", "proposal-v1.json", "verify.py")} | {"tools/tests/test_cycle_review.py"}
COMMANDS = {
    "native": "sh scripts/pinned-cargo.sh test --offline --locked -p specimen-wasm --test cycle_parity -- --nocapture --test-threads=1",
    "build": "bun run build:wasm",
    "wasm": "bun test tests/cycle-parity.test.js",
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read(path):
    require(path.is_file() and path.resolve() == path, "Missing or linked file: " + path.name)
    return path.read_bytes()


def digest(data):
    return sha256(data).hexdigest()


def compact(rows):
    return json.dumps(rows, separators=(",", ":"), allow_nan=False)


def load(raw):
    require(digest(raw) == PIN, "Proposal bytes changed. Independent review required")
    data = json.loads(raw)
    require(data["format"] == "wdbx-studio-cycle-review-v1" and data["status"] == "proposed"
            and data["independent_review"] is None and data["qualification"] == "open/C0/unknown",
            "No qualification or approval is supported")
    require({label: item["command"] for label, item in data["runs"].items()} == COMMANDS,
            "Unexpected command")
    return data


def compare_cases(data, fixture):
    require(fixture["version"] == 1 and set(data["cases"]) == set(CASES), "Wrong case coverage")
    for case, count in CASES.items():
        item = data["cases"][case]
        rows = compact(item["observed_rows"])
        require(len(item["observed_rows"]) == count and rows == compact(fixture[case]["expected"]),
                "Unexpected fixture observations: " + case)
        require(digest(rows.encode()) == item["projection_sha256"], "Wrong projection: " + case)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT).decode().strip()


def sources(data, revision):
    require(revision == SOURCE == data["source"], "Supply the exact reviewed source revision")
    require(git("rev-parse", SOURCE + "^{tree}") == data["tree"], "Unexpected source tree")
    head = git("rev-parse", "HEAD")
    require(git("merge-base", SOURCE, head) == SOURCE, "Wrong ancestry")
    changed = set(git("diff", "--no-renames", "--name-only", SOURCE).splitlines())
    changed.update(git("diff", "--cached", "--no-renames", "--name-only", SOURCE).splitlines())
    changed.update(git("ls-files", "--others", "--exclude-standard").splitlines())
    require(changed <= OVERLAY, "Unreviewed changes outside the evidence files")
    paths = sorted(git("ls-tree", "--name-only", "-r", SOURCE, "--", *data["input_roots"]).splitlines())
    manifest = "".join(f"{digest(read(ROOT / p))}  {p}\n" for p in paths)
    require(len(paths) == data["input_count"] and digest(manifest.encode()) == data["input_sha256"],
            "Build or fixture inputs differ from the proposal")
    require(digest(read(REGISTER)) == data["register_sha256"], "Register digest changed")
    verifier = runpy.run_path(str(ROOT / "tools/check_completion_execution.py"))
    require(not verifier["validate"](ROOT), "The execution register did not validate")
    compare_cases(data, json.loads(read(STUDIO / "conformance/cycle-parity-v1.json")))
    return head


def tool_environment():
    # Select the repository toolchain without asking rustup to install anything.
    cargo = subprocess.check_output(["rustup", "which", "--toolchain", "1.99.1", "cargo"], text=True)
    env = os.environ.copy()
    env["PATH"] = str(Path(cargo.strip()).parent) + os.pathsep + env["PATH"]
    env.update(CARGO_BUILD_JOBS="1", CARGO_NET_OFFLINE="true", RUST_TEST_THREADS="1",
               NO_COLOR="1", PYTHONDONTWRITEBYTECODE="1")
    overrides = ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC", "RUSTC_WRAPPER", "CARGO_BUILD_TARGET",
                 "RUSTC_WORKSPACE_WRAPPER", "UPDATE_GOLDEN", "BUN_OPTIONS")
    require(not any(env.get(key) for key in overrides) and not any(k.startswith("CARGO_PROFILE_") for k in env),
            "Unsupported toolchain, profile or golden override")
    return env


def environment(env):
    def output(*command):
        return subprocess.check_output(command, text=True, cwd=STUDIO, env=env).strip()

    compiler = output("rustc", "-vV").splitlines()
    return {
        "host": " ".join([platform.system(), platform.release(), platform.machine()]),
        "rustc": compiler[0],
        "compiler_host": next(line.removeprefix("host: ") for line in compiler if line.startswith("host: ")),
        "cargo": output("cargo", "-V"),
        "bun": output("bun", "--revision"),
        "wasm_target": "wasm32-unknown-unknown",
        "jobs": int(env["CARGO_BUILD_JOBS"]),
        "test_threads": int(env["RUST_TEST_THREADS"]),
        "cargo_offline": env["CARGO_NET_OFFLINE"] == "true",
    }


def match_fields(expected, actual, group):
    differences = sorted(k for k in set(expected) | set(actual)
                         if k not in actual or k not in expected or actual[k] != expected[k])
    require(not differences, group + " differs: " + ", ".join(differences))


def observed(data, logs):
    native, wasm = logs["native"], logs["wasm"]
    require("Finished `release` profile" in logs["build"] and "$ sh scripts/build-wasm.sh" in logs["build"],
            "No completed release WASM build")
    suites = re.findall(r"(?m)^ +Running (.+)$", native)
    require(len(suites) == 1 and suites[0].startswith("tests/cycle_parity.rs ("),
            "Wrong native suite")
    require(native.count("test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;") == 1,
            "Incomplete native suite")
    require(re.findall(r"(?m)^\S+\.test\.[jt]sx?:$", wasm) == ["tests/cycle-parity.test.js:"]
            and re.search(r"(?m)^ 2 pass\n 0 fail$", wasm), "Incomplete WASM suite")
    require(native.count("cycle-parity-v1 ") == wasm.count("cycle-parity-v1 ") == 2,
            "Unexpected number of observations")
    for case, item in data["cases"].items():
        prefix = "cycle-parity-v1 " + case + " "
        native_pattern = r"(?m)^test " + re.escape(item["native"]) + r" \.\.\. " + prefix + r"(\[.*\])\nok$"
        wasm_pattern = r"(?m)^" + prefix + r"(\[.*\])\n\(pass\) " + re.escape(item["wasm"]) + r"(?: \[[^\n]+\])?$"
        require(re.findall(native_pattern, native) == re.findall(wasm_pattern, wasm)
                == [compact(item["observed_rows"])], "Missing or divergent observations: " + case)
    name = re.search(r"(cycle_parity-[0-9a-f]+)\)$", suites[0])
    require(name is not None, "Native test artifact missing from output")
    return name.group(1)


def artifacts(env, test_binary):
    metadata = subprocess.check_output(
        ["sh", "scripts/pinned-cargo.sh", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
        env=env, cwd=STUDIO)
    target = Path(json.loads(metadata)["target_directory"]).resolve()
    native = read(target / "debug/deps" / test_binary)
    wasm = read(target / "wasm32-unknown-unknown/release/specimen_wasm.wasm")
    require(wasm == read(STUDIO / "lib/specimen/wasm/specimen_wasm.wasm"),
            "Loaded WASM differs from the release artifact")
    return {"native": digest(native), "wasm": digest(wasm)}


def historical(data, directory):
    logs = {}
    for label, row in data["runs"].items():
        raw = read(directory.resolve() / row["receipt"])
        require(digest(raw) == row["sha256"], "Historical receipt changed: " + label)
        logs[label] = raw.decode()
    return logs


def replay(env):
    logs = {}
    for label, command in COMMANDS.items():
        result = subprocess.run(command.split(), cwd=STUDIO, env=env, stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if result.returncode:
            print(result.stdout, file=sys.stderr)
            raise ValueError(f"{label} exited with {result.returncode}")
        logs[label] = result.stdout
    return logs


def verify(revision, runs=None, execute=False):
    data = load(read(HERE / "proposal-v1.json"))
    head = sources(data, revision)
    result = {"source": revision, "checkout": head, "inputs": data["input_count"],
              "status": "proposed", "independent_review": "pending", "qualification": "open/C0/unknown",
              "mode": "source only", "environment": "not checked", "artifacts": "not checked"}
    if runs is not None or execute:
        env = tool_environment()
        match_fields(data["environment"], environment(env), "Environment")
        logs = replay(env) if execute else historical(data, runs)
        test_binary = observed(data, logs)
        hashes = artifacts(env, test_binary)
        match_fields(data["artifacts"], hashes, "Compiled artifacts")
        require(sources(data, revision) == head, "Checkout changed during verification")
        result.update(mode="fresh replay" if execute else "historical receipts",
                      environment="matched", artifacts=hashes, matched_rows=CASES)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("revision", help="Full reviewed source commit, even when checking a later evidence commit")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--runs", type=Path, help="Check historical local run logs and current binaries")
    mode.add_argument("--replay", action="store_true", help="Run both focused suites and compare observations")
    args = parser.parse_args()
    try:
        print(json.dumps(verify(args.revision, args.runs, args.replay), sort_keys=True))
    except (KeyError, ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
