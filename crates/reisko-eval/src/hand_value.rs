use std::fmt;

use reisko_cards::Rank;

use crate::Category;

/// The strength of the best five-card hand among 5, 6 or 7 cards.
///
/// Values order by strength: a higher value is a stronger hand, and equal
/// values tie. Suits do not matter, so two flushes with the same ranks are
/// equal.
///
/// A value is built by [`evaluate`](crate::evaluate).
///
/// # Layout
///
/// The value is one `u32`, returned by [`HandValue::score`]:
///
/// ```text
/// category << 20 | r1 << 16 | r2 << 12 | r3 << 8 | r4 << 4 | r5
/// ```
///
/// `r1` to `r5` are the rank indices (0 for a two up to 12 for an ace) that
/// break ties inside the category, most significant first. Unused positions
/// are zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HandValue(u32);

/// The bit position of the category in the score.
const CATEGORY_SHIFT: u32 = 20;

/// The bit positions of the five tie-breaking ranks, most significant first.
const RANK_SHIFTS: [u32; 5] = [16, 12, 8, 4, 0];

impl HandValue {
    /// Packs a category and its tie-breaking rank indices, most significant
    /// first. Ranks beyond the fifth are ignored.
    pub(crate) fn new(category: Category, ranks: &[u8]) -> HandValue {
        let mut score = u32::from(category.index()) << CATEGORY_SHIFT;
        for (&rank, shift) in ranks.iter().zip(RANK_SHIFTS) {
            score |= (u32::from(rank) & 0xF) << shift;
        }
        HandValue(score)
    }

    /// Returns the packed value. See the type documentation for the layout.
    #[must_use]
    pub const fn score(self) -> u32 {
        self.0
    }

    /// Returns the category of the hand.
    #[must_use]
    pub fn category(self) -> Category {
        let index = usize::try_from(self.0 >> CATEGORY_SHIFT).unwrap_or(usize::MAX);
        Category::ALL
            .get(index)
            .copied()
            .unwrap_or(Category::StraightFlush)
    }

    /// Returns the ranks that break ties inside the category, most
    /// significant first.
    ///
    /// The number of ranks is [`Category::rank_count`]. For a full house, for
    /// example, these are the rank of the three cards and the rank of the
    /// pair. For a straight it is the highest card, which is a five for the
    /// straight from ace to five.
    #[must_use]
    pub fn ranks(self) -> Vec<Rank> {
        RANK_SHIFTS
            .into_iter()
            .take(self.category().rank_count())
            .filter_map(|shift| {
                let index = u8::try_from((self.0 >> shift) & 0xF).ok()?;
                Rank::from_index(index)
            })
            .collect()
    }
}

fn singular(rank: Rank) -> &'static str {
    match rank {
        Rank::Two => "Two",
        Rank::Three => "Three",
        Rank::Four => "Four",
        Rank::Five => "Five",
        Rank::Six => "Six",
        Rank::Seven => "Seven",
        Rank::Eight => "Eight",
        Rank::Nine => "Nine",
        Rank::Ten => "Ten",
        Rank::Jack => "Jack",
        Rank::Queen => "Queen",
        Rank::King => "King",
        Rank::Ace => "Ace",
    }
}

fn plural(rank: Rank) -> &'static str {
    match rank {
        Rank::Two => "Twos",
        Rank::Three => "Threes",
        Rank::Four => "Fours",
        Rank::Five => "Fives",
        Rank::Six => "Sixes",
        Rank::Seven => "Sevens",
        Rank::Eight => "Eights",
        Rank::Nine => "Nines",
        Rank::Ten => "Tens",
        Rank::Jack => "Jacks",
        Rank::Queen => "Queens",
        Rank::King => "Kings",
        Rank::Ace => "Aces",
    }
}

/// Formats the hand in English, for example `Full house, Kings full of Fours`
/// or `Straight, Nine high`.
impl fmt::Display for HandValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ranks = self.ranks();
        let high = ranks.first().copied().unwrap_or(Rank::Two);
        let low = ranks.get(1).copied().unwrap_or(Rank::Two);
        match self.category() {
            Category::StraightFlush if high == Rank::Ace => f.write_str("Royal flush"),
            Category::StraightFlush => write!(f, "Straight flush, {} high", singular(high)),
            Category::FourOfAKind => write!(f, "Four of a kind, {}", plural(high)),
            Category::FullHouse => {
                write!(f, "Full house, {} full of {}", plural(high), plural(low))
            }
            Category::Flush => write!(f, "Flush, {} high", singular(high)),
            Category::Straight => write!(f, "Straight, {} high", singular(high)),
            Category::ThreeOfAKind => write!(f, "Three of a kind, {}", plural(high)),
            Category::TwoPair => write!(f, "Two pair, {} and {}", plural(high), plural(low)),
            Category::Pair => write!(f, "Pair of {}", plural(high)),
            Category::HighCard => write!(f, "High card, {}", singular(high)),
        }
    }
}

#[cfg(test)]
mod tests {
    use reisko_cards::Card;

    use super::*;
    use crate::evaluate;

    fn eval(codes: &str) -> HandValue {
        evaluate(&Card::parse_list(codes).unwrap()).unwrap()
    }

    #[test]
    fn descriptions() {
        let cases = [
            ("AsKsQsJsTs", "Royal flush"),
            ("Ah2h3h4h5h", "Straight flush, Five high"),
            ("9s8s7s6s5s", "Straight flush, Nine high"),
            ("9h9d9s9c2d", "Four of a kind, Nines"),
            ("KhKdKs4c4d", "Full house, Kings full of Fours"),
            ("Ah9h7h4h2h", "Flush, Ace high"),
            ("9c8d7h6s5c", "Straight, Nine high"),
            ("7c7d7hKs2c", "Three of a kind, Sevens"),
            ("JcJdTcTd4s", "Two pair, Jacks and Tens"),
            ("6c6d9s5h3c", "Pair of Sixes"),
            ("AcJd8s5h3c", "High card, Ace"),
        ];
        for (cards, description) in cases {
            assert_eq!(eval(cards).to_string(), description, "{cards}");
        }
    }

    #[test]
    fn layout_packs_category_and_ranks() {
        let value = eval("KhKdKs4c4d");
        assert_eq!(value.score(), (6 << 20) | (11 << 16) | (2 << 12));
        assert_eq!(value.category(), Category::FullHouse);
        assert_eq!(value.ranks(), [Rank::King, Rank::Four]);

        let high_card = eval("AcJd8s5h3c");
        assert_eq!(
            high_card.score(),
            (12 << 16) | (9 << 12) | (6 << 8) | (3 << 4) | 1
        );
        assert_eq!(
            high_card.ranks(),
            [Rank::Ace, Rank::Jack, Rank::Eight, Rank::Five, Rank::Three]
        );
    }

    #[test]
    fn rank_count_matches_the_category() {
        for cards in [
            "AsKsQsJsTs",
            "9h9d9s9c2d",
            "KhKdKs4c4d",
            "Ah9h7h4h2h",
            "9c8d7h6s5c",
            "7c7d7hKs2c",
            "JcJdTcTd4s",
            "6c6d9s5h3c",
            "AcJd8s5h3c",
        ] {
            let value = eval(cards);
            assert_eq!(
                value.ranks().len(),
                value.category().rank_count(),
                "{cards}"
            );
        }
    }
}
