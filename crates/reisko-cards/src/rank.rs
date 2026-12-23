use std::fmt;

/// A card rank, from two (lowest) to ace (highest).
///
/// Ranks order by strength, so `Rank::Two < Rank::Ace`.
///
/// # Examples
///
/// ```
/// use reisko_cards::Rank;
///
/// assert!(Rank::King < Rank::Ace);
/// assert_eq!(Rank::Ten.to_char(), 'T');
/// assert_eq!(Rank::from_char('q'), Some(Rank::Queen));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Rank {
    /// Two, also called a deuce.
    Two = 0,
    /// Three.
    Three = 1,
    /// Four.
    Four = 2,
    /// Five.
    Five = 3,
    /// Six.
    Six = 4,
    /// Seven.
    Seven = 5,
    /// Eight.
    Eight = 6,
    /// Nine.
    Nine = 7,
    /// Ten.
    Ten = 8,
    /// Jack.
    Jack = 9,
    /// Queen.
    Queen = 10,
    /// King.
    King = 11,
    /// Ace.
    Ace = 12,
}

impl Rank {
    /// The number of ranks.
    pub const COUNT: usize = 13;

    /// All ranks from two to ace.
    pub const ALL: [Rank; Rank::COUNT] = [
        Rank::Two,
        Rank::Three,
        Rank::Four,
        Rank::Five,
        Rank::Six,
        Rank::Seven,
        Rank::Eight,
        Rank::Nine,
        Rank::Ten,
        Rank::Jack,
        Rank::Queen,
        Rank::King,
        Rank::Ace,
    ];

    /// Returns the index of the rank: 0 for a two up to 12 for an ace.
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// Returns the rank with the given index, or `None` if the index is
    /// greater than 12.
    #[must_use]
    pub const fn from_index(index: u8) -> Option<Rank> {
        if (index as usize) < Rank::COUNT {
            Some(Rank::ALL[index as usize])
        } else {
            None
        }
    }

    /// Returns the character of the rank: `'2'` to `'9'`, `'T'`, `'J'`,
    /// `'Q'`, `'K'` or `'A'`.
    #[must_use]
    pub const fn to_char(self) -> char {
        match self {
            Rank::Two => '2',
            Rank::Three => '3',
            Rank::Four => '4',
            Rank::Five => '5',
            Rank::Six => '6',
            Rank::Seven => '7',
            Rank::Eight => '8',
            Rank::Nine => '9',
            Rank::Ten => 'T',
            Rank::Jack => 'J',
            Rank::Queen => 'Q',
            Rank::King => 'K',
            Rank::Ace => 'A',
        }
    }

    /// Parses a rank character. Letters are accepted in either case.
    ///
    /// Returns `None` if the character is not a rank.
    #[must_use]
    pub fn from_char(c: char) -> Option<Rank> {
        let upper = c.to_ascii_uppercase();
        Rank::ALL.into_iter().find(|rank| rank.to_char() == upper)
    }
}

impl fmt::Display for Rank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Write::write_char(f, self.to_char())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_follow_strength() {
        for (index, rank) in Rank::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(rank.index()), index);
            assert_eq!(Rank::from_index(rank.index()), Some(rank));
        }
        assert_eq!(Rank::from_index(13), None);
        assert_eq!(Rank::from_index(u8::MAX), None);
        assert!(Rank::Two < Rank::Three);
        assert!(Rank::King < Rank::Ace);
    }

    #[test]
    fn characters_round_trip() {
        let chars: String = Rank::ALL.iter().map(ToString::to_string).collect();
        assert_eq!(chars, "23456789TJQKA");
        for rank in Rank::ALL {
            assert_eq!(Rank::from_char(rank.to_char()), Some(rank));
            assert_eq!(
                Rank::from_char(rank.to_char().to_ascii_lowercase()),
                Some(rank)
            );
        }
    }

    #[test]
    fn rejects_other_characters() {
        for c in ['1', '0', 'x', ' ', 's', '\u{0}'] {
            assert_eq!(Rank::from_char(c), None, "{c:?}");
        }
    }
}
