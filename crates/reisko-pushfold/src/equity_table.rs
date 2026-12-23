//! Preflop all-in equities and tie probabilities between the 169 hand
//! classes.
//!
//! The values come from the files `data/preflop_equity_169.bin` and
//! `data/preflop_tie_169.bin`, which are embedded at compile time.
//!
//! # File format
//!
//! Each file holds 169 * 169 = 28,561 values and nothing else: no header and
//! no padding. Each value is an `f64` in little-endian byte order, so a file
//! has 228,488 bytes. The values are stored row by row. The value at
//! position `hand * 169 + opponent` belongs to the class with index `hand`
//! against the class with index `opponent`. It is the equity in the first
//! file and the probability of a split pot in the second. The index of a
//! class is `row * 13 + column` in the 13 by 13 matrix, which is its position
//! in `HandClass::all()`.
//!
//! The example `generate_equity_table` of this crate writes both files. Its
//! documentation states the method, the command and the run time.

use std::sync::LazyLock;

use reisko_ranges::HandClass;

/// The number of ordered pairs of hand classes.
const CELLS: usize = HandClass::COUNT * HandClass::COUNT;

/// The bytes of an embedded file. The array type fixes the length at compile
/// time, so a file of any other size does not compile.
type Bytes = [u8; CELLS * size_of::<f64>()];

/// The embedded file of equities.
static EQUITY_BYTES: &Bytes = include_bytes!("../data/preflop_equity_169.bin");

/// The embedded file of tie probabilities.
static TIE_BYTES: &Bytes = include_bytes!("../data/preflop_tie_169.bin");

/// The decoded equities, in the order of the file.
static EQUITIES: LazyLock<Vec<f64>> = LazyLock::new(|| decode(EQUITY_BYTES));

/// The decoded tie probabilities, in the order of the file.
static TIES: LazyLock<Vec<f64>> = LazyLock::new(|| decode(TIE_BYTES));

/// Decodes the values of an embedded file.
fn decode(bytes: &Bytes) -> Vec<f64> {
    let (chunks, _) = bytes.as_chunks::<{ size_of::<f64>() }>();
    chunks
        .iter()
        .map(|&chunk| f64::from_le_bytes(chunk))
        .collect()
}

/// The number of hand pairs without a shared card for each ordered pair of
/// classes, in the order of the equities.
static HAND_PAIRS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let combos: Vec<_> = HandClass::all()
        .into_iter()
        .map(HandClass::combos)
        .collect();
    let mut pairs = Vec::with_capacity(CELLS);
    for hands in &combos {
        for opponents in &combos {
            // A class has at most 12 hands, so the count is at most 144.
            let disjoint = hands
                .iter()
                .flat_map(|hand| opponents.iter().map(move |opponent| (hand, opponent)))
                .map(|(hand, opponent)| u8::from(!hand.iter().any(|card| opponent.contains(card))))
                .sum();
            pairs.push(disjoint);
        }
    }
    pairs
});

/// Returns the position of a pair of classes in the tables.
fn cell(hand: HandClass, opponent: HandClass) -> usize {
    class_index(hand) * HandClass::COUNT + class_index(opponent)
}

/// Returns the index of a class: its position in `HandClass::all()`.
pub(crate) fn class_index(class: HandClass) -> usize {
    usize::from(class.row()) * 13 + usize::from(class.col())
}

/// Returns the preflop all-in equity of a hand class against another hand
/// class, heads-up.
///
/// The equity is the share of the pot that `hand` wins on average when both
/// players are all-in before the flop. A split pot counts as half. The value
/// is the mean over all pairs of a hand of `hand` and a hand of `opponent`
/// that share no card. For each such pair the equity is exact: it is counted
/// over all 1,712,304 boards of the remaining 48 cards. Because pairs that
/// share a card are left out, card removal is accounted for.
///
/// [`hand_pairs`] gives the number of hand pairs behind a value. It is the
/// weight of the value when class matchups are combined.
///
/// The equity of `opponent` against `hand` is one minus this value, up to
/// rounding. The equity of a class against itself is 0.5.
///
/// The values are read from a table that is embedded in the crate. The table
/// was computed once with exact integer counts by the example
/// `generate_equity_table` of this crate. The function does no I/O.
///
/// # Examples
///
/// ```
/// use reisko_pushfold::preflop_equity;
/// use reisko_ranges::HandClass;
///
/// let aces: HandClass = "AA".parse()?;
/// let kings: HandClass = "KK".parse()?;
///
/// let equity = preflop_equity(aces, kings);
/// assert!((equity - 0.8195).abs() < 0.0001);
/// assert!((preflop_equity(kings, aces) - (1.0 - equity)).abs() < 1e-12);
/// # Ok::<(), reisko_ranges::ParseHandClassError>(())
/// ```
#[must_use]
pub fn preflop_equity(hand: HandClass, opponent: HandClass) -> f64 {
    EQUITIES[cell(hand, opponent)]
}

/// Returns the probability that a hand class and another hand class split
/// the pot when both players are all-in before the flop.
///
/// The value is the mean over the same hand pairs and boards as
/// [`preflop_equity`]. It is the same for both orders of the two classes.
///
/// The equity counts a split pot as half. A payoff that is not linear in the
/// chips, such as tournament prize equity, needs the three outcomes
/// separately:
///
/// - `hand` wins with probability `preflop_equity - preflop_tie / 2`.
/// - The pot is split with probability `preflop_tie`.
/// - `hand` loses with probability `1 - preflop_equity - preflop_tie / 2`.
///
/// The values are read from a table that is embedded in the crate, computed
/// together with the equities. The function does no I/O.
///
/// # Examples
///
/// ```
/// use reisko_pushfold::{preflop_equity, preflop_tie};
/// use reisko_ranges::HandClass;
///
/// let hand: HandClass = "AKo".parse()?;
///
/// // A class splits the pot with itself more often than not.
/// let tie = preflop_tie(hand, hand);
/// assert!(tie > 0.5);
///
/// // The rest is won and lost equally often.
/// let win = preflop_equity(hand, hand) - tie / 2.0;
/// assert!((win - (1.0 - tie) / 2.0).abs() < 1e-12);
/// # Ok::<(), reisko_ranges::ParseHandClassError>(())
/// ```
#[must_use]
pub fn preflop_tie(hand: HandClass, opponent: HandClass) -> f64 {
    TIES[cell(hand, opponent)]
}

/// Returns the number of pairs of a hand of `hand` and a hand of `opponent`
/// that share no card.
///
/// The pairs are ordered: the first hand belongs to `hand` and the second to
/// `opponent`. For two different pairs the result is 6 * 6 = 36. For a pair
/// against itself it is 6, because each of the six hands leaves exactly one
/// other hand of the class. The sum over all 169 * 169 pairs of classes is
/// 1,326 * 1,225 = 1,624,350: each of the 1,326 hands meets the 1,225 hands
/// made from the other 50 cards.
///
/// # Examples
///
/// ```
/// use reisko_pushfold::hand_pairs;
/// use reisko_ranges::HandClass;
///
/// let aces: HandClass = "AA".parse()?;
/// let ace_king_suited: HandClass = "AKs".parse()?;
///
/// // Each of the six pairs of aces leaves two suits for ace-king suited.
/// assert_eq!(hand_pairs(aces, ace_king_suited), 12);
/// # Ok::<(), reisko_ranges::ParseHandClassError>(())
/// ```
#[must_use]
pub fn hand_pairs(hand: HandClass, opponent: HandClass) -> u32 {
    u32::from(HAND_PAIRS[cell(hand, opponent)])
}

#[cfg(test)]
mod tests {
    use reisko_ranges::HandKind;

    use super::*;

    fn class(label: &str) -> HandClass {
        label.parse().unwrap()
    }

    fn equity(hand: &str, opponent: &str) -> f64 {
        preflop_equity(class(hand), class(opponent))
    }

    fn tie(hand: &str, opponent: &str) -> f64 {
        preflop_tie(class(hand), class(opponent))
    }

    fn pairs(hand: &str, opponent: &str) -> u32 {
        hand_pairs(class(hand), class(opponent))
    }

    /// FNV-1a over the bytes of a file.
    fn fnv1a(bytes: &[u8]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    #[test]
    fn the_embedded_tables_are_pinned() {
        // Solutions depend on the tables, so they must not change unnoticed.
        assert_eq!(fnv1a(EQUITY_BYTES), 9_439_398_268_691_306_979);
        assert_eq!(fnv1a(TIE_BYTES), 11_791_393_265_990_324_540);
    }

    #[test]
    fn tie_probabilities_are_symmetric_and_leave_room_for_a_win() {
        for hand in HandClass::all() {
            for opponent in HandClass::all() {
                let tie = preflop_tie(hand, opponent);
                assert!((0.0..1.0).contains(&tie), "{hand} {opponent}: {tie}");
                let mirrored = preflop_tie(opponent, hand);
                assert_eq!(tie.to_bits(), mirrored.to_bits(), "{hand} {opponent}");
                // Every class wins at least one board against every class.
                let win = preflop_equity(hand, opponent) - tie / 2.0;
                assert!(win > 0.0, "{hand} {opponent}: {win}");
            }
        }
    }

    #[test]
    fn hands_of_the_same_ranks_split_most_pots() {
        // Two pairs of the same rank or two hands of the same two ranks play
        // the same five cards unless a flush decides.
        for class in HandClass::all() {
            assert!(preflop_tie(class, class) > 0.8, "{class}");
        }
        // Different pairs tie only when the board plays.
        assert!(tie("AA", "KK") < 0.01);
    }

    #[test]
    fn classes_are_indexed_in_the_order_of_all() {
        let classes = HandClass::all();
        assert_eq!(classes.len(), HandClass::COUNT);
        for (position, &class) in classes.iter().enumerate() {
            assert_eq!(class_index(class), position, "{class}");
        }
        assert_eq!(EQUITIES.len(), CELLS);
        assert_eq!(HAND_PAIRS.len(), CELLS);
    }

    #[test]
    fn equities_are_strictly_between_zero_and_one() {
        for hand in HandClass::all() {
            for opponent in HandClass::all() {
                let equity = preflop_equity(hand, opponent);
                assert!(equity > 0.0 && equity < 1.0, "{hand} {opponent}: {equity}");
            }
        }
    }

    #[test]
    fn the_equities_of_both_sides_sum_to_one() {
        for hand in HandClass::all() {
            for opponent in HandClass::all() {
                let sum = preflop_equity(hand, opponent) + preflop_equity(opponent, hand);
                assert!((sum - 1.0).abs() <= 1e-12, "{hand} {opponent}: {sum}");
            }
        }
    }

    #[test]
    fn a_class_has_half_the_equity_against_itself() {
        for class in HandClass::all() {
            let equity = preflop_equity(class, class);
            assert_eq!(equity.to_bits(), 0.5_f64.to_bits(), "{class}");
        }
    }

    #[test]
    fn known_matchups_have_the_expected_size() {
        // A higher pair against a lower pair is a favorite of about 4 to 1.
        assert!(equity("AA", "KK") > 0.8);
        assert!(equity("KK", "AA") < 0.2);
        // A pair against two higher cards is close to even.
        assert!(equity("QQ", "AKs") > 0.5 && equity("QQ", "AKs") < 0.6);
        assert!(equity("22", "AKo") > 0.5 && equity("22", "AKo") < 0.55);
        // A dominated hand has about 3 chances in 10.
        assert!(equity("AKo", "AQo") > 0.7 && equity("AKo", "AQo") < 0.8);
        // Two higher cards against two lower cards are about 5 to 3.
        assert!(equity("KQo", "JTo") > 0.6 && equity("KQo", "JTo") < 0.7);
    }

    #[test]
    fn aces_are_a_favorite_against_every_other_class() {
        let aces = class("AA");
        for opponent in HandClass::all() {
            if opponent != aces {
                assert!(preflop_equity(aces, opponent) > 0.75, "{opponent}");
            }
        }
    }

    #[test]
    fn a_higher_pair_is_a_favorite_against_a_lower_pair() {
        let is_pair = |class: &HandClass| class.kind() == HandKind::Pair;
        for high in HandClass::all().into_iter().filter(is_pair) {
            for low in HandClass::all().into_iter().filter(is_pair) {
                if high.high() > low.high() {
                    assert!(preflop_equity(high, low) > 0.8, "{high} {low}");
                }
            }
        }
    }

    #[test]
    fn a_higher_kicker_dominates_a_lower_kicker() {
        // Two classes of the same kind that share the higher rank.
        for hand in HandClass::all() {
            for opponent in HandClass::all() {
                if hand.kind() != HandKind::Pair
                    && hand.kind() == opponent.kind()
                    && hand.high() == opponent.high()
                    && hand.low() > opponent.low()
                {
                    assert!(preflop_equity(hand, opponent) > 0.5, "{hand} {opponent}");
                }
            }
        }
    }

    #[test]
    fn suited_is_a_small_favorite_against_the_same_ranks_offsuit() {
        for suited in HandClass::all() {
            if suited.kind() == HandKind::Suited {
                let offsuit = HandClass::new(suited.high(), suited.low(), HandKind::Offsuit);
                let equity = preflop_equity(suited, offsuit.unwrap());
                assert!(equity > 0.5 && equity < 0.55, "{suited}: {equity}");
            }
        }
    }

    #[test]
    fn hand_pairs_between_classes_without_a_shared_rank() {
        // No card can be shared, so every hand meets every hand.
        assert_eq!(pairs("AA", "KK"), 6 * 6);
        assert_eq!(pairs("AA", "KQs"), 6 * 4);
        assert_eq!(pairs("AA", "KQo"), 6 * 12);
        assert_eq!(pairs("AKs", "QJs"), 4 * 4);
        assert_eq!(pairs("AKs", "QJo"), 4 * 12);
        assert_eq!(pairs("AKo", "QJo"), 12 * 12);
    }

    #[test]
    fn hand_pairs_between_classes_with_a_shared_rank() {
        // A pair holds two of the four suits of its rank. The other hand
        // takes its card of that rank from the two suits that are left.
        //   suited: 2 suits for the hand.
        //   offsuit: 2 suits for the shared rank, 3 for the other card.
        assert_eq!(pairs("AA", "AKs"), 6 * 2);
        assert_eq!(pairs("AA", "AKo"), 6 * 2 * 3);
        assert_eq!(pairs("KK", "AKo"), 6 * 2 * 3);

        // Two suited hands with one shared rank must use different suits.
        assert_eq!(pairs("AKs", "AQs"), 4 * 3);
        // Against a suited hand, the offsuit hand takes the shared rank from
        // the other 3 suits, and its other card from the 3 suits that differ
        // from that one.
        assert_eq!(pairs("AKs", "AQo"), 4 * 3 * 3);
        // The same count holds between two offsuit hands.
        assert_eq!(pairs("AKo", "AQo"), 12 * 3 * 3);
        assert_eq!(pairs("AKo", "KQo"), 12 * 3 * 3);
    }

    #[test]
    fn hand_pairs_between_classes_with_the_same_ranks() {
        // A pair leaves exactly one other pair of its rank.
        assert_eq!(pairs("AA", "AA"), 6);
        // A suited hand leaves the 3 other suits.
        assert_eq!(pairs("AKs", "AKs"), 4 * 3);
        // Against a suited hand in suit s, the offsuit hand avoids s with
        // both cards: 3 suits for the ace, then 2 for the king.
        assert_eq!(pairs("AKs", "AKo"), 4 * 3 * 2);
        // Against an offsuit hand with the ace in suit u and the king in
        // suit w, the other ace has 3 suits and the other king has 3 suits.
        // Of these 9 choices, 2 give both cards the same suit: the two suits
        // that are neither u nor w. That leaves 7.
        assert_eq!(pairs("AKo", "AKo"), 12 * 7);
    }

    #[test]
    fn hand_pairs_are_symmetric_and_complete() {
        let classes = HandClass::all();
        let mut total = 0;
        for &hand in &classes {
            let mut row = 0;
            for &opponent in &classes {
                assert_eq!(hand_pairs(hand, opponent), hand_pairs(opponent, hand));
                row += hand_pairs(hand, opponent);
            }
            // Each hand of the class meets the C(50, 2) = 1,225 hands made
            // from the other 50 cards.
            let hands = u32::try_from(hand.combo_count()).unwrap();
            assert_eq!(row, hands * 1_225, "{hand}");
            total += row;
        }
        // All C(52, 2) = 1,326 hands: 1,326 * 1,225.
        assert_eq!(total, 1_624_350);
    }
}
