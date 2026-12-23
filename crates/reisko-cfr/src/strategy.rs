use std::sync::Arc;

use crate::CfrError;
use crate::error::clip;
use crate::tree::{Layout, PROBABILITY_TOLERANCE};

/// A strategy for both players of a game: a probability for every action of
/// every information set.
///
/// A strategy belongs to the [`GameTree`] it was created from. It is created
/// by [`GameTree::uniform_strategy`], [`Solver::average_strategy`] or
/// [`Solver::current_strategy`] and can be changed with [`Strategy::set`].
///
/// [`GameTree`]: crate::GameTree
/// [`GameTree::uniform_strategy`]: crate::GameTree::uniform_strategy
/// [`Solver::average_strategy`]: crate::Solver::average_strategy
/// [`Solver::current_strategy`]: crate::Solver::current_strategy
///
/// # Examples
///
/// ```
/// use reisko_cfr::games::KuhnPoker;
/// use reisko_cfr::{GameTree, Limits};
///
/// let tree = GameTree::build(&KuhnPoker, Limits::new())?;
/// let mut strategy = tree.uniform_strategy();
/// assert_eq!(strategy.get("K:"), Some(&[0.5, 0.5][..]));
///
/// // Always bet with a king.
/// strategy.set("K:", &[0.0, 1.0])?;
/// assert_eq!(strategy.get("K:"), Some(&[0.0, 1.0][..]));
/// # Ok::<(), reisko_cfr::CfrError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Strategy {
    layout: Arc<Layout>,
    /// One probability per action, in the order of the layout.
    probabilities: Vec<f64>,
}

impl Strategy {
    pub(crate) fn uniform(layout: Arc<Layout>) -> Strategy {
        let mut probabilities = vec![0.0; layout.total_actions()];
        for info_set in 0..layout.keys.len() {
            fill_uniform(&mut probabilities[layout.range(info_set)]);
        }
        Strategy {
            layout,
            probabilities,
        }
    }

    /// Builds a strategy from one weight per action. The weights of each
    /// information set are scaled to sum to one. An information set whose
    /// weights sum to zero plays every action with equal probability.
    pub(crate) fn from_weights(layout: Arc<Layout>, weights: &[f64]) -> Strategy {
        let mut probabilities = weights.to_vec();
        probabilities.resize(layout.total_actions(), 0.0);
        for info_set in 0..layout.keys.len() {
            let slice = &mut probabilities[layout.range(info_set)];
            let sum: f64 = slice.iter().sum();
            if sum > 0.0 && sum.is_finite() {
                for probability in slice.iter_mut() {
                    *probability /= sum;
                }
            } else {
                fill_uniform(slice);
            }
        }
        Strategy {
            layout,
            probabilities,
        }
    }

    pub(crate) fn layout(&self) -> &Arc<Layout> {
        &self.layout
    }

    /// Returns the probabilities of the information set with the given
    /// index.
    pub(crate) fn at(&self, info_set: usize) -> &[f64] {
        &self.probabilities[self.layout.range(info_set)]
    }

    /// Returns the probabilities of the actions of an information set, or
    /// `None` if the game has no information set with this key.
    #[must_use]
    pub fn get(&self, info_set: &str) -> Option<&[f64]> {
        let index = *self.layout.lookup.get(info_set)?;
        Some(self.at(index))
    }

    /// Sets the probabilities of the actions of an information set.
    ///
    /// # Errors
    ///
    /// Returns [`CfrError::UnknownInfoSet`] if the game has no information
    /// set with this key, and [`CfrError::InvalidProbabilities`] if the
    /// number of probabilities is not the number of actions, if a probability
    /// is negative or not finite, or if they do not sum to one.
    pub fn set(&mut self, info_set: &str, probabilities: &[f64]) -> Result<(), CfrError> {
        let Some(&index) = self.layout.lookup.get(info_set) else {
            return Err(CfrError::UnknownInfoSet(clip(info_set)));
        };
        let range = self.layout.range(index);
        let sum: f64 = probabilities.iter().sum();
        let valid = probabilities.len() == range.len()
            && probabilities
                .iter()
                .all(|probability| probability.is_finite() && *probability >= 0.0)
            && (sum - 1.0).abs() <= PROBABILITY_TOLERANCE;
        if !valid {
            return Err(CfrError::InvalidProbabilities(clip(info_set)));
        }
        self.probabilities[range].copy_from_slice(probabilities);
        Ok(())
    }

    /// Returns the number of information sets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.layout.keys.len()
    }

    /// Returns `true` if the game has no information sets.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.layout.keys.is_empty()
    }

    /// Returns every information set key with the probabilities of its
    /// actions, in the order in which the tree was built.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[f64])> {
        self.layout
            .keys
            .iter()
            .enumerate()
            .map(|(index, key)| (key.as_str(), self.at(index)))
    }
}

/// Two strategies are equal if they belong to the same tree and have the same
/// probabilities.
impl PartialEq for Strategy {
    fn eq(&self, other: &Strategy) -> bool {
        Arc::ptr_eq(&self.layout, &other.layout) && self.probabilities == other.probabilities
    }
}

fn fill_uniform(slice: &mut [f64]) {
    let mut count = 0.0;
    for _ in slice.iter() {
        count += 1.0;
    }
    for probability in slice.iter_mut() {
        *probability = 1.0 / count;
    }
}

#[cfg(test)]
mod tests {
    use crate::games::KuhnPoker;
    use crate::{CfrError, GameTree, Limits};

    fn tree() -> GameTree {
        GameTree::build(&KuhnPoker, Limits::new()).unwrap()
    }

    #[test]
    fn the_uniform_strategy_sums_to_one_everywhere() {
        let tree = tree();
        let strategy = tree.uniform_strategy();
        assert_eq!(strategy.len(), 12);
        assert!(!strategy.is_empty());
        assert_eq!(strategy.iter().count(), 12);
        for (key, probabilities) in strategy.iter() {
            assert_eq!(probabilities, [0.5, 0.5], "{key}");
            assert_eq!(strategy.get(key), Some(probabilities));
        }
        assert_eq!(strategy.get("A:"), None);
    }

    #[test]
    fn set_validates_its_input() {
        let tree = tree();
        let mut strategy = tree.uniform_strategy();
        strategy.set("J:", &[0.25, 0.75]).unwrap();
        assert_eq!(strategy.get("J:"), Some(&[0.25, 0.75][..]));

        assert_eq!(
            strategy.set("A:", &[0.5, 0.5]),
            Err(CfrError::UnknownInfoSet("A:".into()))
        );
        for probabilities in [
            &[1.0][..],
            &[0.5, 0.25, 0.25],
            &[0.5, 0.6],
            &[1.5, -0.5],
            &[f64::NAN, 1.0],
        ] {
            assert_eq!(
                strategy.set("J:", probabilities),
                Err(CfrError::InvalidProbabilities("J:".into()))
            );
        }
        // A failed call changes nothing.
        assert_eq!(strategy.get("J:"), Some(&[0.25, 0.75][..]));
    }

    #[test]
    fn strategies_of_different_trees_are_not_equal() {
        let first = tree();
        let second = tree();
        assert_eq!(first.uniform_strategy(), first.uniform_strategy());
        assert_ne!(first.uniform_strategy(), second.uniform_strategy());
    }
}
