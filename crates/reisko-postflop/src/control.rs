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
/// - A fixed interval, set with [`SolveOptions::with_check_interval`]: a
///   check at every multiple of the interval.
/// - Predicted checks, the default. They are at multiples of 10 iterations,
///   and they leave out the checks of an interval of 10 that are far from
///   the target. A solve is checked at its start. After a check at
///   iteration `t` that finds an exploitability `e`, the next check is
///   - 10 iterations later, if `e` is at most two and a half times the
///     target;
///   - else half the way to the iteration at which the target is reached
///     if the exploitability falls with the square of the number of
///     iterations, which is `t * sqrt(e / target)`: so
///     `t * (sqrt(e / target) - 1) / 2` iterations later, rounded up to a
///     multiple of 10;
///   - and never more than `t` iterations later, rounded down to a
///     multiple of 10: the number of iterations at most doubles from one
///     check to the next.
///
///   `t` counts from the start of the solve, or from the last lock or
///   unlock of a decision, which changes the game.
///
/// Both schedules also check at the iteration limit. See
/// [`Solver::solve`].
///
/// ## How late a solve with predicted checks can end
///
/// A solve with predicted checks looks at some of the iterations at which
/// a check every 10 iterations looks, and both run the same iterations. So
/// it never ends earlier, and where it ends at the same iteration it gives
/// the same result. How much later it can end:
///
/// - Not at all, if the exploitability falls no faster than with the
///   square of the number of iterations since the start or the last lock
///   or unlock. It usually falls more slowly.
/// - By less than the number of iterations that it had run at the check
///   before, however fast the exploitability falls, if it stays at or
///   below the target once it is there. So the solve ends less than twice
///   as late.
/// - There is no bound for an exploitability that is at or below the
///   target at one multiple of 10 iterations and above it again at the
///   next. A check every 10 iterations ends the solve there. A predicted
///   check that was more than 10 iterations away, after an exploitability
///   above two and a half times the target, can miss it. The solve then
///   ends at the next check that finds the target reached, or at the
///   iteration limit.
///
/// The third case is why the checks are 10 iterations apart that near the
/// target. Toward a tight target the exploitability of a game of a few
/// hands goes up and down from one check to the next, in the solves that
/// were measured between one and two and a half times the target for
/// hundreds of iterations. No measured solve ended later than with a check
/// every 10 iterations. The benchmarks page, `docs/BENCHMARKS.md` in the
/// repository, has the games and the numbers.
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

/// How near the target a check has to find the exploitability for the next
/// check to follow one step later: at most this many times the target.
const NEAR: f64 = 2.5;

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
    /// exploitability says where the next one is due. See [`SolveOptions`].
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
    /// interval. A solver that ran iterations outside of a solve is checked
    /// at the next multiple of 10. A lock or an unlock of a decision
    /// changes the game: the last check predicts nothing, the next one is
    /// at the next multiple of 10, and the schedule counts its iterations
    /// from the lock or unlock.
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
                Some(next_check(at, self.check_origin, reached, goal))
                    .filter(|&next| next >= iterations)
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
            Some((at, reached)) if at == iterations => {
                next_check(at, self.check_origin, reached, goal)
            }
            _ => iterations.saturating_add(u64::from(STEP)),
        }
    }
}

/// Returns the iteration of the next predicted check after a check at
/// iteration `at` that found the exploitability `reached`, for a target of
/// `goal`, both in chips. `origin` is the iteration from which the schedule
/// counts: the start of the solve, or the last lock or unlock.
///
/// With `t` for the iterations since the origin, the next check is
///
/// - one [`STEP`] later, if the exploitability is at most [`NEAR`] times
///   the target;
/// - else `t * (sqrt(reached / goal) - 1) / 2` iterations later, rounded up
///   to a multiple of [`STEP`]: half the way to where the target is reached
///   if the exploitability falls with the square of the iterations;
/// - at most `t` iterations later, rounded down to a multiple of [`STEP`],
///   and at least one [`STEP`] later.
///
/// A target that is not above 0 is reached only by an exploitability of 0,
/// which no check predicts, so its next check is as late as the last rule
/// allows. A check from before the origin has no iterations to count, so
/// its next check is one step later.
///
/// Two properties bound how late a solve ends, and the tests hold them: the
/// distance to the next check is never above `t` and one step, and a check
/// that finds the exploitability within [`NEAR`] times the target is
/// followed by a check one step later. See [`SolveOptions`].
///
/// The result is the same on every machine: a division, a square root, a
/// subtraction and two multiplications, each of which is rounded by one
/// rule on every processor, and comparisons.
fn next_check(at: u64, origin: u64, reached: f64, goal: f64) -> u64 {
    let step = u64::from(STEP);
    let least = at
        .saturating_add(step)
        .checked_next_multiple_of(step)
        .unwrap_or(u64::MAX);
    // Beyond the numbers that fit 32 bits the checks follow each other at
    // the smallest distance.
    let Ok(since) = u32::try_from(at.saturating_sub(origin)) else {
        return least;
    };
    // The largest number of steps to the next check.
    let most = since / STEP;
    let never = goal.is_nan() || goal <= 0.0;
    if !never && reached <= NEAR * goal {
        return least;
    }
    // Half the way to the predicted iteration. A value that is not a
    // number is above no step, so it gives the smallest distance.
    let wanted = if never {
        f64::INFINITY
    } else {
        f64::from(since) * ((reached / goal).sqrt() - 1.0) / 2.0
    };
    // The smallest number of steps that reaches the wanted distance, found
    // by halving the range of the numbers of steps. This needs no
    // conversion of a float to an integer.
    let (mut low, mut high) = (0, most);
    while low < high {
        let middle = low + (high - low) / 2;
        if wanted > f64::from(middle * STEP) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    least.max(
        least
            .saturating_sub(step)
            .saturating_add(u64::from(low) * step),
    )
}

#[cfg(test)]
mod tests {
    use reisko_cfr::Discount;
    use reisko_tree::NodeKind;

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

    /// Locks the decision after a check of the first player to a fixed
    /// strategy, which changes the game.
    fn lock_after_the_check(solver: &mut Solver) -> usize {
        let NodeKind::Decision { children, .. } = solver.subgame().tree().nodes()[0].kind() else {
            panic!("the root is a decision");
        };
        let after_check = children[0];
        let actions = solver.strategy(after_check).unwrap().actions().len();
        let mut locked = vec![0.0; actions];
        locked[0] = 0.25;
        locked[1] = 0.75;
        solver.lock_all_hands(after_check, &[], &locked).unwrap();
        after_check
    }

    #[test]
    fn a_check_says_where_the_next_one_is() {
        // Half the way to the prediction. After 100 iterations at 9 times
        // the target the target is predicted at 300, and the next check is
        // at 200.
        assert_eq!(next_check(100, 0, 9.0, 1.0), 200);
        // At 4 times the target: predicted at 200, next check at 150. In
        // chips of any size.
        assert_eq!(next_check(100, 0, 4.0, 1.0), 150);
        assert_eq!(next_check(100, 0, 400.0, 100.0), 150);
        assert_eq!(next_check(100, 0, 0.5, 0.125), 150);
        // Rounded up to a step: 80 * (sqrt(3) - 1) / 2 is 29.3.
        assert_eq!(next_check(80, 0, 3.0, 1.0), 110);
        assert_eq!(next_check(200, 0, 6.25, 1.0), 350);
        // Never more than the iterations so far: the number of iterations
        // at most doubles, however far the target is.
        assert_eq!(next_check(100, 0, 1e9, 1.0), 200);
        assert_eq!(next_check(40, 0, 64.0, 1.0), 80);
        assert_eq!(next_check(70, 0, f64::INFINITY, 1.0), 140);
        // And never less than one step: at the start, where there is
        // nothing to predict from, and after 10 iterations.
        assert_eq!(next_check(0, 0, 1e9, 1.0), 10);
        assert_eq!(next_check(10, 0, 1e9, 1.0), 20);
        assert_eq!(next_check(20, 0, 1e9, 1.0), 40);
        assert_eq!(next_check(20, 0, 2.5, 1.0), 30);
        // Within two and a half times the target the next check is one
        // step later, also
        // when the target is reached, and when the exploitability is not a
        // number.
        assert_eq!(next_check(1_000, 0, 2.5, 1.0), 1_010);
        assert_eq!(next_check(1_000, 0, 2.0, 1.0), 1_010);
        assert_eq!(next_check(1_000, 0, 1.01, 1.0), 1_010);
        assert_eq!(next_check(1_000, 0, 0.5, 1.0), 1_010);
        assert_eq!(next_check(1_000, 0, 0.0, 1.0), 1_010);
        assert_eq!(next_check(1_000, 0, -1e-9, 1.0), 1_010);
        assert_eq!(next_check(1_000, 0, f64::NAN, 1.0), 1_010);
        // Just above it: 1,000 * (sqrt(2.51) - 1) / 2 is
        // 208.9.
        assert_eq!(next_check(1_000, 0, 2.51, 1.0), 1_300);
        // After a lock at iteration 600 the schedule counts from there.
        assert_eq!(next_check(600, 600, 9.0, 1.0), 610);
        assert_eq!(next_check(610, 600, 9.0, 1.0), 620);
        assert_eq!(next_check(700, 600, 9.0, 1.0), 800);
        assert_eq!(next_check(700, 600, 4.0, 1.0), 750);
        assert_eq!(next_check(700, 600, 1e9, 1.0), 800);
        // A lock between two steps: the checks stay on the steps.
        assert_eq!(next_check(610, 603, 1e9, 1.0), 620);
        assert_eq!(next_check(640, 603, 1e9, 1.0), 670);
        // A target that is never reached, or only by an exploitability of
        // exactly 0: as late as the doubling allows.
        assert_eq!(next_check(100, 0, 3.0, 0.0), 200);
        assert_eq!(next_check(100, 0, 3.0, -1.0), 200);
        assert_eq!(next_check(100, 0, 3.0, f64::NAN), 200);
        assert_eq!(next_check(0, 0, 3.0, 0.0), 10);
        // Large numbers of iterations do not overflow.
        assert_eq!(next_check(4_000_000_000, 0, 9.0, 1.0), 8_000_000_000);
        assert_eq!(next_check(1 << 40, 0, 9.0, 1.0), (1 << 40) + 14);
        assert_eq!(next_check(u64::MAX - 3, 0, 9.0, 1.0), u64::MAX);
        // A check from before the origin predicts nothing: the next check
        // is one step after it, however far the target is.
        assert_eq!(next_check(90, 125, 1e9, 1.0), 100);
        assert_eq!(next_check(90, 91, f64::INFINITY, 1.0), 100);
        assert_eq!(next_check(90, 125, 1e9, 0.0), 100);
    }

    #[test]
    fn the_next_check_is_within_the_bounds_of_the_schedule() {
        // The two properties that bound how late a solve ends, for every
        // check on a step up to 3,000 iterations, origins on and between
        // the steps, and exploitabilities from far below to far above the
        // target.
        let ratios = [
            0.0,
            0.5,
            1.0,
            1.000_001,
            1.5,
            2.0,
            2.000_001,
            2.5,
            2.500_001,
            3.0,
            4.0,
            9.0,
            64.0,
            1e4,
            1e12,
            f64::INFINITY,
        ];
        for origin in [0_u64, 10, 37, 240, 1_555] {
            let first = origin.next_multiple_of(10);
            for at in (first..=3_000).step_by(10) {
                let since = at - origin;
                for ratio in ratios {
                    for goal in [1.0, 0.003, 27.5] {
                        let next = next_check(at, origin, ratio * goal, goal);
                        // On a step, and later than the check.
                        assert_eq!(next % 10, 0);
                        assert!(next >= at + 10);
                        // The number of iterations at most doubles.
                        assert!(next - at <= since.max(10), "{at} {origin} {ratio}: {next}");
                        // Near the target the next check is one step later.
                        if ratio <= 2.5 {
                            assert_eq!(next, at + 10, "{at} {origin} {ratio}");
                        }
                        // Never beyond half the way to the prediction,
                        // rounded up to a step, and one step at least.
                        if ratio.is_finite() && ratio > 2.5 {
                            let since = f64::from(u32::try_from(since).unwrap());
                            let half = since * (ratio.sqrt() - 1.0) / 2.0;
                            let distance = f64::from(u32::try_from(next - at).unwrap());
                            assert!(
                                distance < half + 10.0 || next == at + 10,
                                "{at} {origin} {ratio}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Returns where a solve ends with a check every 10 iterations and
    /// with predicted checks, if `curve` is its exploitability after a
    /// number of iterations and the target is 1.
    fn ends(curve: impl Fn(u64) -> f64) -> (u64, u64) {
        let fixed = (0_u64..).step_by(10).find(|&at| curve(at) <= 1.0).unwrap();
        let mut at = 0;
        while curve(at) > 1.0 {
            at = next_check(at, 0, curve(at), 1.0);
        }
        (fixed, at)
    }

    /// The number of iterations as a float.
    fn float(iterations: u64) -> f64 {
        f64::from(u32::try_from(iterations).unwrap())
    }

    #[test]
    fn a_fall_with_the_square_of_the_iterations_or_slower_is_never_passed() {
        // The first statement of the bound: an exploitability that falls
        // no faster than with the square of the iterations ends a solve
        // with predicted checks where a check every 10 iterations ends it.
        // Curves from a start of 3 to 3 million times the target.
        let mut solves = 0;
        for start in [3.0, 17.0, 250.0, 4_000.0, 99_999.0, 3e6] {
            // With the square root, the first power, the power of one and
            // a half, and the square of the iterations.
            let curves: [&dyn Fn(u64) -> f64; 4] = [
                &|at| start / float(at).sqrt(),
                &|at| start / float(at),
                &|at| start / (float(at) * float(at).sqrt()),
                &|at| start / (float(at) * float(at)),
            ];
            for (power, curve) in curves.into_iter().enumerate() {
                // The slowest curves need too many iterations from a high
                // start.
                if (power < 2 && start > 4_000.0) || (power == 0 && start > 250.0) {
                    continue;
                }
                let (fixed, predicted) = ends(curve);
                assert_eq!(predicted, fixed, "{start} {power}");
                solves += 1;
            }
        }
        assert_eq!(solves, 19);
    }

    #[test]
    fn a_faster_fall_is_passed_by_less_than_the_iterations_before_it() {
        // The second statement of the bound: however fast the
        // exploitability falls, if it stays below the target then, the
        // solve ends less than twice as late as with a check every 10
        // iterations.
        let mut late = 0;
        for start in [2.0, 3.0, 250.0, 99_999.0, 3e6, 1e12] {
            // The fourth and the eighth power of the iterations.
            let fourth = |at: u64| start / (float(at) * float(at)).powi(2);
            let eighth = |at: u64| start / (float(at) * float(at)).powi(4);
            for (fixed, predicted) in [ends(fourth), ends(eighth)] {
                assert!(predicted >= fixed);
                assert!(predicted - fixed < fixed.max(1), "{start}");
                late += u32::from(predicted > fixed);
            }
            // A drop to nothing at once, after any number of iterations.
            for drop in (10_u64..2_000).step_by(10) {
                let cliff = |at: u64| if at < drop { start } else { 0.0 };
                let (fixed, predicted) = ends(cliff);
                assert_eq!(fixed, drop);
                assert!(predicted >= fixed);
                assert!(predicted - fixed < fixed, "{start} {drop}");
                // Near the target the checks are 10 iterations
                // apart, so nothing is passed.
                if start <= 2.5 {
                    assert_eq!(predicted, fixed);
                }
                late += u32::from(predicted > fixed);
            }
        }
        // The bound is not empty: such solves do end late.
        assert!(late > 500, "{late}");
        // The latest: a drop right after a check that doubles.
        let cliff = |at: u64| if at < 650 { 1e12 } else { 0.0 };
        assert_eq!(ends(cliff), (650, 1_280));
    }

    #[test]
    fn predicted_checks_end_where_a_check_every_ten_iterations_ends() {
        // The river of the reference game to 0.5, 0.3 and 0.1 percent of the
        // pot: the checks double their distance, then go half the way to
        // the prediction, and follow each other at 10 iterations once the
        // exploitability is within two and a half times the target. Stated:
        // the checks that are far from the target, and the first and the
        // last of those that are 10 iterations apart.
        let stated: [(f64, &[u64], u64, u64); 3] = [
            (0.005, &[0, 10, 20, 40, 80], 120, 180),
            (0.003, &[0, 10, 20, 40, 80], 150, 250),
            (0.001, &[0, 10, 20, 40, 80, 160], 280, 490),
        ];
        for (target, far, near, end) in stated {
            let mut schedule = far.to_vec();
            schedule.extend((near..=end).step_by(10));
            let predicted = SolveOptions::new().with_target(target);
            let fixed = predicted.with_check_interval(10);
            let (report, checks) = observed(&mut river(), &predicted, |_| false);
            let (expected, every) = observed(&mut river(), &fixed, |_| false);
            assert_eq!(report, expected, "{target}");
            // The fixed interval checks at the start and every ten
            // iterations.
            let tens: Vec<u64> = (0..=report.iterations()).step_by(10).collect();
            assert_eq!(every, tens, "{target}");
            assert_eq!(checks, schedule, "{target}");
        }
    }

    #[test]
    fn predicted_checks_after_a_lock_count_from_the_lock() {
        // A solve to 0.3 percent, a lock that makes the strategy far more
        // exploitable, and a second solve.
        let options = SolveOptions::new().with_max_iterations(3_000);
        let fixed = options.with_check_interval(10);
        let mut solver = river();
        let mut every_ten = river();
        let start = solver.solve(&options).iterations();
        assert_eq!(every_ten.solve(&fixed).iterations(), start);
        lock_after_the_check(&mut solver);
        lock_after_the_check(&mut every_ten);
        assert!(solver.exploitability_share() > 0.02);

        let (report, checks) = observed(&mut solver, &options, |_| false);
        let (expected, every) = observed(&mut every_ten, &fixed, |_| false);
        assert!(expected.converged());
        assert!(expected.iterations() > 2 * start);
        assert_eq!(report, expected);
        // The schedule starts again at the lock. Counted from the start of
        // the first solve, the third check would be as many iterations
        // after the lock as the solver had run before it.
        assert_eq!(
            checks[..5],
            [start, start + 10, start + 20, start + 40, start + 80]
        );
        assert!(checks.len() * 3 < every.len() * 2);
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
            let options = options.with_max_iterations(limit);
            let (report, more) = observed(&mut solver, &options, |_| false);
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
        // A target that no check comes near, so that every distance is the
        // largest that the schedule allows: 10, and then the iterations so
        // far.
        let options = SolveOptions::new().with_target(1e-9);
        let limited = |limit: u64| options.with_max_iterations(limit);
        let (_, checks) = observed(&mut river(), &limited(200), |_| false);
        assert_eq!(checks, [0, 10, 20, 40, 80, 160, 200]);

        // Iterations outside of a solve: no check to predict from.
        let mut solver = river();
        solver.run(33);
        let (_, checks) = observed(&mut solver, &limited(45), |_| false);
        assert_eq!(checks, [40, 45]);
        // The check at 40 says 80. Run past it.
        let goal = 1e-9 * solver.subgame().starting_pot();
        assert_eq!(solver.scheduled_check(&options, goal), 80);
        solver.run(42);
        assert_eq!(solver.iterations(), 87);
        let (_, checks) = observed(&mut solver, &limited(185), |_| false);
        assert_eq!(checks, [90, 180, 185]);
    }

    #[test]
    fn a_lock_and_an_unlock_start_the_schedule_again() {
        let options = SolveOptions::new().with_target(1e-9);
        let limited = |limit: u64| options.with_max_iterations(limit);
        let mut solver = river();
        let (_, checks) = observed(&mut solver, &limited(45), |_| false);
        assert_eq!(checks, [0, 10, 20, 40, 45]);

        // A lock changes the game, so the last check says nothing, and the
        // schedule counts from the lock: without that the next check
        // would be at 80.
        let node = lock_after_the_check(&mut solver);
        let (_, checks) = observed(&mut solver, &limited(125), |_| false);
        assert_eq!(checks, [50, 60, 70, 90, 125]);

        // An unlock changes it again: without that the next check would
        // be at 130.
        assert!(solver.unlock(node, &[]));
        let (_, checks) = observed(&mut solver, &limited(185), |_| false);
        assert_eq!(checks, [130, 140, 150, 170, 185]);
        // An unlock of a decision that is not locked changes nothing.
        assert!(!solver.unlock(node, &[]));
        let (_, checks) = observed(&mut solver, &limited(260), |_| false);
        assert_eq!(checks, [210, 260]);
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
        // A target of zero is reached only by an exploitability of exactly
        // zero. The predicted checks double their distance.
        let options = options.with_predicted_checks();
        let (report, checks) = observed(&mut river(), &options, |_| false);
        assert_eq!(report.iterations(), 60);
        assert_eq!(checks, [0, 10, 20, 40, 60]);
    }
}
