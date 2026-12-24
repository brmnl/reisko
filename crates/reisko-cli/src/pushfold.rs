//! The command `solve pushfold`.

use reisko_pushfold::{HeadsUpGame, MultiwayGame, MultiwayOptions, SolveOptions, StackValue};
use reisko_ranges::HandClass;
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::PushfoldArgs;
use crate::error::CliError;

/// The result of `solve pushfold` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct PushfoldOutput {
    schema: u32,
    kind: &'static str,
    settings: Settings,
    report: Report,
    /// The names of the 169 hand classes, in the order of the frequencies.
    hands: Vec<String>,
    decisions: Vec<Decision>,
}

/// The settings that the result depends on.
#[derive(Debug, Serialize)]
struct Settings {
    stacks: Vec<f64>,
    small_blind: f64,
    big_blind: f64,
    ante: f64,
    /// `None` when a stack is worth its chips.
    payouts: Option<Vec<f64>>,
    other_stacks: Vec<f64>,
    target: f64,
    max_iterations: u64,
    /// `None` for two players, who are solved without a sample.
    deals: Option<usize>,
    /// `None` for two players.
    seed: Option<u64>,
}

/// What the solve reached.
#[derive(Debug, Serialize)]
struct Report {
    iterations: u64,
    converged: bool,
    pot_value: f64,
    exploitability: f64,
    exploitability_share: f64,
    values: Vec<f64>,
    gains: Vec<f64>,
    /// `None` for two players, whose values are exact.
    standard_errors: Option<Vec<f64>>,
}

/// The strategy of one seat after the given seats moved all-in.
#[derive(Debug, Serialize)]
struct Decision {
    seat: usize,
    all_in: Vec<usize>,
    /// What the frequencies count: `all_in` or `call`.
    action: &'static str,
    frequencies: Vec<f64>,
}

impl Decision {
    fn new(seat: usize, all_in: Vec<usize>, frequencies: &[f64]) -> Decision {
        Decision {
            seat,
            action: if all_in.is_empty() { "all_in" } else { "call" },
            all_in,
            frequencies: frequencies.to_vec(),
        }
    }
}

/// Solves the game that the arguments describe.
pub(crate) fn solve(args: &PushfoldArgs) -> Result<PushfoldOutput, CliError> {
    let stack_value = match &args.payouts {
        Some(payouts) => StackValue::Icm {
            other_stacks: args.other_stacks.clone(),
            payouts: payouts.clone(),
        },
        None => StackValue::Chips,
    };
    let (settings, report, decisions) = if let [first, second] = args.stacks[..] {
        heads_up(args, [first, second], stack_value)?
    } else {
        multiway(args, stack_value)?
    };
    Ok(PushfoldOutput {
        schema: SCHEMA,
        kind: "pushfold",
        settings,
        report,
        hands: HandClass::all().iter().map(ToString::to_string).collect(),
        decisions,
    })
}

/// Returns the settings that both kinds of game share.
fn settings(args: &PushfoldArgs, target: f64, max_iterations: u64) -> Settings {
    Settings {
        stacks: args.stacks.clone(),
        small_blind: args.small_blind,
        big_blind: args.big_blind,
        ante: args.ante,
        payouts: args.payouts.clone(),
        other_stacks: args.other_stacks.clone(),
        target,
        max_iterations,
        deals: None,
        seed: None,
    }
}

/// Solves a game of two players on the 169 hand classes.
fn heads_up(
    args: &PushfoldArgs,
    stacks: [f64; 2],
    stack_value: StackValue,
) -> Result<(Settings, Report, Vec<Decision>), CliError> {
    if args.deals.is_some() {
        return Err(CliError::SampleOption("--deals"));
    }
    if args.seed.is_some() {
        return Err(CliError::SampleOption("--seed"));
    }
    let game = HeadsUpGame::new(
        stacks,
        args.small_blind,
        args.big_blind,
        args.ante,
        stack_value,
    )?;
    let mut options = SolveOptions::new();
    if let Some(target) = args.target {
        options = options.with_target(target);
    }
    if let Some(max_iterations) = args.max_iterations {
        options = options.with_max_iterations(max_iterations);
    }
    let solution = game.solve(&options);

    let evaluation = solution.evaluation();
    let pot_value = game.pot_value();
    let exploitability = evaluation.exploitability();
    let report = Report {
        iterations: solution.iterations(),
        converged: solution.converged(),
        pot_value,
        exploitability,
        exploitability_share: exploitability / pot_value,
        values: evaluation.values().to_vec(),
        gains: evaluation.best_response_gains().to_vec(),
        standard_errors: None,
    };
    let strategy = solution.strategy();
    let decisions = vec![
        Decision::new(0, Vec::new(), strategy.all_in_frequencies()),
        Decision::new(1, vec![0], strategy.call_frequencies()),
    ];
    let settings = settings(args, options.target(), options.max_iterations());
    Ok((settings, report, decisions))
}

/// Solves a game of three or more players on a sample of deals.
fn multiway(
    args: &PushfoldArgs,
    stack_value: StackValue,
) -> Result<(Settings, Report, Vec<Decision>), CliError> {
    let game = MultiwayGame::new(
        &args.stacks,
        args.small_blind,
        args.big_blind,
        args.ante,
        stack_value,
    )?;
    let mut options = MultiwayOptions::new();
    if let Some(target) = args.target {
        options = options.with_target(target);
    }
    if let Some(max_iterations) = args.max_iterations {
        options = options.with_max_iterations(max_iterations);
    }
    if let Some(deals) = args.deals {
        options = options.with_deals(usize::try_from(deals).unwrap_or(usize::MAX));
    }
    if let Some(seed) = args.seed {
        options = options.with_seed(seed);
    }
    let solution = game.solve(&options);

    let evaluation = solution.evaluation();
    let pot_value = game.pot_value();
    let exploitability = evaluation.largest_gain();
    let report = Report {
        iterations: solution.iterations(),
        converged: solution.converged(),
        pot_value,
        exploitability,
        exploitability_share: exploitability / pot_value,
        values: evaluation.values().to_vec(),
        gains: evaluation.best_response_gains().to_vec(),
        standard_errors: Some(evaluation.standard_errors().to_vec()),
    };

    // Every seat with every set of earlier seats that are all-in, the sets
    // counted up as binary numbers with one bit per seat.
    let strategy = solution.strategy();
    let mut decisions = Vec::new();
    for seat in 0..game.seats() {
        for set in 0..1_usize << seat {
            let all_in: Vec<usize> = (0..seat).filter(|other| set >> other & 1 == 1).collect();
            if let Some(frequencies) = strategy.frequencies(seat, &all_in) {
                decisions.push(Decision::new(seat, all_in, frequencies));
            }
        }
    }

    let mut settings = settings(args, options.target(), options.max_iterations());
    settings.deals = Some(options.deals_for(game.seats()));
    settings.seed = Some(options.seed());
    Ok((settings, report, decisions))
}
