use reisko_cards::{Card, Rank};

/// How many suits a flop has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SuitPattern {
    /// Three suits.
    Rainbow,
    /// Two suits.
    TwoTone,
    /// One suit.
    Monotone,
}

/// The type of a flop: what a study groups flops by.
///
/// # Examples
///
/// ```
/// use reisko_cards::Rank;
/// use reisko_study::{FlopType, SuitPattern};
///
/// let flop = ["9s".parse()?, "8s".parse()?, "6d".parse()?];
/// let flop_type = FlopType::of(flop);
/// assert_eq!(flop_type.suits(), SuitPattern::TwoTone);
/// assert!(flop_type.is_connected() && !flop_type.is_paired());
/// assert_eq!(flop_type.high_card(), Rank::Nine);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlopType {
    paired: bool,
    suits: SuitPattern,
    connected: bool,
    high_card: Rank,
}

impl FlopType {
    /// Returns the type of a flop.
    #[must_use]
    pub fn of(flop: [Card; 3]) -> FlopType {
        let [first, second, third] = flop.map(Card::rank);
        let paired = first == second || first == third || second == third;
        let suit = flop.map(Card::suit);
        let suits = if suit[0] == suit[1] && suit[1] == suit[2] {
            SuitPattern::Monotone
        } else if suit[0] == suit[1] || suit[0] == suit[2] || suit[1] == suit[2] {
            SuitPattern::TwoTone
        } else {
            SuitPattern::Rainbow
        };
        // Three different ranks are connected if one straight holds them
        // all. The ace can be the high or the low card.
        let spans = |ace_low: bool| {
            let place = |rank: Rank| {
                if ace_low && rank == Rank::Ace {
                    0
                } else {
                    rank.index() + 1
                }
            };
            let places = [place(first), place(second), place(third)];
            let low = places.iter().copied().min().unwrap_or(0);
            let high = places.iter().copied().max().unwrap_or(0);
            high - low <= 4
        };
        FlopType {
            paired,
            suits,
            connected: !paired && (spans(false) || spans(true)),
            high_card: first.max(second).max(third),
        }
    }

    /// Returns `true` if two or three cards of the flop have the same
    /// rank.
    #[must_use]
    pub const fn is_paired(&self) -> bool {
        self.paired
    }

    /// Returns how many suits the flop has.
    #[must_use]
    pub const fn suits(&self) -> SuitPattern {
        self.suits
    }

    /// Returns `true` if all cards of the flop have one suit.
    #[must_use]
    pub const fn is_monotone(&self) -> bool {
        matches!(self.suits, SuitPattern::Monotone)
    }

    /// Returns `true` if the flop has three different ranks that one
    /// straight holds, such as 9-8-6 or A-3-2. A hand can then have a
    /// straight on the flop.
    #[must_use]
    pub const fn is_connected(&self) -> bool {
        self.connected
    }

    /// Returns the highest rank of the flop.
    #[must_use]
    pub const fn high_card(&self) -> Rank {
        self.high_card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(names: [&str; 3]) -> FlopType {
        FlopType::of(names.map(|name| name.parse().unwrap()))
    }

    #[test]
    fn suits_are_counted() {
        assert_eq!(of(["Ks", "7d", "4c"]).suits(), SuitPattern::Rainbow);
        assert_eq!(of(["Ks", "7s", "4c"]).suits(), SuitPattern::TwoTone);
        assert_eq!(of(["Ks", "7d", "4s"]).suits(), SuitPattern::TwoTone);
        assert_eq!(of(["Kd", "7s", "4s"]).suits(), SuitPattern::TwoTone);
        assert_eq!(of(["Ks", "7s", "4s"]).suits(), SuitPattern::Monotone);
        assert!(of(["Ks", "7s", "4s"]).is_monotone() && !of(["Ks", "7s", "4c"]).is_monotone());
    }

    #[test]
    fn pairs_and_the_high_card_are_found() {
        assert!(!of(["Ks", "7d", "4c"]).is_paired());
        assert!(of(["8h", "8d", "3c"]).is_paired());
        assert!(of(["8h", "3d", "8c"]).is_paired());
        assert!(of(["3h", "8d", "8c"]).is_paired());
        assert!(of(["8h", "8d", "8c"]).is_paired());
        assert_eq!(of(["4s", "Kd", "7c"]).high_card(), Rank::King);
        assert_eq!(of(["2s", "2d", "Ac"]).high_card(), Rank::Ace);
    }

    #[test]
    fn a_connected_flop_fits_into_one_straight() {
        assert!(of(["9s", "8d", "7c"]).is_connected());
        assert!(of(["9s", "8d", "6c"]).is_connected());
        // Nine to five is the widest: 9-8-7-6-5.
        assert!(of(["9s", "7d", "5c"]).is_connected());
        assert!(!of(["9s", "7d", "4c"]).is_connected());
        assert!(!of(["Ks", "7d", "4c"]).is_connected());
        // The ace is high in A-K-T and low in A-5-2.
        assert!(of(["As", "Kd", "Tc"]).is_connected());
        assert!(of(["As", "5d", "2c"]).is_connected());
        assert!(!of(["As", "9d", "6c"]).is_connected());
        assert!(!of(["As", "Kd", "2c"]).is_connected());
        // A pair leaves two ranks, which no hand can turn into a straight
        // on the flop.
        assert!(!of(["9s", "9d", "8c"]).is_connected());
    }
}
