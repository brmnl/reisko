use reisko_ranges::HandClass;
use reisko_tree::Position;
use reisko_values::class_index;

use crate::library::{Library, StudyError};
use crate::values::RootValues;

const CLASSES: usize = HandClass::COUNT;

/// The number of strategically distinct flops.
const DISTINCT_FLOPS: usize = 1_755;

/// How the flops of a pack were chosen: a number of flops drawn at random
/// from a set of flops, each flop of the set with the same chance and no
/// flop twice.
///
/// The set is a set of strategically distinct flops, as a job lists them.
/// The usual set is all 1,755 of them.
///
/// # Examples
///
/// ```
/// use reisko_study::FlopSample;
///
/// let sample = FlopSample::new(40, 1_755).ok_or("a sample")?;
/// assert_eq!((sample.drawn(), sample.population()), (40, 1_755));
/// assert!(!sample.is_complete());
/// assert!(FlopSample::all().is_complete());
/// // A sample is not larger than its set, and not empty.
/// assert!(FlopSample::new(3, 2).is_none() && FlopSample::new(0, 2).is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FlopSample {
    drawn: usize,
    population: usize,
}

impl FlopSample {
    /// The smallest number of flops of a sample whose standard errors are
    /// of about the right size.
    ///
    /// The error of a sample is estimated from the same flops as the
    /// value, and with few flops that estimate is too small. In a test
    /// with samples from a set of 45 solved flops, the share of the class
    /// values within one, two and three stated errors of the value of all
    /// 45 flops was 63, 93 and 99 percent with 25 flops, 66, 90 and 96
    /// percent with 10 flops, 60, 82 and 92 percent with 5 flops, and 38, 55
    /// and 63 percent with 2 flops. A normal error gives 68, 95 and 99.7
    /// percent.
    pub const RELIABLE: usize = 10;

    /// Creates a sample of `drawn` flops from a set of `population` flops,
    /// or returns `None` if the sample is empty or larger than the set.
    #[must_use]
    pub const fn new(drawn: usize, population: usize) -> Option<FlopSample> {
        if drawn == 0 || drawn > population {
            None
        } else {
            Some(FlopSample { drawn, population })
        }
    }

    /// Returns the sample that holds every one of the 1,755 strategically
    /// distinct flops. It has no sampling error.
    #[must_use]
    pub const fn all() -> FlopSample {
        FlopSample {
            drawn: DISTINCT_FLOPS,
            population: DISTINCT_FLOPS,
        }
    }

    /// Returns the number of flops that were drawn.
    #[must_use]
    pub const fn drawn(&self) -> usize {
        self.drawn
    }

    /// Returns the number of flops of the set that the flops were drawn
    /// from.
    #[must_use]
    pub const fn population(&self) -> usize {
        self.population
    }

    /// Returns `true` if the sample holds every flop of its set.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.drawn == self.population
    }

    /// Returns `true` if the sample is too small for the standard errors
    /// of [`ClassValues`] to be relied on: it has fewer than
    /// [`FlopSample::RELIABLE`] flops and does not hold every flop of its
    /// set. The standard errors of such a sample are too small.
    #[must_use]
    pub const fn is_small(&self) -> bool {
        !self.is_complete() && self.drawn < FlopSample::RELIABLE
    }
}

/// The value of every hand class of both players at the start of the flop,
/// from a pack that holds a sample of the flops, with the standard error
/// that the sample leaves.
///
/// # The value
///
/// The value of a class is the mean that [`Library::position_values`]
/// describes, over the flops of the pack: a hand on a flop counts with the
/// number of actual flops that the flop stands for, with its weight in the
/// range of the job, and with the weight of the hands of the other player
/// that fit it and the flop. The values are in the chips of the job.
///
/// # The standard error
///
/// The value is a ratio of two sums over the flops of the sample: the
/// weighted values and the weights. Its standard error is that of a ratio
/// estimator for a simple random sample without replacement:
///
/// `(1 - n / N) * n / (n - 1) * sum((y - value * x)^2) / sum(x)^2`
///
/// is its square, where `n` flops were drawn from `N`, and `y` and `x` are
/// the two sums of one flop. A flop of the sample on which the class has no
/// hand counts with `x = 0`: such flops are a part of `n` also if the pack
/// does not hold them.
///
/// The error is 0 only for a sample that holds every flop of its set. It is
/// not stated, `None`, where a sample that leaves flops out shows no
/// spread: for a sample of one flop, for a hand class that has hands on
/// fewer than two flops of the sample, and for a hand class whose flops
/// leave no spread around its value, as with the same value on each of
/// them. The formula gives 0 in the last case, or a number such as
/// `1e-17` that comes from the rounding of the sums, and either would say
/// that the value is that of all flops. [`ClassValues::unstated`] lists
/// these classes.
///
/// A flop shows a spread if its weighted sum `y` is further from
/// `value * x` than 2^-40 of the size of the two, `|y| + |value * x|`.
/// That is about `9.1e-13`. A spread below it cannot be told from
/// rounding. An error is stated if at least one flop shows a spread, also
/// a flop with little weight.
///
/// The error is an estimate from the same flops as the value. With few
/// flops it is too small: see [`FlopSample::RELIABLE`] and
/// [`FlopSample::is_small`]. A ratio of sums also has a bias of the order
/// of `1 / n` that the error does not count.
///
/// The error states how far the value of the sample is from the value of
/// all flops of the set, for the strategies of the pack. It says nothing
/// about how far these strategies are from an equilibrium.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassValues {
    values: [Vec<Option<f64>>; 2],
    errors: [Vec<Option<f64>>; 2],
    shares: [Vec<f64>; 2],
    pot: f64,
    stack: f64,
    flops: usize,
    sample: FlopSample,
}

impl ClassValues {
    /// Returns the value of a hand class of a player in the chips of the
    /// job, or `None` if the pack has no value for it.
    #[must_use]
    pub fn value(&self, position: Position, class: HandClass) -> Option<f64> {
        self.values[position.index()][class_index(class)]
    }

    /// Returns the value of every hand class of a player, in the order of
    /// [`HandClass::all`].
    #[must_use]
    pub fn values(&self, position: Position) -> &[Option<f64>] {
        &self.values[position.index()]
    }

    /// Returns the standard error of the value of a hand class of a player
    /// in the chips of the job, or `None` if the pack has no value for the
    /// class or the sample shows no spread for it: see [`ClassValues`]. An
    /// error of a sample that leaves flops out is above 0.
    #[must_use]
    pub fn standard_error(&self, position: Position, class: HandClass) -> Option<f64> {
        self.errors[position.index()][class_index(class)]
    }

    /// Returns the standard error of the value of every hand class of a
    /// player, in the order of [`HandClass::all`].
    #[must_use]
    pub fn standard_errors(&self, position: Position) -> &[Option<f64>] {
        &self.errors[position.index()]
    }

    /// Returns the share of the deals of a player in which the player
    /// holds a hand of the class, over the flops of the pack. The shares of
    /// a player sum to one.
    #[must_use]
    pub fn share(&self, position: Position, class: HandClass) -> f64 {
        self.shares[position.index()][class_index(class)]
    }

    /// Returns the hand classes of a player that the pack has a value for
    /// and no standard error: every such class for a sample of one flop of
    /// several, and otherwise the classes with hands on fewer than two
    /// flops of the sample and the classes whose flops leave no spread
    /// around their value.
    #[must_use]
    pub fn unstated(&self, position: Position) -> Vec<HandClass> {
        HandClass::all()
            .into_iter()
            .filter(|class| {
                self.value(position, *class).is_some()
                    && self.standard_error(position, *class).is_none()
            })
            .collect()
    }

    /// Returns the largest standard error of a hand class of a player, or
    /// `None` if no class has one.
    #[must_use]
    pub fn largest_error(&self, position: Position) -> Option<f64> {
        self.errors[position.index()]
            .iter()
            .flatten()
            .copied()
            .reduce(f64::max)
    }

    /// Returns the mean standard error of the hand classes of a player,
    /// each class with its share of the deals, or `None` if no class has
    /// an error.
    #[must_use]
    pub fn mean_error(&self, position: Position) -> Option<f64> {
        let (mut sum, mut shares) = (0.0, 0.0);
        for (error, share) in self.errors[position.index()]
            .iter()
            .zip(&self.shares[position.index()])
        {
            if let Some(error) = error {
                sum += error * share;
                shares += share;
            }
        }
        (shares > 0.0).then(|| sum / shares)
    }

    /// Returns the pot of the job at the start of the flop, in chips.
    #[must_use]
    pub const fn pot(&self) -> f64 {
        self.pot
    }

    /// Returns the stack of the job at the start of the flop, in chips.
    #[must_use]
    pub const fn stack(&self) -> f64 {
        self.stack
    }

    /// Returns the number of flops of the pack that the values come from.
    #[must_use]
    pub const fn flops(&self) -> usize {
        self.flops
    }

    /// Returns how the flops were chosen.
    #[must_use]
    pub const fn sample(&self) -> FlopSample {
        self.sample
    }
}

impl Library {
    /// Reads the value of every hand class of both players at the start of
    /// the flop from a pack that holds a sample of the flops, with the
    /// standard error of each value. See [`ClassValues`].
    ///
    /// `sample` says how the flops of the pack were chosen. The pack may
    /// hold fewer flops than were drawn: a flop on which a range of the
    /// job has no hands cannot be solved, and it counts with no weight.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Sample`] if the pack holds more flops than
    /// the sample has, and the errors of [`Library::root_values`].
    pub fn class_values(&self, sample: FlopSample) -> Result<ClassValues, StudyError> {
        let mut flops: Vec<[Vec<(f64, f64)>; 2]> = Vec::new();
        for (flop, stands_for) in self.flops() {
            let RootValues::Covered(values) = self.root_values(flop)? else {
                continue;
            };
            let mut sums = [vec![(0.0, 0.0); CLASSES], vec![(0.0, 0.0); CLASSES]];
            self.add_flop(&values, f64::from(stands_for), &mut sums);
            flops.push(sums);
        }
        if flops.len() > sample.drawn() {
            return Err(StudyError::Sample {
                held: flops.len(),
                drawn: sample.drawn(),
            });
        }
        let mut values = [vec![None; CLASSES], vec![None; CLASSES]];
        let mut errors = [vec![None; CLASSES], vec![None; CLASSES]];
        let mut shares = [vec![0.0; CLASSES], vec![0.0; CLASSES]];
        for player in 0..2 {
            for class in 0..CLASSES {
                let (mut sum, mut weight) = (0.0, 0.0);
                for flop in &flops {
                    sum += flop[player][class].0;
                    weight += flop[player][class].1;
                }
                shares[player][class] = weight;
                if weight <= 0.0 {
                    continue;
                }
                let value = sum / weight;
                values[player][class] = Some(value);
                let sums = flops.iter().map(|flop| flop[player][class]);
                errors[player][class] = error_of(sample, (value, weight), sums);
            }
            let total: f64 = shares[player].iter().sum();
            if total > 0.0 {
                for share in &mut shares[player] {
                    *share /= total;
                }
            }
        }
        let config = self.job().tree().config();
        Ok(ClassValues {
            values,
            errors,
            shares,
            pot: f64::from(config.starting_pot()),
            stack: f64::from(config.effective_stack()),
            flops: flops.len(),
            sample,
        })
    }
}

/// The largest distance of the weighted sum of a flop from the value times
/// the weight of the flop that counts as no spread, as a share of the size
/// of the two numbers: 2^-40, about `9.1e-13`. See [`error_of`].
const NO_SPREAD: f64 = 9.094_947_017_729_282e-13;

/// Returns the standard error of the value of a hand class, or `None` if
/// the sample shows no spread for it.
///
/// `value` and `weight` are the value of the class and the sum of its
/// weights over the flops of the pack. `flops` holds the two sums of the
/// class for every flop of the pack: the weighted values `y` and the
/// weights `x`.
///
/// A sample that holds every flop has the error 0. In any other sample an
/// error is stated only if a flop shows a spread and the error is above 0.
/// An error of 0 would say that the value is that of all flops.
///
/// # Where a spread starts
///
/// The distance of a flop is `y - value * x`. With the same value on every
/// flop it is 0 in exact numbers, and the formula gives 0. In 64-bit
/// numbers the sums are rounded, so the distance can be a few units in the
/// last place of `y`, and the formula then gives an error such as `1e-17`.
/// That says the same wrong thing as 0. So a flop shows a spread only if
/// its distance is above [`NO_SPREAD`] times `|y| + |value * x|`, the size
/// of the two numbers whose difference it is.
///
/// The threshold is relative, because the rounding of a sum grows with the
/// sum. It is 2^-40 for this reason: a sum of `n` numbers of one sign is
/// off by less than `n * 2^-53` of its size. The two sums of a flop add at
/// most 12 hands of a class, each with one rounded product, and the value
/// divides two sums over at most 1,755 flops. That is less than 1,800
/// rounded steps, so the distance of a flop without a spread is below
/// `1,800 * 2^-53`, about `2.0e-13` of the size. The threshold is more than
/// four times that. A spread below it cannot be told from rounding.
///
/// A class with hands on one flop of the sample shows no spread by the
/// same rule: its one sum is the value times its weight up to rounding. So
/// the flops with hands are not counted apart.
///
/// The rule looks at every flop by itself and not at the sum of the
/// squares. A flop with little weight whose value is off by more than the
/// threshold is a spread, and its error is stated however small it is.
/// The squares are summed as before, so a stated error keeps its bits.
fn error_of(
    sample: FlopSample,
    (value, weight): (f64, f64),
    flops: impl Iterator<Item = (f64, f64)>,
) -> Option<f64> {
    let factor = variance_factor(sample)?;
    let (mut squares, mut spread) = (0.0, false);
    for (sum, weight) in flops {
        let expected = value * weight;
        let distance = sum - expected;
        squares += distance * distance;
        spread |= distance.abs() > NO_SPREAD * (sum.abs() + expected.abs());
    }
    let error = (factor * squares).sqrt() / weight;
    (sample.is_complete() || (spread && error > 0.0)).then_some(error)
}

/// Returns the factor of the squared error of a sample: the correction for
/// a sample without replacement times `n / (n - 1)`. It is 0 for a sample
/// that holds every flop, and `None` for a sample of one flop of several.
fn variance_factor(sample: FlopSample) -> Option<f64> {
    if sample.is_complete() {
        return Some(0.0);
    }
    if sample.drawn() < 2 {
        return None;
    }
    let count = |number: usize| f64::from(u32::try_from(number).unwrap_or(u32::MAX));
    let (drawn, population) = (count(sample.drawn()), count(sample.population()));
    Some((1.0 - drawn / population) * drawn / (drawn - 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_factor_of_the_error_follows_the_sample() {
        assert_eq!(variance_factor(FlopSample::all()), Some(0.0));
        let one = FlopSample::new(1, 1).unwrap();
        assert_eq!(variance_factor(one), Some(0.0));
        assert_eq!(variance_factor(FlopSample::new(1, 9).unwrap()), None);
        // Five of ten flops: half of the set is left out, and five flops
        // give four degrees of freedom.
        let half = variance_factor(FlopSample::new(5, 10).unwrap()).unwrap();
        assert!((half - 0.5 * 5.0 / 4.0).abs() < 1e-15);
        assert_eq!(FlopSample::new(11, 10), None);
        assert_eq!(FlopSample::new(0, 10), None);
    }

    #[test]
    fn a_sample_that_leaves_flops_out_states_no_error_of_zero() {
        let sample = FlopSample::new(4, 10).unwrap();
        let complete = FlopSample::new(4, 4).unwrap();
        // The value 2 on two flops with the weights 1 and 3, and no hand
        // on the two other flops of the sample: every flop is at the value,
        // and the formula gives 0.
        let same = [(2.0, 1.0), (6.0, 3.0), (0.0, 0.0), (0.0, 0.0)];
        let (value, weight) = (8.0 / 4.0, 4.0);
        assert_eq!(error_of(sample, (value, weight), same.into_iter()), None);
        // Every flop of the set: the value is that of all flops.
        let exact = error_of(complete, (value, weight), same.into_iter());
        assert_eq!(exact, Some(0.0));
        // Hands on one flop only show no spread either.
        let once = [(2.0, 1.0), (0.0, 0.0)];
        assert_eq!(error_of(sample, (2.0, 1.0), once.into_iter()), None);
        assert_eq!(error_of(complete, (2.0, 1.0), once.into_iter()), Some(0.0));
        // The values 1 and 3 with the weight 1 each: the value is 2, the
        // squared distances sum to 2, and the factor of 4 flops of 10 is
        // 0.6 * 4 / 3 = 0.8.
        let spread = [(1.0, 1.0), (3.0, 1.0), (0.0, 0.0), (0.0, 0.0)];
        let stated = error_of(sample, (2.0, 2.0), spread.into_iter()).unwrap();
        assert!((stated - f64::sqrt(0.8 * 2.0) / 2.0).abs() < 1e-15);
        // One flop of several has no error at all.
        let single = FlopSample::new(1, 9).unwrap();
        assert_eq!(error_of(single, (2.0, 1.0), once.into_iter()), None);
    }

    /// Returns the error of a class from the two sums of its flops, with
    /// the value and the weight that `class_values` computes from them.
    fn error_from(sample: FlopSample, flops: &[(f64, f64)]) -> Option<f64> {
        let (mut sum, mut weight) = (0.0, 0.0);
        for flop in flops {
            sum += flop.0;
            weight += flop.1;
        }
        error_of(sample, (sum / weight, weight), flops.iter().copied())
    }

    /// Returns what the formula gives without the rule for a spread.
    fn formula(sample: FlopSample, flops: &[(f64, f64)]) -> f64 {
        let weight: f64 = flops.iter().map(|flop| flop.1).sum();
        let value = flops.iter().map(|flop| flop.0).sum::<f64>() / weight;
        let squares: f64 = flops
            .iter()
            .map(|(sum, weight)| (sum - value * weight) * (sum - value * weight))
            .sum();
        (variance_factor(sample).unwrap() * squares).sqrt() / weight
    }

    #[test]
    fn the_same_value_with_rounded_sums_shows_no_spread() {
        assert_eq!(NO_SPREAD, 0.5_f64.powi(40));
        let sample = FlopSample::new(2, 45).unwrap();
        // The value 0.1 with the weights 1.5 and 4.5, and the value 2.7
        // with the weights 0.1 and 0.7. The products are rounded, and the
        // formula gives an error that is not 0 and that only the rounding
        // made.
        let tenth = [(0.1 * 1.5, 1.5), (0.1 * 4.5, 4.5)];
        let other = [(2.7 * 0.1, 0.1), (2.7 * 0.7, 0.7)];
        assert_eq!(formula(sample, &tenth), 1.279_004_146_625_204_3e-17);
        assert_eq!(formula(sample, &other), 7.733_745_818_426_272e-16);
        assert_eq!(error_from(sample, &tenth), None);
        assert_eq!(error_from(sample, &other), None);
        // With every flop of the set, both have the error of the formula
        // for all flops: 0.
        let complete = FlopSample::new(2, 2).unwrap();
        assert_eq!(error_from(complete, &tenth), Some(0.0));
        // Hands on one flop of the sample, with a sum that is rounded.
        let once = [(0.1 * 1.5, 1.5), (0.0, 0.0)];
        assert_eq!(error_from(sample, &once), None);
        let alone = [(2.7 * 0.7, 0.7)];
        assert_eq!(error_from(sample, &alone), None);
        // The same value on many flops with uneven weights.
        let many: Vec<(f64, f64)> = (1..=40_u8)
            .map(|flop| f64::from(flop) / 7.0)
            .map(|weight| (0.3 * weight, weight))
            .collect();
        let forty = FlopSample::new(40, 1_755).unwrap();
        assert!(formula(forty, &many) > 0.0);
        assert_eq!(error_from(forty, &many), None);
    }

    #[test]
    fn a_small_real_spread_is_stated() {
        let sample = FlopSample::new(2, 45).unwrap();
        // Two flops with the weight 1 and values that differ by 2^-37:
        // each is 2^-38 from their mean, which is 2^-39 of the size of the
        // two numbers and so twice the threshold. The error is the one of
        // the formula, bit for bit.
        let step = 0.5_f64.powi(37);
        let above = [(1.0, 1.0), (1.0 + step, 1.0)];
        let stated = error_from(sample, &above).unwrap();
        assert_eq!(stated.to_bits(), formula(sample, &above).to_bits());
        let factor = (1.0 - 2.0 / 45.0) * 2.0;
        let expected = (factor * 2.0 * (step / 2.0) * (step / 2.0)).sqrt() / 2.0;
        assert!(
            (stated / expected - 1.0).abs() < 1e-9,
            "{stated} {expected}"
        );
        // A difference of 2^-39 is half the threshold from the mean.
        let below = [(1.0, 1.0), (1.0 + step / 4.0, 1.0)];
        assert!(formula(sample, &below) > 0.0);
        assert_eq!(error_from(sample, &below), None);
        // The threshold follows the size of the values: the same flops
        // with values 2^20 times as large and as small. A power of two
        // scales every number without rounding.
        for scale in [1_048_576.0, 1.0 / 1_048_576.0] {
            let scaled = above.map(|(sum, weight)| (sum * scale, weight));
            assert_eq!(error_from(sample, &scaled), Some(stated * scale));
            let scaled = below.map(|(sum, weight)| (sum * scale, weight));
            assert!(formula(sample, &scaled) > 0.0);
            assert_eq!(error_from(sample, &scaled), None);
        }
        // A flop with little weight whose value is off counts, next to two
        // heavy flops with the same value. Its squared distance is a part
        // in 10^24 of the squared sums, and the spread is not lost.
        let three = FlopSample::new(3, 45).unwrap();
        let light = [(2e6, 1e6), (2e6, 1e6), (3e-6, 1e-6)];
        let found = error_from(three, &light).unwrap();
        assert_eq!(found.to_bits(), formula(three, &light).to_bits());
        assert!(found > 0.0 && found < 1e-12, "{found}");
        // Without the light flop, the two heavy flops show none.
        assert_eq!(error_from(sample, &light[..2]), None);
        // The usual case is far from the threshold and keeps its bits.
        let usual = [(1.0, 1.0), (3.0, 1.0)];
        let found = error_from(sample, &usual).unwrap();
        assert_eq!(found.to_bits(), formula(sample, &usual).to_bits());
    }
}
