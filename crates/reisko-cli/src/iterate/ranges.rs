//! The ranges that a preflop solution brings to its flops, the ranges of
//! the jobs that solve these flops, and the source that gives the values of
//! the packs back to the preflop solver.

use reisko_cards::Card;
use reisko_cli::Iteration;
use reisko_preflop::PreflopNodeKind;
use reisko_pushfold::hand_pairs;
use reisko_ranges::{HandClass, HandRange};
use reisko_study::ClassValues;
use reisko_tree::Position;
use reisko_values::{Edge, EdgeValues, EquityModel, PositionValues, ValueError, ValueKind};
use serde::{Deserialize, Serialize};

use crate::error::CliError;

pub(crate) const CLASSES: usize = HandClass::COUNT;

/// The number of pairs of hands of two players without a shared card.
const DEALS: f64 = 1_624_350.0;

/// The number of two-card hands.
const HANDS: f64 = 1_326.0;

/// The steps of a weight in range notation: four decimals.
const WEIGHT_STEPS: f64 = 10_000.0;

/// The ranges of the two seats at a flop: for every hand class, how often
/// the seat takes the line with a hand of the class.
pub(crate) type Reach = [Vec<f64>; 2];

/// How far two sets of ranges are apart.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    /// The largest change of how often a hand class of a seat takes a line
    /// that reaches the flop.
    pub(crate) largest: f64,
    /// The mean change over the lines, the seats and the 1,326 hands.
    pub(crate) mean: f64,
}

/// Returns the ranges of both seats at every node of the preflop tree of an
/// iteration, for a strategy: how often each hand class of a seat takes the
/// actions of the seat that lead to the node. `frequencies` returns, for
/// the decision at a node, how often each class takes each action.
pub(crate) fn node_reach<'a>(
    iteration: &Iteration,
    frequencies: impl Fn(usize) -> Option<&'a [Vec<f64>]>,
) -> Result<Vec<Reach>, CliError> {
    let tree = iteration.tree();
    let missing = |node: usize| {
        CliError::PreflopLine(format!(
            "the preflop strategy has nothing for the node {node}"
        ))
    };
    let mut reach: Vec<Option<Reach>> = vec![None; tree.len()];
    reach[0] = Some([vec![1.0; CLASSES], vec![1.0; CLASSES]]);
    // A child comes after its parent, so one pass from the root is enough.
    for (id, node) in tree.nodes().iter().enumerate() {
        let PreflopNodeKind::Decision { seat, children, .. } = node.kind() else {
            continue;
        };
        let (Some(here), Some(taken)) = (reach[id].clone(), frequencies(id)) else {
            return Err(missing(id));
        };
        for (child, taken) in children.iter().zip(taken) {
            let mut next = here.clone();
            for (weight, frequency) in next[*seat].iter_mut().zip(taken) {
                *weight *= frequency;
            }
            if let Some(slot) = reach.get_mut(*child) {
                *slot = Some(next);
            }
        }
    }
    reach
        .into_iter()
        .enumerate()
        .map(|(node, reach)| reach.ok_or_else(|| missing(node)))
        .collect()
}

/// Returns the ranges at the lines of an iteration that reach the flop, in
/// the order of the lines, from the ranges at every node.
pub(crate) fn at_lines(iteration: &Iteration, reach: &[Reach]) -> Vec<Reach> {
    iteration
        .lines()
        .iter()
        .filter_map(|line| reach.get(line.node()).cloned())
        .collect()
}

/// Returns the strategy whose ranges at every node are the given ranges:
/// for every node the frequencies of all actions in a row, as
/// `reisko_preflop::evaluate_heads_up` takes them.
///
/// A hand class takes an action as often as its weight at the node behind
/// the action is to its weight at the decision. For the mean of the ranges
/// of several strategies this is the mean of their frequencies, each
/// weighted with how often its strategy brings the class to the decision:
/// the mean strategy of regret minimization. A class that never comes to a
/// decision takes every action equally often there.
pub(crate) fn strategy_of(iteration: &Iteration, reach: &[Reach]) -> Vec<Vec<f64>> {
    let tree = iteration.tree();
    tree.nodes()
        .iter()
        .enumerate()
        .map(|(id, node)| {
            let PreflopNodeKind::Decision { seat, children, .. } = node.kind() else {
                return Vec::new();
            };
            let uniform = 1.0 / f64::from(u32::try_from(children.len().max(1)).unwrap_or(1));
            let mut entry = Vec::with_capacity(children.len() * CLASSES);
            for child in children {
                for class in 0..CLASSES {
                    let here = reach.get(id).map_or(0.0, |reach| reach[*seat][class]);
                    let behind = reach.get(*child).map_or(0.0, |reach| reach[*seat][class]);
                    entry.push(if here > 0.0 { behind / here } else { uniform });
                }
            }
            entry
        })
        .collect()
}

/// Returns the share of all deals in which both seats take a line.
pub(crate) fn share_of_deals(reach: &Reach) -> f64 {
    let classes = HandClass::all();
    let mut share = 0.0;
    for (hand, first) in classes.iter().zip(&reach[0]) {
        for (other, second) in classes.iter().zip(&reach[1]) {
            share += f64::from(hand_pairs(*hand, *other)) * first * second;
        }
    }
    share / DEALS
}

/// Returns the number of hands of every class.
fn hands() -> Vec<f64> {
    HandClass::all()
        .iter()
        .map(|class| f64::from(u8::try_from(class.combos().len()).unwrap_or(0)))
        .collect()
}

/// Returns how far two sets of ranges at the same lines are apart.
pub(crate) fn change(before: &[Reach], after: &[Reach]) -> Change {
    let hands = hands();
    let (mut largest, mut sum, mut ranges) = (0.0_f64, 0.0, 0.0);
    for (before, after) in before.iter().zip(after) {
        for (before, after) in before.iter().zip(after) {
            ranges += 1.0;
            for ((old, new), hands) in before.iter().zip(after).zip(&hands) {
                let moved = (new - old).abs();
                largest = largest.max(moved);
                sum += moved * hands;
            }
        }
    }
    Change {
        largest,
        mean: if ranges > 0.0 {
            sum / (ranges * HANDS)
        } else {
            0.0
        },
    }
}

/// Returns ranges that are a share of the way from one set of ranges to
/// another: `before + step * (after - before)` for every weight.
pub(crate) fn moved(before: &[Reach], after: &[Reach], step: f64) -> Vec<Reach> {
    let blend = |before: &Vec<f64>, after: &Vec<f64>| -> Vec<f64> {
        before
            .iter()
            .zip(after)
            .map(|(old, new)| old + step * (new - old))
            .collect()
    };
    before
        .iter()
        .zip(after)
        .map(|(before, after)| [blend(&before[0], &after[0]), blend(&before[1], &after[1])])
        .collect()
}

/// Returns the weight of every hand class of a range as a share of the
/// largest weight, rounded to the four decimals of range notation.
fn rounded_shares(reach: &[f64]) -> Vec<f64> {
    let largest = reach.iter().copied().fold(0.0, f64::max);
    reach
        .iter()
        .map(|weight| {
            if largest > 0.0 {
                (weight / largest * WEIGHT_STEPS).round() / WEIGHT_STEPS
            } else {
                0.0
            }
        })
        .collect()
}

/// Returns the weight of every hand class in the range of a job, for the
/// range that a seat brings to a flop.
///
/// A weight is a share of the largest weight of the range, rounded to the
/// four decimals of range notation, and at least the smallest weight that
/// the notation writes: every class is in the range of the job, so that
/// the pack has a value for it also when the seat never takes the line
/// with it.
///
/// A class whose share is below `min_weight` is left out. It stays in the
/// range with the smallest weight if `kept` holds it, the range of the job
/// of the round before: a class that had a solved value keeps one.
pub(crate) fn job_weights(reach: &[f64], min_weight: f64, kept: Option<&HandRange>) -> Vec<f64> {
    let smallest = 1.0 / WEIGHT_STEPS;
    HandClass::all()
        .iter()
        .zip(rounded_shares(reach))
        .map(|(class, share)| {
            if share >= min_weight {
                share.max(smallest)
            } else if kept.is_some_and(|kept| kept.class_weight(*class) > 0.0) {
                smallest
            } else {
                0.0
            }
        })
        .collect()
}

/// Returns the range with the given weight for every hand of each class.
pub(crate) fn range_of(weights: &[f64]) -> HandRange {
    let entries = HandClass::all()
        .into_iter()
        .zip(weights)
        .flat_map(|(class, weight)| class.combos().into_iter().map(move |hand| (hand, *weight)));
    // Every weight is from 0 to 1 and no hand comes twice.
    HandRange::from_weights(entries).unwrap_or_else(|_| HandRange::empty())
}

/// Returns `true` if a flop can be solved for two ranges: both have a hand
/// that the flop does not block, and a hand of one can be dealt together
/// with a hand of the other.
pub(crate) fn fits(ranges: &[HandRange; 2], flop: [Card; 3]) -> bool {
    let board = flop.iter().fold(0_u64, |mask, card| mask | card.mask());
    let free = |range: &HandRange| -> Vec<u64> {
        range
            .combos()
            .iter()
            .map(|[first, second]| first.mask() | second.mask())
            .filter(|hand| hand & board == 0)
            .collect()
    };
    let (first, second) = (free(&ranges[0]), free(&ranges[1]));
    first
        .iter()
        .any(|hand| second.iter().any(|other| hand & other == 0))
}

/// The values of one line from its pack.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    /// The pot and the stack of the line at the start of the flop.
    pub(crate) pot: f64,
    pub(crate) stack: f64,
    /// The value of every hand class of the player out of position and of
    /// the player in position, in chips, where the pack has one.
    pub(crate) values: [Vec<Option<f64>>; 2],
}

impl Entry {
    /// Returns the values of a pack for the line with its pot and stack.
    pub(crate) fn new(classes: &ClassValues) -> Entry {
        Entry {
            pot: classes.pot(),
            stack: classes.stack(),
            values: Position::ALL.map(|position| classes.values(position).to_vec()),
        }
    }

    /// Returns the entry with every value moved by its standard error, up
    /// or down by a seeded coin for each class. One such draw shows how far
    /// the sampling error of the values can move the ranges.
    pub(crate) fn moved(&self, classes: &ClassValues, coins: &mut Coins) -> Entry {
        let mut moved = self.clone();
        for position in Position::ALL {
            let errors = classes.standard_errors(position);
            for (value, error) in moved.values[position.index()].iter_mut().zip(errors) {
                let up = coins.next();
                if let (Some(value), Some(error)) = (value.as_mut(), error) {
                    *value += if up { *error } else { -*error };
                }
            }
        }
        moved
    }

    /// Returns `true` if every hand class that a range holds has a value.
    /// A range holds a class if its weight does not round to 0 in the
    /// range of a job.
    fn covers(&self, player: usize, range: &[f64]) -> bool {
        rounded_shares(range)
            .iter()
            .zip(&self.values[player])
            .all(|(share, value)| *share <= 0.0 || value.is_some())
    }

    /// Returns the share of the hands of a range that the pack has no
    /// value for.
    pub(crate) fn modeled_share(&self, player: usize, range: &[f64]) -> f64 {
        let (mut without, mut all) = (0.0, 0.0);
        for ((weight, hands), value) in range.iter().zip(hands()).zip(&self.values[player]) {
            all += weight * hands;
            if value.is_none() {
                without += weight * hands;
            }
        }
        if all > 0.0 { without / all } else { 0.0 }
    }

    /// Returns `true` if the pack values every hand class that the ranges
    /// of the two seats hold at the flop.
    pub(crate) fn is_solved(&self, reach: &Reach) -> bool {
        // The big blind, seat 1, is out of position.
        self.covers(0, &reach[1]) && self.covers(1, &reach[0])
    }
}

/// A seeded sequence of coins: the generator `SplitMix64`.
#[derive(Debug)]
pub(crate) struct Coins(pub(crate) u64);

impl Coins {
    fn next(&mut self) -> bool {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (mixed ^ (mixed >> 31)) & 1 == 1
    }
}

/// Position values for the preflop solver of an iteration: every line with
/// a pack gets the values of its pack, and everything else the model.
///
/// An edge is the line of a pack if it has two players and the pot and the
/// stack of the line, both in whole chips. No two entries have the same pot
/// and stack, so an edge never gets the values of another line. The values
/// are not scaled.
///
/// A hand class that the pack of the line has no value for gets the value
/// of the model. The result is labeled as solved if every class that the
/// ranges of the edge hold has a value of the pack.
#[derive(Debug)]
pub(crate) struct LineValues<'a> {
    pub(crate) entries: &'a [Entry],
    pub(crate) model: &'a EquityModel,
}

impl PositionValues for LineValues<'_> {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let same = |first: f64, second: f64| (first - second).abs() < 0.5;
        let entry = self.entries.iter().find(|entry| {
            edge.players() == 2 && same(entry.pot, edge.pot()) && same(entry.stack, edge.stack())
        });
        let Some(entry) = entry else {
            return self.model.values(edge);
        };
        let ranges = edge.ranges();
        let solved = entry.covers(0, ranges[0]) && entry.covers(1, ranges[1]);
        // The model is asked only if a class with a weight has no value.
        let needed = entry.values.iter().zip(ranges).any(|(values, range)| {
            values
                .iter()
                .zip(*range)
                .any(|(value, weight)| value.is_none() && *weight > 0.0)
        });
        let model = if needed {
            Some(self.model.values(edge)?)
        } else {
            None
        };
        let values = entry
            .values
            .iter()
            .enumerate()
            .map(|(player, stored)| {
                let filled = model.as_ref().and_then(|model| model.player(player));
                stored
                    .iter()
                    .enumerate()
                    .map(|(class, stored)| {
                        stored.unwrap_or_else(|| filled.map_or(0.0, |filled| filled[class]))
                    })
                    .collect()
            })
            .collect();
        let kind = if solved {
            ValueKind::Solved
        } else {
            ValueKind::Model
        };
        Ok(EdgeValues::new(kind, values))
    }
}

#[cfg(test)]
mod tests {
    use reisko_values::class_index;

    use super::*;

    fn class(name: &str) -> usize {
        class_index(name.parse::<HandClass>().unwrap())
    }

    #[test]
    fn the_range_of_a_job_is_rounded_and_keeps_its_classes() {
        let mut reach = vec![0.0; CLASSES];
        reach[class("AA")] = 0.8;
        reach[class("KK")] = 0.4;
        reach[class("72o")] = 0.000_02;
        reach[class("QQ")] = 0.02;
        // Every class is in the range of a job, with the smallest weight
        // at least.
        let weights = job_weights(&reach, 0.0, None);
        assert_eq!(weights[class("AA")], 1.0);
        assert_eq!(weights[class("KK")], 0.5);
        assert_eq!(weights[class("QQ")], 0.025);
        // 0.000025 of the largest weight rounds to 0.
        assert_eq!(weights[class("72o")], 0.000_1);
        assert_eq!(weights[class("22")], 0.000_1);
        assert_eq!(range_of(&weights).len(), 1_326);
        assert_eq!(rounded_shares(&reach)[class("72o")], 0.0);
        // A class below the smallest share is left out, unless the range
        // of the round before held it.
        let cut = job_weights(&reach, 0.1, None);
        assert_eq!(cut[class("QQ")], 0.0);
        assert_eq!(range_of(&cut).to_string(), "AA, KK:0.5");
        let kept: HandRange = "QQ, 72o, 33".parse().unwrap();
        let sticky = job_weights(&reach, 0.1, Some(&kept));
        assert_eq!(sticky[class("QQ")], 0.000_1);
        assert_eq!(sticky[class("72o")], 0.000_1);
        assert_eq!(sticky[class("33")], 0.000_1);
        assert_eq!(sticky[class("AA")], 1.0);
        assert_eq!(sticky[class("22")], 0.0);
        // A range without a weight: every class with the smallest weight,
        // or an empty range if classes are left out.
        let nothing = vec![0.0; CLASSES];
        assert_eq!(range_of(&job_weights(&nothing, 0.0, None)).len(), 1_326);
        assert!(range_of(&job_weights(&nothing, 0.1, None)).is_empty());
    }

    #[test]
    fn the_change_is_the_largest_and_the_mean_move() {
        let ones: Reach = [vec![1.0; CLASSES], vec![1.0; CLASSES]];
        let mut other = ones.clone();
        other[1][class("AA")] = 0.25;
        other[0][class("AKs")] = 0.5;
        let found = change(&[ones.clone(), ones.clone()], &[ones.clone(), other]);
        assert_eq!(found.largest, 0.75);
        // Six hands move by 0.75 and four by 0.5, of 1,326 in each of four
        // ranges.
        assert!((found.mean - (6.0 * 0.75 + 4.0 * 0.5) / (4.0 * 1_326.0)).abs() < 1e-15);
        let same = std::slice::from_ref(&ones);
        assert_eq!(change(same, same).largest, 0.0);
        // Half of the way from one set of ranges to the other.
        let half = moved(std::slice::from_ref(&ones), &[aces_only()], 0.5);
        assert_eq!(half[0][0][class("AA")], 1.0);
        assert_eq!(half[0][0][class("KK")], 0.5);
        assert_eq!(moved(same, &[aces_only()], 1.0), [aces_only()]);
        // With every hand, both seats take a line in every deal.
        assert!((share_of_deals(&ones) - 1.0).abs() < 1e-12);
        assert!((share_of_deals(&aces_only()) - 6.0 / 1_326.0).abs() < 1e-12);
    }

    /// Ranges in which seat 0 holds aces only and seat 1 every hand.
    fn aces_only() -> Reach {
        let mut aces = [vec![0.0; CLASSES], vec![1.0; CLASSES]];
        aces[0][class("AA")] = 1.0;
        aces
    }

    #[test]
    fn the_strategy_of_mean_ranges_has_these_ranges() {
        let iteration = Iteration::parse(
            r#"{
                "schema": 1,
                "name": "mean",
                "preflop": { "stacks": [2000, 2000] },
                "flops": ["Ks 7d 4c"],
                "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
            }"#,
        )
        .unwrap();
        let tree = iteration.tree();
        // Two strategies: in the first a class takes its second action
        // with a share that grows with the class and the node, in the
        // second with a share that falls. The rest goes to the first
        // action.
        let strategy = |rising: bool| -> Vec<Vec<Vec<f64>>> {
            tree.nodes()
                .iter()
                .enumerate()
                .map(|(id, node)| {
                    let PreflopNodeKind::Decision { actions, .. } = node.kind() else {
                        return Vec::new();
                    };
                    let mut taken = vec![vec![0.0; CLASSES]; actions.len()];
                    for class in 0..CLASSES {
                        let step = f64::from(u32::try_from((class + 7 * id) % 10).unwrap()) / 10.0;
                        let first = if rising { step } else { 1.0 - step };
                        taken[1][class] = first;
                        taken[0][class] += 1.0 - first;
                    }
                    taken
                })
                .collect()
        };
        let (first, second) = (strategy(true), strategy(false));
        let reach = |strategy: &'_ [Vec<Vec<f64>>]| -> Vec<Reach> {
            node_reach(&iteration, |node| {
                Some(strategy[node].as_slice()).filter(|taken| !taken.is_empty())
            })
            .unwrap()
        };
        let (one, two) = (reach(&first), reach(&second));
        let mean = moved(&one, &two, 0.5);
        // The strategy of the mean ranges brings exactly these ranges to
        // every node, also to the flops.
        let entries = strategy_of(&iteration, &mean);
        let by_action: Vec<Vec<Vec<f64>>> = entries
            .iter()
            .map(|entry| entry.chunks(CLASSES).map(<[f64]>::to_vec).collect())
            .collect();
        let again = reach(&by_action);
        assert_eq!(again.len(), tree.len());
        for (found, expected) in again.iter().zip(&mean) {
            for seat in 0..2 {
                for (found, expected) in found[seat].iter().zip(&expected[seat]) {
                    assert!((found - expected).abs() < 1e-12, "{found} {expected}");
                }
            }
        }
        // It is not the plain mean of the frequencies: a class that the
        // first strategy never brings to a decision plays there as the
        // second one does.
        let (node, class) = (0..tree.len())
            .flat_map(|node| (0..CLASSES).map(move |class| (node, class)))
            .find(|&(node, class)| {
                let PreflopNodeKind::Decision { seat, .. } = tree.nodes()[node].kind() else {
                    return false;
                };
                one[node][*seat][class] == 0.0
                    && two[node][*seat][class] > 0.0
                    && (first[node][1][class] - second[node][1][class]).abs() > 0.1
            })
            .unwrap();
        assert!((by_action[node][1][class] - second[node][1][class]).abs() < 1e-12);
        // The frequencies of a class sum to one at every decision, and the
        // lines that reach the flop are a part of the nodes.
        for entry in entries.iter().filter(|entry| !entry.is_empty()) {
            for class in 0..CLASSES {
                let sum: f64 = entry.iter().skip(class).step_by(CLASSES).sum();
                assert!((sum - 1.0).abs() < 1e-12);
            }
        }
        assert_eq!(at_lines(&iteration, &mean).len(), 3);
        assert_eq!(
            at_lines(&iteration, &mean)[0],
            mean[iteration.lines()[0].node()]
        );
    }

    #[test]
    fn a_flop_fits_two_ranges_that_can_be_dealt_on_it() {
        let flop = |text: &str| -> [Card; 3] {
            let cards = Card::parse_list(text).unwrap();
            [cards[0], cards[1], cards[2]]
        };
        let ranges: [HandRange; 2] = ["AA".parse().unwrap(), "KK".parse().unwrap()];
        assert!(fits(&ranges, flop("Ks7d4c")));
        // Three aces leave no pair of aces.
        assert!(!fits(&ranges, flop("AsAhAd")));
        // One hand each that share a card.
        let shared: [HandRange; 2] = ["AsKs".parse().unwrap(), "AsQs".parse().unwrap()];
        assert!(!fits(&shared, flop("7s7d4c")));
    }

    fn entry(pot: f64, stack: f64, names: [&[&str]; 2], value: f64) -> Entry {
        let values = names.map(|names| {
            let mut values = vec![None; CLASSES];
            for name in names {
                values[class(name)] = Some(value);
            }
            values
        });
        Entry { pot, stack, values }
    }

    #[test]
    fn an_edge_gets_the_values_of_its_own_line_only() {
        let model = EquityModel::new();
        let entries = [
            entry(500.0, 1_750.0, [&["AA", "KK"], &["QQ"]], 111.0),
            entry(1_500.0, 1_250.0, [&["AA"], &["QQ"]], 999.0),
        ];
        let source = LineValues {
            entries: &entries,
            model: &model,
        };
        let range = |names: &[&str]| {
            let mut range = vec![0.0; CLASSES];
            for name in names {
                range[class(name)] = 1.0;
            }
            range
        };
        let (first, second) = (range(&["AA", "KK"]), range(&["QQ"]));
        // The pot and the stack of the first line: its values, not scaled.
        let edge = Edge::new(500.0, 1_750.0, &[&first, &second]).unwrap();
        let values = source.values(&edge).unwrap();
        assert_eq!(values.kind(), ValueKind::Solved);
        assert_eq!(values.player(0).unwrap()[class("AA")], 111.0);
        assert_eq!(values.player(1).unwrap()[class("QQ")], 111.0);
        // The second line has its own values.
        let other = Edge::new(1_500.0, 1_250.0, &[&first, &second]).unwrap();
        let values = source.values(&other).unwrap();
        // The pack of the second line has no value for kings: a model.
        assert_eq!(values.kind(), ValueKind::Model);
        assert_eq!(values.player(0).unwrap()[class("AA")], 999.0);
        let modeled = model.values(&other).unwrap();
        assert_eq!(
            values.player(0).unwrap()[class("KK")],
            modeled.player(0).unwrap()[class("KK")]
        );
        // A pot or a stack that is off by a chip, the same ratio of stack
        // and pot at another size, and three players: the model alone.
        for (pot, stack) in [(501.0, 1_750.0), (500.0, 1_749.0), (1_000.0, 3_500.0)] {
            let edge = Edge::new(pot, stack, &[&first, &second]).unwrap();
            assert_eq!(source.values(&edge).unwrap(), model.values(&edge).unwrap());
        }
        let three = Edge::new(500.0, 1_750.0, &[&first, &second, &second]).unwrap();
        assert_eq!(
            source.values(&three).unwrap(),
            model.values(&three).unwrap()
        );
        // A class with a weight that rounds to 0 in a job does not make
        // the line a model, and counts in the share without a value.
        let mut wide = first.clone();
        wide[class("22")] = 0.000_01;
        let edge = Edge::new(500.0, 1_750.0, &[&wide, &second]).unwrap();
        assert_eq!(source.values(&edge).unwrap().kind(), ValueKind::Solved);
        wide[class("22")] = 0.5;
        let edge = Edge::new(500.0, 1_750.0, &[&wide, &second]).unwrap();
        assert_eq!(source.values(&edge).unwrap().kind(), ValueKind::Model);
        assert!((entries[0].modeled_share(0, &wide) - 3.0 / 15.0).abs() < 1e-12);
        // Seat 1 is out of position.
        assert!(entries[0].is_solved(&[second.clone(), first.clone()]));
        assert!(!entries[0].is_solved(&[first, second]));
    }
}
