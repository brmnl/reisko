use crate::Solver;

/// The settings of [`Solver::solve`]: when a solve stops.
///
/// A solve stops when the exploitability of the average strategy is at most
/// the target, or when the solver has run the largest number of iterations,
/// whichever comes first. The target is a share of the starting pot.
///
/// The defaults are a target of 0.3 percent of the pot, at most 1,000
/// iterations and a check of the exploitability every 10 iterations.
///
/// # Examples
///
/// ```
/// use reisko_postflop::SolveOptions;
///
/// let options = SolveOptions::new();
/// assert_eq!(options.target(), 0.003);
/// assert_eq!(options.max_iterations(), 1_000);
/// assert_eq!(options.check_interval(), 10);
///
/// // Half a percent of the pot and at most 200 iterations.
/// let quick = SolveOptions::new().with_target(0.005).with_max_iterations(200);
/// assert_eq!(quick.target(), 0.005);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveOptions {
    target: f64,
    max_iterations: u64,
    check_interval: u64,
}

impl SolveOptions {
    /// Creates the default settings.
    #[must_use]
    pub const fn new() -> SolveOptions {
        SolveOptions {
            target: 0.003,
            max_iterations: 1_000,
            check_interval: 10,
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

    /// Sets after how many iterations the exploitability is computed. A
    /// value of 0 is treated as 1.
    ///
    /// A check costs about as much as two iterations. A short interval
    /// stops closer to the target, and a long interval spends less time on
    /// checks.
    #[must_use]
    pub const fn with_check_interval(mut self, check_interval: u64) -> SolveOptions {
        self.check_interval = check_interval;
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

    /// Returns after how many iterations the exploitability is computed.
    #[must_use]
    pub const fn check_interval(&self) -> u64 {
        self.check_interval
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
    /// The exploitability is computed with an exact best response whenever
    /// the number of iterations is a multiple of the check interval, which
    /// includes the start of a new solve, and at the iteration limit. The
    /// solve stops at the first check that finds the exploitability at or
    /// below the target, or at the iteration limit. A call on a solver
    /// that has run a number of iterations between two checks goes on to
    /// the next check before it looks. The report always states the
    /// exploitability that was reached.
    ///
    /// # Running in steps
    ///
    /// The solver does not read the clock, so a time limit is the caller's
    /// job: call `solve` again and again with a higher iteration limit and
    /// stop when the time is up. If every limit is a multiple of the check
    /// interval, the checks happen at the same iterations as in a single
    /// call, so stepping does not change the result. A call whose limit is
    /// not above [`Solver::iterations`] runs nothing and only reports.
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
    /// multiples of the check interval and at the limit, not where a call
    /// starts. The report of a stopped solve still says whether the target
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
        mut stop: impl FnMut(u64) -> bool,
    ) -> SolveReport {
        let interval = options.check_interval.max(1);
        let pot = self.subgame().starting_pot();
        let report = |solver: &Solver, stopped: bool| {
            let (values, best) = solver.outcomes();
            let gains = [best[0] - values[0], best[1] - values[1]];
            SolveReport {
                iterations: solver.iterations(),
                values,
                gains,
                pot,
                converged: f64::midpoint(gains[0], gains[1]) <= options.target * pot,
                stopped,
            }
        };
        loop {
            // The exploitability is checked at the multiples of the
            // interval and at the limit, wherever an earlier call ended. A
            // solve that was stopped between two checks and goes on then
            // ends where a solve without the stop ends.
            let iterations = self.iterations();
            let reached = (iterations.is_multiple_of(interval)
                || iterations >= options.max_iterations)
                .then(|| report(self, false));
            if let Some(reached) = reached
                && (reached.converged || reached.iterations >= options.max_iterations)
            {
                return reached;
            }
            let next_check = (iterations / interval)
                .saturating_add(1)
                .saturating_mul(interval)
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
}
