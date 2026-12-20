//! Optional exact-key tuning over caller-supplied synthetic workloads.
//! The choice borrows one immutable table and population. Changing the
//! table requires dropping the choice, so stale tuning cannot survive edits.
use super::{EntryRef, HybridTable, PatternKey, Population};
use crate::{
    Result, error,
    host::Host,
    search::{MAX_RAFT_CHUNK, Search},
};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupMethod {
    Loop,
    Index,
    Rafts,
}

#[derive(Clone, Copy, Debug)]
pub struct LookupLimits {
    pub chunk: usize,
    pub workers: usize,
}

pub struct TunedLookup<'a> {
    table: &'a HybridTable,
    population: &'a Population,
    search: &'a dyn Search,
    limits: LookupLimits,
    method: LookupMethod,
}

fn checkpoint(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(error("Cancelled", "Lookup cancelled"));
    }
    Ok(())
}

impl HybridTable {
    /// Take three measurements per available strategy on exactly the same
    /// queries. Compare every answer (including order and duplicates) against
    /// the untuned lookup before allowing its timings into the decision.
    pub fn sandbox<'a>(
        &'a self,
        population: &'a Population,
        queries: &[PatternKey],
        host: &Host<'a>,
        limits: LookupLimits,
        cancel: &AtomicBool,
    ) -> Result<TunedLookup<'a>> {
        if !(1..=MAX_RAFT_CHUNK).contains(&limits.chunk)
            || !(1..=64).contains(&limits.workers)
            || !(1..=32).contains(&queries.len())
        {
            return Err(error(
                "BudgetExceeded",
                "Invalid sandbox limits or workload",
            ));
        }
        checkpoint(cancel)?;
        let mut plan = TunedLookup {
            table: self,
            population,
            search: host.search,
            limits,
            method: LookupMethod::Loop,
        };
        // Small populations have no hash index; no worker is needed either.
        if !self.indexes.entries.contains_key(population) {
            return Ok(plan);
        }
        let expected = queries
            .iter()
            .map(|key| self.find_all(population, key))
            .collect::<Vec<_>>();
        let methods = [LookupMethod::Loop, LookupMethod::Index, LookupMethod::Rafts];
        let mut durations = [vec![], vec![], vec![]];
        let mut correct = [true; 3];
        for _ in 0..3 {
            for (i, method) in methods.iter().enumerate() {
                plan.method = *method;
                let start = host.env.monotonic_ms();
                let actual = queries
                    .iter()
                    .map(|key| plan.find_all(key, cancel))
                    .collect::<Result<Vec<_>>>()?;
                let elapsed = host.env.monotonic_ms() - start;
                correct[i] &= actual == expected && elapsed.is_finite() && elapsed >= 0.;
                durations[i].push(elapsed);
            }
        }
        checkpoint(cancel)?;
        let medians = durations.map(|mut times| {
            times.sort_by(f64::total_cmp);
            times[1]
        });
        let fastest = (0..methods.len())
            .filter(|&i| correct[i])
            .min_by(|&a, &b| medians[a].total_cmp(&medians[b]))
            .ok_or_else(|| error("Invalid", "No reliable sandbox result"))?;
        plan.method = if correct[0] && medians[0] - medians[fastest] < 0.05 * medians[fastest] {
            LookupMethod::Loop
        } else {
            methods[fastest]
        };
        Ok(plan)
    }
}

impl TunedLookup<'_> {
    pub fn method(&self) -> LookupMethod {
        self.method
    }

    pub fn find_all(&self, key: &PatternKey, cancel: &AtomicBool) -> Result<Vec<EntryRef>> {
        checkpoint(cancel)?;
        let entries = self.table.entries();
        let matches =
            |i: usize| &entries[i].population == self.population && &entries[i].key == key;
        let result = match self.method {
            LookupMethod::Loop => {
                let mut result = Vec::new();
                for (i, entry) in entries.iter().enumerate() {
                    if i % self.limits.chunk == 0 {
                        checkpoint(cancel)?;
                    }
                    if matches(i) {
                        result.push(entry.reference);
                    }
                }
                result
            }
            LookupMethod::Index => self.table.find_all(self.population, key),
            LookupMethod::Rafts => {
                let indices = self.search.find_all(
                    entries.len(),
                    &matches,
                    self.limits.chunk,
                    self.limits.workers,
                    cancel,
                    &|_, _| {},
                )?;
                indices
                    .into_iter()
                    .map(|i| {
                        entries
                            .get(i)
                            .map(|e| e.reference)
                            .ok_or_else(|| error("Invalid", "Invalid worker index"))
                    })
                    .collect::<Result<Vec<_>>>()?
            }
        };
        checkpoint(cancel)?;
        Ok(result)
    }
}
