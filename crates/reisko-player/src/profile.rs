use reisko_preflop::PreflopAction;
use reisko_study::{Group, HandCategory};
use reisko_tree::Action;

/// A reason why a profile is not valid.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error("a factor of a profile must be a finite number that is not negative")]
pub struct ProfileError;

/// A style of play: documented deviations from the reference strategy.
///
/// A profile has three factors. Each scales how often the reference takes a
/// kind of action with a hand, before the frequencies are scaled to sum to
/// one again:
///
/// - `fold`: folds. Above 1 the player is tighter, below 1 looser.
/// - `aggression`: bets, raises and all-ins. Above 1 the player is more
///   aggressive, below 1 more passive.
/// - `bluff`: bets, raises and all-ins with a hand that has made nothing on
///   the flop, on top of `aggression`. Below 1 the player bluffs less.
///
/// Checks and calls have the factor 1. With all factors at 1 the player
/// plays the reference. A profile never adds an action: what the reference
/// never does with a hand, the player never does. If the factors leave no
/// action, the player plays the reference.
///
/// A profile looks at the hand of the seat and the flop only, which the
/// seat sees. What a hand has made is defined by
/// [`HandCategory`](reisko_study::HandCategory): a hand has made nothing if
/// it has no pair or better beyond the flop itself. A draw counts as
/// nothing made.
///
/// # Examples
///
/// ```
/// use reisko_player::Profile;
///
/// let tight = Profile::new(1.5, 1.0, 1.0)?;
/// assert_eq!(tight, Profile::tight());
/// assert_eq!(Profile::default(), Profile::reference());
/// # Ok::<(), reisko_player::ProfileError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    fold: f64,
    aggression: f64,
    bluff: f64,
}

impl Profile {
    /// Creates a profile from its three factors.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError`] if a factor is negative or not finite.
    pub fn new(fold: f64, aggression: f64, bluff: f64) -> Result<Profile, ProfileError> {
        if [fold, aggression, bluff]
            .iter()
            .all(|factor| factor.is_finite() && *factor >= 0.0)
        {
            Ok(Profile {
                fold,
                aggression,
                bluff,
            })
        } else {
            Err(ProfileError)
        }
    }

    /// The reference strategy: all factors are 1.
    #[must_use]
    pub const fn reference() -> Profile {
        Profile {
            fold: 1.0,
            aggression: 1.0,
            bluff: 1.0,
        }
    }

    /// A tight player: folds count 1.5 times.
    #[must_use]
    pub const fn tight() -> Profile {
        Profile {
            fold: 1.5,
            ..Profile::reference()
        }
    }

    /// A loose player: folds count 0.6 times.
    #[must_use]
    pub const fn loose() -> Profile {
        Profile {
            fold: 0.6,
            ..Profile::reference()
        }
    }

    /// An aggressive player: bets and raises count 1.5 times.
    #[must_use]
    pub const fn aggressive() -> Profile {
        Profile {
            aggression: 1.5,
            ..Profile::reference()
        }
    }

    /// A passive player: bets and raises count 0.6 times.
    #[must_use]
    pub const fn passive() -> Profile {
        Profile {
            aggression: 0.6,
            ..Profile::reference()
        }
    }

    /// A player with fewer bluffs: bets and raises without a made hand
    /// count 0.4 times.
    #[must_use]
    pub const fn honest() -> Profile {
        Profile {
            bluff: 0.4,
            ..Profile::reference()
        }
    }

    /// Returns the factor for folds.
    #[must_use]
    pub const fn fold(&self) -> f64 {
        self.fold
    }

    /// Returns the factor for bets, raises and all-ins.
    #[must_use]
    pub const fn aggression(&self) -> f64 {
        self.aggression
    }

    /// Returns the extra factor for bets, raises and all-ins without a
    /// made hand.
    #[must_use]
    pub const fn bluff(&self) -> f64 {
        self.bluff
    }

    /// Returns the frequencies of a hand after the profile, from the
    /// frequencies of the reference for the actions of a decision.
    #[must_use]
    pub fn apply(
        &self,
        actions: &[Action],
        reference: &[f64],
        category: &HandCategory,
    ) -> Vec<f64> {
        let made = category.group() == Group::Made;
        let factors = actions.iter().map(|action| match action {
            Action::Fold => self.fold,
            Action::Check | Action::Call => 1.0,
            Action::Bet(_) | Action::Raise(_) | Action::AllIn(_) => {
                self.aggression * if made { 1.0 } else { self.bluff }
            }
        });
        scaled(reference, factors)
    }

    /// Returns the frequencies of a hand class before the flop after the
    /// profile, from the frequencies of the reference for the actions of a
    /// decision. The factor for folds applies to folds and the factor for
    /// aggression to raises and all-ins. Before the flop no hand has made
    /// anything, so the factor for bluffs is not used.
    #[must_use]
    pub fn apply_preflop(&self, actions: &[PreflopAction], reference: &[f64]) -> Vec<f64> {
        let factors = actions.iter().map(|action| match action {
            PreflopAction::Fold => self.fold,
            PreflopAction::Check | PreflopAction::Call => 1.0,
            PreflopAction::Raise(_) | PreflopAction::AllIn(_) => self.aggression,
        });
        scaled(reference, factors)
    }
}

/// Returns frequencies times their factors, scaled to sum to one. If no
/// factor changes a frequency, or the factors leave no action, the
/// frequencies are returned as they are.
fn scaled(reference: &[f64], factors: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut adjusted: Vec<f64> = reference
        .iter()
        .zip(factors)
        .map(|(frequency, factor)| frequency * factor)
        .collect();
    // Factors of one leave the reference as it is, to the last bit.
    let unchanged = adjusted
        .iter()
        .zip(reference)
        .all(|(adjusted, stored)| adjusted.to_bits() == stored.to_bits());
    if unchanged {
        return reference.to_vec();
    }
    let total: f64 = adjusted.iter().sum();
    if total > 0.0 && total.is_finite() {
        for frequency in &mut adjusted {
            *frequency /= total;
        }
        adjusted
    } else {
        reference.to_vec()
    }
}

/// The default is [`Profile::reference`].
impl Default for Profile {
    fn default() -> Profile {
        Profile::reference()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(hand: [&str; 2]) -> HandCategory {
        let flop = ["Ks", "7d", "4c"].map(|name| name.parse().unwrap());
        HandCategory::on_flop(flop, hand.map(|name| name.parse().unwrap())).unwrap()
    }

    fn close(found: &[f64], expected: &[f64]) {
        assert_eq!(found.len(), expected.len());
        for (found, expected) in found.iter().zip(expected) {
            assert!(
                (found - expected).abs() < 1e-12,
                "{found} instead of {expected}"
            );
        }
    }

    #[test]
    fn factors_scale_the_kinds_of_actions() {
        let actions = [Action::Fold, Action::Call, Action::Raise(200)];
        let reference = [0.5, 0.3, 0.2];
        let made = category(["Ah", "Kd"]);
        close(
            &Profile::reference().apply(&actions, &reference, &made),
            &reference,
        );
        // Folds count twice: 1.0, 0.3 and 0.2 of 1.5.
        let tight = Profile::new(2.0, 1.0, 1.0).unwrap();
        close(
            &tight.apply(&actions, &reference, &made),
            &[1.0 / 1.5, 0.3 / 1.5, 0.2 / 1.5],
        );
        // Raises count half: 0.5, 0.3 and 0.1 of 0.9.
        let passive = Profile::new(1.0, 0.5, 1.0).unwrap();
        close(
            &passive.apply(&actions, &reference, &made),
            &[0.5 / 0.9, 0.3 / 0.9, 0.1 / 0.9],
        );
        // The factor for bluffs does not touch a made hand.
        let honest = Profile::new(1.0, 1.0, 0.0).unwrap();
        close(&honest.apply(&actions, &reference, &made), &reference);
        // Without a made hand the raise goes: 0.5 and 0.3 of 0.8.
        let nothing = category(["Ah", "Qd"]);
        close(
            &honest.apply(&actions, &reference, &nothing),
            &[0.625, 0.375, 0.0],
        );
        // A draw has made nothing either. Both factors apply to its raise:
        // 0.2 * 1.5 * 0.4 = 0.12 of 0.92.
        let draw = category(["6h", "5h"]);
        let both = Profile::new(1.0, 1.5, 0.4).unwrap();
        close(
            &both.apply(&actions, &reference, &draw),
            &[0.5 / 0.92, 0.3 / 0.92, 0.12 / 0.92],
        );
    }

    #[test]
    fn a_profile_never_adds_an_action_and_never_leaves_none() {
        let actions = [Action::Check, Action::Bet(33), Action::AllIn(400)];
        let made = category(["Ah", "Kd"]);
        // The reference never goes all-in with the hand.
        let aggressive = Profile::new(1.0, 5.0, 1.0).unwrap();
        let adjusted = aggressive.apply(&actions, &[0.6, 0.4, 0.0], &made);
        close(&adjusted, &[0.6 / 2.6, 2.0 / 2.6, 0.0]);
        // The reference only bets, and the profile never bets: the
        // reference is played.
        let never = Profile::new(1.0, 0.0, 1.0).unwrap();
        close(
            &never.apply(&actions, &[0.0, 1.0, 0.0], &made),
            &[0.0, 1.0, 0.0],
        );
        // The same for a fold as the only action taken.
        let never = Profile::new(0.0, 1.0, 1.0).unwrap();
        close(
            &never.apply(&[Action::Fold, Action::Call], &[1.0, 0.0], &made),
            &[1.0, 0.0],
        );
    }

    #[test]
    fn factors_are_checked_and_the_named_profiles_differ_in_one_factor() {
        for factors in [
            (-0.1, 1.0, 1.0),
            (1.0, f64::NAN, 1.0),
            (1.0, 1.0, f64::INFINITY),
        ] {
            assert_eq!(
                Profile::new(factors.0, factors.1, factors.2),
                Err(ProfileError)
            );
        }
        assert!(ProfileError.to_string().contains("factor"));
        let reference = Profile::reference();
        assert_eq!(
            (reference.fold(), reference.aggression(), reference.bluff()),
            (1.0, 1.0, 1.0)
        );
        assert!(Profile::tight().fold() > 1.0 && Profile::loose().fold() < 1.0);
        assert!(Profile::aggressive().aggression() > 1.0 && Profile::passive().aggression() < 1.0);
        assert!(Profile::honest().bluff() < 1.0);
    }

    #[test]
    fn before_the_flop_folds_and_raises_are_scaled() {
        let actions = [
            PreflopAction::Fold,
            PreflopAction::Call,
            PreflopAction::Raise(750),
        ];
        let reference = [0.5, 0.3, 0.2];
        close(
            &Profile::reference().apply_preflop(&actions, &reference),
            &reference,
        );
        let tight = Profile::new(2.0, 1.0, 1.0).unwrap();
        close(
            &tight.apply_preflop(&actions, &reference),
            &[1.0 / 1.5, 0.3 / 1.5, 0.2 / 1.5],
        );
        let passive = Profile::new(1.0, 0.5, 0.0).unwrap();
        // The factor for bluffs is not used before the flop.
        close(
            &passive.apply_preflop(&actions, &reference),
            &[0.5 / 0.9, 0.3 / 0.9, 0.1 / 0.9],
        );
        let all_in = [PreflopAction::Check, PreflopAction::AllIn(2_000)];
        let aggressive = Profile::new(1.0, 3.0, 1.0).unwrap();
        close(
            &aggressive.apply_preflop(&all_in, &[0.5, 0.5]),
            &[0.25, 0.75],
        );
    }
}
