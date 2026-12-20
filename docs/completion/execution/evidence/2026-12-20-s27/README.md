# S27 · Repeated green spans and distinct feedback voters

Both hosts observed **240 green spans, 144 voter trials and 80 accepted
feedback commands** apiece. The two observation lines matched byte for byte.
The [acceptance case](../../../studio-acceptance-v1.json#L136) stays open
at C0. This records deterministic examples of
[§18.2](../../../../../specimen-studio/public/WDBX-Specimen-Architecture-Specification.md#L1007).
It establishes neither statistical independence nor release qualification.

## What the counts mean

Each host ran ten [prompt layouts](../../../../../specimen-studio/conformance/feedback-spans-v1.json)
twice, once on the imported unmarked starter and once on a newly seeded
`coin-v2` starter. Only the disposable starter's fanout limit changed to 19
before each cycle. The resulting 20 real answers per host were each replayed
with four feedback seeds from the unchanged
[draw table](../../../../../specimen-studio/conformance/feedback-draw-v2.json).
No history, segment, contributor list or support memory was fabricated.

In a layout, C means `2+2` and G means `hello`. Five intervening clauses
place Repeat in violet and Calculate in amber, blue, rose and cyan. We
check every segment's color and sole voting reference. We resolve green
voters by concrete node reference in first-occurrence order, then report
their initials. CC and CCCC each select one voter. The other eight layouts
select two. The 80 commands therefore cover 16 single-voter and 64
two-voter selections. The repeated non-green clauses never give Repeat
a green vote.

| Seed | Unmarked pair | Current pair |
| ---: | :---: | :---: |
| 1 | 11 | 11 |
| 2 | 11 | 01 |
| 17 | 11 | 10 |
| 42 | 10 | 00 |

Each digit indicates a one-point gain or no change in voter order.
Single-voter cases use only the first digit. For instance, at seed 2
on the new starter, CG raised Greeting alone and GC raised Calculate
alone. Both ended at seed 939567759. Across the selected cases, the old
rule produced 64 effective changes and the new rule produced 36. These are
fixture totals, unsuitable for estimating the probability of success.

## Save and retry checks

- The [native test](../../../../../specimen-studio/native/specimen-core/tests/feedback_spans.rs)
  applied `/right green` to the stored answer, saved revision two, closed
  the writer, reopened the Store, tried the three refusals below and reopened
  again to compare the entire committed snapshot.
- The [WASM test](../../../../../specimen-studio/tests/feedback-spans.test.js)
  loaded the release module with Bun, then saved 80 specimen and network
  pairs. A [fresh process](../../../../../specimen-studio/tests/feedback-spans-reopen.mjs)
  loaded a new module instance, reopened the files through the Studio
  import adapter, tried the refusals and compared the re-exported bytes.
  This exercises the portable file route. IndexedDB, Chrome UI, the worker
  transport and an installed Tauri window are outside this trial.
- Each host checked every serialized node, the one- or two-draw seed,
  change count, positive feedback event and single green history mark.
  Even the zero-change outcomes consumed the selection. After reopening,
  `/right green` was a duplicate. `/wrong` and `/wrong amber` overlapped
  prior voters. Each host observed 240 `Invalid` refusals with the expected
  reasons and no additional changes.

## Reproduce

Use a fresh private scratch directory for `PROFILE` and a unique crew
tag for `TAG`. From `specimen-studio/` with cached dependencies, the pinned
Rust 1.99.1 toolchain and the local WASM target, run the following in order.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
s27_check() {
  crew run "$TAG" -- nice -n 15 sh -euc '
    test "$1" = --profile && test -d "$2" || exit 1
    export TMPDIR="$2" WDBX_STUDIO_TEST_DATA="$2"
    shift 2
    exec "$@" </dev/null
  ' studio-s27 --profile "$PROFILE" "$@"
}
s27_check sh scripts/pinned-cargo.sh test --locked --offline -p specimen-core --test feedback_spans -- --nocapture --test-threads=1
s27_check bun run build:wasm
s27_check bun test tests/feedback-spans.test.js tests/feedback-rule.test.js
```

In each raw log, `s27-host native` or `s27-host wasm` precedes one
`s27-v1 ` line containing 80 JSON rows. Strength arrays use the fixed order
Calculate, Greeting, Repeat. The `order` field instead lists the unique
green voters in segment order. The compared line includes its prefix and
final LF and excludes host labels, timestamps and generated IDs. Its
measured length was 23,217 bytes and SHA-256 was
`e3ba11425852c1029140b94a586d503007690b974a7e1e9f662f0c1d44fb3a3f`.
The input fixture SHA-256 was
`b028002682f69987d8ee78ea3bb1ddc219802c5ab313e9c4271c98872355266b`.
The release module SHA-256 was
`c645034e9236506eb1ac4d43ef4fab3d1c27389816997bfe1c723b77e882ba03`.

## Independently compare the observations

Use the two raw test logs printed by `crew` above. Set `NATIVE_LOG` to
the focused Rust test log and `WASM_LOG` to the Bun test log. Run from
`specimen-studio/` and keep the first output directory for comparison.

```sh
s27_check python3 -B scripts/verify-feedback-spans.py \
  --native "$NATIVE_LOG" --wasm "$WASM_LOG" --profile "$PROFILE/comparison"
s27_check python3 -B -m unittest discover -s scripts/tests -p test_verify_feedback_spans.py
```

The [Python check](../../../../../specimen-studio/scripts/verify-feedback-spans.py)
reads neither kernel nor the recorded draw table. It derives the two rule
projections from each seed and the first occurrence of each voter. It
checks the initial strengths, ordered changes, saved seed, history,
message, untouched third node and three refused retries. Every layout,
seed and rule must appear exactly once. Reordering complete rows leaves
the comparison unchanged.

At `f4e0053`, both the focused logs and the later full Bun run produced
the same normalized observation digest
`e218f3e9269283c76357ae116f06168e9fa3f287b0b36fb341a6d4832a48b5df`.
This digest covers the sorted values. The earlier line digest covers
the exact bytes and marker. The [control tests](../../../../../specimen-studio/scripts/tests/test_verify_feedback_spans.py)
use the original draw table separately and reject 800 single-field
changes plus missing, extra and repeated rows. They also check duplicate
fields, incomplete logs, exchanged host labels and output preservation.
The host labels identify the expected test outputs. Keep the original
build, test and review records to establish where the files came from.
This comparison grants no change to the qualification register.

## Local receipts on 2026-12-20

The production source remained at `b076035`. Use the revision containing
these tests for replay. The observations below used macOS arm64 and Bun
`1.4.6-canary.1`.

| Crew log suffix | Observed check |
| --- | --- |
| `091349-52913`, `091412-53240`, `091413-53282` | Native run, WASM build and WASM run with prior version tests |
| `091424-53741` | Both host-labelled payloads matched the original measurement |
| `091309-52129` | Separate same-session technical check of earlier identical observations in `091055-49039` and `091213-50827`. All 80 matched the independent calculation and 803 altered inputs were rejected. Independent release review remains open. |
| `091301-51986`, `091342-52753` | Full lint reported two new style issues and a prior missing sort comparator. The corrected tests passed full lint with the original outcome strings intact. |
| `091425-53771` | `bun run check:native` passed the GTK metadata and 12 checks, then workspace Clippy |
| `091509-54661` | `bun run check` passed with 256 Bun tests and the browser build |
| `091530-55221` | `bun run test:native` passed with 409 tests. The CPU/GPU parity test requires qualified hardware and was skipped. |
| `091643-56836`, `091643-57046`, `091648-58932` | Both completion validators and all 33 register checks passed. All 163 requirements remain open at C0. |

The native run still reported a debug symbol stripping warning from
`rust-objcopy` and a future Rust compatibility warning for `block`. The
browser build still reported an unclassified route. No production defaults,
prior fixtures, eligibility rules or register references changed.
