//! Worker for `tools/profile_retrieval.py`. Reads the repository's frozen
//! synthetic corpus only. No caller-selected data, stores or policy inputs.
//! The driver checks every measured selection against `evaluation::run`.
use abi_wdbx::{
    evaluation::{
        self, BuiltLedger, Corpus, EvaluationConfig, FamilyFixture, constitution, ledger,
        report::file_digest,
    },
    index::ExactIndex,
    v3::episode::{ConstitutionalResult, Disposition, SignatureEvidence},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, time::Instant};

const WARMUPS: usize = 2;
const REPETITIONS: usize = 20;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy)]
enum Arm {
    Vector,
    Evidence,
}

#[derive(Serialize, PartialEq)]
struct Answer<'a> {
    family_id: &'a str,
    candidates_before_filter: Vec<&'a str>,
    candidates: Vec<&'a str>,
    top1: Option<&'a str>,
    disposition: Option<String>,
}

struct Prepared {
    corpus: Corpus,
    ledger: BuiltLedger,
    readings: BTreeMap<[u8; 32], ConstitutionalResult>,
    index: ExactIndex,
    ids: Vec<String>,
}

// The same conversion as the shipped evaluation harness. Both use the
// existing binary32 exact index against the same binary64 corpus.
#[allow(clippy::cast_possible_truncation)]
fn vector(values: &[f64]) -> Vec<f32> {
    values.iter().map(|v| *v as f32).collect()
}

impl Prepared {
    fn new(path: &Path) -> Result<(Self, Value)> {
        let start = Instant::now();
        let corpus = Corpus::load(path).map_err(|_| "Invalid frozen corpus")?;
        let load_ns = start.elapsed().as_nanos();
        let start = Instant::now();
        let ledger = ledger::build(&corpus).map_err(|_| "Synthetic ledger setup failed")?;
        let ledger_ns = start.elapsed().as_nanos();
        let start = Instant::now();
        let readings = constitution::read(&ledger.store, corpus.tenant(), &ledger.signer)
            .map_err(|_| "Canonical read failed")?;
        let projection_ns = start.elapsed().as_nanos();
        let start = Instant::now();
        let mut index = ExactIndex::new();
        let mut ids = Vec::new();
        for record in corpus.records() {
            index
                .put_vector(&vector(&record.record.vector))
                .map_err(|_| "Index setup failed")?;
            ids.push(record.record.record_id.clone());
        }
        let index_ns = start.elapsed().as_nanos();
        Ok((
            Self {
                corpus,
                ledger,
                readings,
                index,
                ids,
            },
            json!({
                "load_ns":load_ns,"ledger_ns":ledger_ns,"projection_ns":projection_ns,"index_ns":index_ns,
            }),
        ))
    }

    fn state(&self) -> Result<String> {
        let digest = file_digest(&self.ledger.scratch.path().join("episodes.v1.jsonl"));
        if digest.is_empty() {
            return Err("Missing synthetic ledger");
        }
        Ok(digest)
    }

    /// The public fixture uses member scope. Refuse a changed workload
    /// instead of widening eligibility. Both arms call this exact path.
    fn admitted(&self, id: &str) -> Result<Option<Disposition>> {
        let record = self.corpus.record(id).ok_or("Missing candidate")?;
        let digest = self
            .ledger
            .digests
            .get(id)
            .ok_or("Missing candidate receipt")?;
        let tenant = self.corpus.tenant();
        let Some(receipt) = self
            .ledger
            .store
            .find_receipt(tenant, digest)
            .map_err(|_| "Receipt lookup failed")?
        else {
            return Ok(None);
        };
        if self.corpus.query().scope != "member" {
            return Err("Unexpected frozen scope");
        }
        if receipt.guild_ref != tenant || !record.record.member_scoped {
            return Ok(None);
        }
        let Some(reading) = self.readings.get(&receipt.episode_digest) else {
            return Ok(None);
        };
        Ok(
            (reading.dimensions.cryptographic.signature != SignatureEvidence::Invalid)
                .then_some(reading.disposition),
        )
    }

    fn query<'a>(&'a self, family: &'a FamilyFixture, arm: Arm) -> Result<Answer<'a>> {
        let hits = self
            .index
            .search(&vector(&family.query_vector), self.corpus.candidate_count())
            .map_err(|_| "Exact search failed")?;
        let mut before = Vec::with_capacity(hits.len());
        let mut candidates = Vec::with_capacity(hits.len());
        let mut selected: Option<(&str, f32, Disposition)> = None;
        for hit in hits {
            let slot = usize::try_from(hit.id)
                .ok()
                .and_then(|n| n.checked_sub(1))
                .ok_or("Invalid result index")?;
            let id = self
                .ids
                .get(slot)
                .ok_or("Missing record identifier")?
                .as_str();
            before.push(id);
            let Some(disposition) = self.admitted(id)? else {
                continue;
            };
            candidates.push(id);
            match arm {
                Arm::Vector => {
                    selected.get_or_insert((id, hit.score, disposition));
                }
                Arm::Evidence if disposition != Disposition::Rejected => {
                    // Preserve explicit tiers. Prefer higher cosine within a
                    // tier and lexical ID only on a score tie.
                    if selected.is_none_or(|(best_id, score, best)| {
                        constitution::tier(disposition)
                            .cmp(&constitution::tier(best))
                            .then_with(|| score.total_cmp(&hit.score))
                            .then_with(|| id.cmp(best_id))
                            .is_lt()
                    }) {
                        selected = Some((id, hit.score, disposition));
                    }
                }
                Arm::Evidence => {}
            }
        }
        Ok(Answer {
            family_id: &family.family_id,
            candidates_before_filter: before,
            candidates,
            top1: selected.map(|(id, _, _)| id),
            disposition: match arm {
                Arm::Vector => None,
                Arm::Evidence => selected.map(|(_, _, d)| d.label().to_owned()),
            },
        })
    }
}

fn trial(path: &Path, arm: Arm) -> Result<Value> {
    let (prepared, setup) = Prepared::new(path)?;
    let before = prepared.state()?;
    let families = prepared.corpus.families();
    let answers = families
        .iter()
        .map(|family| prepared.query(family, arm))
        .collect::<Result<Vec<_>>>()?;
    let mut samples = vec![Vec::with_capacity(REPETITIONS); families.len()];
    // Rotate the first family per pass, identically across both arms.
    for pass in 1..(WARMUPS + REPETITIONS) {
        for offset in 0..families.len() {
            let i = (offset + pass) % families.len();
            let start = Instant::now();
            let result = std::hint::black_box(prepared.query(&families[i], arm)?);
            let elapsed = start.elapsed().as_nanos();
            if result != answers[i] {
                return Err("Nondeterministic retrieval");
            }
            if pass >= WARMUPS {
                samples[i].push(elapsed);
            }
        }
    }
    if prepared.state()? != before {
        return Err("Ledger changed during query");
    }
    Ok(json!({
        "corpus":file_digest(path),"ledger":before,"setup":setup,"answers":answers,
        "samples_ns":samples,"warmups":WARMUPS,"repetitions":REPETITIONS,
    }))
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/retrieval-baseline");
    let path = root.join("corpus-v1.json");
    if file_digest(&path) != "0a8567711d920fb24ac07cc6b9c79a8d7de8e2ff7bc1dffe17662b82891b8f9d" {
        return Err("Frozen synthetic corpus identity changed");
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [mode] = args.as_slice() else {
        return Err("Choose reference, vector or evidence");
    };
    let result = match mode.as_str() {
        "reference" => {
            let reference = evaluation::run(&EvaluationConfig {
                corpus_path: path,
                ..Default::default()
            })
            .map_err(|_| "Reference failed")?;
            reference
                .to_json()
                .map_err(|_| "Reference encoding failed")?
        }
        "vector" => trial(&path, Arm::Vector)?,
        "evidence" => trial(&path, Arm::Evidence)?,
        _ => return Err("Choose reference, vector or evidence"),
    };
    println!(
        "{}",
        json!({"mode":mode,"debug_assertions":cfg!(debug_assertions),"result":result})
    );
    Ok(())
}
