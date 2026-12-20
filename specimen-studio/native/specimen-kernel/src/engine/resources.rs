//! Snapshot-scoped side resources. An index hit supplies original data for
//! relevance checks. Neither phrase matching nor support runs a node scorer.
use super::{rows, text};
use crate::language::{self, Expr, Scope};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Only thesaurus and chargebook allow substrings (also inside a word).
/// Sorted normalized terms form a prefix index without allocating a trie.
#[derive(Default)]
struct Phrases(Vec<(String, usize)>);

impl Phrases {
    fn matches(&self, normalized: &str) -> BTreeSet<usize> {
        // Several occurrences of a term contribute once. Restore document
        // order, including duplicate keys, for clamping and fan-out limits.
        let mut hits = BTreeSet::new();
        let (empty, terms) = self
            .0
            .split_at(self.0.partition_point(|(key, _)| key.is_empty()));
        hits.extend(empty.iter().map(|(_, i)| *i));
        if terms.is_empty() {
            return hits;
        }
        for (start, _) in normalized.char_indices() {
            let mut matching = terms;
            for (depth, byte) in normalized[start..].bytes().enumerate() {
                // The preceding prefix is shared and exact matches have
                // already been consumed, so every term has a next byte.
                matching =
                    &matching[matching.partition_point(|(key, _)| key.as_bytes()[depth] < byte)..];
                matching =
                    &matching[..matching.partition_point(|(key, _)| key.as_bytes()[depth] == byte)];
                let (exact, longer) =
                    matching.split_at(matching.partition_point(|(key, _)| key.len() == depth + 1));
                hits.extend(exact.iter().map(|(_, i)| *i));
                if longer.is_empty() {
                    break;
                }
                matching = longer;
            }
        }
        hits
    }
}

pub(super) struct ResourceIndex<'a> {
    items: &'a [Value],
    by_id: BTreeMap<String, Vec<&'a Value>>,
    thesaurus: Phrases,
    chargebook: Phrases,
    pub(super) visits: usize,
}

impl<'a> ResourceIndex<'a> {
    pub(super) fn new(state: &'a Value) -> Self {
        let items = rows(state, "resources");
        let mut by_id: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
        let mut thesaurus = Phrases::default();
        let mut chargebook = Phrases::default();
        for (i, resource) in items.iter().enumerate() {
            let original = text(resource, "text");
            let id = language::identify(original).id;
            for key in [
                text(resource, "ref"),
                text(resource, "patternId"),
                &id,
                text(resource, "resourceId"),
            ] {
                if !key.is_empty() {
                    by_id.entry(key.to_owned()).or_default().push(resource);
                }
            }
            match text(resource, "subsystem") {
                "thesaurus" => thesaurus.0.push((language::normalize(original), i)),
                "chargebook" => chargebook.0.push((language::normalize(original), i)),
                _ => (),
            }
        }
        thesaurus.0.sort_unstable();
        chargebook.0.sort_unstable();
        Self {
            items,
            by_id,
            thesaurus,
            chargebook,
            visits: 0,
        }
    }

    pub(super) fn synonyms(
        &mut self,
        normalized: &str,
    ) -> impl Iterator<Item = &'a Value> + use<'a> {
        let hits = self.thesaurus.matches(normalized);
        self.visits += hits.len();
        let items = self.items;
        hits.into_iter().map(move |i| &items[i])
    }

    pub(super) fn charges(&mut self, input: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
        let hits = self.chargebook.matches(&language::normalize(input));
        self.visits += hits.len();
        let items = self.items;
        hits.into_iter().map(move |i| &items[i])
    }
    pub(super) fn support(&mut self, input: &str, action: &str, node: &Value) -> Vec<Value> {
        let query = language::normalize(&format!("{input} {action}"));
        fn literals(expr: &[Expr], keys: &mut BTreeSet<String>) {
            for item in expr {
                if let Expr::Call { name, args } = item {
                    if name.eq_ignore_ascii_case("LookUp") || name.eq_ignore_ascii_case("memory") {
                        for arg in args {
                            let text = arg
                                .iter()
                                .filter_map(|e| {
                                    if let Expr::Text { value } = e {
                                        Some(value.as_str())
                                    } else {
                                        None
                                    }
                                })
                                .collect::<String>();
                            keys.insert(text.trim().to_owned());
                        }
                    }
                    for arg in args {
                        literals(arg, keys);
                    }
                }
            }
        }
        let mut explicit = BTreeSet::new();
        if let Ok(ast) = language::parse(action, Scope::NodeAction) {
            literals(&ast, &mut explicit);
        }
        let mut keys = language::tokens(&query)
            .iter()
            .map(|t| language::identify(t).id)
            .chain([
                language::identify(input).id,
                language::identify(action).id,
                text(node, "patternId").into(),
            ])
            .collect::<BTreeSet<_>>();
        for key in &explicit {
            keys.insert(key.clone());
            keys.insert(language::identify(key).id);
        }
        let mut seen = BTreeSet::new();
        keys.iter()
            .filter_map(|key| self.by_id.get(key))
            .flatten()
            .filter(|r| seen.insert(text(r, "ref")))
            .filter(|r| {
                self.visits += 1;
                (!text(r, "resourceId").is_empty()
                    && text(r, "resourceId") == text(node, "patternId"))
                    || explicit.contains(text(r, "ref"))
                    || explicit.contains(text(r, "patternId"))
                    || explicit.contains(text(r, "text"))
                    || query.contains(&language::normalize(text(r, "text")))
            })
            .map(|r| (*r).clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indexed_substrings_equal_direct_contains_in_document_order() {
        let keys = [
            "é", "étoile", "toile", "a", "", "aa", "aaa", "a", "aab", "à", "🙂", "🙂🙂",
        ];
        let mut index = Phrases(
            keys.iter()
                .enumerate()
                .map(|(i, key)| (key.to_string(), i))
                .collect(),
        );
        index.0.sort_unstable();
        for input in ["", "étoile", "aaabaa", "🙂🙂🙂", "àéa", "unrelated", "cat"] {
            let expected = keys
                .iter()
                .enumerate()
                .filter_map(|(i, key)| input.contains(key).then_some(i))
                .collect::<BTreeSet<_>>();
            assert_eq!(index.matches(input), expected);
        }
    }
}
