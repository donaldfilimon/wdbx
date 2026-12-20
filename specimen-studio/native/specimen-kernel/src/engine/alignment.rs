//! Literal slot assignment, synthesis contract v1 (retained by v2).
//! All decisions are made on immutable references before the remix is attempted.
use super::{Result, cancelled, error, rows, text};
use num_rational::{BigRational, Ratio};
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicBool,
};

type Score = Ratio<u64>;

struct Literal<'a> {
    words: Vec<&'a str>,
    pairs: Vec<(&'a str, &'a str)>,
}

impl<'a> Literal<'a> {
    fn new(action: &'a str) -> Option<Self> {
        if action.contains('&') {
            return None;
        }
        let mut words = action.split_whitespace().collect::<Vec<_>>();
        let mut pairs = words
            .windows(2)
            .map(|pair| (pair[0], pair[1]))
            .collect::<Vec<_>>();
        words.sort_unstable();
        pairs.sort_unstable();
        Some(Self { words, pairs })
    }
    fn score(&self, other: &Self) -> Score {
        (overlap(&self.words, &other.words) * 2 + overlap(&self.pairs, &other.pairs)) * 100 / 3
    }
}

// Merge sorted multisets, consuming repeated occurrences individually.
fn overlap<T: Ord>(a: &[T], b: &[T]) -> Score {
    let (mut i, mut j, mut common) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                common += 1;
                i += 1;
                j += 1;
            }
        }
    }
    let total = a.len() + b.len() - common;
    if total == 0 {
        Score::from_integer(1)
    } else {
        Score::new(common as u64, total as u64)
    }
}

// Exhaustive donor assignments up to eight slots. Prefixes consuming the
// same donors admit the same suffixes; retain the best sum and lexical tie.
// A single edge fits u64 under the 8,000-byte limit. A sum of independently
// reduced fractions may not, so do not round the sum or cross-products.
fn optimal(edges: &[Vec<Option<Score>>]) -> Option<Vec<usize>> {
    let mut states = BTreeMap::from([(
        0u16,
        (BigRational::from_integer(0.into()), Reverse(Vec::new())),
    )]);
    for row in edges {
        let mut next = BTreeMap::new();
        for (mask, (score, Reverse(prefix))) in states {
            for (d, weight) in row.iter().enumerate() {
                let Some(weight) = weight else { continue };
                let bit = 1u16 << d;
                if mask & bit != 0 {
                    continue;
                }
                let mut path = prefix.clone();
                path.push(d);
                let sum =
                    &score + BigRational::new((*weight.numer()).into(), (*weight.denom()).into());
                let candidate = (sum, Reverse(path));
                let entry = next.entry(mask | bit).or_insert_with(|| candidate.clone());
                if candidate > *entry {
                    *entry = candidate;
                }
            }
        }
        states = next;
    }
    states.into_values().max().map(|(_, Reverse(path))| path)
}

fn greedy(edges: &[Vec<Option<Score>>]) -> Option<Vec<usize>> {
    let mut ordered = Vec::new();
    for (r, row) in edges.iter().enumerate() {
        for (d, weight) in row.iter().enumerate() {
            if let Some(score) = weight {
                ordered.push((Reverse(*score), r, d));
            }
        }
    }
    ordered.sort_unstable();
    let mut assigned = vec![None; edges.len()];
    let mut used = BTreeSet::new();
    for (_, r, d) in ordered {
        if assigned[r].is_none() && used.insert(d) {
            assigned[r] = Some(d);
        }
    }
    assigned.into_iter().collect()
}

pub(super) struct Alignment<'a> {
    pub pairs: Vec<(usize, &'a Value)>,
    pub retired: BTreeSet<&'a str>,
}

pub(super) fn align<'a>(
    weak: &'a [Value],
    strong: &'a [Value],
    cancel: &AtomicBool,
) -> Result<Option<Alignment<'a>>> {
    let mut recipients = weak.iter().enumerate().collect::<Vec<_>>();
    let mut donors = strong.iter().collect::<Vec<_>>();
    recipients.sort_unstable_by_key(|(_, a)| text(a, "id"));
    donors.sort_unstable_by_key(|a| text(a, "id"));
    let (active, tail) = recipients.split_at(weak.len().min(strong.len()));
    if tail.iter().any(|(_, slot)| slot["remixed"] == true) {
        return Ok(None);
    }
    let actions = donors
        .iter()
        .map(|d| Literal::new(text(d, "action")))
        .collect::<Vec<_>>();
    let mut edges = Vec::new();
    for (_, recipient) in active {
        cancelled(cancel)?;
        let Some(literal) = Literal::new(text(recipient, "action")) else {
            return Ok(None);
        };
        let row = actions
            .iter()
            .map(|action| {
                let score = literal.score(action.as_ref()?);
                (score >= Score::from_integer(20)).then_some(score)
            })
            .collect::<Vec<_>>();
        if row.iter().all(Option::is_none) {
            return Ok(None);
        }
        edges.push(row);
    }
    let chosen = if weak.len().max(strong.len()) <= 8 {
        optimal(&edges)
    } else {
        greedy(&edges)
    };
    Ok(chosen.map(|assignment| Alignment {
        pairs: active
            .iter()
            .zip(assignment)
            .map(|((i, _), d)| (*i, donors[d]))
            .collect(),
        retired: tail.iter().map(|(_, slot)| text(slot, "id")).collect(),
    }))
}

/// Older snapshots may lack the pair of extension fields. New events must
/// preserve both, with a one-to-one mapping and permanently disjoint tail.
pub(crate) fn validate_lineage(state: &Value) -> Result<()> {
    let invalid = || error("MalformedSave", "Invalid or reused mutation slot history");
    let mut retired = BTreeSet::new();
    let mut remixed = BTreeMap::new();
    for event in rows(state, "mutations") {
        if event.get("mapping").is_none() && event.get("retiredSlots").is_none() {
            continue;
        }
        let mapping = event["mapping"].as_array().ok_or_else(invalid)?;
        let tail = event["retiredSlots"].as_array().ok_or_else(invalid)?;
        if mapping.is_empty() || mapping.len() + tail.len() > 100 {
            return Err(invalid());
        }
        let mut previous = "";
        let mut donors = BTreeSet::new();
        for pair in mapping {
            let r = text(pair, "recipient");
            let d = text(pair, "donor");
            if r <= previous
                || d.is_empty()
                || !donors.insert(d)
                || retired.contains(r)
                || retired.contains(d)
            {
                return Err(invalid());
            }
            previous = r;
        }
        let slot = text(event, "slot");
        if !mapping.iter().any(|p| text(p, "recipient") == slot)
            || remixed.insert(slot, text(event, "recipient")).is_some()
        {
            return Err(invalid());
        }
        for value in tail {
            let id = value.as_str().ok_or_else(invalid)?;
            if id <= previous
                || donors.contains(id)
                || remixed.contains_key(id)
                || !retired.insert(id)
            {
                return Err(invalid());
            }
            previous = id;
        }
    }
    if !retired.is_empty() || !remixed.is_empty() {
        for node in rows(state, "nodes") {
            for slot in rows(node, "entries")
                .iter()
                .flat_map(|entry| rows(entry, "alternatives"))
            {
                let id = text(slot, "id");
                if retired.contains(id)
                    || remixed
                        .get(id)
                        .is_some_and(|owner| *owner != text(node, "ref") || slot["remixed"] != true)
                {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lexical_assignment_breaks_exact_ties_and_greedy_rejects_partial_results() {
        let n = |numerator| Some(Score::new(numerator, 3));
        let equal = vec![vec![n(131), n(130)], vec![n(128), n(127)]];
        assert_eq!(optimal(&equal), Some(vec![0, 1]));
        let conflict = vec![vec![n(131), n(130)], vec![n(128), None]];
        assert_eq!(optimal(&conflict), Some(vec![1, 0]));
        assert_eq!(greedy(&conflict), None);
        let nine = vec![vec![n(100); 9]; 9];
        assert_eq!(greedy(&nine), Some((0..9).collect()));
    }
    #[test]
    fn literal_similarity_preserves_order_counts_and_case() {
        let score = |a, b| Literal::new(a).unwrap().score(&Literal::new(b).unwrap());
        assert_eq!(score("hello", "hello"), Score::from_integer(100));
        assert_eq!(score("a b", "b a"), Score::new(200, 3));
        assert_eq!(score("a a a", "a a"), Score::new(550, 9));
        assert_eq!(score("A b", "a b"), Score::new(200, 9));
        assert_eq!(score("yes", "yes!"), Score::new(100, 3));
    }
}
