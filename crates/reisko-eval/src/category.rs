use std::fmt;

/// The category of a five-card hand, from high card (weakest) to straight
/// flush (strongest).
///
/// Categories order by strength, so `Category::Pair < Category::Flush`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Category {
    /// Five unrelated cards.
    HighCard = 0,
    /// Two cards of one rank.
    Pair = 1,
    /// Two cards of one rank and two cards of another.
    TwoPair = 2,
    /// Three cards of one rank.
    ThreeOfAKind = 3,
    /// Five ranks in sequence. The ace can be high or low.
    Straight = 4,
    /// Five cards of one suit.
    Flush = 5,
    /// Three cards of one rank and two cards of another.
    FullHouse = 6,
    /// Four cards of one rank.
    FourOfAKind = 7,
    /// Five ranks in sequence in one suit. This includes the royal flush.
    StraightFlush = 8,
}

impl Category {
    /// The number of categories.
    pub const COUNT: usize = 9;

    /// All categories from weakest to strongest.
    pub const ALL: [Category; Category::COUNT] = [
        Category::HighCard,
        Category::Pair,
        Category::TwoPair,
        Category::ThreeOfAKind,
        Category::Straight,
        Category::Flush,
        Category::FullHouse,
        Category::FourOfAKind,
        Category::StraightFlush,
    ];

    /// Returns the index of the category: 0 for a high card up to 8 for a
    /// straight flush.
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// Returns the number of ranks that break ties inside this category.
    ///
    /// A pair, for example, is decided by the rank of the pair and three
    /// kickers, so its count is 4. A straight is decided by its highest card
    /// alone.
    #[must_use]
    pub const fn rank_count(self) -> usize {
        match self {
            Category::HighCard | Category::Flush => 5,
            Category::Pair => 4,
            Category::TwoPair | Category::ThreeOfAKind => 3,
            Category::FullHouse | Category::FourOfAKind => 2,
            Category::Straight | Category::StraightFlush => 1,
        }
    }

    /// Returns the English name of the category, for example `"Full house"`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Category::HighCard => "High card",
            Category::Pair => "Pair",
            Category::TwoPair => "Two pair",
            Category::ThreeOfAKind => "Three of a kind",
            Category::Straight => "Straight",
            Category::Flush => "Flush",
            Category::FullHouse => "Full house",
            Category::FourOfAKind => "Four of a kind",
            Category::StraightFlush => "Straight flush",
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_order_by_strength() {
        assert!(Category::ALL.is_sorted());
        for (index, category) in Category::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(category.index()), index);
        }
        assert!(Category::Straight < Category::Flush);
        assert!(Category::Flush < Category::FullHouse);
    }

    #[test]
    fn names_and_rank_counts() {
        assert_eq!(Category::FullHouse.to_string(), "Full house");
        assert_eq!(Category::HighCard.name(), "High card");
        let counts: Vec<usize> = Category::ALL
            .into_iter()
            .map(Category::rank_count)
            .collect();
        assert_eq!(counts, [5, 4, 3, 3, 1, 5, 2, 2, 1]);
    }
}
