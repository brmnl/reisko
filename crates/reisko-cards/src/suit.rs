use std::fmt;

/// A card suit.
///
/// Suits have no strength in Hold'em. The derived order (clubs, diamonds,
/// hearts, spades) exists only for canonical sorting.
///
/// # Examples
///
/// ```
/// use reisko_cards::Suit;
///
/// assert_eq!(Suit::Hearts.to_char(), 'h');
/// assert_eq!(Suit::from_char('S'), Some(Suit::Spades));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Suit {
    /// Clubs.
    Clubs = 0,
    /// Diamonds.
    Diamonds = 1,
    /// Hearts.
    Hearts = 2,
    /// Spades.
    Spades = 3,
}

impl Suit {
    /// The number of suits.
    pub const COUNT: usize = 4;

    /// All suits in canonical order: clubs, diamonds, hearts, spades.
    pub const ALL: [Suit; Suit::COUNT] = [Suit::Clubs, Suit::Diamonds, Suit::Hearts, Suit::Spades];

    /// Returns the index of the suit: 0 for clubs, 1 for diamonds, 2 for
    /// hearts and 3 for spades.
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// Returns the suit with the given index, or `None` if the index is
    /// greater than 3.
    #[must_use]
    pub const fn from_index(index: u8) -> Option<Suit> {
        if (index as usize) < Suit::COUNT {
            Some(Suit::ALL[index as usize])
        } else {
            None
        }
    }

    /// Returns the character of the suit: `'c'`, `'d'`, `'h'` or `'s'`.
    #[must_use]
    pub const fn to_char(self) -> char {
        match self {
            Suit::Clubs => 'c',
            Suit::Diamonds => 'd',
            Suit::Hearts => 'h',
            Suit::Spades => 's',
        }
    }

    /// Parses a suit character in either case.
    ///
    /// Returns `None` if the character is not a suit.
    #[must_use]
    pub fn from_char(c: char) -> Option<Suit> {
        let lower = c.to_ascii_lowercase();
        Suit::ALL.into_iter().find(|suit| suit.to_char() == lower)
    }
}

impl fmt::Display for Suit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Write::write_char(f, self.to_char())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_follow_canonical_order() {
        for (index, suit) in Suit::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(suit.index()), index);
            assert_eq!(Suit::from_index(suit.index()), Some(suit));
        }
        assert_eq!(Suit::from_index(4), None);
        assert_eq!(Suit::from_index(u8::MAX), None);
    }

    #[test]
    fn characters_round_trip() {
        let chars: String = Suit::ALL.iter().map(ToString::to_string).collect();
        assert_eq!(chars, "cdhs");
        for suit in Suit::ALL {
            assert_eq!(Suit::from_char(suit.to_char()), Some(suit));
            assert_eq!(
                Suit::from_char(suit.to_char().to_ascii_uppercase()),
                Some(suit)
            );
        }
    }

    #[test]
    fn rejects_other_characters() {
        for c in ['x', 'A', '2', ' ', '\u{2660}'] {
            assert_eq!(Suit::from_char(c), None, "{c:?}");
        }
    }
}
