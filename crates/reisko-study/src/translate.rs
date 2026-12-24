//! Translation of a bet that is not in the tree to a size of the tree.

use reisko_tree::{Action, Position};

/// How a bet maps to the sizes of a tree: the two sizes around it and the
/// probability of the smaller one.
///
/// # Examples
///
/// ```
/// use reisko_study::pseudo_harmonic;
///
/// // A bet of 50 into a pot of 100, in a tree with bets of 33 and 100.
/// let mapping = pseudo_harmonic(100, &[33, 100], 50).ok_or("the tree has sizes")?;
/// assert_eq!((mapping.smaller(), mapping.larger()), (0, 1));
/// assert!((mapping.smaller_probability() - 0.6617).abs() < 0.0001);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mapping {
    smaller: usize,
    larger: usize,
    smaller_probability: f64,
}

impl Mapping {
    /// Returns the index of the size at or below the bet. For a bet below
    /// the smallest size it is the smallest size.
    #[must_use]
    pub const fn smaller(&self) -> usize {
        self.smaller
    }

    /// Returns the index of the size at or above the bet. For a bet above
    /// the largest size it is the largest size.
    #[must_use]
    pub const fn larger(&self) -> usize {
        self.larger
    }

    /// Returns the probability with which the mapping plays the smaller
    /// size. It is 1 if the two sizes are the same.
    #[must_use]
    pub const fn smaller_probability(&self) -> f64 {
        self.smaller_probability
    }

    /// Returns the index of the size with the larger probability, and the
    /// smaller size if both are equally likely.
    #[must_use]
    pub fn favored(&self) -> usize {
        // Rounding may leave the probability a hair below one half at a
        // bet where the two sizes are equally likely.
        if self.smaller_probability >= 0.5 - 1e-12 {
            self.smaller
        } else {
            self.larger
        }
    }
}

/// Maps a bet to the sizes of a tree with the pseudo-harmonic mapping of
/// Ganzfried and Sandholm. Returns `None` if the tree has no size.
///
/// `sizes` holds the bets of the tree in chips, in rising order, and `pot`
/// the pot before the bet. A size of the tree maps to itself. A bet below
/// the smallest size maps to the smallest one, and a bet above the largest
/// size to the largest one.
///
/// With the sizes `a` and `b` around the bet `x`, all as shares of the pot,
/// the mapping plays the smaller size with the probability
///
/// ```text
/// (b - x) * (1 + a) / ((b - a) * (1 + x))
/// ```
///
/// The two sizes are equally likely at a bet of
/// `(a + b + 2ab) / (a + b + 2)`. For the sizes of a third of the pot and
/// of the pot this is three fifths of the pot.
///
/// S. Ganzfried and T. Sandholm, "Action Translation in Extensive-Form
/// Games with Large Action Spaces: Axioms, Paradoxes, and the
/// Pseudo-Harmonic Mapping", IJCAI 2013.
#[must_use]
pub fn pseudo_harmonic(pot: u32, sizes: &[u32], bet: u32) -> Option<Mapping> {
    let one = |index| Mapping {
        smaller: index,
        larger: index,
        smaller_probability: 1.0,
    };
    match sizes.iter().position(|&size| size >= bet) {
        // Above the largest size.
        None => sizes.len().checked_sub(1).map(one),
        Some(0) => Some(one(0)),
        Some(index) if sizes[index] == bet => Some(one(index)),
        Some(index) => {
            let pot = f64::from(pot.max(1));
            let share = |chips: u32| f64::from(chips) / pot;
            let (smaller, larger, bet) = (share(sizes[index - 1]), share(sizes[index]), share(bet));
            let lower = (larger - bet) * (1.0 + smaller) / ((larger - smaller) * (1.0 + bet));
            Some(Mapping {
                smaller: index - 1,
                larger: index,
                smaller_probability: lower.clamp(0.0, 1.0),
            })
        }
    }
}

/// Returns `true` if a played action can be taken at a decision where the
/// bet to match is `facing`: the chips that the other player has put in on
/// the street, or 0 if there is no bet.
///
/// A bet needs chips and no bet to face. A raise states the chips of the
/// player on the street after it, as in a betting tree. It needs a bet to
/// face and more chips than that bet: a raise to the bet or less is a
/// call or less. An all-in needs chips. A fold, a check and a call can
/// always be asked for, and stand only for themselves.
#[must_use]
pub const fn can_be_played(played: Action, facing: u32) -> bool {
    match played {
        Action::Fold | Action::Check | Action::Call => true,
        Action::Bet(chips) => chips > 0 && facing == 0,
        Action::Raise(chips) => facing > 0 && chips > facing,
        Action::AllIn(chips) => chips > 0,
    }
}

/// Returns the bet that a player has to match at a node of a betting tree,
/// as chips of the other player on the street, or 0 if there is no bet.
///
/// `street_start` holds the chips that each player had put in when the
/// street of the node began, counted from the start of the tree: 0 for the
/// first street of a tree.
#[must_use]
pub const fn bet_to_match(node: &reisko_tree::Node, player: Position, street_start: u32) -> u32 {
    let other = node.invested(player.opponent());
    if other > node.invested(player) {
        other.saturating_sub(street_start)
    } else {
        0
    }
}

/// Returns `true` if an action of a tree is the played action under
/// another name: a bet or a raise of all chips is the all-in.
#[must_use]
pub const fn same_chips(played: Action, of_tree: Action) -> bool {
    match (played, of_tree) {
        (Action::AllIn(first), Action::Bet(second) | Action::Raise(second))
        | (Action::Bet(first) | Action::Raise(first), Action::AllIn(second)) => first == second,
        _ => false,
    }
}

/// Returns the index of the size of a tree that stands for a bet of
/// another size when one size has to be chosen: the one that the
/// pseudo-harmonic mapping gives the larger probability. Returns `None` if
/// the tree has no size.
pub(crate) fn translate(pot: u32, sizes: &[u32], bet: u32) -> Option<usize> {
    pseudo_harmonic(pot, sizes, bet).map(|mapping| mapping.favored())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_of_the_tree_stands_for_itself() {
        assert_eq!(translate(100, &[33, 100, 250], 33), Some(0));
        assert_eq!(translate(100, &[33, 100, 250], 100), Some(1));
        assert_eq!(translate(100, &[33, 100, 250], 250), Some(2));
        assert_eq!(translate(100, &[], 50), None);
    }

    #[test]
    fn a_bet_outside_the_sizes_becomes_the_nearest_one() {
        assert_eq!(translate(100, &[50, 100], 10), Some(0));
        assert_eq!(translate(100, &[50, 100], 400), Some(1));
        assert_eq!(translate(100, &[75], 20), Some(0));
        assert_eq!(translate(100, &[75], 200), Some(0));
    }

    #[test]
    fn a_bet_between_two_sizes_follows_the_pseudo_harmonic_mapping() {
        // Sizes of half the pot and of the pot: the point where both are
        // equally likely is (0.5 + 1 + 1) / (0.5 + 1 + 2) = 5 / 7 of the
        // pot, about 71.4 chips of a pot of 100.
        assert_eq!(translate(100, &[50, 100], 71), Some(0));
        assert_eq!(translate(100, &[50, 100], 72), Some(1));
        // Sizes of a fifth of the pot and of twice the pot: the point is at
        // (0.2 + 2 + 0.8) / (0.2 + 2 + 2) = 5 / 7 again, far below the
        // middle of the two sizes at 110.
        assert_eq!(translate(100, &[20, 200], 71), Some(0));
        assert_eq!(translate(100, &[20, 200], 72), Some(1));
        // The pot scales the sizes.
        assert_eq!(translate(1_000, &[500, 1_000], 714), Some(0));
        assert_eq!(translate(1_000, &[500, 1_000], 715), Some(1));
    }

    #[test]
    fn the_mapping_states_both_sizes_and_the_probability() {
        // A bet of 75 between 50 and 100 of a pot of 100:
        // (1 - 0.75) * 1.5 / (0.5 * 1.75) = 3 / 7.
        let mapping = pseudo_harmonic(100, &[50, 100], 75).unwrap();
        assert_eq!((mapping.smaller(), mapping.larger()), (0, 1));
        assert!((mapping.smaller_probability() - 3.0 / 7.0).abs() < 1e-12);
        assert_eq!(mapping.favored(), 1);
        // A size of the tree and bets outside the sizes are certain.
        for (bet, index) in [(50, 0), (100, 1), (10, 0), (400, 1)] {
            let mapping = pseudo_harmonic(100, &[50, 100], bet).unwrap();
            assert_eq!((mapping.smaller(), mapping.larger()), (index, index));
            assert!((mapping.smaller_probability() - 1.0).abs() < 1e-12);
        }
        assert_eq!(pseudo_harmonic(100, &[], 50), None);
        // The probability falls from one to zero between the two sizes.
        let at = |bet| {
            pseudo_harmonic(100, &[50, 100], bet)
                .unwrap()
                .smaller_probability()
        };
        assert!(at(51) > at(60) && at(60) > at(90) && at(90) > at(99));
        assert!(at(51) < 1.0 && at(99) > 0.0);
    }

    #[test]
    fn only_legal_sizes_can_be_played() {
        // A bet needs chips and no bet to face.
        assert!(can_be_played(Action::Bet(50), 0));
        assert!(!can_be_played(Action::Bet(0), 0));
        assert!(!can_be_played(Action::Bet(50), 33));
        // A raise needs a bet to face and more chips on the street than
        // that bet, whatever the player has put in before.
        assert!(can_be_played(Action::Raise(100), 33));
        assert!(!can_be_played(Action::Raise(33), 33));
        assert!(!can_be_played(Action::Raise(20), 33));
        assert!(!can_be_played(Action::Raise(100), 0));
        assert!(can_be_played(Action::Raise(117), 116));
        assert!(!can_be_played(Action::Raise(116), 116));
        assert!(!can_be_played(Action::Raise(84), 116));
        assert!(can_be_played(Action::AllIn(400), 0) && can_be_played(Action::AllIn(400), 33));
        assert!(!can_be_played(Action::AllIn(0), 0));
        assert!(can_be_played(Action::Fold, 0) && can_be_played(Action::Call, 0));
        // Only the all-in has another name.
        assert!(same_chips(Action::Bet(400), Action::AllIn(400)));
        assert!(same_chips(Action::AllIn(400), Action::Raise(400)));
        assert!(!same_chips(Action::Raise(100), Action::Bet(100)));
        assert!(!same_chips(Action::Bet(400), Action::AllIn(300)));
        assert!(!same_chips(Action::Bet(100), Action::Bet(100)));
    }

    #[test]
    fn a_bet_at_the_point_of_equal_probability_becomes_the_smaller_size() {
        // Between a third of the pot and the pot the point is three fifths
        // of the pot. Rounding puts the probability a hair below one half.
        for (pot, sizes, bet) in [(300, [100, 300], 180), (700, [350, 700], 500)] {
            let mapping = pseudo_harmonic(pot, &sizes, bet).unwrap();
            assert!((mapping.smaller_probability() - 0.5).abs() < 1e-12);
            assert_eq!(mapping.favored(), 0, "{pot} {bet}");
        }
    }
}
