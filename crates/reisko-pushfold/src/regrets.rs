//! Regret matching for decisions between an aggressive action and a fold.

use reisko_cfr::DiscountFactors;

/// The accumulated regrets and strategy sums of a list of decisions.
///
/// Each decision has two actions: an aggressive one, which is to move all-in
/// or to call, and a fold. A decision is one hand class at one point of a
/// game.
pub(crate) struct Regrets {
    /// The accumulated regret of the aggressive action per decision.
    pub(crate) act: Vec<f64>,
    /// The accumulated regret of folding per decision.
    pub(crate) fold: Vec<f64>,
    /// The sum of the frequencies of the aggressive action per decision.
    pub(crate) act_sum: Vec<f64>,
    /// The sum of the frequencies of folding per decision.
    pub(crate) fold_sum: Vec<f64>,
    /// The current frequency of the aggressive action per decision.
    pub(crate) current: Vec<f64>,
}

impl Regrets {
    /// Returns the state before the first iteration for the given number of
    /// decisions. Every decision takes each action half of the time.
    pub(crate) fn new(decisions: usize) -> Regrets {
        Regrets {
            act: vec![0.0; decisions],
            fold: vec![0.0; decisions],
            act_sum: vec![0.0; decisions],
            fold_sum: vec![0.0; decisions],
            current: vec![0.5; decisions],
        }
    }

    /// Adds the regrets of an iteration, given the gain of the aggressive
    /// action over folding per decision, and adds the current strategy to the
    /// sums. Then sets the current strategy from the new regrets.
    pub(crate) fn update(&mut self, gains: &[f64]) {
        for (decision, gain) in gains.iter().enumerate() {
            let frequency = self.current[decision];
            self.act[decision] += (1.0 - frequency) * gain;
            self.fold[decision] -= frequency * gain;
            self.act_sum[decision] += frequency;
            self.fold_sum[decision] += 1.0 - frequency;
        }
        self.match_regrets();
    }

    /// Discounts the regrets and the sums after an iteration. Then sets the
    /// current strategy from the discounted regrets.
    pub(crate) fn discount(&mut self, factors: DiscountFactors) {
        for regret in self.act.iter_mut().chain(&mut self.fold) {
            *regret *= if *regret > 0.0 {
                factors.positive
            } else {
                factors.negative
            };
        }
        for sum in self.act_sum.iter_mut().chain(&mut self.fold_sum) {
            *sum *= factors.strategy;
        }
        self.match_regrets();
    }

    /// Regret matching: each action is played in proportion to its positive
    /// accumulated regret, or both equally if neither regret is positive.
    fn match_regrets(&mut self) {
        for ((current, act), fold) in self.current.iter_mut().zip(&self.act).zip(&self.fold) {
            let (act, fold) = (act.max(0.0), fold.max(0.0));
            *current = if act + fold > 0.0 {
                act / (act + fold)
            } else {
                0.5
            };
        }
    }

    /// Returns the average frequency of the aggressive action per decision.
    /// Before the first iteration it is one half.
    pub(crate) fn average(&self) -> Vec<f64> {
        self.act_sum
            .iter()
            .zip(&self.fold_sum)
            .map(|(act, fold)| {
                if act + fold > 0.0 {
                    act / (act + fold)
                } else {
                    0.5
                }
            })
            .collect()
    }
}

/// Returns what a decision gains by always taking the better action, when the
/// aggressive action is worth `gain` more than folding and is taken with the
/// given frequency. The result is never negative.
pub(crate) fn deviation_gain(gain: f64, frequency: f64) -> f64 {
    if gain > 0.0 {
        (1.0 - frequency) * gain
    } else {
        frequency * -gain
    }
}

#[cfg(test)]
mod tests {
    use reisko_cfr::Discount;

    use super::*;

    #[test]
    fn regret_matching_follows_the_positive_regrets() {
        let mut regrets = Regrets::new(169);
        // A gain of 2 for the aggressive action at one half: the regret of
        // acting is 1 and the regret of folding is -1.
        let mut gains = vec![0.0; 169];
        gains[0] = 2.0;
        gains[1] = -4.0;
        regrets.update(&gains);
        assert_eq!((regrets.act[0], regrets.fold[0]), (1.0, -1.0));
        assert_eq!((regrets.act[1], regrets.fold[1]), (-2.0, 2.0));
        assert_eq!(regrets.current[..3], [1.0, 0.0, 0.5]);
        assert_eq!(regrets.average()[..3], [0.5, 0.5, 0.5]);

        // Discounted CFR after the first iteration halves the regrets and
        // quarters the sums.
        regrets.discount(Discount::dcfr().factors(1.0));
        assert_eq!((regrets.act[0], regrets.fold[0]), (0.5, -0.5));
        assert_eq!((regrets.act_sum[0], regrets.fold_sum[0]), (0.125, 0.125));
        assert_eq!(regrets.current[..3], [1.0, 0.0, 0.5]);

        // The next strategies enter the average.
        regrets.update(&vec![0.0; 169]);
        assert_eq!(regrets.average()[..2], [0.9, 0.1]);
    }

    #[test]
    fn a_deviation_gain_is_what_the_better_action_adds() {
        // The aggressive action is better by 4 and is taken a quarter of the
        // time: always taking it adds three quarters of 4.
        assert_eq!(deviation_gain(4.0, 0.25).to_bits(), 3.0_f64.to_bits());
        // Folding is better by 4: never acting adds a quarter of 4.
        assert_eq!(deviation_gain(-4.0, 0.25).to_bits(), 1.0_f64.to_bits());
    }
}
