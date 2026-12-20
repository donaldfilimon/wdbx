//! Literal all-term search over one verified projection. The host can queue
//! a handle, but the handle never keeps a cache or a store alive.
use super::{Fact, Index, MemoryOwner, PersonalMemory, Revision, gap};
use crate::{
    Result, error,
    scheduler::{Job, Priority, Scheduler},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, Weak},
};

#[derive(Default)]
pub(super) struct TermIndex {
    // Shared key values preserve deterministic lexical ordering across posts.
    postings: BTreeMap<String, BTreeSet<Arc<str>>>,
    scheduler: Arc<Scheduler>,
}

fn terms(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
}

impl TermIndex {
    pub(super) fn insert(&mut self, key: &str, value: &str) {
        let address: Arc<str> = Arc::from(key);
        for term in terms(key).chain(terms(value)) {
            self.postings
                .entry(term)
                .or_default()
                .insert(Arc::clone(&address));
        }
    }
}

/// Single-use host work item. Dropping it performs no work. Neither results
/// nor jobs are persisted, including when the same owner reopens a store.
pub struct SearchJob {
    id: String,
    revision: Revision,
    scheduler: Weak<Scheduler>,
    query: BTreeSet<String>,
    limit: usize,
    status: Mutex<Status>,
}

enum Status {
    Pending,
    Running,
    Cancelled,
    Completed,
}

impl SearchJob {
    fn status(&self) -> Result<MutexGuard<'_, Status>> {
        self.status
            .lock()
            .map_err(|_| error("Scheduler", "Search state unavailable"))
    }

    fn start(&self) -> Result<()> {
        let mut status = self.status()?;
        match *status {
            Status::Pending => {
                *status = Status::Running;
                Ok(())
            }
            Status::Cancelled => {
                *status = Status::Completed;
                Err(error("Cancelled", "Search cancelled"))
            }
            _ => Err(error("SpentJob", "Search already dispatched")),
        }
    }

    fn check(&self) -> Result<()> {
        if matches!(*self.status()?, Status::Cancelled) {
            return Err(error("Cancelled", "Search cancelled"));
        }
        Ok(())
    }

    // Serialize the last cancellation check and publication. The permit
    // remains held here, so a late cancel cannot enqueue an early cancel
    // for an already released job.
    fn finish<T>(&self, result: Result<T>) -> Result<T> {
        let mut status = self.status()?;
        let cancelled = matches!(*status, Status::Cancelled);
        *status = Status::Completed;
        if cancelled {
            Err(error("Cancelled", "Search cancelled"))
        } else {
            result
        }
    }
}

impl PersonalMemory {
    /// Match every literal alphanumeric term in the key or value, ignoring
    /// case and punctuation. Return at most 100 facts in original key order.
    pub fn search(&self, actor: MemoryOwner, query: &str, limit: usize) -> Result<Vec<&Fact>> {
        self.run_search(actor, &self.prepare_search(actor, query, limit)?)
    }

    /// Prepare the request without copying any fact into the host's job.
    pub fn prepare_search(
        &self,
        actor: MemoryOwner,
        query: &str,
        limit: usize,
    ) -> Result<SearchJob> {
        let index = self.view(actor)?;
        if query.len() > 2000 || !(1..=100).contains(&limit) {
            return Err(error(
                "BudgetExceeded",
                "Search requires up to 2,000 bytes and 1–100 results",
            ));
        }
        let query = terms(query).collect::<BTreeSet<_>>();
        if query.is_empty() {
            return Err(error("Invalid", "Enter at least one search term"));
        }
        Ok(SearchJob {
            id: crate::uid(),
            revision: self.revision(actor)?,
            scheduler: Arc::downgrade(&index.search.scheduler),
            query,
            limit,
            status: Mutex::new(Status::Pending),
        })
    }

    fn checked_search(&self, actor: MemoryOwner, job: &SearchJob) -> Result<&Index> {
        self.check(job.revision.owner)?;
        let index = self.view(actor)?;
        // Same logical revision after reopening, or an explicit rebuild,
        // must not authorize work queued on a previous projection.
        if job.revision != self.revision(actor)?
            || !job
                .scheduler
                .ptr_eq(&Arc::downgrade(&index.search.scheduler))
        {
            return Err(error(
                "StaleJob",
                "Memory view changed. Prepare the search again.",
            ));
        }
        Ok(index)
    }

    /// Cancel before or during dispatch. A different profile cannot consume,
    /// cancel or inspect this ticket, even if revision numbers coincide.
    pub fn cancel_search(&self, actor: MemoryOwner, job: &SearchJob) -> Result<()> {
        let index = self.checked_search(actor, job)?;
        let mut status = job.status()?;
        match *status {
            Status::Completed => return Err(error("SpentJob", "Search already completed")),
            Status::Running => index.search.scheduler.cancel(&job.id),
            Status::Pending | Status::Cancelled => {}
        }
        *status = Status::Cancelled;
        Ok(())
    }

    /// Dispatch one search through the Studio scheduler. Resolve references
    /// only against the verified live index after owner and revision checks.
    pub fn run_search(&self, actor: MemoryOwner, job: &SearchJob) -> Result<Vec<&Fact>> {
        let index = self.checked_search(actor, job)?;
        job.start()?;
        index.dispatch(job)
    }
}

impl Index {
    fn dispatch(&self, job: &SearchJob) -> Result<Vec<&Fact>> {
        let permit =
            match self
                .search
                .scheduler
                .begin_state(job.id.clone(), None, 30, Priority::Foreground)
            {
                Ok(permit) => permit,
                Err(e) => return job.finish(Err(e)),
            };
        let result = self.resolve(job, &permit);
        job.finish(result)
    }

    fn resolve(&self, job: &SearchJob, permit: &Job<'_>) -> Result<Vec<&Fact>> {
        // A bounded scheduler queue may have evicted an early cancellation
        // between start and registration. The ticket itself remembers it.
        job.check()?;
        let mut lists = Vec::with_capacity(job.query.len());
        for term in &job.query {
            permit.check()?;
            let Some(list) = self.search.postings.get(term) else {
                return Ok(Vec::new());
            };
            lists.push(list);
        }
        lists.sort_unstable_by_key(|list| list.len());
        let mut hits = Vec::new();
        for key in lists[0] {
            permit.check()?;
            if lists[1..].iter().all(|list| list.contains(key)) {
                let node = self.keys.get(key.as_ref()).ok_or_else(gap)?;
                hits.push(self.facts.get(node).ok_or_else(gap)?);
                if hits.len() == job.limit {
                    break;
                }
            }
        }
        permit.check()?;
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn only_the_owner_can_cancel_a_waiting_search_and_the_permit_is_released() {
        let root = tempfile::tempdir().unwrap();
        let me = MemoryOwner::from_host(5, 1).unwrap();
        let peer = MemoryOwner::from_host(5, 2).unwrap();
        let memory = PersonalMemory::open(root.path(), me).unwrap();
        let request = memory.prepare_search(me, "units", 1).unwrap();
        let scheduler = &memory.view(me).unwrap().search.scheduler;
        let held = scheduler
            .begin_state("fixture".into(), None, 30, Priority::Foreground)
            .unwrap();
        thread::scope(|s| {
            let pending = s.spawn(|| memory.run_search(me, &request).map(|hits| hits.len()));
            let until = Instant::now() + Duration::from_secs(5);
            while !scheduler.active().contains(&request.id)
                && !pending.is_finished()
                && Instant::now() < until
            {
                thread::sleep(Duration::from_millis(1));
            }
            let registered = scheduler.active().contains(&request.id);
            let denial = memory.cancel_search(peer, &request);
            let cancelled = memory.cancel_search(me, &request);
            drop(held);
            let finished = pending.join().unwrap();
            assert!(registered);
            assert_eq!(denial.unwrap_err().code, "WrongScope");
            cancelled.unwrap();
            assert_eq!(finished.unwrap_err().code, "Cancelled");
        });
        assert!(scheduler.active().is_empty());
        assert!(memory.search(me, "units", 1).unwrap().is_empty());
    }

    #[test]
    fn ticket_cancellation_survives_early_eviction_and_late_empty_publication() {
        let root = tempfile::tempdir().unwrap();
        let actor = MemoryOwner::from_host(2, 1).unwrap();
        let memory = PersonalMemory::open(root.path(), actor).unwrap();
        let index = memory.view(actor).unwrap();
        let scheduler = &index.search.scheduler;
        let early = memory.prepare_search(actor, "missing", 1).unwrap();
        early.start().unwrap();
        memory.cancel_search(actor, &early).unwrap();
        for i in 0..65 {
            scheduler.cancel(&format!("unrelated-{i}"));
        }
        assert_eq!(index.dispatch(&early).unwrap_err().code, "Cancelled");

        let late = memory.prepare_search(actor, "missing", 1).unwrap();
        late.start().unwrap();
        let permit = scheduler
            .begin_state(late.id.clone(), None, 30, Priority::Foreground)
            .unwrap();
        let empty = index.resolve(&late, &permit);
        assert!(empty.as_ref().unwrap().is_empty());
        memory.cancel_search(actor, &late).unwrap();
        assert_eq!(late.finish(empty).unwrap_err().code, "Cancelled");
        drop(permit);

        let complete = memory.prepare_search(actor, "missing", 1).unwrap();
        assert!(memory.run_search(actor, &complete).unwrap().is_empty());
        assert_eq!(
            memory.cancel_search(actor, &complete).unwrap_err().code,
            "SpentJob"
        );
        // A completed ticket never consumes an early-cancel entry.
        let probe = scheduler.begin(complete.id.clone(), None, 1).unwrap();
        probe.check().unwrap();
    }
}
