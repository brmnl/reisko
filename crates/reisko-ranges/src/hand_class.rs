use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use reisko_cards::{Card, Rank, Suit};

use crate::Combo;

/// The longest piece of rejected input that a [`ParseHandClassError`] keeps.
const MAX_ERROR_INPUT_CHARS: usize = 16;

/// The kind of a starting hand: a pair, suited or offsuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandKind {
    /// Two cards of the same rank.
    Pair,
    /// Two cards of different ranks and the same suit.
    Suited,
    /// Two cards of different ranks and different suits.
    Offsuit,
}

/// One of the 169 strategically distinct starting hands, such as `AA`, `AKs`
/// or `AKo`.
///
/// The classes form the conventional 13 by 13 matrix. Rows and columns run
/// from ace down to two. Pairs are on the diagonal, suited hands above it and
/// offsuit hands below it.
///
/// # Examples
///
/// ```
/// use reisko_ranges::{HandClass, HandKind};
///
/// let class: HandClass = "AKs".parse()?;
/// assert_eq!(class.kind(), HandKind::Suited);
/// assert_eq!(class.combo_count(), 4);
/// assert_eq!((class.row(), class.col()), (0, 1));
/// assert_eq!(HandClass::at(1, 0).map(|class| class.to_string()), Some("AKo".to_string()));
/// # Ok::<(), reisko_ranges::ParseHandClassError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HandClass {
    high: Rank,
    low: Rank,
    kind: HandKind,
}

/// The error returned when a hand class label such as `AKs` is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid hand class: {input:?}")]
pub struct ParseHandClassError {
    input: String,
}

impl ParseHandClassError {
    fn new(input: &str) -> ParseHandClassError {
        ParseHandClassError {
            input: input.chars().take(MAX_ERROR_INPUT_CHARS).collect(),
        }
    }

    /// Returns the rejected input, truncated to 16 characters.
    #[must_use]
    pub fn input(&self) -> &str {
        &self.input
    }
}

impl HandClass {
    /// The number of hand classes.
    pub const COUNT: usize = 169;

    /// Builds a hand class from its higher rank, its lower rank and its kind.
    ///
    /// Returns `None` if `low` is higher than `high`, if a pair has two
    /// different ranks, or if a suited or offsuit hand has two equal ranks.
    #[must_use]
    pub fn new(high: Rank, low: Rank, kind: HandKind) -> Option<HandClass> {
        let valid = low <= high && ((kind == HandKind::Pair) == (high == low));
        valid.then_some(HandClass { high, low, kind })
    }

    /// Returns all 169 classes in matrix order, row by row, from `AA` to
    /// `22`.
    #[must_use]
    pub fn all() -> Vec<HandClass> {
        (0..13u8)
            .flat_map(|row| (0..13u8).filter_map(move |col| HandClass::at(row, col)))
            .collect()
    }

    /// Returns the class at a cell of the matrix. Rows and columns count from
    /// 0, the ace, to 12, the two.
    ///
    /// Returns `None` if the row or the column is greater than 12.
    #[must_use]
    pub fn at(row: u8, col: u8) -> Option<HandClass> {
        let row_rank = Rank::from_index(12u8.checked_sub(row)?)?;
        let col_rank = Rank::from_index(12u8.checked_sub(col)?)?;
        Some(match row.cmp(&col) {
            Ordering::Equal => HandClass {
                high: row_rank,
                low: row_rank,
                kind: HandKind::Pair,
            },
            Ordering::Less => HandClass {
                high: row_rank,
                low: col_rank,
                kind: HandKind::Suited,
            },
            Ordering::Greater => HandClass {
                high: col_rank,
                low: row_rank,
                kind: HandKind::Offsuit,
            },
        })
    }

    /// Returns the class that a two-card hand belongs to.
    #[must_use]
    pub fn of(hand: Combo) -> HandClass {
        let [a, b] = hand;
        let (high, low) = if a.rank() >= b.rank() { (a, b) } else { (b, a) };
        let kind = if high.rank() == low.rank() {
            HandKind::Pair
        } else if high.suit() == low.suit() {
            HandKind::Suited
        } else {
            HandKind::Offsuit
        };
        HandClass {
            high: high.rank(),
            low: low.rank(),
            kind,
        }
    }

    /// Returns the higher rank. For a pair it equals the lower rank.
    #[must_use]
    pub const fn high(self) -> Rank {
        self.high
    }

    /// Returns the lower rank. For a pair it equals the higher rank.
    #[must_use]
    pub const fn low(self) -> Rank {
        self.low
    }

    /// Returns the kind of the class.
    #[must_use]
    pub const fn kind(self) -> HandKind {
        self.kind
    }

    /// Returns the matrix row of the class, from 0 to 12.
    #[must_use]
    pub fn row(self) -> u8 {
        let rank = if self.kind == HandKind::Offsuit {
            self.low
        } else {
            self.high
        };
        12 - rank.index()
    }

    /// Returns the matrix column of the class, from 0 to 12.
    #[must_use]
    pub fn col(self) -> u8 {
        let rank = if self.kind == HandKind::Offsuit {
            self.high
        } else {
            self.low
        };
        12 - rank.index()
    }

    /// Returns the number of two-card hands in the class: 6 for a pair, 4 for
    /// a suited hand and 12 for an offsuit hand.
    #[must_use]
    pub const fn combo_count(self) -> usize {
        match self.kind {
            HandKind::Pair => 6,
            HandKind::Suited => 4,
            HandKind::Offsuit => 12,
        }
    }

    /// Returns every two-card hand of the class. Each hand has its card with
    /// the higher identifier first.
    #[must_use]
    pub fn combos(self) -> Vec<Combo> {
        let mut combos = Vec::with_capacity(self.combo_count());
        for high_suit in Suit::ALL {
            for low_suit in Suit::ALL {
                let keep = match self.kind {
                    HandKind::Pair => high_suit < low_suit,
                    HandKind::Suited => high_suit == low_suit,
                    HandKind::Offsuit => high_suit != low_suit,
                };
                if keep {
                    let a = Card::new(self.high, high_suit);
                    let b = Card::new(self.low, low_suit);
                    combos.push(if a > b { [a, b] } else { [b, a] });
                }
            }
        }
        combos
    }
}

impl FromStr for HandClass {
    type Err = ParseHandClassError;

    /// Parses a label such as `AA`, `AKs` or `T9o`. Letters are accepted in
    /// either case and the two ranks in either order.
    fn from_str(label: &str) -> Result<HandClass, ParseHandClassError> {
        let error = || ParseHandClassError::new(label);
        let mut chars = label.chars();
        let first = chars.next().and_then(Rank::from_char).ok_or_else(error)?;
        let second = chars.next().and_then(Rank::from_char).ok_or_else(error)?;
        let kind = match (chars.next(), chars.next()) {
            (None, _) if first == second => HandKind::Pair,
            (Some('s' | 'S'), None) => HandKind::Suited,
            (Some('o' | 'O'), None) => HandKind::Offsuit,
            _ => return Err(error()),
        };
        HandClass::new(first.max(second), first.min(second), kind).ok_or_else(error)
    }
}

/// Formats the class as its label, for example `AKs`.
impl fmt::Display for HandClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let suffix = match self.kind {
            HandKind::Pair => "",
            HandKind::Suited => "s",
            HandKind::Offsuit => "o",
        };
        write!(f, "{}{}{}", self.high, self.low, suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(label: &str) -> HandClass {
        label.parse().unwrap()
    }

    fn hand(codes: &str) -> Combo {
        Card::parse_list(codes).unwrap().try_into().unwrap()
    }

    #[test]
    fn classes_cover_all_combos_exactly_once() {
        let all = HandClass::all();
        assert_eq!(all.len(), HandClass::COUNT);
        let mut combos: Vec<Combo> = all.iter().flat_map(|class| class.combos()).collect();
        assert_eq!(combos.len(), 1326);
        combos.sort();
        combos.dedup();
        assert_eq!(combos.len(), 1326);
        for class in all {
            let combos = class.combos();
            assert_eq!(combos.len(), class.combo_count(), "{class}");
            assert!(combos.iter().all(|&combo| HandClass::of(combo) == class));
            assert!(combos.iter().all(|combo| combo[0] > combo[1]));
        }
    }

    #[test]
    fn matrix_layout() {
        let label = |row, col| HandClass::at(row, col).unwrap().to_string();
        assert_eq!(label(0, 0), "AA");
        assert_eq!(label(0, 1), "AKs");
        assert_eq!(label(1, 0), "AKo");
        assert_eq!(label(12, 12), "22");
        assert_eq!(label(12, 11), "32o");
        assert_eq!(label(11, 12), "32s");
        for class in HandClass::all() {
            assert_eq!(
                HandClass::at(class.row(), class.col()),
                Some(class),
                "{class}"
            );
        }
        assert_eq!(HandClass::at(13, 0), None);
        assert_eq!(HandClass::at(0, 13), None);
        assert_eq!(HandClass::at(u8::MAX, u8::MAX), None);
    }

    #[test]
    fn new_validates_ranks_and_kind() {
        assert_eq!(
            HandClass::new(Rank::Ace, Rank::King, HandKind::Suited),
            Some(class("AKs"))
        );
        assert_eq!(
            HandClass::new(Rank::Ace, Rank::Ace, HandKind::Pair),
            Some(class("AA"))
        );
        assert_eq!(
            HandClass::new(Rank::King, Rank::Ace, HandKind::Suited),
            None
        );
        assert_eq!(HandClass::new(Rank::Ace, Rank::King, HandKind::Pair), None);
        assert_eq!(HandClass::new(Rank::Ace, Rank::Ace, HandKind::Suited), None);
        assert_eq!(
            HandClass::new(Rank::Ace, Rank::Ace, HandKind::Offsuit),
            None
        );
    }

    #[test]
    fn classifies_concrete_hands() {
        let of = |codes: &str| HandClass::of(hand(codes)).to_string();
        assert_eq!(of("KhAh"), "AKs");
        assert_eq!(of("AhKh"), "AKs");
        assert_eq!(of("9cTd"), "T9o");
        assert_eq!(of("5c5d"), "55");
        assert_eq!(class("AKo").combos().len(), 12);
    }

    #[test]
    fn labels_round_trip() {
        for class in HandClass::all() {
            let label = class.to_string();
            assert_eq!(label.parse(), Ok(class));
            assert_eq!(label.to_ascii_lowercase().parse(), Ok(class));
            assert_eq!(label.to_ascii_uppercase().parse(), Ok(class));
        }
        assert_eq!(class("KAs"), class("AKs"));
    }

    #[test]
    fn rejects_invalid_labels() {
        for label in [
            "", "A", "AK", "AAs", "AAo", "AKx", "AKso", "A1s", "AsKs", " AKs",
        ] {
            let error = label.parse::<HandClass>().unwrap_err();
            assert_eq!(error.input(), label);
        }
        let long = "A".repeat(100);
        let error = long.parse::<HandClass>().unwrap_err();
        assert_eq!(error.input().len(), MAX_ERROR_INPUT_CHARS);
        assert_eq!(
            "AKx".parse::<HandClass>().unwrap_err().to_string(),
            "invalid hand class: \"AKx\""
        );
    }
}
