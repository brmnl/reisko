//! The command `coverage`: which flops of a situation are solved.

use std::collections::{BTreeMap, BTreeSet};

use reisko_cards::{Card, canonical_flops};
use serde::Serialize;
use serde_json::Value;

use crate::SCHEMA;
use crate::cli::CoverageArgs;
use crate::error::CliError;
use crate::flops::FlopType;
use crate::packs::{Opened, leaves, line, percent, rejected};
use crate::work::{flop_name, shown};

/// The fields of a job that do not change the situation: its name and
/// description, its flops, who made the data, what a machine may use, and
/// whether the pack carries the values for a safe re-solve of the turn.
const NOT_THE_SITUATION: [&str; 7] = [
    "name",
    "description",
    "flops",
    "data.license",
    "data.generated_by",
    "solve.memory_limit",
    "pack.turn_values",
];

/// The largest number of flops that the text lists without `--list`.
const SHORT_LIST: usize = 20;

/// The result of `coverage` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct CoverageOutput {
    schema: u32,
    kind: &'static str,
    packs: Vec<String>,
    /// All strategically distinct flops.
    all: Counts,
    /// The flops that the jobs of the packs list.
    job: Counts,
    types: Vec<TypeCounts>,
    /// The flops that no pack holds, of all flops.
    missing: Vec<String>,
    /// The flops that a job lists and no pack holds.
    missing_of_job: Vec<String>,
    /// The flops that more than one pack holds.
    more_than_once: Vec<String>,
    /// The number of solved flops that a pack holds with the values for a
    /// safe re-solve of the turn.
    with_turn_values: usize,
    target: f64,
    /// The solved flops that are above the target of their job.
    missed_target: Vec<Missed>,
}

/// Flops that are solved and flops that are not.
#[derive(Debug, Serialize)]
struct Counts {
    count: usize,
    solved: usize,
    missing: usize,
}

/// The flops of one type.
#[derive(Debug, Serialize)]
struct TypeCounts {
    #[serde(rename = "type")]
    flop_type: FlopType,
    count: usize,
    solved: usize,
    missing: usize,
}

/// A flop that missed the target.
#[derive(Debug, Serialize)]
struct Missed {
    flop: String,
    exploitability_share: f64,
}

/// Returns the job of a pack without the fields that do not change the
/// situation.
fn situation(opened: &Opened) -> BTreeMap<String, Value> {
    let mut fields = leaves(&opened.job.to_value());
    for field in NOT_THE_SITUATION {
        fields.remove(field);
    }
    fields
}

/// Lists the flops that one or more packs of a situation hold, against all
/// flops and against the flops of their jobs.
pub(crate) fn coverage(args: &CoverageArgs) -> Result<CoverageOutput, CliError> {
    let mut packs = Vec::with_capacity(args.packs.len());
    for path in &args.packs {
        packs.push(Opened::open(path)?);
    }
    let Some((first, others)) = packs.split_first() else {
        return Err(CliError::Store(String::from("no pack was given")));
    };
    let reference = situation(first);
    for other in others {
        let fields = situation(other);
        let differs = reference
            .iter()
            .find(|(field, value)| fields.get(*field) != Some(*value))
            .map(|(field, _)| field.clone())
            .or_else(|| {
                fields
                    .keys()
                    .find(|field| !reference.contains_key(*field))
                    .cloned()
            });
        if let Some(field) = differs {
            let reason = format!(
                "the pack is of another situation than {}: the field {field} of its job differs",
                shown(&first.path)
            );
            return Err(rejected(&other.path, reason));
        }
    }

    let mut solved: BTreeSet<[Card; 3]> = BTreeSet::new();
    let mut more_than_once = BTreeSet::new();
    let mut of_job: BTreeSet<[Card; 3]> = BTreeSet::new();
    let mut missed_target = Vec::new();
    let mut with_turn_values: BTreeSet<[Card; 3]> = BTreeSet::new();
    let target = first.job.solve_options().target();
    for pack in &packs {
        of_job.extend(pack.job.flops().iter().copied());
        for flop in pack.flops() {
            if pack.job.turn_values() {
                with_turn_values.insert(flop);
            }
            if !solved.insert(flop) {
                more_than_once.insert(flop);
            }
            let share = pack.info().exploitability(flop.map(Card::id));
            if let Some(share) = share.filter(|share| *share > target) {
                missed_target.push(Missed {
                    flop: flop_name(flop),
                    exploitability_share: share,
                });
            }
        }
    }

    let all: Vec<[Card; 3]> = canonical_flops().iter().map(|flop| flop.cards()).collect();
    let mut by_type: BTreeMap<FlopType, (usize, usize)> = BTreeMap::new();
    for flop in &all {
        let counts = by_type.entry(FlopType::of(*flop)).or_default();
        counts.0 += 1;
        counts.1 += usize::from(solved.contains(flop));
    }
    let names = |flops: &mut dyn Iterator<Item = &[Card; 3]>| -> Vec<String> {
        flops.map(|flop| flop_name(*flop)).collect()
    };
    let missing = names(&mut all.iter().filter(|flop| !solved.contains(*flop)));
    let missing_of_job = names(&mut of_job.iter().filter(|flop| !solved.contains(*flop)));
    let solved_of_job = of_job.iter().filter(|flop| solved.contains(*flop)).count();
    Ok(CoverageOutput {
        schema: SCHEMA,
        kind: "coverage",
        packs: packs.iter().map(|pack| shown(&pack.path)).collect(),
        all: Counts {
            count: all.len(),
            solved: all.len() - missing.len(),
            missing: missing.len(),
        },
        job: Counts {
            count: of_job.len(),
            solved: solved_of_job,
            missing: missing_of_job.len(),
        },
        types: by_type
            .into_iter()
            .map(|(flop_type, (count, solved))| TypeCounts {
                flop_type,
                count,
                solved,
                missing: count - solved,
            })
            .collect(),
        missing,
        missing_of_job,
        more_than_once: names(&mut more_than_once.iter()),
        with_turn_values: with_turn_values.len(),
        target,
        missed_target,
    })
}

impl CoverageOutput {
    /// Writes the result as text. Long lists of flops are left out unless
    /// `list` is set.
    pub(crate) fn text(&self, list: bool) -> String {
        let mut text = String::new();
        for pack in &self.packs {
            line(&mut text, format_args!("pack: {pack}"));
        }
        line(
            &mut text,
            format_args!(
                "all flops: {} of {} solved, {} missing",
                self.all.solved, self.all.count, self.all.missing
            ),
        );
        line(
            &mut text,
            format_args!(
                "flops of the job: {} of {} solved, {} missing",
                self.job.solved, self.job.count, self.job.missing
            ),
        );
        line(
            &mut text,
            format_args!(
                "values for a safe re-solve of the turn: {} of {} solved flops",
                self.with_turn_values, self.all.solved
            ),
        );
        for counts in &self.types {
            let name = serde_json::to_value(counts.flop_type).unwrap_or_default();
            line(
                &mut text,
                format_args!(
                    "  {}: {} of {} solved, {} missing",
                    name.as_str().unwrap_or_default(),
                    counts.solved,
                    counts.count,
                    counts.missing
                ),
            );
        }
        let mut flops = |title: &str, flops: &[String]| {
            if flops.is_empty() {
                return;
            }
            if list || flops.len() <= SHORT_LIST {
                line(&mut text, format_args!("{title}: {}", flops.join(" ")));
            } else {
                line(
                    &mut text,
                    format_args!("{title}: {} flops; --list shows them", flops.len()),
                );
            }
        };
        flops("missing of the job", &self.missing_of_job);
        flops("missing of all flops", &self.missing);
        flops("in more than one pack", &self.more_than_once);
        if self.missed_target.is_empty() {
            line(
                &mut text,
                format_args!(
                    "target: {} of the pot; no flop is above it",
                    percent(self.target)
                ),
            );
        } else {
            line(
                &mut text,
                format_args!(
                    "target: {} of the pot; {} flops are above it",
                    percent(self.target),
                    self.missed_target.len()
                ),
            );
            for missed in &self.missed_target {
                line(
                    &mut text,
                    format_args!(
                        "  {}: {}",
                        missed.flop,
                        percent(missed.exploitability_share)
                    ),
                );
            }
        }
        text
    }
}
