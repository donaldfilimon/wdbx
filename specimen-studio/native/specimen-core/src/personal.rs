//! Opt-in local personal memory over the native Studio store.
//!
//! A trusted host supplies an already authenticated, stable tenant and
//! subject on each call. Do not accept these numbers from request payloads.
//! The host owns its private root directory and authentication. Each owner
//! gets a separate writer lock, snapshot, canonical ledger, blobs and index.
//!
//! Forget removes a fact from active reads and records a canonical forget
//! of the preceding document. Historical blobs and Studio tombstones are
//! retained by the underlying store. This API never promises physical erasure.
//!
//! # Recovery
//!
//! A declined preflight returns AdmissionRefused without saving the attempted
//! change. The calling host retains its draft and can still read the admitted
//! version. A missing blob, later refusal or mismatched document
//! makes reads unavailable. For a missing blob, restore only the matching
//! committed bytes from a trusted copy and call [PersonalMemory::rebuild].
//! For a divergent snapshot, close all writers and reconcile the complete
//! profile against its last admitted ledger and journal, preserving all later
//! forget records. Reopen only when the document and tombstones agree. If
//! no such copy is available, keep the profile unavailable. Never replace
//! the ledger with an older snapshot or publish the refused edit on retry.
//!
//! # Example
//!
//! One host-owned profile using synthetic identities and a disposable root.
//!
//! ~~~rust
//! # fn example() -> specimen_core::Result<()> {
//! use specimen_core::personal::{MemoryOwner, PersonalMemory};
//! use std::sync::atomic::AtomicBool;
//!
//! let root = tempfile::tempdir()?;
//! let owner = MemoryOwner::from_host(7, 42)?;
//! let cancel = AtomicBool::new(false);
//! let mut memory = PersonalMemory::open(root.path(), owner)?;
//! let revision = memory.revision(owner)?;
//! let id = memory.remember(owner, revision, "units", "imperial", &cancel)?;
//! let revision = memory.revision(owner)?;
//! memory.correct(owner, revision, &id, "metric", &cancel)?;
//! assert_eq!(memory.lookup(owner, "units")?.unwrap().value, "metric");
//! let revision = memory.revision(owner)?;
//! memory.forget(owner, revision, &id, &cancel)?;
//! drop(memory);
//! let reopened = PersonalMemory::open(root.path(), owner)?;
//! assert!(reopened.read(owner, &id)?.is_none());
//! # Ok(())
//! # }
//! # example().unwrap();
//! ~~~

mod search;
pub use search::SearchJob;

use crate::{
    Error, Result,
    canonical::{CanonicalConfig, Digest, PROJECTION_LIMIT},
    engine::{rows, text},
    error,
    host::NativeHost,
    persistence::Store,
};
use serde_json::{Value, json};
use specimen_kernel::{
    language::{self, Expr, Scope},
    mutate::{self, NodeInput},
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Supplied by the host after authentication. No scope is inferred from text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryOwner {
    tenant: u64,
    subject: u64,
}

impl MemoryOwner {
    pub fn from_host(tenant: u64, subject: u64) -> Result<Self> {
        if tenant == 0 || subject == 0 {
            return Err(wrong_scope());
        }
        Ok(Self { tenant, subject })
    }

    fn namespace(self) -> String {
        format!("personal_v1_t{:016x}_u{:016x}", self.tenant, self.subject)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    owner: MemoryOwner,
    number: u64,
    head: Option<Digest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRef {
    owner: MemoryOwner,
    node: String,
}

/// A literal fact. The host must obtain action authorization separately.
pub struct Fact {
    pub id: MemoryRef,
    pub key: String,
    pub value: String,
}

// A diagnostic about a lookup must not include the remembered content.
impl std::fmt::Debug for Fact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fact").finish_non_exhaustive()
    }
}

/// Counts refer to document episodes. Editing a second fact supersedes the
/// previous document too, so supersessions are not individual correction counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rebuild {
    pub active: usize,
    pub logical_forgets: usize,
    pub supersessions: usize,
}

#[derive(Default)]
struct Index {
    search: search::TermIndex,
    facts: BTreeMap<String, Fact>,
    keys: BTreeMap<String, String>,
}

pub struct PersonalMemory {
    owner: MemoryOwner,
    store: Store,
    host: NativeHost,
    index: Option<Index>,
}

fn wrong_scope() -> Error {
    error(
        "WrongScope",
        "This memory operation is outside the current profile",
    )
}

fn gap() -> Error {
    error(
        "ProjectionGap",
        "The local memory and canonical projection do not agree",
    )
}

fn checkpoint(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(error("Cancelled", "No memory change committed"));
    }
    Ok(())
}

fn literal(key: &str, value: &str) -> Result<()> {
    if key.trim().is_empty()
        || value.trim().is_empty()
        || key.len() > 2000
        || value.len() > 8000
        || key.contains('&')
        || !language::parse(value, Scope::NodeAction)?
            .iter()
            .all(|expr| matches!(expr, Expr::Text { .. }))
    {
        return Err(error(
            "Invalid",
            "Memory keys and values must be bounded literal text",
        ));
    }
    Ok(())
}

impl PersonalMemory {
    /// Open a dedicated local profile. The default desktop and terminal
    /// workspaces, including their histories, are never imported here.
    pub fn open(root: impl AsRef<Path>, owner: MemoryOwner) -> Result<Self> {
        let scope = owner.namespace();
        let store = Store::open_requiring_admission(
            root.as_ref().join(&scope),
            CanonicalConfig {
                scope,
                ..Default::default()
            },
        )?;
        let mut memory = Self {
            owner,
            store,
            host: NativeHost::new(),
            index: None,
        };
        memory.rebuild(owner, &AtomicBool::new(false))?;
        Ok(memory)
    }

    fn check(&self, actor: MemoryOwner) -> Result<()> {
        if actor != self.owner {
            return Err(wrong_scope());
        }
        Ok(())
    }

    fn view(&self, actor: MemoryOwner) -> Result<&Index> {
        self.check(actor)?;
        self.index.as_ref().ok_or_else(gap)
    }

    pub fn revision(&self, actor: MemoryOwner) -> Result<Revision> {
        self.view(actor)?;
        Ok(Revision {
            owner: self.owner,
            number: self.store.snapshot.revision,
            head: self.store.journal().last_edit().map(|edit| edit.episode),
        })
    }

    pub fn read(&self, actor: MemoryOwner, id: &MemoryRef) -> Result<Option<&Fact>> {
        self.check(id.owner)?;
        Ok(self.view(actor)?.facts.get(&id.node))
    }

    pub fn lookup(&self, actor: MemoryOwner, key: &str) -> Result<Option<&Fact>> {
        let view = self.view(actor)?;
        Ok(view.keys.get(key.trim()).and_then(|id| view.facts.get(id)))
    }

    /// Replace both read paths together. A failed reconciliation leaves no
    /// stale view available. Refused callers cannot invalidate another view.
    pub fn rebuild(&mut self, actor: MemoryOwner, cancel: &AtomicBool) -> Result<Rebuild> {
        self.check(actor)?;
        checkpoint(cancel)?;
        self.index = None;
        let snapshot = &self.store.snapshot;
        if !snapshot.specimen.is_null() && snapshot.specimen["personalScope"] != actor.namespace() {
            return Err(wrong_scope());
        }
        let projected = self.store.rebuild_from_ledger()?;
        let agreement = self.store.forget_agreement()?;
        if !projected.is_complete()
            || !agreement.agrees()
            || projected.episodes >= PROJECTION_LIMIT
            || projected.document.as_ref()
                != (!snapshot.specimen.is_null()).then_some(&snapshot.specimen)
        {
            return Err(gap());
        }
        let mut index = Index::default();
        if let Some(doc) = projected.document {
            for node in rows(&doc, "nodes") {
                checkpoint(cancel)?;
                let [entry] = rows(node, "entries") else {
                    return Err(gap());
                };
                let [vote] = rows(entry, "alternatives") else {
                    return Err(gap());
                };
                let (key, value) = (text(entry, "pattern"), text(vote, "action"));
                literal(key, value)?;
                index.search.insert(key, value);
                let reference = text(node, "ref").to_owned();
                let id = MemoryRef {
                    owner: actor,
                    node: reference.clone(),
                };
                let fact = Fact {
                    id,
                    key: key.into(),
                    value: value.into(),
                };
                if index.keys.insert(key.into(), reference.clone()).is_some()
                    || index.facts.insert(reference, fact).is_some()
                {
                    return Err(gap());
                }
            }
        }
        if projected
            .tombstones
            .iter()
            .any(|entry| index.facts.contains_key(text(&entry["node"], "ref")))
        {
            return Err(gap());
        }
        let report = Rebuild {
            active: index.facts.len(),
            logical_forgets: agreement.ledger_tombstones.len(),
            supersessions: self
                .store
                .journal()
                .edits()
                .filter(|e| e.supersedes.is_some())
                .count(),
        };
        checkpoint(cancel)?;
        self.index = Some(index);
        Ok(report)
    }

    fn start(&self, actor: MemoryOwner, expected: Revision, cancel: &AtomicBool) -> Result<()> {
        self.check(expected.owner)?;
        if self.revision(actor)? != expected {
            return Err(error("Conflict", "The memory revision changed"));
        }
        checkpoint(cancel)
    }

    fn update(&mut self, expected: Revision, next: Value, cancel: &AtomicBool) -> Result<()> {
        // A removal needs an edit and a forget. Reserve space for one
        // removal per remaining fact before admitting new data or corrections.
        let active = rows(&next, "nodes").len();
        let removing = active < rows(&self.store.snapshot.specimen, "nodes").len();
        let writes = 1 + usize::from(removing);
        if self.store.journal().entries.len() + writes + 2 * active >= PROJECTION_LIMIT {
            return Err(error(
                "BudgetExceeded",
                "Local memory projection limit reached",
            ));
        }
        checkpoint(cancel)?;
        let publication = self.store.edit(expected.number, next);
        if matches!(&publication,Err(e) if e.code=="AdmissionRefused") {
            // The preflight wrote nothing. Prior data and index remain valid.
            return publication.map(|_| ());
        }
        self.index = None;
        publication?;
        if !self
            .store
            .canonical_report()
            .is_some_and(|report| report.is_admitted())
        {
            return Err(gap());
        }
        // The write has committed. Never tell a late canceller it did not.
        self.rebuild(self.owner, &AtomicBool::new(false))?;
        Ok(())
    }

    fn write(
        &mut self,
        expected: Revision,
        id: Option<&str>,
        key: &str,
        value: &str,
        cancel: &AtomicBool,
    ) -> Result<MemoryRef> {
        literal(key, value)?;
        let host = self.host.host();
        let snapshot = &self.store.snapshot.specimen;
        let mut empty;
        let doc = if snapshot.is_null() {
            // Reuse the runtime's pinned settings, with no starter facts.
            empty = mutate::seed(&host);
            for field in ["nodes", "resources", "attachments", "events"] {
                empty[field] = json!([]);
            }
            empty["name"] = json!("Personal memory");
            empty["personalScope"] = json!(self.owner.namespace());
            &empty
        } else {
            snapshot
        };
        let input = NodeInput {
            name: "Personal memory".into(),
            pattern: key.into(),
            action: value.into(),
            ..Default::default()
        };
        let next = mutate::add_node(&host, doc, &input, id)?;
        self.update(expected, next, cancel)?;
        Ok(self.lookup(self.owner, key)?.ok_or_else(gap)?.id.clone())
    }

    pub fn remember(
        &mut self,
        actor: MemoryOwner,
        expected: Revision,
        key: &str,
        value: &str,
        cancel: &AtomicBool,
    ) -> Result<MemoryRef> {
        self.start(actor, expected, cancel)?;
        self.write(expected, None, key, value, cancel)
    }

    fn existing(&self, actor: MemoryOwner, id: &MemoryRef) -> Result<&Fact> {
        self.read(actor, id)?
            .ok_or_else(|| error("Missing", "This memory is no longer active"))
    }

    pub fn correct(
        &mut self,
        actor: MemoryOwner,
        expected: Revision,
        id: &MemoryRef,
        value: &str,
        cancel: &AtomicBool,
    ) -> Result<()> {
        self.start(actor, expected, cancel)?;
        let fact = self.existing(actor, id)?;
        if fact.value == value.trim() {
            return Ok(());
        }
        let key = fact.key.clone();
        self.write(expected, Some(&id.node), &key, value, cancel)?;
        Ok(())
    }

    pub fn forget(
        &mut self,
        actor: MemoryOwner,
        expected: Revision,
        id: &MemoryRef,
        cancel: &AtomicBool,
    ) -> Result<()> {
        self.start(actor, expected, cancel)?;
        self.existing(actor, id)?;
        let next = mutate::remove_node(&self.host.host(), &self.store.snapshot.specimen, &id.node);
        self.update(expected, next, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divergent_legacy_snapshot_is_never_served_even_after_reopen() {
        let root = tempfile::tempdir().unwrap();
        let owner = MemoryOwner::from_host(11, 42).unwrap();
        let cancel = AtomicBool::new(false);
        let mut original = PersonalMemory::open(root.path(), owner).unwrap();
        let id = original
            .remember(
                owner,
                original.revision(owner).unwrap(),
                "theme",
                "night",
                &cancel,
            )
            .unwrap();
        let revision = original.revision(owner).unwrap();
        drop(original);

        // Exercise the native store's actual refusal path in a disposable
        // fixture. Production callers do not supply a policy to this API.
        let scope = owner.namespace();
        let store = Store::open_with_canonical(
            root.path().join(&scope),
            CanonicalConfig {
                scope,
                learning_enabled: false,
                ..Default::default()
            },
        )
        .unwrap();
        let mut disabled = PersonalMemory {
            owner,
            store,
            host: NativeHost::new(),
            index: None,
        };
        disabled.rebuild(owner, &cancel).unwrap();
        assert_eq!(
            disabled
                .correct(owner, revision, &id, "day", &cancel)
                .unwrap_err()
                .code,
            "ProjectionGap"
        );
        assert!(!disabled.store.canonical_report().unwrap().is_admitted());
        assert_eq!(disabled.store.journal().entries.len(), 1);
        assert!(disabled.store.canonical_drift().unwrap());
        assert_eq!(
            disabled.lookup(owner, "theme").unwrap_err().code,
            "ProjectionGap"
        );
        assert_eq!(disabled.read(owner, &id).unwrap_err().code, "ProjectionGap");
        assert_eq!(
            disabled.rebuild(owner, &cancel).unwrap_err().code,
            "ProjectionGap"
        );
        drop(disabled);

        assert!(
            matches!(PersonalMemory::open(root.path(),owner),Err(e) if e.code=="ProjectionGap")
        );
        let other = MemoryOwner::from_host(11, 43).unwrap();
        let separate = PersonalMemory::open(root.path(), other).unwrap();
        assert!(separate.lookup(other, "theme").unwrap().is_none());
    }

    fn fixture(root: &Path, owner: MemoryOwner, mut config: CanonicalConfig) -> PersonalMemory {
        config.scope = owner.namespace();
        let store = Store::open_requiring_admission(root.join(&config.scope), config).unwrap();
        let mut memory = PersonalMemory {
            owner,
            store,
            host: NativeHost::new(),
            index: None,
        };
        memory.rebuild(owner, &AtomicBool::new(false)).unwrap();
        memory
    }

    #[test]
    fn refused_preflight_leaves_prior_revision_readable_and_the_host_keeps_its_draft() {
        let dir = tempfile::tempdir().unwrap();
        let owner = MemoryOwner::from_host(9, 13).unwrap();
        let cancel = AtomicBool::new(false);
        let mut active = PersonalMemory::open(dir.path(), owner).unwrap();
        let id = active
            .remember(
                owner,
                active.revision(owner).unwrap(),
                "units",
                "metric",
                &cancel,
            )
            .unwrap();
        let expected = active.revision(owner).unwrap();
        let before = active.store.snapshot.specimen.clone();
        let ledger = active.store.root().join("episodes/episodes.v1.jsonl");
        let bytes = std::fs::read(&ledger).unwrap();
        drop(active);
        let mut disabled = fixture(
            dir.path(),
            owner,
            CanonicalConfig {
                learning_enabled: false,
                ..Default::default()
            },
        );
        let draft = String::from("imperial");
        assert_eq!(
            disabled
                .correct(owner, expected, &id, &draft, &cancel)
                .unwrap_err()
                .code,
            "AdmissionRefused"
        );
        assert_eq!(
            disabled
                .store
                .canonical_report()
                .unwrap()
                .refusals()
                .count(),
            1
        );
        assert_eq!(disabled.revision(owner).unwrap(), expected);
        assert_eq!(
            disabled.lookup(owner, "units").unwrap().unwrap().value,
            "metric"
        );
        assert_eq!(disabled.store.snapshot.specimen, before);
        assert_eq!(std::fs::read(&ledger).unwrap(), bytes);
        assert!(!disabled.store.canonical_drift().unwrap());
        drop(disabled);

        let mut reopened = PersonalMemory::open(dir.path(), owner).unwrap();
        assert_eq!(reopened.revision(owner).unwrap(), expected);
        assert_eq!(reopened.read(owner, &id).unwrap().unwrap().value, "metric");
        // The caller explicitly retries its still-owned draft.
        reopened
            .correct(owner, expected, &id, &draft, &cancel)
            .unwrap();
        assert_eq!(reopened.read(owner, &id).unwrap().unwrap().value, draft);
    }

    #[test]
    fn an_actual_commit_refusal_after_preflight_preserves_the_first_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let owner = MemoryOwner::from_host(2, 7).unwrap();
        let cancel = AtomicBool::new(false);
        // One token remains after the first edit. Both proposed operations
        // pass independently. Only the document edit can then commit.
        let mut limited = fixture(
            dir.path(),
            owner,
            CanonicalConfig {
                token_budget: 2,
                ..Default::default()
            },
        );
        let id = limited
            .remember(
                owner,
                limited.revision(owner).unwrap(),
                "place",
                "lake",
                &cancel,
            )
            .unwrap();
        let expected = limited.revision(owner).unwrap();
        assert_eq!(
            limited
                .forget(owner, expected, &id, &cancel)
                .unwrap_err()
                .code,
            "ProjectionGap"
        );
        let operations = &limited.store.canonical_report().unwrap().operations;
        assert_eq!(operations.len(), 2);
        let receipt = operations[0].decision.receipt().unwrap();
        assert!(operations[1].decision.is_refused());
        assert_eq!(limited.store.journal().entries.len(), 2);
        assert_eq!(
            limited
                .store
                .journal()
                .last_edit()
                .unwrap()
                .episode
                .as_bytes(),
            &receipt.episode_digest
        );
        assert!(!limited.store.forget_agreement().unwrap().agrees());
        assert_eq!(
            limited.lookup(owner, "place").unwrap_err().code,
            "ProjectionGap"
        );
        drop(limited);
        assert!(matches!(PersonalMemory::open(dir.path(),owner),Err(e) if e.code=="ProjectionGap"));
    }
}
