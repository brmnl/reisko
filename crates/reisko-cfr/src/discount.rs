use crate::CfrError;

/// The discounting scheme of Discounted CFR.
///
/// After iteration `t`, accumulated positive regrets are multiplied by
/// `t^alpha / (t^alpha + 1)`, accumulated negative regrets by
/// `t^beta / (t^beta + 1)`, and the sums of the average strategy by
/// `(t / (t + 1))^gamma`. An infinite `alpha` or `beta` leaves the regrets as
/// they are, and a `beta` of negative infinity resets negative regrets to
/// zero.
///
/// The scheme is from N. Brown and T. Sandholm, "Solving Imperfect-Information
/// Games via Discounted Regret Minimization", AAAI 2019.
///
/// # Examples
///
/// ```
/// use reisko_cfr::Discount;
///
/// // The parameters recommended in the paper, and the default.
/// assert_eq!(Discount::dcfr(), Discount::default());
/// assert_eq!(Discount::dcfr().alpha(), 1.5);
///
/// let linear = Discount::new(1.0, 1.0, 1.0)?;
/// assert_eq!(linear.gamma(), 1.0);
/// # Ok::<(), reisko_cfr::CfrError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Discount {
    alpha: f64,
    beta: f64,
    gamma: f64,
}

impl Discount {
    /// Builds a discounting scheme from its three parameters.
    ///
    /// # Errors
    ///
    /// Returns [`CfrError::InvalidDiscount`] if a parameter is not a number,
    /// if `alpha` is negative infinity, or if `gamma` is negative or
    /// infinite.
    pub fn new(alpha: f64, beta: f64, gamma: f64) -> Result<Discount, CfrError> {
        let valid = !alpha.is_nan()
            && alpha != f64::NEG_INFINITY
            && !beta.is_nan()
            && gamma.is_finite()
            && gamma >= 0.0;
        if valid {
            Ok(Discount { alpha, beta, gamma })
        } else {
            Err(CfrError::InvalidDiscount)
        }
    }

    /// Discounted CFR with the recommended parameters: `alpha` 1.5, `beta` 0
    /// and `gamma` 2.
    #[must_use]
    pub const fn dcfr() -> Discount {
        Discount {
            alpha: 1.5,
            beta: 0.0,
            gamma: 2.0,
        }
    }

    /// Plain CFR: no discounting, and every iteration counts the same in the
    /// average strategy.
    #[must_use]
    pub const fn cfr() -> Discount {
        Discount {
            alpha: f64::INFINITY,
            beta: f64::INFINITY,
            gamma: 0.0,
        }
    }

    /// CFR+: negative regrets are reset to zero, and iteration `t` counts
    /// `t` times in the average strategy.
    #[must_use]
    pub const fn cfr_plus() -> Discount {
        Discount {
            alpha: f64::INFINITY,
            beta: f64::NEG_INFINITY,
            gamma: 1.0,
        }
    }

    /// Returns the exponent for positive regrets.
    #[must_use]
    pub const fn alpha(&self) -> f64 {
        self.alpha
    }

    /// Returns the exponent for negative regrets.
    #[must_use]
    pub const fn beta(&self) -> f64 {
        self.beta
    }

    /// Returns the exponent for the average strategy.
    #[must_use]
    pub const fn gamma(&self) -> f64 {
        self.gamma
    }

    /// Returns the factors to apply after the given iteration. Iterations are
    /// counted from 1.
    ///
    /// The iteration is a float so that a solver can keep it without
    /// converting an integer on every call.
    #[must_use]
    pub fn factors(&self, iteration: f64) -> DiscountFactors {
        DiscountFactors {
            positive: regret_factor(iteration, self.alpha),
            negative: regret_factor(iteration, self.beta),
            strategy: (iteration / (iteration + 1.0)).powf(self.gamma),
        }
    }
}

/// The factors that a [`Discount`] applies after one iteration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiscountFactors {
    /// The factor for accumulated positive regrets.
    pub positive: f64,
    /// The factor for accumulated negative regrets.
    pub negative: f64,
    /// The factor for the sums of the average strategy.
    pub strategy: f64,
}

/// The default is [`Discount::dcfr`].
impl Default for Discount {
    fn default() -> Discount {
        Discount::dcfr()
    }
}

/// Returns `t^exponent / (t^exponent + 1)` with its limits for infinite
/// exponents.
fn regret_factor(t: f64, exponent: f64) -> f64 {
    if exponent == f64::INFINITY {
        1.0
    } else if exponent == f64::NEG_INFINITY {
        0.0
    } else {
        let power = t.powf(exponent);
        if power.is_finite() {
            power / (power + 1.0)
        } else {
            1.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn dcfr_factors_follow_the_formulas() {
        let DiscountFactors {
            positive,
            negative,
            strategy,
        } = Discount::dcfr().factors(4.0);
        // 4^1.5 = 8, so 8 / 9. 4^0 = 1, so 1 / 2. (4 / 5)^2 = 0.64.
        assert!(close(positive, 8.0 / 9.0));
        assert!(close(negative, 0.5));
        assert!(close(strategy, 0.64));
    }

    #[test]
    fn plain_cfr_does_not_discount() {
        for t in [1.0, 10.0, 1e9] {
            assert_eq!(
                Discount::cfr().factors(t),
                DiscountFactors {
                    positive: 1.0,
                    negative: 1.0,
                    strategy: 1.0
                }
            );
        }
    }

    #[test]
    fn cfr_plus_resets_negative_regrets_and_weights_linearly() {
        let DiscountFactors {
            positive,
            negative,
            strategy,
        } = Discount::cfr_plus().factors(3.0);
        assert!(close(positive, 1.0));
        assert!(close(negative, 0.0));
        assert!(close(strategy, 0.75));
    }

    #[test]
    fn large_iteration_counts_stay_finite() {
        let DiscountFactors {
            positive,
            negative,
            strategy,
        } = Discount::dcfr().factors(1e300);
        assert!(close(positive, 1.0));
        assert!(close(negative, 0.5));
        assert!(strategy > 0.0 && strategy <= 1.0);
    }

    #[test]
    fn invalid_parameters_are_rejected() {
        assert!(Discount::new(1.5, 0.0, 2.0).is_ok());
        assert!(Discount::new(f64::INFINITY, f64::NEG_INFINITY, 1.0).is_ok());
        for (alpha, beta, gamma) in [
            (f64::NAN, 0.0, 2.0),
            (1.5, f64::NAN, 2.0),
            (1.5, 0.0, f64::NAN),
            (f64::NEG_INFINITY, 0.0, 2.0),
            (1.5, 0.0, -1.0),
            (1.5, 0.0, f64::INFINITY),
        ] {
            assert_eq!(
                Discount::new(alpha, beta, gamma),
                Err(CfrError::InvalidDiscount)
            );
        }
    }
}
