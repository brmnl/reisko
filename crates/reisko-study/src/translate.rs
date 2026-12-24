//! Translation of a bet that is not in the tree to a size of the tree.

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
        if self.smaller_probability >= 0.5 {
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
}
