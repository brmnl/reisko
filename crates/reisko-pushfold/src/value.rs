//! How the final stacks of a hand are valued.

use crate::{IcmError, icm};

/// How the final stacks of a hand are valued.
///
/// A solver maximizes the expected value of each player's final stack. The
/// values of the players need not sum to a constant.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum StackValue {
    /// A stack is worth its chips. The game is then constant-sum.
    #[default]
    Chips,
    /// A stack is worth its prize equity in a tournament under the
    /// Independent Chip Model. See [`icm`].
    ///
    /// The players of the hand are the first players of the ICM calculation,
    /// in the order of their seats. The other players follow. A tournament
    /// has at most nine players in total.
    Icm {
        /// The stacks of the other players of the tournament, who are not in
        /// the hand.
        other_stacks: Vec<f64>,
        /// The prize for each place, starting with first place.
        payouts: Vec<f64>,
    },
}

/// The reason why final stacks could not be valued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ValueError {
    /// The tournament of an ICM value function is invalid.
    Icm(IcmError),
    /// A value is not a finite number.
    NonFinite,
}

impl StackValue {
    /// Returns the values of the players of a hand for their final stacks,
    /// in the order of the stacks.
    pub(crate) fn values(&self, stacks: &[f64]) -> Result<Vec<f64>, ValueError> {
        let values = match self {
            StackValue::Chips => stacks.to_vec(),
            StackValue::Icm {
                other_stacks,
                payouts,
            } => {
                let mut all = stacks.to_vec();
                all.extend_from_slice(other_stacks);
                let mut equities = icm(&all, payouts).map_err(ValueError::Icm)?;
                equities.truncate(stacks.len());
                equities
            }
        };
        if values.iter().all(|value| value.is_finite()) {
            Ok(values)
        } else {
            Err(ValueError::NonFinite)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_are_worth_themselves() {
        assert_eq!(StackValue::default(), StackValue::Chips);
        assert_eq!(
            StackValue::Chips.values(&[3.0, 0.0, 7.5]),
            Ok(vec![3.0, 0.0, 7.5])
        );
        assert_eq!(
            StackValue::Chips.values(&[1.0, f64::INFINITY]),
            Err(ValueError::NonFinite)
        );
    }

    #[test]
    fn a_tournament_values_the_players_of_the_hand_first() {
        // Three players with 3, 1 and 4 chips and one prize of 80: a stack
        // is worth 10 per chip. Only the two players of the hand are
        // returned.
        let tournament = StackValue::Icm {
            other_stacks: vec![4.0],
            payouts: vec![80.0],
        };
        let values = tournament.values(&[3.0, 1.0]).unwrap();
        assert_eq!(values.len(), 2);
        assert!((values[0] - 30.0).abs() < 1e-12);
        assert!((values[1] - 10.0).abs() < 1e-12);

        assert_eq!(
            tournament.values(&[3.0, -1.0]),
            Err(ValueError::Icm(IcmError::InvalidStack(1)))
        );
    }
}
