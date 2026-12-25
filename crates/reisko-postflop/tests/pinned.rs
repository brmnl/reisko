//! Tests that pin the exact results of solves.
//!
//! Each test solves a subgame and compares a digest of the bits of its
//! results with a number that was recorded before. A change of the solver
//! that makes it faster must leave every digest as it is. A change that
//! alters a result on purpose renews the digests, says why, and raises
//! [`reisko_postflop::RESULTS_REVISION`], which packs and work directories
//! record: a renewed digest means that stored data of the solver before is
//! no longer what this solver computes.
//!
//! The digest covers the strategy of every decision on every board, the
//! values and best response values of both players, the values of the
//! hands, and on a sample of the boards the values of the actions, the
//! values of the hands at every node and the weights with which the
//! players come to it.

mod common;

use common::deals_of;
use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_eval::WeightedHand;
use reisko_postflop::reference::ReferenceSubgame;
use reisko_postflop::{RESULTS_REVISION, SolveOptions, Solver, Storage, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

/// The numbers of threads on which a solve is repeated. Every number gives
/// the same bits.
const THREADS: [usize; 5] = [1, 2, 3, 4, 8];

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A 64-bit FNV-1a digest of numbers.
struct Digest(u64);

impl Digest {
    const fn new() -> Digest {
        Digest(0xCBF2_9CE4_8422_2325)
    }

    fn add(&mut self, bits: u64) {
        for byte in bits.to_le_bytes() {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }

    /// Adds the bits of every number, so that 0 and -0 differ. A list that
    /// is missing counts as a number of its own.
    fn numbers(&mut self, numbers: Option<&[f64]>) {
        let Some(numbers) = numbers else {
            self.add(u64::MAX);
            return;
        };
        self.add(u64::try_from(numbers.len()).unwrap_or(u64::MAX));
        for number in numbers {
            self.add(number.to_bits());
        }
    }
}

/// Returns the digest of the results of a solver as 16 hexadecimal digits.
///
/// The strategies are read on every board. With `sample` above 0, every
/// board with an index that is a multiple of `sample` also gives the values
/// of the actions, the values of the hands at every node and the weights of
/// the hands there.
fn digest(solver: &Solver, sample: usize) -> String {
    let mut digest = Digest::new();
    digest.add(solver.iterations());
    digest.numbers(Some(&solver.values()));
    digest.numbers(Some(&solver.best_response_values()));
    for position in Position::ALL {
        digest.numbers(Some(&solver.hand_values(position)));
    }
    let subgame = solver.subgame();
    let tree = subgame.tree();
    let start = tree.config().start_street().index();
    let boards: Vec<Vec<Vec<Card>>> = (0..=2)
        .map(|count| {
            if start + count < 3 {
                deals_of(subgame.board(), count)
            } else {
                Vec::new()
            }
        })
        .collect();
    for (id, node) in tree.nodes().iter().enumerate() {
        let depth = node.street().index().saturating_sub(start);
        let decision = matches!(node.kind(), NodeKind::Decision { .. });
        for (index, dealt) in boards[depth].iter().enumerate() {
            if decision {
                let strategy = solver.strategy_at(id, dealt);
                let actions = strategy
                    .as_ref()
                    .map_or(0, |strategy| strategy.actions().len());
                for action in 0..actions {
                    let row = strategy
                        .as_ref()
                        .and_then(|strategy| strategy.action(action));
                    digest.numbers(row);
                }
            }
            if sample == 0 || index % sample != 0 {
                continue;
            }
            if decision {
                let values = solver.action_values_at(id, dealt);
                let actions = values.as_ref().map_or(0, |values| values.actions().len());
                for action in 0..actions {
                    digest.numbers(values.as_ref().and_then(|values| values.action(action)));
                }
            }
            for position in Position::ALL {
                digest.numbers(solver.hand_values_at(id, dealt, position).as_deref());
                digest.numbers(
                    solver
                        .best_response_hand_values_at(id, dealt, position)
                        .as_deref(),
                );
                digest.numbers(solver.reach_at(id, dealt, position).as_deref());
            }
        }
    }
    format!("{:016x}", digest.0)
}

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

/// Gives the hands of a range weights that differ from hand to hand, in
/// steps of 1/16 from 1/4 to 1.
fn weighted(range: Vec<WeightedHand>) -> Vec<WeightedHand> {
    range
        .into_iter()
        .zip((0_u8..13).cycle())
        .map(|((hand, _), step)| (hand, 0.25 + f64::from(step * 7 % 13) / 16.0))
        .collect()
}

fn cards(codes: &str) -> Vec<Card> {
    Card::parse_list(codes).unwrap_or_default()
}

/// A turn subgame with the tree of the turn of the reference game and
/// ranges of about a hundred hands with different weights.
fn turn() -> Result<Subgame, Box<dyn std::error::Error>> {
    let config = ReferenceSubgame::Turn.config();
    Ok(Subgame::new(
        &cards("Ks 7d 4c 3h"),
        &weighted(notation("22-99, A2s-A9s, KTs+, QTs+, JTs, T9s, 98s, 87s")),
        &weighted(notation(
            "TT+, 77, 44, AQs+, A5s-A2s, KQs, QJs, JTs, 76s, AKo, KQo",
        )),
        BetTree::build(&config)?,
    )?)
}

/// A turn subgame on four spades, where equivalent river cards are solved
/// once, with a raise and the all-in.
fn turn_on_four_spades() -> Result<Subgame, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::Turn, 100, 150)
        .with_sizes(&BetSizes::new(&[0.75], &[1.0]))
        .with_max_raises(1);
    Ok(Subgame::new(
        &cards("Ks 7s 4s 2s"),
        &notation("QQ, AJs, 98s"),
        &notation("TT, AQs"),
        BetTree::build(&config)?,
    )?)
}

/// A flop subgame on three spades with one bet size and the all-in on
/// every street, so that showdowns are reached before the river too.
fn flop() -> Result<Subgame, Box<dyn std::error::Error>> {
    let config = TreeConfig::new(Street::Flop, 100, 250)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_max_raises(0);
    Ok(Subgame::new(
        &cards("Ks 7s 4s"),
        &notation("QQ, AJs, 98s"),
        &notation("TT, AQs, 65s"),
        BetTree::build(&config)?,
    )?)
}

#[test]
fn the_digests_belong_to_the_stated_revision_of_the_results() {
    // The digests and the iterations of this file are those of this
    // revision. A change that renews one of them raises the revision in
    // the solver and here.
    assert_eq!(RESULTS_REVISION, 3);
}

#[test]
fn the_river_of_the_reference_game_is_solved_to_the_same_bits() -> TestResult {
    let mut solver = Solver::new(ReferenceSubgame::River.subgame()?, Discount::dcfr());
    let report = solver.solve(&SolveOptions::new());
    assert_eq!(report.iterations(), 250);
    let full = digest(&solver, 1);

    // Compact storage rounds what it stores, by a fixed rule.
    let subgame = ReferenceSubgame::River
        .subgame()?
        .with_storage(Storage::Compact);
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(60);
    assert_eq!(
        [full, digest(&solver, 1)],
        ["4491bd9a1caf867f", "084eec7a7bd7d552"]
    );
    Ok(())
}

#[test]
fn a_turn_is_solved_to_the_same_bits_on_any_number_of_threads() -> TestResult {
    // The threads take the river cards from a queue. Which thread takes
    // which card differs from run to run, and the bits do not.
    for threads in THREADS {
        let mut solver = Solver::new(turn()?, Discount::dcfr()).with_threads(threads);
        solver.run(20);
        assert_eq!(digest(&solver, 5), "affae9c2935f3d2b", "{threads} threads");
    }
    for threads in [1, 2, 8] {
        let subgame = turn()?.with_storage(Storage::Compact);
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
        solver.run(12);
        assert_eq!(digest(&solver, 5), "4f8111f177468d15", "{threads} threads");
    }
    Ok(())
}

#[test]
fn the_turn_of_the_reference_game_starts_with_the_same_bits() -> TestResult {
    let mut solver = Solver::new(ReferenceSubgame::Turn.subgame()?, Discount::dcfr());
    solver.run(4);
    assert_eq!(digest(&solver, 0), "6c410701238c4768");
    Ok(())
}

#[test]
fn a_flop_with_equivalent_cards_is_solved_to_the_same_bits() -> TestResult {
    // The turn cards have branches of different sizes here, so the
    // threads do not take them in the order of the cards.
    for threads in THREADS {
        let subgame = flop()?;
        assert!(subgame.symmetry_count() > 1);
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
        solver.run(30);
        assert_eq!(digest(&solver, 7), "e2a2c4e67d976c36", "{threads} threads");
    }
    // Every card on its own.
    for threads in [1, 3] {
        let subgame = flop()?.with_isomorphism(false);
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
        solver.run(10);
        assert_eq!(digest(&solver, 31), "4234a1a96d2c4de9", "{threads} threads");
    }
    Ok(())
}

#[test]
fn a_re_solve_and_a_locked_decision_are_solved_to_the_same_bits() -> TestResult {
    // A re-solve: the player out of position may take a fixed value.
    let subgame = turn_on_four_spades()?;
    let values: Vec<WeightedHand> = subgame
        .hands(OOP)
        .iter()
        .zip((0_u8..7).cycle())
        .map(|(hand, step)| (*hand, 20.0 + 9.5 * f64::from(step)))
        .collect();
    let subgame = subgame.with_fixed_values(OOP, &values)?;
    for threads in [1, 2, 8] {
        let mut solver = Solver::new(subgame.clone(), Discount::dcfr()).with_threads(threads);
        solver.run(40);
        assert_eq!(digest(&solver, 1), "54501f5b6dd6d665", "{threads} threads");
    }

    // A locked decision: the player in position plays a fixed strategy at
    // the first decision after a check.
    let subgame = turn_on_four_spades()?.with_isomorphism(false);
    let NodeKind::Decision { children, .. } = subgame.tree().nodes()[0].kind() else {
        return Err("the root is a decision".into());
    };
    let after_check = children[0];
    let NodeKind::Decision {
        player, actions, ..
    } = subgame.tree().nodes()[after_check].kind()
    else {
        return Err("a decision follows the check".into());
    };
    assert_eq!(*player, IP);
    let mut locked = vec![0.0; actions.len()];
    locked[0] = 0.25;
    locked[1] = 0.75;
    for threads in [1, 4] {
        let mut solver = Solver::new(subgame.clone(), Discount::dcfr()).with_threads(threads);
        solver.lock_all_hands(after_check, &[], &locked)?;
        solver.run(40);
        assert!(solver.is_locked(after_check, &[]));
        assert_eq!(digest(&solver, 1), "80e1db3a11818013", "{threads} threads");
    }
    Ok(())
}
