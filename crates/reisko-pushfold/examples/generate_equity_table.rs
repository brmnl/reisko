//! Generates the tables of preflop all-in equities and tie probabilities
//! between the 169 hand classes that `reisko-pushfold` embeds.
//!
//! Run from the repository root:
//!
//! ```sh
//! cargo run --release -p reisko-pushfold --example generate_equity_table -- \
//!     crates/reisko-pushfold/data
//! ```
//!
//! The argument is the directory that receives the two files
//! `preflop_equity_169.bin` and `preflop_tie_169.bin`. An optional second
//! argument sets the number of worker threads. The default is the number of
//! available cores. The output is the same for every number of threads and on
//! every run. The crate embeds the files, so they must exist for this example
//! to compile. The run overwrites them.
//!
//! # Method
//!
//! The work is done per board, not per matchup.
//!
//! 1. All 2,598,960 five-card boards are reduced by suit isomorphism to
//!    134,459 canonical boards, each with the number of boards it stands for.
//! 2. For a canonical board, each of the 1,081 two-card hands made from the
//!    other 47 cards is evaluated together with the board.
//! 3. For each unordered pair of those hands that share no card, the values
//!    are compared. The multiplicity of the board is added to a counter for
//!    the classes of the two hands and the outcome.
//! 4. The equity of class A against class B is the number of wins plus half
//!    the number of ties, divided by the number of comparisons. The tie
//!    probability is the number of ties divided by the number of comparisons.
//!
//! Step 3 may use the canonical board in place of every board it stands for,
//! because a hand class is closed under suit permutations. A suit permutation
//! that maps one board to another maps each pair of hands to a pair of the
//! same classes with the same outcome.
//!
//! All counters are integers, and the threads add their counters at the end.
//! The result does not depend on the order of the work. Before the files are
//! written, the run checks that every pair of classes was compared exactly
//! 1,712,304 times for each of its hand pairs without a shared card. That is
//! the number of boards from the 48 cards that two hands leave.
//!
//! # File format
//!
//! Each file holds 169 * 169 values of type `f64` in little-endian byte
//! order, row by row, and nothing else. The value at position `a * 169 + b`
//! belongs to class `a` against class `b`, with the classes in the order of
//! `HandClass::all()`.
//!
//! # Committed run
//!
//! The committed files were written by the command above with `3` as the
//! second argument, which is 3 worker threads, on an Intel N95 processor with
//! 4 cores. The run took 97 seconds: 4 seconds on one thread to reduce the
//! boards and 93 seconds on 3 threads to count.

use std::collections::BTreeMap;
use std::error::Error;
use std::io::Write;
use std::path::Path;
use std::thread;
use std::time::Instant;

use reisko_cards::{Card, canonicalize};
use reisko_eval::{HandValue, evaluate_unchecked};
use reisko_pushfold::hand_pairs;
use reisko_ranges::HandClass;

/// The name of the file with the equities.
const EQUITY_FILE: &str = "preflop_equity_169.bin";

/// The name of the file with the tie probabilities.
const TIE_FILE: &str = "preflop_tie_169.bin";

/// The number of five-card boards from 52 cards.
const BOARDS: u64 = 2_598_960;

/// The number of five-card boards that differ under suit permutations.
const CANONICAL_BOARDS: usize = 134_459;

/// The number of five-card boards from the 48 cards that two hands leave.
const BOARDS_PER_HAND_PAIR: u64 = 1_712_304;

/// The outcomes of a comparison of two hands, as offsets into the counters.
const FIRST_WINS: usize = 0;
const TIE: usize = 1;
const SECOND_WINS: usize = 2;
const OUTCOMES: usize = 3;

/// The counters of one class against all classes.
const ROW: usize = HandClass::COUNT * OUTCOMES;

/// Five board cards.
type Board = [Card; 5];

/// A two-card hand on a board.
#[derive(Clone, Copy)]
struct Hand {
    /// The bit mask of the two cards.
    cards: u64,
    /// The value of the hand together with the board.
    value: HandValue,
    /// The index of the hand class.
    class: usize,
}

/// Comparison counts per pair of classes and outcome.
///
/// The counter at `(a * 169 + b) * 3 + outcome` counts the comparisons of a
/// hand of class `a` with a hand of class `b` where the hand of class `a`
/// comes first in the order of the hands on a board.
struct Counts {
    cells: Vec<u64>,
}

impl Counts {
    fn new() -> Counts {
        Counts {
            cells: vec![0; HandClass::COUNT * ROW],
        }
    }

    /// Adds the counters of `other`.
    fn add(&mut self, other: &Counts) {
        for (cell, &count) in self.cells.iter_mut().zip(&other.cells) {
            *cell += count;
        }
    }

    /// Compares every pair of hands without a shared card on one board and
    /// adds `multiplicity` to the counter of each comparison.
    fn count_board(&mut self, board: Board, multiplicity: u64, hands: &mut Vec<Hand>) {
        hands_on(board, hands);
        for (position, first) in hands.iter().enumerate() {
            let row = &mut self.cells[first.class * ROW..][..ROW];
            for second in &hands[position + 1..] {
                if first.cards & second.cards == 0 {
                    let outcome = match first.value.cmp(&second.value) {
                        std::cmp::Ordering::Greater => FIRST_WINS,
                        std::cmp::Ordering::Equal => TIE,
                        std::cmp::Ordering::Less => SECOND_WINS,
                    };
                    row[second.class * OUTCOMES + outcome] += multiplicity;
                }
            }
        }
    }

    /// Returns the counts for the ordered pair of classes `a` and `b`: the
    /// hand pairs that `a` wins, the ties, and all hand pairs.
    fn tally(&self, a: usize, b: usize) -> (u64, u64, u64) {
        let cell =
            |x: usize, y: usize, outcome: usize| self.cells[x * ROW + y * OUTCOMES + outcome];
        let wins = cell(a, b, FIRST_WINS) + cell(b, a, SECOND_WINS);
        let losses = cell(b, a, FIRST_WINS) + cell(a, b, SECOND_WINS);
        let ties = cell(a, b, TIE) + cell(b, a, TIE);
        (wins, ties, wins + ties + losses)
    }
}

/// Fills `hands` with every two-card hand that does not use a board card.
fn hands_on(board: Board, hands: &mut Vec<Hand>) {
    let board_mask = board.iter().fold(0, |mask, card| mask | card.mask());
    let live: Vec<Card> = Card::all()
        .filter(|card| card.mask() & board_mask == 0)
        .collect();
    hands.clear();
    for (position, &first) in live.iter().enumerate() {
        for &second in &live[position + 1..] {
            let mut cards = [first; 7];
            cards[1] = second;
            cards[2..].copy_from_slice(&board);
            hands.push(Hand {
                cards: first.mask() | second.mask(),
                value: evaluate_unchecked(&cards),
                class: class_index(HandClass::of([first, second])),
            });
        }
    }
}

/// Returns the index of a class: its position in `HandClass::all()`.
fn class_index(class: HandClass) -> usize {
    usize::from(class.row()) * 13 + usize::from(class.col())
}

/// Returns the canonical boards in ascending order, each with the number of
/// boards that it stands for.
fn canonical_boards() -> Vec<(Board, u64)> {
    let deck: Vec<Card> = Card::all().collect();
    let mut boards: BTreeMap<Board, u64> = BTreeMap::new();
    for (a, &first) in deck.iter().enumerate() {
        for (b, &second) in deck.iter().enumerate().skip(a + 1) {
            for (c, &third) in deck.iter().enumerate().skip(b + 1) {
                for (d, &fourth) in deck.iter().enumerate().skip(c + 1) {
                    for &fifth in &deck[d + 1..] {
                        let board = [first, second, third, fourth, fifth];
                        let (groups, _) = canonicalize(&[&board]);
                        // A group that is not a board is not counted, and the
                        // check of the totals in `run` then fails.
                        if let Some(Ok(canonical)) = groups
                            .first()
                            .map(|group| Board::try_from(group.as_slice()))
                        {
                            *boards.entry(canonical).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
    }
    boards.into_iter().collect()
}

/// Counts the comparisons on all boards with the given number of threads.
///
/// Thread `t` takes the boards at the positions `t`, `t + threads` and so
/// on, which spreads the work evenly.
fn count_boards(boards: &[(Board, u64)], threads: usize) -> Result<Counts, Box<dyn Error>> {
    let mut total = Counts::new();
    thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|offset| {
                scope.spawn(move || {
                    let mut counts = Counts::new();
                    let mut hands = Vec::new();
                    for &(board, multiplicity) in boards.iter().skip(offset).step_by(threads) {
                        counts.count_board(board, multiplicity, &mut hands);
                    }
                    counts
                })
            })
            .collect();
        for worker in workers {
            let counts = worker.join().map_err(|_| "a worker thread panicked")?;
            total.add(&counts);
        }
        Ok(total)
    })
}

/// Turns the counts into the equities and the tie probabilities of all
/// ordered pairs of classes, row by row.
///
/// Fails unless every pair of classes was compared on every board for each of
/// its hand pairs without a shared card.
fn tables(counts: &Counts) -> Result<(Vec<f64>, Vec<f64>), Box<dyn Error>> {
    let classes = HandClass::all();
    let mut equities = Vec::with_capacity(classes.len() * classes.len());
    let mut tie_probabilities = Vec::with_capacity(classes.len() * classes.len());
    for &hand in &classes {
        for &opponent in &classes {
            let (wins, ties, total) = counts.tally(class_index(hand), class_index(opponent));
            let expected = u64::from(hand_pairs(hand, opponent)) * BOARDS_PER_HAND_PAIR;
            if total != expected {
                return Err(format!(
                    "{hand} against {opponent} has {total} comparisons, expected {expected}"
                )
                .into());
            }
            // All numbers are below 2^32, so the conversions are exact and
            // the quotients are correctly rounded.
            let numerator = u32::try_from(2 * wins + ties)?;
            let denominator = u32::try_from(2 * total)?;
            equities.push(f64::from(numerator) / f64::from(denominator));
            let ties = u32::try_from(ties)?;
            let total = u32::try_from(total)?;
            tie_probabilities.push(f64::from(ties) / f64::from(total));
        }
    }
    Ok((equities, tie_probabilities))
}

/// Writes a table to a file in the format described at the top.
fn write_table(path: &Path, table: &[f64]) -> Result<usize, Box<dyn Error>> {
    let bytes: Vec<u8> = table.iter().flat_map(|value| value.to_le_bytes()).collect();
    std::fs::write(path, &bytes)?;
    Ok(bytes.len())
}

/// Computes the tables and writes them to the directory `directory`.
fn run(directory: &Path, threads: usize) -> Result<(), Box<dyn Error>> {
    let mut out = std::io::stdout().lock();
    let start = Instant::now();

    let boards = canonical_boards();
    let represented: u64 = boards.iter().map(|&(_, multiplicity)| multiplicity).sum();
    if boards.len() != CANONICAL_BOARDS || represented != BOARDS {
        return Err(format!(
            "found {} canonical boards for {represented} boards, expected {CANONICAL_BOARDS} for {BOARDS}",
            boards.len()
        )
        .into());
    }
    writeln!(
        out,
        "{} canonical boards after {:.1} s",
        boards.len(),
        start.elapsed().as_secs_f64()
    )?;

    let counts = count_boards(&boards, threads)?;
    let (equities, tie_probabilities) = tables(&counts)?;
    for (name, table) in [(EQUITY_FILE, &equities), (TIE_FILE, &tie_probabilities)] {
        let bytes = write_table(&directory.join(name), table)?;
        writeln!(out, "wrote {bytes} bytes to {name}")?;
    }
    writeln!(
        out,
        "finished after {:.1} s with {threads} threads",
        start.elapsed().as_secs_f64()
    )?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let Some(directory) = arguments.next() else {
        return Err("usage: generate_equity_table <output directory> [threads]".into());
    };
    let threads = match arguments.next() {
        Some(text) => text.parse::<usize>()?.max(1),
        None => thread::available_parallelism().map_or(1, std::num::NonZero::get),
    };
    run(Path::new(&directory), threads)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(codes: &str) -> Board {
        Card::parse_list(codes).unwrap().try_into().unwrap()
    }

    fn class(label: &str) -> usize {
        class_index(label.parse().unwrap())
    }

    #[test]
    fn a_board_compares_every_pair_of_disjoint_hands_once() {
        let mut counts = Counts::new();
        let mut hands = Vec::new();
        counts.count_board(board("2c 7d 9h Jc Ks"), 3, &mut hands);

        // 47 cards are left: C(47, 2) = 1,081 hands. Each hand leaves 45
        // cards for the other hand: C(45, 2) = 990 hands. Every unordered
        // pair is seen from both hands: 1,081 * 990 / 2 = 535,095 pairs.
        assert_eq!(hands.len(), 1_081);
        assert_eq!(counts.cells.iter().sum::<u64>(), 3 * 535_095);
    }

    #[test]
    fn a_board_counts_wins_for_the_better_hand() {
        let mut counts = Counts::new();
        counts.count_board(board("2c 7d 9h Jc Ks"), 3, &mut Vec::new());

        // No straight or flush is possible for aces or queens, so each of
        // the 6 * 6 hand pairs is won by the aces, 3 times each.
        let (aces, queens) = (class("AA"), class("QQ"));
        assert_eq!(counts.tally(aces, queens), (108, 0, 108));
        assert_eq!(counts.tally(queens, aces), (0, 0, 108));

        // A queen and a ten make the straight from nine to king. Suited,
        // the two hands use different suits: 4 * 3 = 12 hand pairs, all
        // tied.
        let suited = class("QTs");
        assert_eq!(counts.tally(suited, suited), (0, 36, 36));

        // The 3 pairs of queens without the queen of a suited hand lose to
        // its straight: 4 * 3 = 12 hand pairs.
        assert_eq!(counts.tally(suited, queens), (36, 0, 36));
    }

    #[test]
    fn a_board_that_plays_ties_every_comparison() {
        let mut counts = Counts::new();
        counts.count_board(board("Ts Js Qs Ks As"), 1, &mut Vec::new());

        let tied: u64 = counts.cells.iter().skip(TIE).step_by(OUTCOMES).sum();
        assert_eq!(tied, 535_095);
        assert_eq!(counts.cells.iter().sum::<u64>(), tied);
    }

    #[test]
    fn threads_do_not_change_the_counts() {
        let boards = [
            (board("2c 7d 9h Jc Ks"), 12),
            (board("2c 2d 2h 3c 3d"), 4),
            (board("5c 6c 7c 8c Td"), 24),
            (board("Ac Ad Kh Qs 2s"), 1),
            (board("3c 4d 5h 6s 8c"), 6),
        ];
        let single = count_boards(&boards, 1).unwrap();
        for threads in [2, 3, 8] {
            let split = count_boards(&boards, threads).unwrap();
            assert_eq!(split.cells, single.cells, "{threads} threads");
        }
    }
}
