//! What the final stacks of a hand are worth: chips or prize equity.

use reisko_pushfold::{StackValue, icm};
use reisko_ranges::HandClass;

use crate::PreflopError;
use crate::pots::Layer;

const CLASSES: usize = HandClass::COUNT;

/// The value function of a solve, prepared for a table.
pub(crate) struct Worth {
    /// The stack of every seat before the hand.
    stacks: Vec<f64>,
    /// The stacks of the other players of a tournament and its prizes.
    tournament: Option<(Vec<f64>, Vec<f64>)>,
    /// What the stacks before the hand are worth.
    start: Vec<f64>,
}

impl Worth {
    /// Prepares a value function for the seats of a table.
    pub(crate) fn new(stacks: &[u32], value: &StackValue) -> Result<Worth, PreflopError> {
        let stacks: Vec<f64> = stacks.iter().map(|&stack| f64::from(stack)).collect();
        let tournament = match value {
            StackValue::Chips => None,
            StackValue::Icm {
                other_stacks,
                payouts,
            } => Some((other_stacks.clone(), payouts.clone())),
            _ => return Err(PreflopError::UnknownStackValue),
        };
        let mut worth = Worth {
            start: vec![0.0; stacks.len()],
            stacks,
            tournament,
        };
        worth.start = worth.prizes(&worth.stacks)?;
        Ok(worth)
    }

    /// Returns `true` if a stack is worth its chips.
    pub(crate) const fn is_chips(&self) -> bool {
        self.tournament.is_none()
    }

    /// Returns what the given stacks of the seats are worth.
    fn prizes(&self, stacks: &[f64]) -> Result<Vec<f64>, PreflopError> {
        let Some((others, payouts)) = &self.tournament else {
            return Ok(stacks.to_vec());
        };
        let mut all = stacks.to_vec();
        all.extend_from_slice(others);
        let mut prizes = icm(&all, payouts)?;
        prizes.truncate(stacks.len());
        Ok(prizes)
    }

    /// Returns what every seat wins or loses when the hand ends with the
    /// given stacks: the worth of the final stack less the worth of the
    /// stack before the hand.
    pub(crate) fn of(&self, finals: &[f64]) -> Result<Vec<f64>, PreflopError> {
        let mut values = self.prizes(finals)?;
        for (value, start) in values.iter_mut().zip(&self.start) {
            *value -= start;
        }
        Ok(values)
    }

    /// Returns what a number of chips counts for in a target: the chips
    /// themselves, or their share of the prizes of a tournament, which is
    /// the sum of the prizes divided by all chips in play.
    pub(crate) fn unit(&self, chips: f64) -> f64 {
        let Some((others, payouts)) = &self.tournament else {
            return chips;
        };
        let in_play: f64 = self.stacks.iter().chain(others).sum();
        let prizes: f64 = payouts.iter().sum();
        if in_play > 0.0 {
            chips * prizes / in_play
        } else {
            0.0
        }
    }

    /// Returns the final stacks of all seats after a hand in which every
    /// seat paid the given amount and the layers of the pot were shared as
    /// `share` says: for a layer, the part of each of its takers.
    pub(crate) fn finals(
        &self,
        paid: &[f64],
        layers: &[Layer],
        share: impl Fn(&Layer) -> Vec<f64>,
    ) -> Vec<f64> {
        let mut finals: Vec<f64> = self
            .stacks
            .iter()
            .zip(paid)
            .map(|(stack, paid)| stack - paid)
            .collect();
        for layer in layers {
            for (&taker, part) in layer.takers.iter().zip(share(layer)) {
                finals[taker] += layer.amount * part;
            }
        }
        finals
    }

    /// Converts the chips that the takers of a flop get from the pot into
    /// what they win or lose.
    ///
    /// `paid` holds what every seat paid. `gets` holds, for every taker,
    /// the chips that each hand class gets from the pot on average, and
    /// `ranges` how often each class of the taker comes to the flop.
    ///
    /// The worth of a class is that of the stack with its average chips.
    /// A source of position values may give a class more than the pot,
    /// when it wins chips that the others had behind, or less than
    /// nothing. The other takers then lose or win the difference.
    /// The rest of the pot, which is all that the seats paid, goes to the
    /// other takers in proportion to what they get on average over their
    /// ranges. This values the average
    /// result of the play after the flop, not each of its results, which
    /// the position values do not state. The returned value for a class is
    /// 0 if `wanted` says that it is not needed.
    ///
    /// The second result is what every seat wins or loses when each taker
    /// gets its average over its range. It is the value of the flop for
    /// the seats that folded.
    pub(crate) fn flop(
        &self,
        paid: &[f64],
        takers: &[usize],
        gets: &[Vec<f64>],
        ranges: &[&[f64]],
        wanted: impl Fn(usize, usize) -> bool,
    ) -> Result<(Vec<Vec<f64>>, Vec<f64>), PreflopError> {
        let base: Vec<f64> = self
            .stacks
            .iter()
            .zip(paid)
            .map(|(stack, paid)| stack - paid)
            .collect();
        let hands: Vec<f64> = HandClass::all()
            .iter()
            .map(|class| f64::from(u8::try_from(class.combos().len()).unwrap_or(0)))
            .collect();
        let means: Vec<f64> = gets
            .iter()
            .zip(ranges)
            .map(|(gets, range)| {
                let held = range.iter().any(|weight| *weight > 0.0);
                let (mut total, mut sum) = (0.0, 0.0);
                for ((get, weight), hands) in gets.iter().zip(*range).zip(&hands) {
                    let weight = if held { weight * hands } else { *hands };
                    total += weight;
                    sum += weight * get;
                }
                if total > 0.0 { sum / total } else { 0.0 }
            })
            .collect();
        // The whole pot is handed out, so that no chips leave the table.
        let pot: f64 = paid.iter().sum();
        let total: f64 = means.iter().sum();
        let mut values = Vec::with_capacity(takers.len());
        for (index, (&taker, gets)) in takers.iter().zip(gets).enumerate() {
            let others = total - means[index];
            let count = f64::from(u8::try_from(takers.len().saturating_sub(1)).unwrap_or(1));
            let mut own = vec![0.0; CLASSES];
            for (class, (value, get)) in own.iter_mut().zip(gets).enumerate() {
                if !wanted(index, class) {
                    continue;
                }
                // What the class does not get goes to the others. A class
                // that gets more than the pot wins chips that the others
                // had behind, so the rest is then negative. No stack falls
                // below zero.
                let rest = pot - get;
                let mut finals = base.clone();
                finals[taker] = (finals[taker] + get).max(0.0);
                for (other, &seat) in takers.iter().enumerate() {
                    if other != index {
                        let part = if others > 0.0 {
                            means[other] / others
                        } else {
                            1.0 / count
                        };
                        finals[seat] = (finals[seat] + rest * part).max(0.0);
                    }
                }
                *value = self.of(&finals)?[taker];
            }
            values.push(own);
        }
        let mut finals = base;
        let count = f64::from(u8::try_from(takers.len().max(1)).unwrap_or(1));
        for (&taker, mean) in takers.iter().zip(&means) {
            finals[taker] += if total > 0.0 {
                pot * mean / total
            } else {
                pot / count
            };
        }
        Ok((values, self.of(&finals)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tournament(others: &[f64], payouts: &[f64]) -> StackValue {
        StackValue::Icm {
            other_stacks: others.to_vec(),
            payouts: payouts.to_vec(),
        }
    }

    #[test]
    fn chips_are_worth_what_is_won_or_lost() {
        let worth = Worth::new(&[1_000, 500], &StackValue::Chips).unwrap();
        assert!(worth.is_chips());
        assert_eq!(worth.of(&[1_200.0, 300.0]).unwrap(), [200.0, -200.0]);
        assert!((worth.unit(100.0) - 100.0).abs() < 1e-12);
    }

    #[test]
    fn a_tournament_values_stacks_with_icm() {
        // Three players with 4, 2 and 2 chips and one prize of 100: a chip
        // is worth 12.5. The third player is not in the hand.
        let worth = Worth::new(&[4, 2], &tournament(&[2.0], &[100.0])).unwrap();
        assert!(!worth.is_chips());
        // The first player wins one chip from the second.
        let values = worth.of(&[5.0, 1.0]).unwrap();
        assert!((values[0] - 12.5).abs() < 1e-9 && (values[1] + 12.5).abs() < 1e-9);
        // A big blind of 2 chips counts for 2 * 100 / 8 = 25.
        assert!((worth.unit(2.0) - 25.0).abs() < 1e-12);

        // Prizes of 60, 30 and 10 for stacks of 3, 1 and 0: the worth is
        // 52.5, 37.5 and 10. After the second player doubles through the
        // first, both have 2 chips: 45 each.
        let worth = Worth::new(&[3, 1, 0], &tournament(&[], &[60.0, 30.0, 10.0])).unwrap();
        let values = worth.of(&[2.0, 2.0, 0.0]).unwrap();
        assert!((values[0] + 7.5).abs() < 1e-9, "{values:?}");
        assert!((values[1] - 7.5).abs() < 1e-9 && values[2].abs() < 1e-9);
    }

    #[test]
    fn an_invalid_tournament_is_rejected() {
        let error = Worth::new(&[4, 2], &tournament(&[2.0], &[-1.0])).err();
        assert!(matches!(error, Some(PreflopError::Icm(_))), "{error:?}");
        // More than nine players.
        let error = Worth::new(&[1; 5], &tournament(&[1.0; 5], &[1.0])).err();
        assert!(matches!(error, Some(PreflopError::Icm(_))));
    }

    #[test]
    fn final_stacks_add_the_shares_of_the_layers() {
        let worth = Worth::new(&[1_000, 400, 700], &StackValue::Chips).unwrap();
        let layers = [
            Layer {
                amount: 1_200.0,
                takers: vec![0, 1],
            },
            Layer {
                amount: 900.0,
                takers: vec![0],
            },
        ];
        // The short stack wins the main pot. The side pot goes back.
        let finals = worth.finals(&[1_000.0, 400.0, 700.0], &layers, |layer| {
            if layer.takers.len() == 2 {
                vec![0.0, 1.0]
            } else {
                vec![1.0]
            }
        });
        assert_eq!(finals, [900.0, 1_200.0, 0.0]);
    }

    #[test]
    fn a_flop_is_valued_at_the_average_chips_of_a_class() {
        // Winner takes all, so the worth of a stack is its share of the
        // chips: with 8 chips in play and a prize of 80, a chip is worth
        // 10. Two takers paid 1 chip each. The first one comes to the flop
        // with class 5 only, which gets 1 chip, like every class of the
        // second taker. So both get 1 chip on average.
        let worth = Worth::new(&[3, 3, 2], &tournament(&[], &[80.0])).unwrap();
        let mut first = vec![1.0; CLASSES];
        first[0] = 2.0;
        first[1] = 0.5;
        let second = vec![1.0; CLASSES];
        let mut held = vec![0.0; CLASSES];
        held[5] = 1.0;
        let ones = vec![1.0; CLASSES];
        let (values, mean) = worth
            .flop(
                &[1.0, 1.0, 0.0],
                &[0, 1],
                &[first, second],
                &[&held, &ones],
                |_, class| class != 2,
            )
            .unwrap();
        // If the first taker had class 0, it would get the whole pot and
        // win one chip. With class 1 it gets half a chip and loses half.
        assert!((values[0][0] - 10.0).abs() < 1e-9, "{}", values[0][0]);
        assert!((values[0][1] + 5.0).abs() < 1e-9, "{}", values[0][1]);
        assert!(values[0][5].abs() < 1e-9);
        // The second taker gets its chip back with every class.
        assert!(values[1][0].abs() < 1e-9 && values[1][7].abs() < 1e-9);
        // A class that is not wanted is left at 0.
        assert_eq!((values[0][2], values[1][2]), (0.0, 0.0));
        // On average nobody wins or loses.
        assert!(mean.iter().all(|value| value.abs() < 1e-9), "{mean:?}");
    }

    #[test]
    fn a_class_that_gets_more_than_the_pot_takes_chips_from_the_others() {
        // As above: 8 chips in play, a prize of 80, two takers who paid 1
        // chip each. Class 0 of the first taker gets 3 chips from a pot of
        // 2: it wins one chip that the second taker had behind.
        let worth = Worth::new(&[3, 3, 2], &tournament(&[], &[80.0])).unwrap();
        let mut first = vec![1.0; CLASSES];
        first[0] = 3.0;
        first[1] = -1.0;
        let second = vec![1.0; CLASSES];
        let mut held = vec![0.0; CLASSES];
        held[5] = 1.0;
        let ones = vec![1.0; CLASSES];
        let (values, _) = worth
            .flop(
                &[1.0, 1.0, 0.0],
                &[0, 1],
                &[first, second],
                &[&held, &ones],
                |taker, class| taker == 0 && class < 2,
            )
            .unwrap();
        // The stacks are 5, 1 and 2 chips: all 8 are still in play, and
        // the class wins 2 chips of 10 each.
        assert!((values[0][0] - 20.0).abs() < 1e-9, "{}", values[0][0]);
        // A class that gets less than nothing loses a chip from behind:
        // the stacks are 1, 5 and 2.
        assert!((values[0][1] + 20.0).abs() < 1e-9, "{}", values[0][1]);
    }
}
