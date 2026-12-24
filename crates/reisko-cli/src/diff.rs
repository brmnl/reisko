//! The command `diff`: compare two packs.
//!
//! Three things are compared: the manifests with the settings of the jobs,
//! field by field; the flops that each pack holds; and, for every block
//! that both packs hold in the same shape, the decoded frequencies and
//! values. The largest differences are listed with their flop, node, hand
//! and action.

use std::collections::BTreeSet;

use reisko_cards::Card;
use reisko_reader::Lookup;
use reisko_store::{BlockKind, FrequencyBlock, Key, ValueBlock, hands};
use serde::Serialize;
use serde_json::{Value, json};

use crate::SCHEMA;
use crate::cli::DiffArgs;
use crate::error::CliError;
use crate::packs::{Opened, flop_cards, leaves, line, rejected};
use crate::work::{flop_name, shown};

/// The result of `diff` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct DiffOutput {
    schema: u32,
    kind: &'static str,
    a: String,
    b: String,
    /// `true` if the manifests, the flops and all numbers are the same.
    identical: bool,
    /// The fields of the manifest that differ, apart from the settings.
    manifest: Vec<FieldDiff>,
    /// The fields of the jobs that differ.
    settings: Vec<FieldDiff>,
    flops: FlopDiff,
    blocks: BlockDiff,
    frequencies: NumberDiff,
    values: NumberDiff,
}

/// A field with another value in each pack. A field that a pack does not
/// have is `null` there.
#[derive(Debug, Serialize)]
struct FieldDiff {
    field: String,
    a: Value,
    b: Value,
}

/// The flops of the two packs.
#[derive(Debug, Serialize)]
struct FlopDiff {
    both: usize,
    only_a: Vec<String>,
    only_b: Vec<String>,
    /// The flops in both packs whose manifests state another
    /// exploitability.
    other_exploitability: Vec<String>,
}

/// The blocks of the flops that both packs hold.
#[derive(Debug, Serialize)]
struct BlockDiff {
    /// Blocks that both packs hold in the same shape. Their numbers are
    /// compared.
    compared: usize,
    /// Of these, the blocks whose bytes differ.
    different: usize,
    only_a: usize,
    only_b: usize,
    /// Blocks that both packs hold with another number of actions or
    /// hands. Their numbers are not compared.
    other_shape: usize,
}

/// The differences of one kind of number.
#[derive(Debug, Default, Serialize)]
struct NumberDiff {
    /// The number of numbers that differ.
    different: u64,
    /// The largest difference.
    largest: f64,
    /// The largest differences, the largest first.
    differences: Vec<Entry>,
    /// The largest differences while the blocks are compared: at most as
    /// many as are listed, so none for a list of none.
    #[serde(skip)]
    kept: Vec<Kept>,
}

/// One number that differs, as the comparison keeps it. The names of its
/// flop and its hand are written at the end, for the numbers that are
/// listed.
#[derive(Debug, Clone)]
struct Kept {
    key: Key,
    /// The place of the number in its block.
    place: usize,
    actions: usize,
    a: f64,
    b: f64,
    difference: f64,
}

/// One number that differs.
#[derive(Debug, Clone, Serialize)]
struct Entry {
    flop: String,
    node: u32,
    hand: String,
    /// The number of the action at the decision, from 0.
    action: usize,
    a: f64,
    b: f64,
    difference: f64,
}

impl NumberDiff {
    /// Compares the numbers of a block and keeps the `top` largest
    /// differences. With a `top` of 0 the numbers are only counted.
    fn compare(&mut self, key: &Key, actions: usize, a: &[f64], b: &[f64], top: usize) {
        for (place, (first, second)) in a.iter().zip(b).enumerate() {
            let difference = (first - second).abs();
            if difference == 0.0 {
                continue;
            }
            self.different += 1;
            self.largest = self.largest.max(difference);
            let smallest_kept = self.kept.last().map_or(0.0, |kept| kept.difference);
            if top == 0 || (self.kept.len() == top && difference <= smallest_kept) {
                continue;
            }
            let at = self
                .kept
                .partition_point(|kept| kept.difference >= difference);
            let kept = Kept {
                key: *key,
                place,
                actions,
                a: *first,
                b: *second,
                difference,
            };
            self.kept.insert(at, kept);
            self.kept.truncate(top);
        }
    }

    /// Writes the differences that were kept with the names of their flops
    /// and hands.
    fn finish(&mut self) {
        self.differences = self
            .kept
            .drain(..)
            .map(|kept| {
                let actions = kept.actions.max(1);
                let hand = hands(kept.key.flop())
                    .and_then(|hands| hands.get(kept.place / actions).copied())
                    .and_then(|[low, high]| Some((Card::from_id(low)?, Card::from_id(high)?)));
                Entry {
                    flop: flop_cards(kept.key.flop()).map_or_else(String::new, flop_name),
                    node: kept.key.node(),
                    hand: hand.map_or_else(String::new, |(low, high)| format!("{low}{high}")),
                    action: kept.place % actions,
                    a: kept.a,
                    b: kept.b,
                    difference: kept.difference,
                }
            })
            .collect();
    }
}

/// Returns the fields of two JSON objects that differ.
fn field_diffs(a: &Value, b: &Value) -> Vec<FieldDiff> {
    let (first, second) = (leaves(a), leaves(b));
    let fields: BTreeSet<&String> = first.keys().chain(second.keys()).collect();
    fields
        .into_iter()
        .filter(|field| first.get(*field) != second.get(*field))
        .map(|field| FieldDiff {
            field: field.clone(),
            a: first.get(field).cloned().unwrap_or(Value::Null),
            b: second.get(field).cloned().unwrap_or(Value::Null),
        })
        .collect()
}

/// Returns the manifest of a pack without its settings as a JSON object.
fn manifest_value(pack: &Opened) -> Value {
    let manifest = pack.reader.manifest();
    let info = pack.info();
    json!({
        "format_version": manifest.format_version(),
        "solver_version": info.solver_version(),
        "generated": info.generated(),
        "license": info.license(),
        "origin": { "generated_by": info.generated_by(), "job": info.job() },
    })
}

/// Reads a block of a pack.
fn block(pack: &Opened, key: &Key) -> Result<Vec<u8>, CliError> {
    match pack.reader.block(key) {
        Ok(Lookup::Found(bytes)) => Ok(bytes),
        Ok(_) => Err(rejected(&pack.path, "a block of the index cannot be read")),
        Err(error) => Err(rejected(&pack.path, error.to_string())),
    }
}

/// Compares the blocks of two packs: counts the blocks of the shared flops
/// that only one pack holds, and compares the numbers of the blocks that
/// both hold in the same shape.
fn compare_blocks(
    a: &Opened,
    b: &Opened,
    shared: &BTreeSet<[Card; 3]>,
    top: usize,
) -> Result<(BlockDiff, NumberDiff, NumberDiff), CliError> {
    let keys_a: BTreeSet<Key> = a
        .reader
        .entries()
        .iter()
        .map(reisko_store::IndexEntry::key)
        .collect();
    let keys_b: BTreeSet<Key> = b
        .reader
        .entries()
        .iter()
        .map(reisko_store::IndexEntry::key)
        .collect();
    let shared_flop =
        |key: &&Key| flop_cards(key.flop()).is_some_and(|flop| shared.contains(&flop));
    let mut blocks = BlockDiff {
        compared: 0,
        different: 0,
        only_a: keys_a.difference(&keys_b).filter(shared_flop).count(),
        only_b: keys_b.difference(&keys_a).filter(shared_flop).count(),
        other_shape: 0,
    };
    let mut frequencies = NumberDiff::default();
    let mut values = NumberDiff::default();
    for key in keys_a.intersection(&keys_b) {
        let (first, second) = (block(a, key)?, block(b, key)?);
        let decoded = if key.kind() == BlockKind::FREQUENCIES {
            let parsed = (
                FrequencyBlock::parse(&first),
                FrequencyBlock::parse(&second),
            );
            let (Ok(first), Ok(second)) = parsed else {
                return Err(rejected(&a.path, "a block of frequencies cannot be read"));
            };
            let same_shape = first.actions() == second.actions() && first.hands() == second.hands();
            same_shape.then(|| (first.actions(), first.decode(), second.decode()))
        } else if key.kind() == BlockKind::VALUES || key.kind() == BlockKind::TURN_VALUES {
            // The values at the start of the turn are compared like the
            // values of the actions. Their columns take the place of the
            // actions.
            let parsed = (ValueBlock::parse(&first), ValueBlock::parse(&second));
            let (Ok(first), Ok(second)) = parsed else {
                return Err(rejected(&a.path, "a block of values cannot be read"));
            };
            let same_shape = first.columns() == second.columns() && first.hands() == second.hands();
            same_shape.then(|| (first.columns(), first.decode(), second.decode()))
        } else {
            // A kind that this version does not know is compared by its
            // bytes only.
            blocks.compared += 1;
            blocks.different += usize::from(first != second);
            continue;
        };
        let Some((actions, numbers_a, numbers_b)) = decoded else {
            blocks.other_shape += 1;
            continue;
        };
        let (Ok(numbers_a), Ok(numbers_b)) = (numbers_a, numbers_b) else {
            return Err(rejected(&a.path, "a block cannot be decoded"));
        };
        blocks.compared += 1;
        blocks.different += usize::from(first != second);
        let numbers = if key.kind() == BlockKind::FREQUENCIES {
            &mut frequencies
        } else {
            &mut values
        };
        numbers.compare(key, actions, &numbers_a, &numbers_b, top);
    }
    frequencies.finish();
    values.finish();
    Ok((blocks, frequencies, values))
}

/// Compares two packs.
pub(crate) fn diff(args: &DiffArgs) -> Result<DiffOutput, CliError> {
    let a = Opened::open(&args.a)?;
    let b = Opened::open(&args.b)?;
    let top = usize::try_from(args.top).unwrap_or(usize::MAX);

    let flops_a: BTreeSet<[Card; 3]> = a.flops().into_iter().collect();
    let flops_b: BTreeSet<[Card; 3]> = b.flops().into_iter().collect();
    let names = |flops: &mut dyn Iterator<Item = &[Card; 3]>| -> Vec<String> {
        flops.map(|flop| flop_name(*flop)).collect()
    };
    let stated = |pack: &Opened, flop: &[Card; 3]| {
        pack.info()
            .exploitability(flop.map(Card::id))
            .map(f64::to_bits)
    };
    let flops = FlopDiff {
        both: flops_a.intersection(&flops_b).count(),
        only_a: names(&mut flops_a.difference(&flops_b)),
        only_b: names(&mut flops_b.difference(&flops_a)),
        other_exploitability: names(
            &mut flops_a
                .intersection(&flops_b)
                .filter(|flop| stated(&a, flop) != stated(&b, flop)),
        ),
    };

    let shared: BTreeSet<[Card; 3]> = flops_a.intersection(&flops_b).copied().collect();
    let (blocks, frequencies, values) = compare_blocks(&a, &b, &shared, top)?;

    let manifest = field_diffs(&manifest_value(&a), &manifest_value(&b));
    let settings = field_diffs(a.info().settings(), b.info().settings());
    let identical = manifest.is_empty()
        && settings.is_empty()
        && flops.only_a.is_empty()
        && flops.only_b.is_empty()
        && blocks.different + blocks.only_a + blocks.only_b + blocks.other_shape == 0
        && a.info() == b.info();
    Ok(DiffOutput {
        schema: SCHEMA,
        kind: "diff",
        a: shown(&a.path),
        b: shown(&b.path),
        identical,
        manifest,
        settings,
        flops,
        blocks,
        frequencies,
        values,
    })
}

impl DiffOutput {
    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("a: {}", self.a));
        line(&mut text, format_args!("b: {}", self.b));
        if self.identical {
            line(&mut text, format_args!("the packs hold the same"));
            return text;
        }
        for (title, fields) in [("manifest", &self.manifest), ("settings", &self.settings)] {
            if fields.is_empty() {
                line(&mut text, format_args!("{title}: the same"));
                continue;
            }
            line(
                &mut text,
                format_args!("{title}: {} fields differ", fields.len()),
            );
            for field in fields {
                line(
                    &mut text,
                    format_args!("  {}: {} | {}", field.field, field.a, field.b),
                );
            }
        }
        line(
            &mut text,
            format_args!(
                "flops: {} in both, {} only in a, {} only in b",
                self.flops.both,
                self.flops.only_a.len(),
                self.flops.only_b.len()
            ),
        );
        let lists = [
            ("only in a", &self.flops.only_a),
            ("only in b", &self.flops.only_b),
            (
                "with another exploitability",
                &self.flops.other_exploitability,
            ),
        ];
        for (title, flops) in lists {
            if !flops.is_empty() {
                line(&mut text, format_args!("  {title}: {}", flops.join(" ")));
            }
        }
        line(
            &mut text,
            format_args!(
                "blocks of the flops in both: {} compared, {} of them differ; {} only in a, {} \
                 only in b, {} of another shape",
                self.blocks.compared,
                self.blocks.different,
                self.blocks.only_a,
                self.blocks.only_b,
                self.blocks.other_shape
            ),
        );
        for (title, numbers) in [("frequencies", &self.frequencies), ("values", &self.values)] {
            line(
                &mut text,
                format_args!(
                    "{title}: {} differ, the largest difference is {:.6}",
                    numbers.different, numbers.largest
                ),
            );
            for entry in &numbers.differences {
                line(
                    &mut text,
                    format_args!(
                        "  {} node {} hand {} action {}: {:.6} | {:.6}, difference {:.6}",
                        entry.flop,
                        entry.node,
                        entry.hand,
                        entry.action,
                        entry.a,
                        entry.b,
                        entry.difference
                    ),
                );
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(node: u32) -> Key {
        Key::new([0, 21, 46], node, BlockKind::FREQUENCIES).unwrap()
    }

    #[test]
    fn a_list_of_none_keeps_no_difference_while_the_blocks_are_compared() {
        let a = [0.0, 0.5, 0.25, 1.0];
        let b = [0.0, 0.25, 0.75, 0.0];
        let mut diff = NumberDiff::default();
        diff.compare(&key(0), 2, &a, &b, 0);
        diff.compare(&key(9), 2, &b, &a, 0);
        // The numbers are counted, and nothing is kept for a list.
        assert_eq!(diff.different, 6);
        assert_eq!(diff.largest.to_bits(), 1.0_f64.to_bits());
        assert_eq!(diff.kept.len(), 0);
        diff.finish();
        assert_eq!(diff.differences.len(), 0);
    }

    #[test]
    fn at_most_the_listed_differences_are_kept() {
        let a = [0.0, 0.5, 0.25, 1.0];
        let b = [0.0, 0.25, 0.75, 0.0];
        let mut diff = NumberDiff::default();
        diff.compare(&key(0), 2, &a, &b, 2);
        assert_eq!(diff.kept.len(), 2);
        diff.compare(&key(9), 2, &[0.0, 0.0], &[0.875, 0.0], 2);
        assert_eq!(diff.kept.len(), 2);
        assert_eq!(diff.different, 4);
        // No name is written before the end.
        assert_eq!(diff.differences.len(), 0);
        diff.finish();
        let listed: Vec<(u32, usize, f64)> = diff
            .differences
            .iter()
            .map(|entry| (entry.node, entry.action, entry.difference))
            .collect();
        // The largest first: the second hand at the node 0, then the first
        // hand at the node 9.
        assert_eq!(listed, [(0, 1, 1.0), (9, 0, 0.875)]);
        assert_eq!(diff.differences[0].flop, "2c7dKh");
        assert_eq!(diff.kept.len(), 0);
    }
}
