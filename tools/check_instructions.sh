#!/usr/bin/env bash
# AGENTS.md is the canonical agent-instruction file. CLAUDE.md must be exactly
# its pointer form: title and the canonical pointer line. Any other content in
# CLAUDE.md is drift: move the rule into AGENTS.md instead.
set -euo pipefail

cd "$(dirname "$0")/.."

[[ -f AGENTS.md ]] || { printf 'error: AGENTS.md is missing\n' >&2; exit 1; }

expected=$(printf '# CLAUDE.md\n\nSee [AGENTS.md](AGENTS.md) — it is canonical for this repository.\n')

if ! diff -u <(printf '%s\n' "${expected}") CLAUDE.md; then
    printf 'error: CLAUDE.md drifted from its pointer form\n' >&2
    exit 1
fi

printf 'Agent instructions: CLAUDE.md matches its AGENTS.md pointer form\n'
