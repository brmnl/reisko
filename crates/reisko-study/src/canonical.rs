//! The canonical order of the suits of a live solve.
//!
//! Suits have no strength, so a spot of the turn and the same spot with
//! its suits renamed are the same game. A solver adds its numbers in the
//! order of the cards. A renaming changes that order, and rounding then
//! gives two solves of the same game different last bits, which grow over
//! the iterations. So a live solve renames the suits of its spot to one
//! form first, which is the same for every renaming of the spot, and
//! solves that form.

use std::cmp::Ordering;

use reisko_cards::{Card, SuitPermutation};

use crate::lock::Lock;

/// The hands of a player with their weights.
pub(crate) type Weighted = Vec<([Card; 2], f64)>;

/// Returns a hand with its suits renamed and its higher card first, as a
/// solver lists it.
pub(crate) fn renamed_hand(permutation: SuitPermutation, hand: [Card; 2]) -> [Card; 2] {
    let (first, second) = (permutation.apply(hand[0]), permutation.apply(hand[1]));
    if first > second {
        [first, second]
    } else {
        [second, first]
    }
}

/// A spot of the turn with its suits in their canonical order: what the
/// solver of a live solve gets.
///
/// # Canonical form
///
/// Each of the 24 renamings of the suits is applied to the flop, the turn
/// card, the hands of both ranges and the cards of the locks. The
/// canonical form is the result that is smallest when these are compared
/// in order:
///
/// 1. The flop, with its cards sorted by card identifier in ascending
///    order, card by card.
/// 2. The turn card.
/// 3. The range of the player out of position and then that of the player
///    in position. A range is the list of its hands with their weights.
///    Each hand has its higher card first, and the hands are sorted in
///    ascending order. Two ranges are compared hand by hand, each hand by
///    its cards and then by its weight in the order of `f64::total_cmp`.
/// 4. For a safe re-solve, the lists that it has besides the ranges, in
///    the order in which they were given: the hands that each player can
///    hold with their weights in the range of the job, and the same hands
///    with their values at the start of the turn. Each list is compared
///    like a range.
/// 5. The locks in the order in which they were given. A lock is compared
///    by its river card and then by its listed hands with their
///    frequencies, sorted like a range.
///
/// The flop and the turn card decide whenever every suit that a renaming
/// moves is told apart by the board. The ranges and the locks decide
/// between renamings that keep the board, for example when two suits are
/// not on it. If several renamings give the smallest form, the first one
/// in the order of [`SuitPermutation::ALL`] is used. They all give the
/// same cards, weights and frequencies, so the solver gets the same input
/// from each of them.
///
/// The renamings of a spot give the same set of 24 forms as the spot, so
/// they all have the same canonical form.
///
/// # Renamings that keep the spot
///
/// Several renamings give the canonical form exactly when a renaming of
/// the suits keeps the spot: it maps the board, the ranges and the locks
/// to themselves. Hands that such a renaming maps to each other are in
/// the same situation. [`CanonicalSpot::renamings`] holds all renamings
/// that give the form, so that a live solve can read the numbers of such
/// hands from one of them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CanonicalSpot {
    /// The renaming that leads from the actual cards to the canonical
    /// form: the first of [`CanonicalSpot::renamings`].
    pub(crate) renaming: SuitPermutation,
    /// Every renaming that leads from the actual cards to the canonical
    /// form, in the order of [`SuitPermutation::ALL`]. There is more than
    /// one if a renaming of the suits keeps the spot.
    pub(crate) renamings: Vec<SuitPermutation>,
    /// The renamed flop in ascending order, and then the renamed turn
    /// card.
    pub(crate) board: [Card; 4],
    /// The renamed ranges, first that of the player out of position. The
    /// hands are in ascending order, each with its higher card first.
    pub(crate) ranges: [Weighted; 2],
    /// The other lists of hands with a number each, renamed and sorted
    /// like the ranges: the hands and the values of a safe re-solve.
    pub(crate) extras: Vec<Weighted>,
    /// The renamed locks, in the order in which they were given.
    pub(crate) locks: Vec<Lock>,
}

impl CanonicalSpot {
    /// Returns the canonical form of a spot of the turn. `ranges` holds
    /// the range of the player out of position and then that of the
    /// player in position.
    pub(crate) fn of(
        flop: [Card; 3],
        turn: Card,
        ranges: &[Weighted; 2],
        locks: &[Lock],
    ) -> CanonicalSpot {
        CanonicalSpot::of_with(flop, turn, ranges, &[], locks)
    }

    /// Returns the canonical form of a spot that has more lists of hands
    /// with a number each than its ranges: the hands that a player can
    /// hold with their weights, and the values of these hands. They are
    /// renamed with the ranges, and they decide between renamings that
    /// keep the board and the ranges.
    pub(crate) fn of_with(
        flop: [Card; 3],
        turn: Card,
        ranges: &[Weighted; 2],
        extras: &[Weighted],
        locks: &[Lock],
    ) -> CanonicalSpot {
        let board = |permutation: SuitPermutation| {
            let mut cards = flop.map(|card| permutation.apply(card));
            cards.sort_unstable();
            [cards[0], cards[1], cards[2], permutation.apply(turn)]
        };
        let least = SuitPermutation::ALL
            .into_iter()
            .map(board)
            .min()
            .unwrap_or_else(|| board(SuitPermutation::IDENTITY));
        let renamed = |permutation: SuitPermutation| CanonicalSpot {
            renaming: permutation,
            renamings: vec![permutation],
            board: least,
            ranges: [
                renamed_range(permutation, &ranges[0]),
                renamed_range(permutation, &ranges[1]),
            ],
            extras: extras
                .iter()
                .map(|extra| renamed_range(permutation, extra))
                .collect(),
            locks: locks.iter().map(|lock| lock.renamed(permutation)).collect(),
        };
        // The renamings that give the smallest board. The ranges and the
        // locks decide between them.
        let mut tied = SuitPermutation::ALL
            .into_iter()
            .filter(|permutation| board(*permutation) == least);
        let mut best = renamed(tied.next().unwrap_or(SuitPermutation::IDENTITY));
        for permutation in tied {
            let candidate = renamed(permutation);
            match candidate.compare(&best) {
                Ordering::Less => best = candidate,
                Ordering::Equal => best.renamings.push(permutation),
                Ordering::Greater => {}
            }
        }
        best
    }

    /// Compares the ranges and the locks of two forms of a spot with the
    /// same board.
    fn compare(&self, other: &CanonicalSpot) -> Ordering {
        compare_listed(&self.ranges[0], &other.ranges[0], f64::total_cmp)
            .then_with(|| compare_listed(&self.ranges[1], &other.ranges[1], f64::total_cmp))
            .then_with(|| {
                self.extras
                    .iter()
                    .zip(&other.extras)
                    .map(|(own, their)| compare_listed(own, their, f64::total_cmp))
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| {
                self.locks
                    .iter()
                    .zip(&other.locks)
                    .map(|(own, their)| own.compare(their))
                    .find(|order| order.is_ne())
                    .unwrap_or_else(|| self.locks.len().cmp(&other.locks.len()))
            })
    }
}

/// Returns a range with its suits renamed: each hand with its higher card
/// first, and the hands in ascending order.
fn renamed_range(permutation: SuitPermutation, range: &[([Card; 2], f64)]) -> Weighted {
    let mut renamed: Weighted = range
        .iter()
        .map(|&(hand, weight)| (renamed_hand(permutation, hand), weight))
        .collect();
    renamed.sort_by_key(|(hand, _)| *hand);
    renamed
}

/// Compares two lists of hands that each come with something: entry by
/// entry, each by its hand and then by what comes with it, and at last by
/// their lengths.
pub(crate) fn compare_listed<T>(
    first: &[([Card; 2], T)],
    second: &[([Card; 2], T)],
    mut compare: impl FnMut(&T, &T) -> Ordering,
) -> Ordering {
    first
        .iter()
        .zip(second)
        .map(|((own_hand, own), (their_hand, their))| {
            own_hand.cmp(their_hand).then_with(|| compare(own, their))
        })
        .find(|order| order.is_ne())
        .unwrap_or_else(|| first.len().cmp(&second.len()))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use reisko_tree::Action;

    use super::*;

    fn cards(codes: &str) -> Vec<Card> {
        Card::parse_list(codes).unwrap()
    }

    fn card(code: &str) -> Card {
        code.parse().unwrap()
    }

    fn hand(codes: &str) -> [Card; 2] {
        cards(codes).try_into().unwrap()
    }

    fn flop(codes: &str) -> [Card; 3] {
        cards(codes).try_into().unwrap()
    }

    fn range(hands: &[(&str, f64)]) -> Weighted {
        hands
            .iter()
            .map(|(codes, weight)| (hand(codes), *weight))
            .collect()
    }

    /// A spot with its suits renamed: the cards of the board, of the
    /// ranges and of the locks.
    fn rename(
        permutation: SuitPermutation,
        (flop, turn): ([Card; 3], Card),
        ranges: &[Weighted; 2],
        locks: &[Lock],
    ) -> CanonicalSpot {
        let of = |range: &Weighted| -> Weighted {
            range
                .iter()
                .map(|(hand, weight)| (hand.map(|card| permutation.apply(card)), *weight))
                .collect()
        };
        let locks: Vec<Lock> = locks
            .iter()
            .map(|lock| {
                let listed: Vec<([Card; 2], Vec<f64>)> = lock
                    .hands()
                    .iter()
                    .map(|(hand, own)| (hand.map(|card| permutation.apply(card)), own.clone()))
                    .collect();
                let renamed = Lock::exact(lock.turn_line(), &listed, lock.others());
                match lock.river() {
                    Some(river) => renamed.on_river(permutation.apply(river), lock.river_line()),
                    None => renamed,
                }
            })
            .collect();
        CanonicalSpot::of(
            flop.map(|card| permutation.apply(card)),
            permutation.apply(turn),
            &[of(&ranges[0]), of(&ranges[1])],
            &locks,
        )
    }

    /// The hands of a range with the bits of their weights.
    type Bits = Vec<([Card; 2], u64)>;

    /// What the solver gets: everything but the renaming.
    fn input(spot: &CanonicalSpot) -> ([Card; 4], Vec<Bits>, &[Lock]) {
        let bits = |range: &Weighted| -> Bits {
            range
                .iter()
                .map(|(hand, weight)| (*hand, weight.to_bits()))
                .collect()
        };
        (
            spot.board,
            spot.ranges.iter().map(bits).collect(),
            &spot.locks,
        )
    }

    #[test]
    fn the_board_decides_when_it_tells_the_suits_apart() {
        // The flop takes the lowest suits in the order of its ranks, as
        // the canonical flop of a pack does, and the turn card follows.
        let spot = CanonicalSpot::of(
            flop("Ks 7d 4c"),
            card("2h"),
            &[range(&[("Ah Kh", 1.0)]), range(&[("Qs Qc", 0.5)])],
            &[],
        );
        assert_eq!(spot.board.to_vec(), cards("4c 7d Kh 2s"));
        assert_eq!(spot.ranges[0], range(&[("As Ks", 1.0)]));
        assert_eq!(spot.ranges[1], range(&[("Qh Qc", 0.5)]));
        let (canonical, permutation) = reisko_cards::canonical_flop(flop("Ks 7d 4c"));
        assert_eq!(spot.board[..3], canonical);
        assert_eq!(spot.renaming, permutation);
    }

    #[test]
    fn the_values_of_a_safe_re_solve_are_renamed_and_decide_after_the_ranges() {
        // Hearts and diamonds are not on the board, and the ranges treat
        // them alike. Without more lists both renamings give the form.
        let board = (flop("Ks 7s 4c"), card("2c"));
        let ranges = [
            range(&[("Ah Qh", 0.5), ("Ad Qd", 0.5)]),
            range(&[("Th Td", 1.0)]),
        ];
        let plain = CanonicalSpot::of(board.0, board.1, &ranges, &[]);
        assert_eq!(plain.renamings.len(), 2);
        assert_eq!(plain.extras.len(), 0);

        // A list of values tells the two suits apart. The canonical form
        // gives the smaller value to the lower suit, and the list is
        // renamed and sorted like a range.
        let values = range(&[("Ah Qh", 3.0), ("Ad Qd", 2.0), ("Jc Js", 7.0)]);
        let spot = CanonicalSpot::of_with(
            board.0,
            board.1,
            &ranges,
            std::slice::from_ref(&values),
            &[],
        );
        assert_eq!(spot.renamings.len(), 1);
        assert_eq!(spot.board, plain.board);
        assert_eq!(spot.ranges, plain.ranges);
        assert_eq!(
            spot.extras,
            vec![range(&[("Jd Jc", 7.0), ("Ah Qh", 2.0), ("As Qs", 3.0)])]
        );
        // The values of the twin spot, with hearts and diamonds
        // exchanged, give the same form by the other renaming.
        let exchanged = range(&[("Ah Qh", 2.0), ("Ad Qd", 3.0), ("Jc Js", 7.0)]);
        let twin = CanonicalSpot::of_with(
            board.0,
            board.1,
            &ranges,
            std::slice::from_ref(&exchanged),
            &[],
        );
        assert_eq!(twin.extras, spot.extras);
        assert_eq!(input(&twin), input(&spot));
        assert_ne!(twin.renaming, spot.renaming);
        // Lists that treat the suits alike leave both renamings.
        let alike = range(&[("Ah Qh", 2.0), ("Ad Qd", 2.0)]);
        let both =
            CanonicalSpot::of_with(board.0, board.1, &ranges, std::slice::from_ref(&alike), &[]);
        assert_eq!(both.renamings, plain.renamings);
    }

    #[test]
    fn the_ranges_decide_between_suits_that_the_board_does_not_tell_apart() {
        // Hearts and diamonds are not on the board. The range of the
        // player out of position tells them apart by a weight, and the
        // canonical form gives the smaller weight to the lower suit.
        let board = (flop("Ks 7s 4c"), card("2c"));
        let ranges = [
            range(&[("Ah Qh", 0.75), ("Ad Qd", 0.25), ("Jc Js", 1.0)]),
            range(&[("Th Td", 1.0)]),
        ];
        let spot = CanonicalSpot::of(board.0, board.1, &ranges, &[]);
        assert_eq!(spot.board.to_vec(), cards("4c 7d Kd 2c"));
        assert_eq!(
            spot.ranges[0],
            range(&[("Jd Jc", 1.0), ("Ah Qh", 0.25), ("As Qs", 0.75)])
        );
        assert_eq!(spot.ranges[1], range(&[("Ts Th", 1.0)]));
        // With the weights exchanged the suits are exchanged, and the
        // form is the same.
        let exchanged = [
            range(&[("Ah Qh", 0.25), ("Ad Qd", 0.75), ("Jc Js", 1.0)]),
            ranges[1].clone(),
        ];
        let other = CanonicalSpot::of(board.0, board.1, &exchanged, &[]);
        assert_eq!(input(&other), input(&spot));
        assert_ne!(other.renaming, spot.renaming);
        // The range of the player in position decides when the first one
        // does not.
        let ranges = [
            range(&[("Jc Js", 1.0)]),
            range(&[("Ah Qh", 0.75), ("Ad Qd", 0.25)]),
        ];
        let spot = CanonicalSpot::of(board.0, board.1, &ranges, &[]);
        assert_eq!(spot.ranges[1], range(&[("Ah Qh", 0.25), ("As Qs", 0.75)]));
    }

    #[test]
    fn the_locks_decide_between_suits_that_the_ranges_do_not_tell_apart() {
        let board = (flop("8h 8d 3c"), card("2s"));
        let ranges = [
            range(&[("Ah Qh", 1.0), ("Ad Qd", 1.0)]),
            range(&[("Kh Kd", 1.0)]),
        ];
        let lock = |codes: &str, river: &str| {
            Lock::exact(
                &[Action::Check],
                &[(hand(codes), vec![0.0, 1.0])],
                &[1.0, 0.0],
            )
            .on_river(card(river), &[])
        };
        // A lock that names a hand of hearts, and the same lock for the
        // hand of diamonds: the two are renamings of each other, and the
        // solver gets the same lock.
        let hearts = CanonicalSpot::of(board.0, board.1, &ranges, &[lock("Ah Qh", "9c")]);
        let diamonds = CanonicalSpot::of(board.0, board.1, &ranges, &[lock("Qd Ad", "9c")]);
        assert_eq!(input(&hearts), input(&diamonds));
        assert_ne!(hearts.renaming, diamonds.renaming);
        assert_eq!(hearts.locks[0].hands()[0].0, hand("Ad Qd"));
        // The river card of a lock decides too.
        let hearts = CanonicalSpot::of(board.0, board.1, &ranges, &[lock("Ac Qc", "9h")]);
        let diamonds = CanonicalSpot::of(board.0, board.1, &ranges, &[lock("Ac Qc", "9d")]);
        assert_eq!(input(&hearts), input(&diamonds));
        assert_ne!(hearts.renaming, diamonds.renaming);
        assert_eq!(hearts.locks[0].river(), Some(card("9d")));
    }

    #[test]
    fn the_renamings_that_keep_a_spot_are_all_listed() {
        // Ranges that treat all suits alike: every pair of aces, and every
        // suited king-queen.
        let suits = ["c", "d", "h", "s"];
        let mut pairs = Vec::new();
        let mut suited = Vec::new();
        for (index, first) in suits.iter().enumerate() {
            suited.push((hand(&format!("K{first} Q{first}")), 0.5));
            for second in &suits[index + 1..] {
                pairs.push((hand(&format!("A{first} A{second}")), 1.0));
            }
        }
        let ranges = [pairs, suited];
        let count = |board: &str, turn: &str, locks: &[Lock]| {
            let spot = CanonicalSpot::of(flop(board), card(turn), &ranges, locks);
            assert_eq!(spot.renamings[0], spot.renaming);
            assert!(spot.renamings.is_sorted());
            // Every listed renaming gives the same form.
            for renaming in &spot.renamings {
                let mut cards = flop(board).map(|card| renaming.apply(card));
                cards.sort_unstable();
                assert_eq!(cards, spot.board[..3]);
                assert_eq!(renaming.apply(card(turn)), spot.board[3]);
                for (range, canonical) in ranges.iter().zip(&spot.ranges) {
                    assert_eq!(renamed_range(*renaming, range), *canonical);
                }
                let renamed: Vec<Lock> = locks.iter().map(|lock| lock.renamed(*renaming)).collect();
                assert_eq!(renamed, spot.locks);
            }
            spot.renamings.len()
        };
        // Every suit is on the board.
        assert_eq!(count("Ks 7d 4c", "2h", &[]), 1);
        // Two suits are not on the board, or are those of a pair.
        assert_eq!(count("Ks 7s 4c", "2c", &[]), 2);
        assert_eq!(count("8h 8d 3c", "2s", &[]), 2);
        // The turn card tells the suits of the pair apart.
        assert_eq!(count("8h 8d 3c", "2h", &[]), 1);
        // Three suits are not on the board.
        assert_eq!(count("Ks 7s 4s", "2s", &[]), 6);
        // The four suits of one rank.
        assert_eq!(count("8h 8d 8c", "8s", &[]), 6);
        // A lock that names no suit keeps the renamings. One that names a
        // hand or a river card of a suit keeps those that keep the suit.
        let spread = Lock::spread(&[Action::Check], &[0.5, 0.5]);
        assert_eq!(count("Ks 7s 4s", "2s", std::slice::from_ref(&spread)), 6);
        let named = Lock::exact(
            &[Action::Check],
            &[(hand("Kh Qh"), vec![0.0, 1.0])],
            &[1.0, 0.0],
        );
        assert_eq!(count("Ks 7s 4s", "2s", &[named]), 2);
        let on_river = spread.on_river(card("9d"), &[]);
        assert_eq!(count("Ks 7s 4s", "2s", &[on_river]), 2);
    }

    #[test]
    fn every_renaming_of_a_spot_has_the_same_canonical_form() {
        let locks = [
            Lock::exact(
                &[Action::Bet(50)],
                &[
                    (hand("Ah Qh"), vec![0.0, 1.0]),
                    (hand("Qc Qd"), vec![0.5, 0.5]),
                    // A hand that is listed twice: the last entry counts,
                    // so the order of the two is kept.
                    (hand("Ah Qh"), vec![1.0, 0.0]),
                ],
                &[0.3, 0.7],
            ),
            Lock::spread(&[Action::Check, Action::Check], &[1.0]).on_river(card("9d"), &[]),
        ];
        let ranges = [
            range(&[
                ("Ah Qh", 0.75),
                ("Ad Qd", 0.25),
                ("Ac Qc", 0.5),
                ("As Ad", 1.0),
                ("7h 6h", 0.125),
                ("7c 6c", 1.0),
            ]),
            range(&[
                ("Qc Qd", 1.0),
                ("Qh Qs", 0.5),
                ("Jd Js", 0.25),
                ("9h 8h", 1.0),
                ("9d 8d", 1.0),
            ]),
        ];
        for (board, turn) in [
            ("Ks 7d 4c", "2h"),
            ("Ks 7d 4c", "2s"),
            ("Ks 7s 4c", "2c"),
            ("Ks 7s 4s", "2s"),
            ("Ks 7s 4s", "2d"),
            ("8h 8d 3c", "2s"),
            ("8h 8d 3c", "8s"),
            ("8h 8d 8c", "8s"),
            ("8h 8d 8c", "2s"),
            ("Ts 9s 2d", "2s"),
        ] {
            let board = (flop(board), card(turn));
            for locks in [&[][..], &locks[..]] {
                let spot = CanonicalSpot::of(board.0, board.1, &ranges, locks);
                // The form of the form is the form, with no renaming.
                let again = CanonicalSpot::of(
                    [spot.board[0], spot.board[1], spot.board[2]],
                    spot.board[3],
                    &spot.ranges,
                    &spot.locks,
                );
                assert_eq!(again.renaming, SuitPermutation::IDENTITY);
                assert_eq!(input(&again), input(&spot));
                for permutation in SuitPermutation::ALL {
                    let renamed = rename(permutation, board, &ranges, locks);
                    assert_eq!(input(&renamed), input(&spot), "{board:?} {permutation:?}");
                    // The renaming of the renamed spot leads to the same
                    // cards as the renaming of the spot.
                    for card in [board.0[0], board.0[1], board.0[2], board.1] {
                        assert!(
                            spot.board
                                .contains(&renamed.renaming.apply(permutation.apply(card)))
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_order_of_the_hands_and_of_the_flop_does_not_count() {
        let ranges = [
            range(&[("Ah Qh", 0.75), ("Ad Qd", 0.25), ("Jc Js", 1.0)]),
            range(&[("Th Td", 1.0), ("9h 9d", 0.5)]),
        ];
        let turned = [
            range(&[("Js Jc", 1.0), ("Qd Ad", 0.25), ("Qh Ah", 0.75)]),
            range(&[("9d 9h", 0.5), ("Td Th", 1.0)]),
        ];
        let turn = card("2c");
        let spot = CanonicalSpot::of(flop("Ks 7s 4c"), turn, &ranges, &[]);
        let other = CanonicalSpot::of(flop("4c Ks 7s"), turn, &turned, &[]);
        assert_eq!(other, spot);
    }

    proptest! {
        #[test]
        fn a_random_spot_and_its_renaming_have_the_same_form(
            board in proptest::sample::subsequence((0u8..52).collect::<Vec<u8>>(), 4),
            turn in 0usize..4,
            hands in proptest::collection::vec((0u8..52, 0u8..52, 1u8..4, 0u8..3), 0..40),
            permutation in 0usize..SuitPermutation::COUNT,
        ) {
            let card = |id: u8| Card::from_id(id).unwrap();
            let mut flop: Vec<Card> = board.iter().map(|id| card(*id)).collect();
            let turn = flop.remove(turn);
            let flop = [flop[0], flop[1], flop[2]];
            // Every hand goes to one of the players, with one of three
            // weights. A hand is listed once.
            let mut ranges = [Weighted::new(), Weighted::new()];
            let mut seen = std::collections::BTreeSet::new();
            for (first, second, weight, player) in hands {
                let listed = [first.max(second), first.min(second)];
                if first == second || player == 2 || !seen.insert((listed, player)) {
                    continue;
                }
                let hand = [card(first), card(second)];
                ranges[usize::from(player)].push((hand, f64::from(weight) / 4.0));
            }
            let permutation = SuitPermutation::ALL[permutation];
            let spot = CanonicalSpot::of(flop, turn, &ranges, &[]);
            let renamed = rename(permutation, (flop, turn), &ranges, &[]);
            prop_assert_eq!(input(&renamed), input(&spot));
            // The form is a renaming of the spot.
            let mut expected = flop.map(|card| spot.renaming.apply(card));
            expected.sort_unstable();
            prop_assert_eq!(&spot.board[..3], &expected[..]);
            prop_assert_eq!(spot.board[3], spot.renaming.apply(turn));
            for (range, canonical) in ranges.iter().zip(&spot.ranges) {
                let mut expected: Weighted = range
                    .iter()
                    .map(|(hand, weight)| (renamed_hand(spot.renaming, *hand), *weight))
                    .collect();
                expected.sort_by_key(|(hand, _)| *hand);
                prop_assert_eq!(canonical, &expected);
            }
        }
    }
}
