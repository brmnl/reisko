use crate::Solver;

/// The settings of [`Solver::solve`]: when a solve stops.
///
/// A solve stops when the exploitability of the average strategy is at most
/// the target, or when the solver has run the largest number of iterations,
/// whichever comes first. The target is a share of the starting pot.
///
/// The defaults are a target of 0.3 percent of the pot, at most 1,000
/// iterations and predicted checks of the exploitability.
///
/// # When the exploitability is checked
///
/// A check computes an exact best response with 64-bit numbers, which costs
/// about as much as one and a half iterations. There are two schedules.
///
/// - Predicted checks, the default. A new solve is checked at its start
///   and after 10 iterations. Every check predicts the next one: after a
///   check at iteration `t` that finds an exploitability `e` above the
///   target, the next check is at `t * sqrt(e / target)`, rounded up to a
///   multiple of 10 and at least 10 iterations later. This is where the
///   target is reached if the exploitability falls with the square of the
///   number of iterations. It usually falls more slowly, so the checks come
///   closer together toward the end, and the last ones are 10 iterations
///   apart. A solve needs a handful of checks. If the exploitability falls
///   faster than predicted, the solve runs past the first multiple of 10
///   at which the target is reached, and stops at the next check. Small
///   games, whose exploitability falls in steps toward a tight target, can
///   end some tens of iterations later this way. A fixed interval of 10
///   iterations does not.
/// - A fixed interval, set with [`SolveOptions::with_check_interval`]: a
///   check at every multiple of the interval.
///
/// Both schedules also check at the iteration limit. See
/// [`Solver::solve`].
///
/// # Examples
///
/// ```
/// use reisko_postflop::SolveOptions;
///
/// let options = SolveOptions::new();
/// assert_eq!(options.target(), 0.003);
/// assert_eq!(options.max_iterations(), 1_000);
/// assert!(options.predicts_checks());
/// assert_eq!(options.check_interval(), 10);
///
/// // Half a percent of the pot and at most 200 iterations.
/// let quick = SolveOptions::new().with_target(0.005).with_max_iterations(200);
/// assert_eq!(quick.target(), 0.005);
///
/// // A check every 25 iterations.
/// let fixed = SolveOptions::new().with_check_interval(25);
/// assert!(!fixed.predicts_checks());
/// assert_eq!(fixed.check_interval(), 25);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveOptions {
    target: f64,
    max_iterations: u64,
    check_interval: u64,
    predicted: bool,
}

/// The step of the predicted checks: every predicted check is at a multiple
/// of this number of iterations.
const STEP: u32 = 10;

impl SolveOptions {
    /// Creates the default settings.
    #[must_use]
    pub const fn new() -> SolveOptions {
        SolveOptions {
            target: 0.003,
            max_iterations: 1_000,
            check_interval: 10,
            predicted: true,
        }
    }

    /// Sets the target exploitability as a share of the starting pot. A
    /// value of 0.003 is 0.3 percent of the pot.
    ///
    /// With a target that cannot be reached, such as a negative number, the
    /// solve runs to the iteration limit.
    #[must_use]
    pub const fn with_target(mut self, target: f64) -> SolveOptions {
        self.target = target;
        self
    }

    /// Sets the largest number of iterations. It counts all iterations of
    /// the solver, including those from earlier calls.
    #[must_use]
    pub const fn with_max_iterations(mut self, max_iterations: u64) -> SolveOptions {
        self.max_iterations = max_iterations;
        self
    }

    /// Sets a fixed interval of the checks: the exploitability is computed
    /// at every multiple of this number of iterations, in place of the
    /// predicted checks. A value of 0 is treated as 1.
    ///
    /// A check costs about as much as one and a half iterations. A short
    /// interval stops closer to the target, and a long interval spends less
    /// time on checks.
    #[must_use]
    pub const fn with_check_interval(mut self, check_interval: u64) -> SolveOptions {
        self.check_interval = check_interval;
        self.predicted = false;
        self
    }

    /// Sets the predicted checks, which are the default: every check of the
    /// exploitability predicts where the next one is due. See
    /// [`SolveOptions`].
    #[must_use]
    pub const fn with_predicted_checks(mut self) -> SolveOptions {
        self.check_interval = 10;
        self.predicted = true;
        self
    }

    /// Returns the target exploitability as a share of the starting pot.
    #[must_use]
    pub const fn target(&self) -> f64 {
        self.target
    }

    /// Returns the largest number of iterations.
    #[must_use]
    pub const fn max_iterations(&self) -> u64 {
        self.max_iterations
    }

    /// Returns the step of the checks. With a fixed interval the
    /// exploitability is computed at every multiple of it. Predicted
    /// checks are at some of the multiples of 10.
    #[must_use]
    pub const fn check_interval(&self) -> u64 {
        self.check_interval
    }

    /// Returns `true` if the checks of the exploitability are predicted,
    /// and `false` if they have a fixed interval.
    #[must_use]
    pub const fn predicts_checks(&self) -> bool {
        self.predicted
    }
}

/// The default settings are those of [`SolveOptions::new`].
impl Default for SolveOptions {
    fn default() -> SolveOptions {
        SolveOptions::new()
    }
}

/// What [`Solver::solve`] reached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveReport {
    iterations: u64,
    values: [f64; 2],
    gains: [f64; 2],
    pot: f64,
    converged: bool,
    stopped: bool,
}

impl SolveReport {
    /// Returns the total number of iterations the solver has run.
    #[must_use]
    pub const fn iterations(&self) -> u64 {
        self.iterations
    }

    /// Returns the expected result of each player in chips under the
    /// average strategy, the player out of position first. See
    /// [`Solver::values`].
    #[must_use]
    pub const fn values(&self) -> [f64; 2] {
        self.values
    }

    /// Returns what each player gains in chips by switching to a best
    /// response. See [`Solver::gains`].
    #[must_use]
    pub const fn gains(&self) -> [f64; 2] {
        self.gains
    }

    /// Returns the exploitability that was reached, in chips. See
    /// [`Solver::exploitability`].
    #[must_use]
    pub fn exploitability(&self) -> f64 {
        f64::midpoint(self.gains[0], self.gains[1])
    }

    /// Returns the exploitability that was reached as a share of the
    /// starting pot.
    #[must_use]
    pub fn exploitability_share(&self) -> f64 {
        self.exploitability() / self.pot
    }

    /// Returns `true` if the target exploitability was reached.
    #[must_use]
    pub const fn converged(&self) -> bool {
        self.converged
    }

    /// Returns `true` if the caller's check stopped the solve before a
    /// stopping rule of the options applied. See [`Solver::solve_until`].
    #[must_use]
    pub const fn stopped(&self) -> bool {
        self.stopped
    }
}

impl Solver {
    /// Runs iterations until a stopping rule of the options applies, and
    /// reports what was reached.
    ///
    /// The exploitability is computed with an exact best response at the
    /// checks of the schedule of the options, which include the start of a
    /// new solve, and at the iteration limit. See [`SolveOptions`] for the
    /// two schedules. The solve stops at the first check that finds the
    /// exploitability at or below the target, or at the iteration limit. A
    /// call on a solver that has run a number of iterations between two
    /// checks goes on to the next check before it looks. The report always
    /// states the exploitability that was reached.
    ///
    /// The solver remembers the last predicted check, so a later call goes
    /// on with the same schedule. A check at a limit or at a stop of the
    /// caller is not remembered, and neither is a check of a fixed
    /// interval. A solver that ran iterations outside of a solve, or whose
    /// decisions were locked or unlocked since the last check, is checked
    /// at the next multiple of 10.
    ///
    /// # Running in steps
    ///
    /// The solver does not read the clock, so a time limit is the caller's
    /// job: call `solve` again and again with a higher iteration limit and
    /// stop when the time is up. A call whose limit is not above
    /// [`Solver::iterations`] runs nothing and only reports.
    ///
    /// With a fixed interval, if every limit is a multiple of the interval,
    /// the checks happen at the same iterations as in a single call, so
    /// stepping does not change the result. With predicted checks, the
    /// steps check where a single call checks and at every limit. So they
    /// end where the single call ends, or at an earlier limit at which the
    /// target is reached already. [`Solver::solve_until`] stops a solve
    /// without this difference.
    ///
    /// The same subgame and settings give the same report and strategy on
    /// every run and machine, for every number of threads.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_cards::Card;
    /// use reisko_cfr::Discount;
    /// use reisko_postflop::{SolveOptions, Solver, Subgame};
    /// use reisko_tree::{BetTree, Street, TreeConfig};
    ///
    /// let hand = |codes: &str| -> Result<([Card; 2], f64), reisko_cards::ParseCardError> {
    ///     let cards = Card::parse_list(codes)?;
    ///     Ok(([cards[0], cards[1]], 1.0))
    /// };
    /// let subgame = Subgame::new(
    ///     &Card::parse_list("Ks 7d 4c 3h 2s")?,
    ///     &[hand("Kc Kd")?, hand("Ah Qh")?, hand("Qh Jh")?],
    ///     &[hand("Ad Kh")?, hand("7h 7c")?, hand("9h 8h")?],
    ///     BetTree::build(&TreeConfig::new(Street::River, 100, 200))?,
    /// )?;
    /// let mut solver = Solver::new(subgame, Discount::dcfr());
    ///
    /// let report = solver.solve(&SolveOptions::new());
    /// assert!(report.converged());
    /// assert!(report.exploitability_share() <= 0.003);
    /// assert_eq!(report.iterations(), solver.iterations());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn solve(&mut self, options: &SolveOptions) -> SolveReport {
        self.solve_until(options, |_| false)
    }

    /// Runs like [`Solver::solve`], and stops early when the caller says so.
    ///
    /// `stop` is asked before every iteration, with the number of iterations
    /// run so far. When it returns `true`, the solve ends at once and
    /// reports the exploitability that was reached, with
    /// [`SolveReport::stopped`] set.
    ///
    /// This is how a live solve gets a time limit or is canceled: the check
    /// compares the caller's clock with a deadline, or reads a flag that
    /// another thread sets. The solver itself reads no clock. One iteration
    /// is the longest time between two checks.
    ///
    /// A solve that was stopped can go on with another call with the same
    /// options. Its result then equals the result of a solve that was never
    /// stopped: the exploitability is compared with the target only at the
    /// checks of the schedule and at the limit, not where a call starts or
    /// stops. The report of a stopped solve still says whether the target
    /// was reached at the iteration where it stopped.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_cards::Card;
    /// use reisko_cfr::Discount;
    /// use reisko_postflop::{SolveOptions, Solver, Subgame};
    /// use reisko_tree::{BetTree, Street, TreeConfig};
    ///
    /// let hand = |codes: &str| -> Result<([Card; 2], f64), reisko_cards::ParseCardError> {
    ///     let cards = Card::parse_list(codes)?;
    ///     Ok(([cards[0], cards[1]], 1.0))
    /// };
    /// let subgame = Subgame::new(
    ///     &Card::parse_list("Ks 7d 4c 3h 2s")?,
    ///     &[hand("Kc Kd")?, hand("Ah Qh")?, hand("Qh Jh")?],
    ///     &[hand("Ad Kh")?, hand("7h 7c")?, hand("9h 8h")?],
    ///     BetTree::build(&TreeConfig::new(Street::River, 100, 200))?,
    /// )?;
    /// let mut solver = Solver::new(subgame, Discount::dcfr());
    ///
    /// // A budget of 25 iterations, however far the solve has come.
    /// let options = SolveOptions::new().with_target(0.0);
    /// let report = solver.solve_until(&options, |iterations| iterations >= 25);
    /// assert!(report.stopped());
    /// assert_eq!(report.iterations(), 25);
    /// assert!(report.exploitability() >= 0.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn solve_until(
        &mut self,
        options: &SolveOptions,
        stop: impl FnMut(u64) -> bool,
    ) -> SolveReport {
        self.solve_observed(options, stop, |_| {})
    }

    /// Runs like [`Solver::solve_until`], and tells `checked` the number of
    /// iterations at every check of the schedule and of the limit.
    fn solve_observed(
        &mut self,
        options: &SolveOptions,
        mut stop: impl FnMut(u64) -> bool,
        mut checked: impl FnMut(u64),
    ) -> SolveReport {
        let pot = self.subgame().starting_pot();
        let goal = options.target * pot;
        let report = |solver: &Solver, stopped: bool| {
            let (values, best) = solver.outcomes();
            let gains = [best[0] - values[0], best[1] - values[1]];
            SolveReport {
                iterations: solver.iterations(),
                values,
                gains,
                pot,
                converged: f64::midpoint(gains[0], gains[1]) <= goal,
                stopped,
            }
        };
        loop {
            // The exploitability is checked at the checks of the schedule
            // and at the limit, wherever an earlier call ended. A solve
            // that was stopped between two checks and goes on then ends
            // where a solve without the stop ends.
            let iterations = self.iterations();
            let scheduled = self.scheduled_check(options, goal);
            let due = scheduled == iterations;
            let reached = (due || iterations >= options.max_iterations).then(|| {
                checked(iterations);
                report(self, false)
            });
            if let Some(reached) = reached {
                if due && options.predicted {
                    // Only a check of the schedule moves the schedule. A
                    // check at a limit that the schedule does not have
                    // leaves it as it is.
                    self.checked = Some((iterations, reached.exploitability()));
                }
                if reached.converged || iterations >= options.max_iterations {
                    return reached;
                }
            }
            let next_check = if due {
                self.check_after(options, goal)
            } else {
                scheduled
            }
            .min(options.max_iterations);
            while self.iterations() < next_check {
                if stop(self.iterations()) {
                    // Nothing ran since the check above.
                    if let Some(reached) = reached
                        && self.iterations() == reached.iterations
                    {
                        return SolveReport {
                            stopped: true,
                            ..reached
                        };
                    }
                    return report(self, true);
                }
                self.run(1);
            }
        }
    }

    /// Returns the iteration of the next check of the schedule, which is
    /// the current iteration if a check is due now. `goal` is the target
    /// in chips.
    fn scheduled_check(&self, options: &SolveOptions, goal: f64) -> u64 {
        let iterations = self.iterations();
        let on_the_step = |step: u64| iterations.checked_next_multiple_of(step);
        if !options.predicted {
            return on_the_step(options.check_interval.max(1)).unwrap_or(u64::MAX);
        }
        let predicted = match self.checked {
            // A call that starts where the last check was looks again.
            Some((at, _)) if at == iterations => Some(iterations),
            Some((at, reached)) if at < iterations => {
                // A solver that ran past the predicted check, outside of a
                // solve, has no prediction.
                Some(predict(at, reached, goal)).filter(|&next| next >= iterations)
            }
            _ => None,
        };
        predicted
            .or_else(|| on_the_step(u64::from(STEP)))
            .unwrap_or(u64::MAX)
    }

    /// Returns the iteration of the next check of the schedule after a
    /// check at the current iteration. `goal` is the target in chips.
    fn check_after(&self, options: &SolveOptions, goal: f64) -> u64 {
        let iterations = self.iterations();
        if !options.predicted {
            let interval = options.check_interval.max(1);
            return (iterations / interval)
                .saturating_add(1)
                .saturating_mul(interval);
        }
        match self.checked {
            Some((at, reached)) if at == iterations => predict(at, reached, goal),
            _ => iterations.saturating_add(u64::from(STEP)),
        }
    }
}

/// Predicts the iteration of the next check from a check at iteration `at`
/// that found the exploitability `reached`, for a target of `goal`, both in
/// chips.
///
/// The prediction is `at * sqrt(reached / goal)`: the iteration at which
/// the target is reached if the exploitability falls with the square of the
/// number of iterations. It is rounded up to a multiple of [`STEP`], and it
/// is at least [`STEP`] iterations after the check. So the check at the
/// start of a solve, which has nothing to predict from, is followed by a
/// check after [`STEP`] iterations. A target that is not above 0 is never
/// reached, so its next check is at the end of all iterations.
///
/// The result is the same on every machine: a division, a square root and
/// a multiplication, each of which is rounded by one rule on every
/// processor, and comparisons.
fn predict(at: u64, reached: f64, goal: f64) -> u64 {
    let step = u64::from(STEP);
    let least = at
        .saturating_add(step)
        .checked_next_multiple_of(step)
        .unwrap_or(u64::MAX);
    if goal.is_nan() || goal <= 0.0 {
        return u64::MAX;
    }
    // Beyond the numbers that fit 32 bits the checks follow each other at
    // the smallest distance.
    let Ok(time) = u32::try_from(at) else {
        return least;
    };
    let wanted = f64::from(time) * (reached / goal).sqrt();
    // The smallest number of steps that reaches the wanted iteration, found
    // by halving the range of the numbers of steps. This needs no
    // conversion of a float to an integer.
    let most = u32::MAX / STEP;
    if wanted > f64::from(most * STEP) {
        return u64::MAX;
    }
    let (mut low, mut high) = (0, most);
    while low < high {
        let middle = low + (high - low) / 2;
        // A value that is not a number is above no step, so it gives the
        // smallest distance.
        if wanted > f64::from(middle * STEP) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    (u64::from(low) * step).max(least)
}

#[cfg(test)]
mod tests {
    use reisko_cfr::Discount;

    use super::*;
    use crate::reference::ReferenceSubgame;

    fn river() -> Solver {
        Solver::new(ReferenceSubgame::River.subgame().unwrap(), Discount::dcfr())
    }

    /// Solves and returns the report with the iterations of the checks.
    fn observed(
        solver: &mut Solver,
        options: &SolveOptions,
        stop: impl FnMut(u64) -> bool,
    ) -> (SolveReport, Vec<u64>) {
        let mut checks = Vec::new();
        let report = solver.solve_observed(options, stop, |at| checks.push(at));
        (report, checks)
    }

    #[test]
    fn a_check_predicts_the_next_one() {
        // 25 times the target: the square root says five times as far.
        assert_eq!(predict(20, 25.0, 1.0), 100);
        assert_eq!(predict(100, 2.25, 1.0), 150);
        // Rounded up to the step: 20 * sqrt(2) is 28.3, and 30 * sqrt(1.5)
        // is 36.7.
        assert_eq!(predict(20, 2.0, 1.0), 30);
        assert_eq!(predict(30, 1.5, 1.0), 40);
        // A prediction on a step stays there, in chips of any size.
        assert_eq!(predict(50, 4.0, 1.0), 100);
        assert_eq!(predict(50, 0.04, 0.01), 100);
        assert_eq!(predict(50, 400.0, 100.0), 100);
        // At least one step later, also when the target is reached or the
        // exploitability is not a number.
        assert_eq!(predict(140, 1.01, 1.0), 150);
        assert_eq!(predict(140, 0.5, 1.0), 150);
        assert_eq!(predict(140, 0.0, 1.0), 150);
        assert_eq!(predict(140, -1e-9, 1.0), 150);
        assert_eq!(predict(140, f64::NAN, 1.0), 150);
        // The check at the start has nothing to predict from.
        assert_eq!(predict(0, 1e9, 1.0), 10);
        assert_eq!(predict(0, 0.0, 1.0), 10);
        assert_eq!(predict(10, 1.2, 1.0), 20);
        // A check between two steps is followed by a check on a step.
        assert_eq!(predict(13, 1.2, 1.0), 30);
        assert_eq!(predict(13, 100.0, 1.0), 130);
        // A target that is never reached has no check before the limit.
        assert_eq!(predict(20, 3.0, 0.0), u64::MAX);
        assert_eq!(predict(20, 3.0, -1.0), u64::MAX);
        assert_eq!(predict(20, 3.0, f64::NAN), u64::MAX);
        assert_eq!(predict(20, f64::INFINITY, 1.0), u64::MAX);
        assert_eq!(predict(20, 1e300, 1e-300), u64::MAX);
        // Large numbers of iterations do not overflow.
        assert_eq!(predict(4_000_000_000, 1.0, 1.0), 4_000_000_010);
        assert_eq!(predict(4_000_000_000, 4.0, 1.0), u64::MAX);
        assert_eq!(predict(1 << 40, 4.0, 1.0), (1 << 40) + 14);
        assert_eq!(predict(u64::MAX - 3, 4.0, 1.0), u64::MAX);
    }

    #[test]
    fn predicted_checks_end_where_a_check_every_ten_iterations_ends() {
        // The river of the reference game to 0.3 percent of the pot, and to
        // 0.5 and 0.1 percent.
        let stated: [(f64, &[u64]); 3] = [
            (0.005, &[0, 10, 80, 160, 180]),
            (0.003, &[0, 10, 100, 220, 240, 250]),
            (0.001, &[0, 10, 170, 410, 470, 490]),
        ];
        for (target, schedule) in stated {
            let predicted = SolveOptions::new().with_target(target);
            let fixed = predicted.with_check_interval(10);
            let (report, checks) = observed(&mut river(), &predicted, |_| false);
            let (expected, every) = observed(&mut river(), &fixed, |_| false);
            assert_eq!(report, expected, "{target}");
            // The fixed interval checks at the start and every ten
            // iterations. The prediction needs a handful of checks.
            let tens: Vec<u64> = (0..=report.iterations()).step_by(10).collect();
            assert_eq!(every, tens, "{target}");
            assert_eq!(checks, schedule, "{target}");
        }
    }

    #[test]
    fn a_stop_and_a_limit_do_not_move_the_predicted_checks() {
        let options = SolveOptions::new();
        let (expected, single) = observed(&mut river(), &options, |_| false);

        // Stopped by the caller between two checks, twice.
        let mut solver = river();
        let mut checks = Vec::new();
        for budget in [17, 131, u64::MAX] {
            let (report, more) = observed(&mut solver, &options, |at| at >= budget);
            assert_eq!(report.stopped(), budget < u64::MAX);
            checks.extend(more);
        }
        assert_eq!(checks, single);
        assert_eq!(solver.solve(&options), expected);

        // Limits that the schedule does not have: each one is checked, and
        // the checks of the schedule stay where they are.
        assert!(!single.contains(&50) && !single.contains(&130));
        let mut solver = river();
        let mut checks = Vec::new();
        for limit in [50, 130, 1_000] {
            let (report, more) =
                observed(&mut solver, &options.with_max_iterations(limit), |_| false);
            assert_eq!(report.converged(), limit == 1_000);
            checks.extend(more);
        }
        let mut with_limits = single.clone();
        with_limits.extend([50, 130]);
        with_limits.sort_unstable();
        assert_eq!(checks, with_limits);
        assert_eq!(solver.solve(&options), expected);
    }

    #[test]
    fn a_solver_without_a_prediction_is_checked_at_the_next_step() {
        let options = SolveOptions::new();
        // Iterations outside of a solve: no check to predict from.
        let mut solver = river();
        solver.run(33);
        let (_, checks) = observed(&mut solver, &options.with_max_iterations(45), |_| false);
        assert_eq!(checks, [40, 45]);
        // The check at 40 predicts. Run past its prediction.
        let next = solver.scheduled_check(&options, 0.003 * solver.subgame().starting_pot());
        assert!(next > 45);
        solver.run(next - 45 + 7);
        let (_, checks) = observed(&mut solver, &options.with_max_iterations(next + 12), |_| {
            false
        });
        assert_eq!(checks, [next + 10, next + 12]);

        // A lock changes the game, so the last check says nothing.
        let mut solver = river();
        let (_, checks) = observed(&mut solver, &options.with_max_iterations(25), |_| false);
        assert_eq!(checks, [0, 10, 25]);
        let actions = solver.strategy(0).unwrap().actions().len();
        let mut locked = vec![0.0; actions];
        locked[0] = 1.0;
        solver.lock_all_hands(0, &[], &locked).unwrap();
        let (_, checks) = observed(&mut solver, &options.with_max_iterations(35), |_| false);
        assert_eq!(checks, [30, 35]);
    }

    #[test]
    fn a_fixed_interval_checks_at_its_multiples() {
        let options = SolveOptions::new()
            .with_target(0.0)
            .with_check_interval(25)
            .with_max_iterations(60);
        let (report, checks) = observed(&mut river(), &options, |_| false);
        assert_eq!(report.iterations(), 60);
        assert_eq!(checks, [0, 25, 50, 60]);
        // A target of zero is never reached: the prediction runs to the
        // limit after the check at the start.
        let options = options.with_predicted_checks();
        let (report, checks) = observed(&mut river(), &options, |_| false);
        assert_eq!(report.iterations(), 60);
        assert_eq!(checks, [0, 60]);
    }
}
