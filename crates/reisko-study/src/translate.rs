//! Translation of a bet that is not in the tree to a size of the tree.

/// Returns the index of the size of a tree that stands for a bet of
/// another size, or `None` if the tree has no size.
///
/// `sizes` holds the bets of the tree in chips, in rising order, and `pot`
/// the pot before the bet. A bet below the smallest size becomes the
/// smallest one, and a bet above the largest size the largest one.
///
/// A bet between two sizes becomes the one that the pseudo-harmonic mapping
/// of Ganzfried and Sandholm gives the larger probability. With the sizes
/// `a` and `b` and the bet `x` as shares of the pot, the mapping plays the
/// smaller size with the probability
///
/// ```text
/// (b - x) * (1 + a) / ((b - a) * (1 + x))
/// ```
///
/// So the bet becomes the smaller size up to the point where this is one
/// half, which is `(a + b + 2ab) / (a + b + 2)`. For the sizes of a third
/// of the pot and of the pot this point is at three fifths of the pot.
///
/// S. Ganzfried and T. Sandholm, "Action Translation in Extensive-Form
/// Games with Large Action Spaces: Axioms, Paradoxes, and the
/// Pseudo-Harmonic Mapping", IJCAI 2013.
pub(crate) fn translate(pot: u32, sizes: &[u32], bet: u32) -> Option<usize> {
    let above = sizes.iter().position(|&size| size >= bet);
    match above {
        // Above the largest size.
        None => sizes.len().checked_sub(1),
        Some(0) => Some(0),
        Some(index) if sizes[index] == bet => Some(index),
        Some(index) => {
            let pot = f64::from(pot.max(1));
            let share = |chips: u32| f64::from(chips) / pot;
            let (smaller, larger, bet) = (share(sizes[index - 1]), share(sizes[index]), share(bet));
            let lower = (larger - bet) * (1.0 + smaller) / ((larger - smaller) * (1.0 + bet));
            Some(if lower >= 0.5 { index - 1 } else { index })
        }
    }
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
}
