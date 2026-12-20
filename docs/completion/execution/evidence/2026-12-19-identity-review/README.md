# Substrate release v1 source review, 2026-12-19

The live checker at `fb8eb3e` refused five paths. The prior catalog still
validated in snapshot mode. Review of the old bytes at `1db5a17` and the
commits below found that all five changes fit existing tasks. This record
covers source identity at C0. It grants no product, owner or release approval.

## Source review

The independent source reviewer checked the five old digests against Git,
reviewed the changes and approved preparing a separate migration.

| Source | Change and existing routing |
| --- | --- |
| `crates/abi-wdbx/src/wal.rs` | `2c8de38` attempts rollback after an append failure and retains a WAL newer than the readable checkpoint. Task 3, `FORMAT-legacy-wal`, `MOD-0069`. |
| `crates/abi-wdbx/src/v2.rs` | `2c8de38` rotates the writer after a suspect journal and syncs Unix parent directories. Task 3, `FORMAT-v2-journals`, `MOD-0066`. |
| `crates/abi-wdbx/src/v3/episode/store.rs` | `bfcac5b` moves edge operations and scoped reads into private modules and checks live guild authority in `prepare_record`. Task 4, `FORMAT-v3-episode-ledger`, `H-C15`, `V6-0258`, `PLAN-0084` and `PLAN-0088`. |
| `README.md` and `docs/claims.md` | `bfcac5b` describes checks for approvals, resolutions and seven scoped reads. The host supplies principals. Unmapped actors retain the class-only fallback and historical replay is independent of the current map. Task 9 includes `PLAN-0132` and `V6-0511`. Task 2 remains open under `PLAN-0065` and `PLAN-0067`. |

Task 3 also includes `PLAN-0073` and `V6-0317`, `0319`, `0323`,
`0332`, `0333` and `0336`. The changes introduce no public module,
format family or change to persisted encoding. Existing local cases include
`a_wal_whose_checkpoint_is_unreadable_is_kept_and_reported`,
`a_retry_after_a_failed_publish_is_the_write_that_survives` and the
`scoped` tests in `v3_guild_authority`. They do not establish crash
qualification, remote identity, privacy approval or ABI acceptance.

## Independent check of the proposed files

A second reviewer independently reconstructed the catalog and inventory
from Git and the current bytes before the checker pin changed. Both files
matched byte for byte. The old pin refused the proposed catalog. The
reviewer approved only the following version 1 identity change.

| File | Prior SHA-256 | Reviewed SHA-256 |
| --- | --- | --- |
| Catalog | `6dd4b1c4cdeb156229a763e786e0ec53616d525fe4439ead217ba7108dbfc23f` | `e8692e633860317e6003a995dcaf3495080fc2dad91d6fbfd521bf5dc88f6c97` |
| Inventory | `80c636a083fff8f205a8d8f3a7009077b7dc98c51280449de0adc653c820a2b5` | `9b551ff47cdb39ab85d5bf895a31e60fe28b9bc8cfb829f44f34b04bf9f8ada5` |

Measured across 14 active snapshots and 40 unique live paths, only the three
format identities and two documentation sources changed. The original
snapshots remain intact. The added `readme-bfcac5b.md` and
`claims-bfcac5b.md` are byte copies of the two documents at `bfcac5b`.
README lines 186–198 became 186–199 and claims lines 177–190 became 177–192.
The reviewer counted 376 README and 257 claims anchor moves plus three new
inspection anchors, bringing the total from 5,216 to 5,219.

Only the location, test oracle reference and closure reference changed for
`CLAIMS-0391` (line 393) and `README-0378`, `README-0513`, `README-0514`,
`README-0587` and `README-0590` (each one line later). All 1,484 assertion
texts and IDs match the prior inventory. The measured routes remain 866
included, 586 excluded and 32 external. Each row remains proposed at C0
with empty evidence. All 121 declaration blockers remain open. No historical
route, owner, dependency, behavior link, protocol, baseline or scope decision
changed. The missing v5 prerequisite remains unresolved.
