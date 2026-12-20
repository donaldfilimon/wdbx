# Studio source coverage at cf07006

The [source map](../../../sources/studio.md#26-source-coverage-map) has
29 narrative blocks. Each entry below identifies a concrete observation,
a boundary, a refusal or other negative case and a gap. The evidence
covers parts of each block. CH26, S43 and all other register rows remain
open at C0 with unknown qualification results.

## History rollover and recall

Row 7 was missing a test that actually filled the rolling history. The
[new shared sequence](../../../../../specimen-studio/conformance/history-window-v1.json)
uses a two-record rolling limit and one pin. Seven synthetic prompts
produce thirteen checkpoints across three sessions. Each letter identifies
one input and answer, and an asterisk marks a retained pin.

```text
a   a*   a*b   a*bc   a*cd   a*cd
a*cd   a*de   de   d*e   d*ef
d*ef   d*fg
```

Adding d evicts b while preserving pinned a. Pinning d at capacity is
refused and leaves the workspace unchanged, including after the first
reopen. Recall cites a and its stored time. Releasing the oldest pin
evicts a immediately. Pinning d now succeeds. The time query cites the
previous input and its actual timestamp. After the second reopen, recall
cites d and omits the old pin. Exact retained records, including IDs,
segments, votes and trace, are compared within each host.

The [native host](../../../../../specimen-studio/native/specimen-core/tests/history_window.rs)
writes the V2 Store and drops and reopens the writer. The
[Chrome test](../../../../../specimen-studio/tests/history-window.mjs)
uses the shipped UI, controls the limits in Settings, operates the
Conversation and Pinned views, checks the visible refusal, reads both
IndexedDB records, and matches worker result IDs to saved cycles.
Each browser session launches a new offline Chrome process using the
same disposable profile. Time and generated IDs differ between hosts.
The compact histories match across hosts. These tests concern active
history retention. Eviction provides no physical erasure guarantee.

## Reading the evidence

The [test index](#test-index) links each short name to a test function.
`specimen-core` covers native host and store paths. `specimen-wasm` tests
listed here run the dispatcher or probe natively. Browser observations
are separately identified above. `specimen-kernel` tests cover individual
mechanisms, including explicitly versioned v3 components. Their presence
does not establish that the shipped text-v2 path uses them. A negative
control can be an expected omission or unchanged state without an error.
The final bullet for each item identifies the remaining scope.

## Source blocks

### 1. Section 1: save file, pattern tables, default 20, original content, IDs, confidence, jitter

§§3–6, 9, 24 · `node`, `state`

- **Observed** Real store reopens the starter. Distinct originals share one lookup address and retain separate votes.
- **Boundary** The default node holds 20 entries. Exact matches score 100 with zero jitter.
- **Negative** The 21st entry and duplicate originals fail. A stale store revision and broken import leave the prior revision.
- **Open** Check all durable organs together and non-endpoint confidence under mixed loads.

### 2. Section 1 clarity: class selection, low/medium/high resolution equivalence

§§3.1, 4, 9.1 · `low`, `high`, `address`

- **Observed** Text-v3 excludes punctuation from complexity. Medium order and high full values affect keys.
- **Boundary** Six lexical tokens stay low. Changing resolution alone creates a distinct table key.
- **Negative** Inserting a mismatched key leaves the table unchanged.
- **Open** Show equivalent class selection in each shipped encoder and modality.

### 3. Section 2: relational triples, fan-out, votes, weighted alternatives, inhibition, spin bottle

§§7–9, 11 · `utility`, `elect`, `redundant`

- **Observed** Prepared variants carry a resolved predicate. Redundant contributions elect within a group while a complement survives.
- **Boundary** A weighted draw at either endpoint selects an eligible alternative.
- **Negative** The inhibited first alternative cannot win despite the highest weight.
- **Open** Run the complete relation, fan-out and arbitration sequence through the shipped client.

### 4. Strength, `/right`, `/wrong`, zero-strength removal, crystallization

§§9.2, 18, 23 · `strength`, `node`

- **Observed** Targeted wrong feedback removes a spent contributor, leaving peers intact. Jitter returns below maximum.
- **Boundary** Both endpoint votes have zero jitter. One selected contributor is removed and its tombstone survives ledger rebuild.
- **Negative** Repeating feedback on that contribution fails.
- **Open** Exercise both composer commands at the crystallization boundary under multiple contributors.

### 5. Nine language utilities and named dependencies

§7.1 · `utility`, `limits`

- **Observed** The nine-utility fixture checks lemmas, definition, charge, a resolved predicate and fan-out origin.
- **Boundary** All variants retain inhibition. Unicode size and variant limits are exercised separately.
- **Negative** Invalid language tables and over-budget preparation return errors.
- **Open** Trace each named dependency through a real registered host and verify interactions across languages.

### 6. Sigil separation, procedural arithmetic/action examples, dictionary reuse

§§7–8 · `calc`, `keys`, `proposal`

- **Observed** Nested math runs while quoted calls stay inert. A scoped dictionary lookup returns the requested original.
- **Boundary** Removing a structural term affects only that lookup. Broad linked recall still includes eligible dictionary records.
- **Negative** Division by zero and a wrong argument type fail. The wrong dictionary subsystem returns the explicit fallback.
- **Open** Exercise combined procedural and lexical actions through every permitted scope.

### 7. Last `100,00` messages/answers, pins, temporal coherence

R12, §15 · `history`

- **Observed** Pinned input and answer survive rollover and two cold reopens. Recall and time cite the recorded timestamp.
- **Boundary** Two ordinary records and one pin fit. Unpinning the oldest record evicts it and frees the pin slot.
- **Negative** The second pin fails visibly with no state change. The released pin is absent from later recall.
- **Open** Check larger configured limits, migration, byte pressure and the editorial 100,000-record interpretation.

### 8. Sparse transient matrices, ReLU/Sigmoid bias, urgency, self-observer/inhibition

§13 · `neural`, `cpu`, `image`

- **Observed** Fixed inputs reproduce decoder output. A full imagination probe records sigmoid activation.
- **Boundary** A failed accelerator returns the same values as CPU with a fallback indicator.
- **Negative** A malformed sparse column fails validation.
- **Open** Measure activation-specific behavior, urgency, self-observer inhibition and ephemeral lifetime in the complete transient pipeline.

### 9. Stronger brainstorm jitter and smeared stochastic biases

§14.3 · `jitter`, `policy`

- **Observed** The scoring-v3 draw tape distinguishes magnitude and sign without drifting the base score.
- **Boundary** Default draws around 50 reach 49 and 51. A brainstorm draw at 98 reaches the ceiling of 100.
- **Negative** An invalid policy or exhausted tape refuses atomically.
- **Open** Measure the proposed spread of stochastic biases in the actual Studio brainstorm path. A policy function alone cannot establish this.

### 10. GPU eyes, peripheral focus/blur, arousal, nonlinear SDF arrays, OCR, fuzzy art

§16 · `vision`, `focus`, `ocr`

- **Observed** A synthetic image produces a signed field and a positive match. A corrected OCR source asset survives export.
- **Boundary** The field is negative at the center and positive outside. Identical images score 100.
- **Negative** Red and blue inputs produce different IDs and cross-score below 62. This is a dissimilarity check only.
- **Open** Exercise physical GPU, peripheral focus changes, arousal thresholds, live OCR and fuzzy-art lifetime. Asset retention does not measure OCR quality.

### 11. ATP, tonal inertia, curve/snapback, self-input, rewards

§14 · `atp`, `tone`

- **Observed** ATP release and decay survive a real store reopen. A literal greeting records a thesaurus transformation.
- **Boundary** Charge resumes at the deadline. The paired jitter settings preserve the same ATP state.
- **Negative** Before the deadline, a new charge is suppressed. Numeric and negated wording stays intact.
- **Open** Exercise tonal inertia, self-input and reward dynamics together over longer traces.

### 12. Growth and questions for unknown knowledge

§19.1 · `proposal`, `dismiss`

- **Observed** Type B creates a pending proposal for an unseen subject.
- **Boundary** Review preserves the node population. Dismissal changes pending status.
- **Negative** A repeated dismissal fails.
- **Open** Demonstrate a user-facing clarification question and authorized learning from the answer.

### 13. Pattern-ID-guided side retrieval using votes and activators, no secondary confidence

§12 · `keys`, `scan`

- **Observed** Actual input and vote terms independently supply their answer text. Live scoring and post-index visits are separate observations.
- **Boundary** Linked and unlinked records, a reversed original and two nodes sharing an address give distinct support lists.
- **Negative** A missing key yields the fallback. The wrong subsystem cannot emit orchard. A nonexistent link is refused.
- **Open** Broaden multilingual and conversation-dependent relevance. Prove the scoring exclusion for every side store.

### 14. HybridTable for all systems, small array/large hash, full JSON save/load

§§6, 24 · `entries`, `capacity`, `state`

- **Observed** The hybrid table retains matching entries across index changes. The starter survives save and import.
- **Boundary** Resource rebuilds at 64, 65 and 10,000 preserve lookup order.
- **Negative** Over-cap insertion and rebuild leave the previous table. Invalid import preserves the store.
- **Open** Demonstrate the common table across every organ and a full combined JSON reload.

### 15. XML node/entry/vote clarification

§5.1 · `node`, `duplicate`

- **Observed** Concrete nodes contain entries. Votes reference their source nodes and segments identify the source vote.
- **Boundary** Two matching original spellings under one address produce distinct contributors.
- **Negative** Duplicate entries and malformed history fail validation.
- **Open** Reconcile every illustrated attribute and optional field. Section 5.1 treats XML as illustrative and requires JSON storage.

### 16. Imagination ingredient pooling and later no-learning clarification

§13 · `image`, `neural`, `cpu`

- **Observed** A native imagination cycle produces nonempty visual output. Repeated decoder calls with fixed inputs match.
- **Boundary** The synthesis records sigmoid use and the CPU fallback matches the CPU result.
- **Negative** Invalid layer structure fails validation. No direct refusal for a bad ingredient is established here.
- **Open** Trace ingredient-by-ingredient pooling, absence of learning and persistent weight conservation in one complete cycle.

### 17. Distributed gated reasoning versus higher-order composition

§§2, 9, 11 · `node`, `join`

- **Observed** Retrieval can return 42 candidates, followed by two qualifying contributions with separate segment sources.
- **Boundary** An open discovery barrier in the v3 broker blocks composition until work completes.
- **Negative** An unmatched same-address request has no vote. The deadline case disallows partial composition.
- **Open** Demonstrate the same composition barrier across all actual distributed reasoning paths.

### 18. Two-pass anti-staleness using Thesaurus and ATP/Chargebook

§11.3 · `tone`, `atp`

- **Observed** A greeting transformation identifies the thesaurus. Independent active-store tests check ATP charge and decay.
- **Boundary** A sentence containing negation and numbers keeps its original wording.
- **Negative** Protected literal text bypasses substitution. No direct out-of-tolerance substitution refusal is claimed.
- **Open** Exercise both passes together with controlled Chargebook conflict, threshold edges and retry limits.

### 19. Index Rafts, placement, yielding, threads, sandbox, chunk size

§20 · `threads`, `simple`, `incomplete`

- **Observed** The native threaded scan follows planned raft ranges. The sandbox selects a loop for near ties.
- **Boundary** A five-percent edge selects the index in the controlled case.
- **Negative** A faster but incomplete raft result is disqualified.
- **Open** Check live placement, yielding and disjoint coverage during host contention.

### 20. Reserved sigil list, eight primitives, custom automata distinction

§8 · `tape`, `contact`

- **Observed** The tape interpreter emits byte 65, echoes UTF-8 and wraps a cell to 255. Script contacts are scoped.
- **Boundary** The tape tests exercise loops, movement, input and output under bounded work.
- **Negative** Unmatched brackets, invalid symbols, runaway loops and oversized output are refused.
- **Open** Audit every reserved sigil and independently exercise the full custom-automaton registry.

### 21. Contributor fractal, segment-targeted feedback, first-class ephemeral metadata

§§5.3, 18 · `node`

- **Observed** Each output segment names its own contributor and source vote. One segment receives feedback.
- **Boundary** Removing its last strength point leaves the other same-address nodes intact.
- **Negative** The same feedback cannot be applied twice.
- **Open** Check nested mixed-source spans, ephemeral metadata expiry and export across multiple roles.

### 22. Attachments, unmatched remainder, hard/soft mode, direction, grouped votes, autowiring

§10 · `hard`, `soft`, `remainder`

- **Observed** A hard attachment schedules evaluation without forcing a target vote. Soft affinity uses a controlled draw.
- **Boundary** The endpoint and interior affinity cases are distinct. An unfinished attachment blocks sealing.
- **Negative** The empty remainder and wrong scope or issuer cases are refused.
- **Open** Verify bidirectional groups, unmatched remainders and automatic wiring end to end in the live scheduler.

### 23. Duplicate node IDs and global 1,000 active scans

§§3–6, 20.6 · `node`, `wide`, `broker`

- **Observed** Independent nodes share an address. A product cycle reaches status 1001. The v3 broker drains 1,501 jobs.
- **Boundary** At 1,000 leased comparisons the broker keeps 501 pending.
- **Negative** A further dispatch gets no lease while full. Duplicate original insertion is refused separately.
- **Open** Show one global active bound across running Studio cycles, attachments and maintenance. Traversal count is not concurrency.

### 24. Weak/strong vote mutation, Markov remix, one-time slots, donor cycles, inhibition

§§19.3–19.5 · `mutation`, `inhibit`

- **Observed** A successful remix retains the original action and keeps the donor intact. Inhibition survives removal and reopen.
- **Boundary** A subsequent reciprocal attempt leaves nodes and mutation records unchanged.
- **Negative** A changed remixed slot fails store admission. Unknown inhibition rules are rejected.
- **Open** Audit Markov transition choices, lifetime restrictions across all edits and longer donor cycles.

### 25. Idle tag/PHAGY coin flip, unique cleanup jobs and timeouts, unresolved grave rules

§§19.2, 19.6–19.7 · `idle`, `lease`, `cleanup`

- **Observed** Committed sampled tags advance to different groups. The native scheduler releases a PHAGY lease on drop.
- **Boundary** Sampling stays within eight nodes. PHAGY preserves a pinned record and mutation lineage.
- **Negative** A second PHAGY lease while the first is held fails.
- **Open** Check timeout reclamation, real idle distributions and grave rules. A dropped lease is distinct from an expired agent.

### 26. Address/retrieval/reasoning separation and ethereal contact ledger

§§2, 21 · `node`, `contact`

- **Observed** The same structural address can miss at voting. A declared nested lookup records a read effect.
- **Boundary** The child operation is limited by its parent and the current registry.
- **Negative** Undeclared and dynamic contact, a stale registry and the wrong scope fail.
- **Open** Reconcile the complete ethereal contact ledger and persistence across every runtime organ.

### 27. Explicit subsystem lookup and optional duplicated resource IDs linked to node IDs

R05, §12 · `links`, `keys`

- **Observed** The structural index returns three resource references, including one unlinked original. Two records share the same optional link.
- **Boundary** A link lookup selects exactly two. A scoped literal lookup can reach the unlinked term.
- **Negative** The wrong subsystem returns a fallback and a missing node link is refused.
- **Open** Run a duplicated-link request through the entire voting and composition path across all registered subsystems.

### 28. Shorter recipient pool and per-slot donor/original weight coin flips

§§19.3–19.4 · `shorten`, `tail`, `pool`

- **Observed** A five-slot recipient paired with four keeps four, preserving surviving slot history and the donor.
- **Boundary** A four-slot recipient paired with five still keeps four.
- **Negative** A previously remixed tail blocks shortening without changing the nodes or mutation records.
- **Open** Verify independent per-slot donor versus original weight draws, including both endpoints and replay after edits.

### 29. Non-pattern A/B, context magnets, residual correction, idle correlation, `/learn`

§§5.1, 17, 22 · `context`, `proposal`, `dismiss`

- **Observed** Type A links a correction to an originating cycle. A Type B review proposes a pattern without editing the nodes.
- **Boundary** Repeated review retains a single linked correction. Only a pending proposal may be dismissed.
- **Negative** A second dismissal fails. Unreviewed proposals do not automatically teach a node.
- **Open** Exercise the complete context-magnet, idle correlation and explicit /learn workflow under positive and negative policy choices.

## Test index

| Name | Rust source | Exact test identifier |
| --- | --- | --- |
| `address` | [specimen-kernel/tests/identity.rs](../../../../../specimen-studio/native/specimen-kernel/tests/identity.rs#L211) | `s04_every_complete_key_dimension_is_used` |
| `atp` | [specimen-core/tests/state_transitions.rs](../../../../../specimen-studio/native/specimen-core/tests/state_transitions.rs#L70) | `s24_real_store_reopens_and_recharges_only_at_the_deadline` |
| `broker` | [specimen-kernel/tests/orchestration_v3.rs](../../../../../specimen-studio/native/specimen-kernel/tests/orchestration_v3.rs#L6) | `s14_all_1501_admitted_comparisons_drain_without_truncation` |
| `calc` | [specimen-kernel/tests/language_v3_scripts.rs](../../../../../specimen-studio/native/specimen-kernel/tests/language_v3_scripts.rs#L68) | `scripts_math_pratt_and_literal_quotes_execute_once` |
| `capacity` | [specimen-kernel/tests/identity.rs](../../../../../specimen-studio/native/specimen-kernel/tests/identity.rs#L433) | `resources_enforce_cap_and_rebuild_array_hash_equivalence` |
| `cleanup` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L209) | `phagy_preserves_pins_and_lineage` |
| `contact` | [specimen-kernel/tests/language_v3_scripts.rs](../../../../../specimen-studio/native/specimen-kernel/tests/language_v3_scripts.rs#L136) | `s46_nested_contacts_narrow_parent_and_current_registry` |
| `context` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L144) | `bounded_correction_is_linked_once` |
| `cpu` | [specimen-kernel/src/neural.rs](../../../../../specimen-studio/native/specimen-kernel/src/neural.rs#L242) | `neural::tests::missing_or_failing_accelerator_falls_back_to_cpu` |
| `dismiss` | [specimen-kernel/src/command/mod.rs](../../../../../specimen-studio/native/specimen-kernel/src/command/mod.rs#L497) | `command::tests::dismiss_proposal_marks_and_errors` |
| `duplicate` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L276) | `malformed_history_and_duplicate_entries_are_rejected` |
| `elect` | [specimen-kernel/tests/scoring_v3_election.rs](../../../../../specimen-studio/native/specimen-kernel/tests/scoring_v3_election.rs#L3) | `s09_alternatives_use_closed_grid_endpoints_and_inhibition` |
| `entries` | [specimen-kernel/tests/identity.rs](../../../../../specimen-studio/native/specimen-kernel/tests/identity.rs#L409) | `s40_array_hash_crossover_and_multiple_chunks_preserve_all_matches` |
| `focus` | [specimen-core/src/vision.rs](../../../../../specimen-studio/native/specimen-core/src/vision.rs#L333) | `vision::tests::signed_field_and_focus` |
| `hard` | [specimen-kernel/tests/orchestration_v3_attachments.rs](../../../../../specimen-studio/native/specimen-kernel/tests/orchestration_v3_attachments.rs#L21) | `s12_hard_evaluates_below_threshold_without_forcing_target_vote` |
| `high` | [specimen-kernel/tests/text_v3.rs](../../../../../specimen-studio/native/specimen-kernel/tests/text_v3.rs#L93) | `medium_order_roles_operators_and_high_complete_values_survive` |
| `history` | [specimen-core/tests/history_window.rs](../../../../../specimen-studio/native/specimen-core/tests/history_window.rs#L35) | `ch26_s43_pins_survive_rolling_overwrite_refusal_and_reopen` |
| `idle` | [specimen-kernel/src/engine.rs](../../../../../specimen-studio/native/specimen-kernel/src/engine.rs#L1238) | `engine::host_tests::s37_groups_follow_the_committed_seed_and_keep_the_eight_node_bound` |
| `image` | [specimen-wasm/src/lib.rs](../../../../../specimen-studio/native/specimen-wasm/src/lib.rs#L205) | `tests::imagine_case_exercises_transcendentals` |
| `incomplete` | [specimen-kernel/tests/lookup_sandbox.rs](../../../../../specimen-studio/native/specimen-kernel/tests/lookup_sandbox.rs#L143) | `s41_incomplete_but_faster_rafts_are_disqualified` |
| `inhibit` | [specimen-core/tests/state_transitions.rs](../../../../../specimen-studio/native/specimen-core/tests/state_transitions.rs#L247) | `s36_inhibition_survives_node_removal_and_reopen_and_checks_every_rule` |
| `jitter` | [specimen-kernel/tests/scoring_v3_policy.rs](../../../../../specimen-studio/native/specimen-kernel/tests/scoring_v3_policy.rs#L94) | `jitter_cap_sign_independence_no_drift_and_trace` |
| `join` | [specimen-kernel/tests/orchestration_v3.rs](../../../../../specimen-studio/native/specimen-kernel/tests/orchestration_v3.rs#L274) | `s15_explicit_deadline_and_discovery_barrier_never_compose_partial` |
| `keys` | [specimen-wasm/tests/support_context.rs](../../../../../specimen-studio/native/specimen-wasm/tests/support_context.rs#L136) | `s16_linked_support_is_distinct_from_an_emitted_lookup` |
| `lease` | [specimen-core/src/scheduler.rs](../../../../../specimen-studio/native/specimen-core/src/scheduler.rs#L409) | `scheduler::tests::lease_and_coverage` |
| `limits` | [specimen-kernel/tests/language_v3_limits.rs](../../../../../specimen-studio/native/specimen-kernel/tests/language_v3_limits.rs#L68) | `unicode_bounds_invalid_tables_and_variant_budgets_fail_deterministically` |
| `links` | [specimen-kernel/tests/identity.rs](../../../../../specimen-studio/native/specimen-kernel/tests/identity.rs#L237) | `s17_resource_links_are_nonunique_and_optional` |
| `low` | [specimen-kernel/tests/text_v3.rs](../../../../../specimen-studio/native/specimen-kernel/tests/text_v3.rs#L127) | `punctuation_does_not_count_as_lexical_ast_complexity` |
| `mutation` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L519) | `successful_mutation_keeps_slots_and_forbids_reciprocal_borrowing` |
| `neural` | [specimen-kernel/src/neural.rs](../../../../../specimen-studio/native/specimen-kernel/src/neural.rs#L221) | `neural::tests::fixed_and_validated` |
| `node` | [specimen-core/tests/node_boundary.rs](../../../../../specimen-studio/native/specimen-core/tests/node_boundary.rs#L45) | `ch01_ch02_ch04_ch26_shared_address_never_grants_a_vote_or_feedback` |
| `ocr` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L407) | `corrected_ocr_source_asset_survives_portable_export` |
| `policy` | [specimen-kernel/tests/scoring_v3_policy.rs](../../../../../specimen-studio/native/specimen-kernel/tests/scoring_v3_policy.rs#L114) | `invalid_policies_and_draw_exhaustion_are_atomic` |
| `pool` | [specimen-kernel/tests/lifecycle_local_gaps_v1.rs](../../../../../specimen-studio/native/specimen-kernel/tests/lifecycle_local_gaps_v1.rs#L201) | `s33_four_weak_with_five_strong_keeps_four` |
| `proposal` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L225) | `literal_text_remains_inert_and_type_b_only_proposes` |
| `redundant` | [specimen-kernel/tests/scoring_v3_contributions.rs](../../../../../specimen-studio/native/specimen-kernel/tests/scoring_v3_contributions.rs#L155) | `s11_actual_redundancy_elects_only_within_its_group` |
| `remainder` | [specimen-kernel/tests/orchestration_v3_attachments.rs](../../../../../specimen-studio/native/specimen-kernel/tests/orchestration_v3_attachments.rs#L111) | `s12_empty_remainder_unicode_wrong_scope_and_issuer_are_refused_safely` |
| `scan` | [specimen-core/tests/score_work.rs](../../../../../specimen-studio/native/specimen-core/tests/score_work.rs#L98) | `s18_scoring_and_voting_are_distinct_on_native_worker_search` |
| `shorten` | [specimen-kernel/tests/lifecycle_local_gaps_v1.rs](../../../../../specimen-studio/native/specimen-kernel/tests/lifecycle_local_gaps_v1.rs#L167) | `shortening_mechanism_keeps_first_min_slots_by_array_position` |
| `simple` | [specimen-kernel/tests/lookup_sandbox.rs](../../../../../specimen-studio/native/specimen-kernel/tests/lookup_sandbox.rs#L108) | `s41_loop_wins_near_tie_without_raft_dispatch_and_at_five_percent_index_wins` |
| `soft` | [specimen-kernel/tests/orchestration_v3_attachments.rs](../../../../../specimen-studio/native/specimen-kernel/tests/orchestration_v3_attachments.rs#L66) | `s12_affinity_endpoints_and_interior_draws_are_exact` |
| `state` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L60) | `durable_roundtrip_stale_revision_and_failed_import` |
| `strength` | [specimen-kernel/tests/cycle_acceptance.rs](../../../../../specimen-studio/native/specimen-kernel/tests/cycle_acceptance.rs#L171) | `s28_losing_maximum_strength_restores_jitter_without_changing_attachment_mode` |
| `tail` | [specimen-kernel/tests/lifecycle_local_gaps_v1.rs](../../../../../specimen-studio/native/specimen-kernel/tests/lifecycle_local_gaps_v1.rs#L188) | `shortening_mechanism_remixed_tail_blocks_shortening` |
| `tape` | [specimen-kernel/tests/language_v3_scripts.rs](../../../../../specimen-studio/native/specimen-kernel/tests/language_v3_scripts.rs#L103) | `s21_actual_tape_execution_and_atomic_failures` |
| `threads` | [specimen-core/tests/raft_partition.rs](../../../../../specimen-studio/native/specimen-core/tests/raft_partition.rs#L48) | `threaded_scan_uses_the_planned_raft_ranges` |
| `tone` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L481) | `tone_variation_preserves_numbers_and_negation` |
| `utility` | [specimen-kernel/tests/language_v3.rs](../../../../../specimen-studio/native/specimen-kernel/tests/language_v3.rs#L148) | `all_nine_utilities_have_observable_semantics_and_safe_fanout` |
| `vision` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L285) | `visual_positive_negative_and_cycle_evidence` |
| `wide` | [specimen-core/tests/conformance.rs](../../../../../specimen-studio/native/specimen-core/tests/conformance.rs#L377) | `all_same_id_entries_are_reachable_past_one_thousand` |

## Reproduce

Production and test sources are bound to
`cf07006b59132770169a75faf25ad3010e7549da`. The [checker](verify.py)
requires that revision's Studio tree, substrate inputs, register and source
specification. It verifies all source headings, normalized locations,
four fields per item, test names, links to test declarations and the digest
of the cross-reference through the test index. Later changes require a
separate review. A run without receipts checks the mapping only.

From the WDBX root, with the pinned toolchain, cached dependencies,
installed WASM target, Bun and Chrome, run sequentially in a private
scratch directory. Have the repository runner record each command's exit
status and full log separately.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
export PYTHONDONTWRITEBYTECODE=1
unset UPDATE_GOLDEN
packet=docs/completion/execution/evidence/2026-12-20-ch26
crew run codex-wdbx-review -- nice -n 12 python3 "$packet/verify.py"
crew run codex-wdbx-review -- nice -n 12 python3 "$packet/test_verify.py" -v
(
  set -e
  cd specimen-studio
  scratch=$(mktemp -d ../../.work/codex-wdbx-history.XXXXXX)
  crew run codex-wdbx-review -- nice -n 12 bun run test:native
  crew run codex-wdbx-review -- nice -n 12 sh scripts/pinned-cargo.sh test --offline --locked -p specimen-core --test history_window -- --nocapture --test-threads=1
  crew run codex-wdbx-review -- nice -n 12 bun run check
  crew run codex-wdbx-review -- nice -n 12 bun tests/persistence.e2e.mjs --history --profile "$scratch"
)
```

Pass the full native suite log, focused native history log and Chrome
history log in that order. These are the original local records.

```sh
crew run codex-wdbx-review -- nice -n 12 python3 "$packet/verify.py" --receipts \
  ../.work/runs/20261220-042052-27743.log \
  ../.work/runs/20261220-041908-23424.log \
  ../.work/runs/20261220-042225-39641.log
```

The receipt check matches suite-specific passes and both history outputs.
Logs alone cannot authenticate provenance or prove the interpretation of
each test. Review their commands, observed exit statuses and source
revision alongside this report. The original suite passed 394 native
tests and skipped the hardware-dependent GPU case. The browser gate
passed 244 Bun tests and built the application. Chrome 159.0.8154.113
passed history, worker transport, cold persistence, core workflows,
accessibility, component and usability checks. Independent review,
release qualification and every listed open item remain outstanding.
