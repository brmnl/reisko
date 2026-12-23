//! Preflop all-in equities between the 169 hand classes.
//!
//! The values come from the file `data/preflop_equity_169.bin`, which is
//! embedded at compile time.
//!
//! # File format
//!
//! The file holds 169 * 169 = 28,561 values and nothing else: no header and
//! no padding. Each value is an `f64` in little-endian byte order, so the
//! file has 228,488 bytes. The values are stored row by row. The value at
//! position `hand * 169 + opponent` is the equity of the class with index
//! `hand` against the class with index `opponent`. The index of a class is
//! `row * 13 + column` in the 13 by 13 matrix, which is its position in
//! `HandClass::all()`.
//!
//! The example `generate_equity_table` of this crate writes the file. Its
//! documentation states the method, the command and the run time.

use std::sync::LazyLock;

use reisko_ranges::HandClass;

/// The number of ordered pairs of hand classes.
const CELLS: usize = HandClass::COUNT * HandClass::COUNT;

/// The embedded file. The array type fixes its length at compile time, so a
/// file of any other size does not compile.
static BYTES: &[u8; CELLS * size_of::<f64>()] = include_bytes!("../data/preflop_equity_169.bin");

/// The decoded equities, in the order of the file.
static EQUITIES: LazyLock<Vec<f64>> = LazyLock::new(|| {
    let (chunks, _) = BYTES.as_chunks::<{ size_of::<f64>() }>();
    chunks
        .iter()
        .map(|&chunk| f64::from_le_bytes(chunk))
        .collect()
});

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
    index(hand) * HandClass::COUNT + index(opponent)
}

/// Returns the index of a class: its position in `HandClass::all()`.
fn index(class: HandClass) -> usize {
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

    fn pairs(hand: &str, opponent: &str) -> u32 {
        hand_pairs(class(hand), class(opponent))
    }

    #[test]
    fn the_embedded_table_is_pinned() {
        // FNV-1a over the bytes of the file. Solutions depend on the table,
        // so it must not change unnoticed.
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for &byte in BYTES {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        assert_eq!(hash, 9_439_398_268_691_306_979);
    }

    #[test]
    fn classes_are_indexed_in_the_order_of_all() {
        let classes = HandClass::all();
        assert_eq!(classes.len(), HandClass::COUNT);
        for (position, &class) in classes.iter().enumerate() {
            assert_eq!(index(class), position, "{class}");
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
