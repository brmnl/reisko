//! The command `solve preflop`.
//!
//! The command builds the betting tree of the round before the flop and
//! solves it: two players on the 169 hand classes, three or more players on
//! a seeded sample of deals. A line that reaches the flop is valued by the
//! equity model of `reisko-values`, and the result says so.

use std::fmt::Write as _;

use reisko_preflop::{
    Decision, Leaves, MultiwayOptions, PreflopAction, PreflopConfig, PreflopError, PreflopNodeKind,
    PreflopTree, RaiseSizes, SolveOptions, evaluate_heads_up, solve_heads_up, solve_multiway,
};
use reisko_pushfold::StackValue;
use reisko_ranges::{HandClass, HandRange};
use reisko_values::{EquityModel, PositionValues};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::PreflopArgs;
use crate::error::CliError;

/// The number of two-card hands.
const HANDS: f64 = 1_326.0;

/// A list of raise sizes of a command-line argument. It can be empty.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RaiseList(pub(crate) Vec<f64>);

/// The largest size of a raise and the largest growth per caller, as
/// multiples of the bet that is raised. The bound keeps a size, and the
/// text that prints it, short.
const MAX_SIZE: f64 = 1_000.0;

/// Parses a list of raise sizes separated by commas, such as `2.5,3`. A
/// size is a multiple of the bet that is raised, above 1 and at most
/// 1,000. The word `none` stands for the empty list.
pub(crate) fn raise_sizes(text: &str) -> Result<RaiseList, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("none") {
        return Ok(RaiseList(Vec::new()));
    }
    text.split(',')
        .map(|piece| match crate::parse::finite(piece) {
            Ok(size) if size > 1.0 && size <= MAX_SIZE => Ok(size),
            _ => Err(String::from(
                "expected sizes above 1 and of at most 1000, as multiples of the bet, separated \
                 by commas, or `none`",
            )),
        })
        .collect::<Result<Vec<f64>, String>>()
        .map(RaiseList)
}

/// Parses what a raise grows by for every caller: a multiple of the bet
/// that is raised, from 0 to 1,000.
pub(crate) fn per_caller(text: &str) -> Result<f64, String> {
    match crate::parse::finite(text) {
        Ok(number) if (0.0..=MAX_SIZE).contains(&number) => Ok(number),
        _ => Err(String::from("expected a number from 0 to 1000")),
    }
}

/// Parses a share: a number from 0 to 1.
pub(crate) fn share(text: &str) -> Result<f64, String> {
    match crate::parse::finite(text) {
        Ok(number) if (0.0..=1.0).contains(&number) => Ok(number),
        _ => Err(String::from("expected a number from 0 to 1")),
    }
}

/// One action of a line as it was written: `raise` or `raise:250`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    name: &'static str,
    amount: Option<u32>,
    text: String,
}

/// A line of actions of a command-line argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PreflopLine(Vec<Step>);

/// Parses a line of actions before the flop, separated by commas: `fold`,
/// `check`, `call`, `raise` or `all_in`, with the chips of a raise or an
/// all-in after a colon if the decision has more than one such action.
pub(crate) fn line(text: &str) -> Result<PreflopLine, String> {
    let mut steps = Vec::new();
    for (place, token) in text
        .split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .enumerate()
    {
        let (name, amount) = match token.split_once(':') {
            Some((name, amount)) => {
                let amount: u32 = amount.trim().parse().map_err(|_| {
                    format!("the chips of the action {} are not a number", place + 1)
                })?;
                (name.trim(), Some(amount))
            }
            None => (token, None),
        };
        let name = match name.to_ascii_lowercase().replace('-', "_").as_str() {
            "fold" => "fold",
            "check" => "check",
            "call" => "call",
            "raise" => "raise",
            "all_in" | "allin" => "all_in",
            _ => {
                return Err(format!(
                    "the action {} is not fold, check, call, raise or all_in",
                    place + 1
                ));
            }
        };
        if amount.is_some() && !matches!(name, "raise" | "all_in") {
            return Err(format!("the action {} takes no chips", place + 1));
        }
        steps.push(Step {
            name,
            amount,
            text: token.to_owned(),
        });
    }
    Ok(PreflopLine(steps))
}

/// An action as a result names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Move {
    action: &'static str,
    /// The chips that the bet of the player totals after a raise or an
    /// all-in. `None` for the other actions.
    amount: Option<u32>,
}

impl From<PreflopAction> for Move {
    fn from(action: PreflopAction) -> Move {
        let (action, amount) = match action {
            PreflopAction::Fold => ("fold", None),
            PreflopAction::Check => ("check", None),
            PreflopAction::Call => ("call", None),
            PreflopAction::Raise(chips) => ("raise", Some(chips)),
            PreflopAction::AllIn(chips) => ("all_in", Some(chips)),
        };
        Move { action, amount }
    }
}

impl Move {
    /// Writes the action as a line writes it: `call` or `raise:250`.
    fn text(self) -> String {
        match self.amount {
            Some(amount) => format!("{}:{amount}", self.action),
            None => self.action.to_owned(),
        }
    }
}

/// The result of `solve preflop` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct PreflopOutput {
    schema: u32,
    kind: &'static str,
    settings: Settings,
    tree: TreeView,
    report: Report,
    /// The names of the 169 hand classes, in the order of the frequencies.
    hands: Vec<String>,
    /// Every decision of the tree, or the one that was asked for.
    decisions: Vec<DecisionView>,
    /// Whether one decision was asked for with a line.
    #[serde(skip)]
    selected: bool,
}

/// The settings that the result depends on.
#[derive(Debug, Serialize)]
struct Settings {
    stacks: Vec<u32>,
    small_blind: u32,
    big_blind: u32,
    ante: u32,
    straddle: Option<u32>,
    limp: bool,
    all_in: bool,
    open_sizes: Vec<f64>,
    three_bet_sizes: Vec<f64>,
    four_bet_sizes: Vec<f64>,
    per_caller: f64,
    max_nodes: usize,
    /// `None` when a stack is worth its chips.
    payouts: Option<Vec<f64>>,
    other_stacks: Vec<f64>,
    position_edge: f64,
    rake: f64,
    /// `None` for a rake without a cap.
    rake_cap: Option<f64>,
    target: f64,
    max_iterations: u64,
    /// `None` for two players, who are solved without a sample.
    deals: Option<usize>,
    /// `None` for two players.
    seed: Option<u64>,
}

/// The size of the betting tree.
#[derive(Debug, Serialize)]
struct TreeView {
    nodes: usize,
    decisions: usize,
    folds: usize,
    showdowns: usize,
    flops: usize,
}

/// What the solve reached.
#[derive(Debug, Serialize)]
struct Report {
    /// `classes` for two players, `sample` for three or more, and
    /// `evaluated` for a strategy that was given and not solved.
    solver: &'static str,
    iterations: u64,
    converged: bool,
    /// `chips` or `prize_equity`.
    unit: &'static str,
    /// What each seat wins or loses per hand on average.
    values: Vec<f64>,
    /// What each seat gains by deviating.
    gains: Vec<f64>,
    /// The mean of the two gains for two players, the largest gain for
    /// three or more.
    exploitability: f64,
    leaves: LeavesView,
    /// How the lines that reach the flop were valued: `none` if no line
    /// reaches the flop, `modeled`, `solved`, or `mixed`.
    flop_values: &'static str,
}

/// How the ends of the lines were valued.
#[derive(Debug, Serialize)]
struct LeavesView {
    exact: usize,
    solved: usize,
    modeled: usize,
}

/// A decision of the tree with its strategy.
#[derive(Debug, Serialize)]
struct DecisionView {
    node: usize,
    seat: usize,
    /// The actions that lead to the decision from the start of the hand.
    line: Vec<Move>,
    pot: u32,
    actions: Vec<Move>,
    /// For every action, how often each hand class takes it.
    frequencies: Vec<Vec<f64>>,
    /// For every action, its value for each hand class.
    values: Vec<Vec<f64>>,
}

/// Builds the configuration of the table from the arguments.
fn config(args: &PreflopArgs) -> Result<PreflopConfig, PreflopError> {
    let stacks: Vec<u32> = match (&args.stacks, args.stack) {
        (Some(stacks), _) => {
            if let Some(players) = args.players
                && usize::from(players) != stacks.len()
            {
                return Err(PreflopError::StackCount {
                    players: usize::from(players),
                    found: stacks.len(),
                });
            }
            stacks.clone()
        }
        (None, stack) => {
            vec![stack.unwrap_or(0); usize::from(args.players.unwrap_or(2))]
        }
    };
    let largest = stacks.iter().copied().max().unwrap_or(0);
    let sizes = RaiseSizes::new(
        &args.open_sizes.0,
        &args.three_bet_sizes.0,
        &args.four_bet_sizes.0,
    )
    .with_per_caller(args.per_caller);
    Ok(
        PreflopConfig::new(stacks.len(), largest, args.small_blind, args.big_blind)?
            .with_stacks(&stacks)?
            .with_ante(args.ante)?
            .with_straddle(args.straddle)?
            .with_sizes(&sizes)?
            .with_limp(args.limp)
            .with_all_in(!args.no_all_in)
            .with_max_nodes(usize::try_from(args.max_nodes).unwrap_or(usize::MAX)),
    )
}

/// Returns, for every node of a tree, the actions that lead to it.
fn lines(tree: &PreflopTree) -> Vec<Vec<PreflopAction>> {
    let mut lines: Vec<Vec<PreflopAction>> = vec![Vec::new(); tree.len()];
    // A child comes after its parent, so one pass from the root is enough.
    for (id, node) in tree.nodes().iter().enumerate() {
        if let PreflopNodeKind::Decision {
            actions, children, ..
        } = node.kind()
        {
            for (action, child) in actions.iter().zip(children) {
                let mut line = lines[id].clone();
                line.push(*action);
                if let Some(slot) = lines.get_mut(*child) {
                    *slot = line;
                }
            }
        }
    }
    lines
}

/// Finds the decision that a line of actions leads to.
fn follow(tree: &PreflopTree, steps: &[Step]) -> Result<usize, String> {
    let mut node = 0;
    for (place, step) in steps.iter().enumerate() {
        let Some(PreflopNodeKind::Decision {
            actions, children, ..
        }) = tree.node(node).map(reisko_preflop::PreflopNode::kind)
        else {
            return Err(format!(
                "the action {} of the line, {}, comes after the end of the betting",
                place + 1,
                step.text
            ));
        };
        let fitting: Vec<usize> = (0..actions.len())
            .filter(|index| {
                let found = Move::from(actions[*index]);
                found.action == step.name && (step.amount.is_none() || found.amount == step.amount)
            })
            .collect();
        let [index] = fitting[..] else {
            let problem = if fitting.is_empty() {
                "is not"
            } else {
                "is more than one"
            };
            let available: Vec<String> = actions
                .iter()
                .map(|action| Move::from(*action).text())
                .collect();
            return Err(format!(
                "the action {} of the line, {}, {problem} of the actions of the decision: {}",
                place + 1,
                step.text,
                available.join(", ")
            ));
        };
        node = children[index];
    }
    match tree.node(node).map(reisko_preflop::PreflopNode::kind) {
        Some(PreflopNodeKind::Decision { .. }) => Ok(node),
        _ => Err(String::from(
            "the line ends the betting, so it leads to no decision",
        )),
    }
}

/// Returns the numbers of every action of a decision, each by hand class.
fn per_action<'a>(actions: usize, numbers: impl Fn(usize) -> Option<&'a [f64]>) -> Vec<Vec<f64>> {
    (0..actions)
        .map(|action| numbers(action).map_or_else(Vec::new, <[f64]>::to_vec))
        .collect()
}

/// What both solvers return, in one form.
struct Solved {
    solver: &'static str,
    values: Vec<f64>,
    gains: Vec<f64>,
    exploitability: f64,
    iterations: u64,
    converged: bool,
    leaves: Leaves,
    prize_equity: bool,
    decisions: Vec<DecisionView>,
}

/// Returns the decisions of a solved tree as the result writes them: all
/// of them, or the one that was asked for.
fn decisions<'a>(
    tree: &PreflopTree,
    selected: Option<usize>,
    solved: impl Fn(usize) -> Option<&'a Decision>,
) -> Vec<DecisionView> {
    let lines = lines(tree);
    let mut decisions = Vec::new();
    for (id, node) in tree.nodes().iter().enumerate() {
        if selected.is_some_and(|selected| selected != id) {
            continue;
        }
        let Some(decision) = solved(id) else {
            continue;
        };
        let actions = decision.actions();
        decisions.push(DecisionView {
            node: id,
            seat: decision.seat(),
            line: lines[id].iter().map(|action| Move::from(*action)).collect(),
            pot: node.pot(),
            actions: actions.iter().map(|action| Move::from(*action)).collect(),
            frequencies: per_action(actions.len(), |action| decision.frequencies(action)),
            values: per_action(actions.len(), |action| decision.values(action)),
        });
    }
    decisions
}

/// Returns the settings of the result. The settings of the solver are
/// filled in by the solver that runs.
fn settings(args: &PreflopArgs, config: &PreflopConfig) -> Settings {
    Settings {
        stacks: config.stacks().to_vec(),
        small_blind: config.small_blind(),
        big_blind: config.big_blind(),
        ante: config.ante(),
        straddle: config.straddle(),
        limp: config.limp(),
        all_in: config.all_in(),
        open_sizes: args.open_sizes.0.clone(),
        three_bet_sizes: args.three_bet_sizes.0.clone(),
        four_bet_sizes: args.four_bet_sizes.0.clone(),
        per_caller: args.per_caller,
        max_nodes: config.max_nodes(),
        payouts: args.payouts.clone(),
        other_stacks: args.other_stacks.clone(),
        position_edge: args.position_edge,
        rake: args.rake,
        rake_cap: args.rake_cap,
        target: 0.0,
        max_iterations: 0,
        deals: None,
        seed: None,
    }
}

/// What a solver works on.
struct Game<'a> {
    tree: &'a PreflopTree,
    values: &'a (dyn PositionValues + Sync),
    stack_value: StackValue,
    /// The decision to write, if one was asked for.
    selected: Option<usize>,
    /// A strategy of two players to evaluate in place of a solve: see
    /// [`solve_with`].
    strategy: Option<&'a [Vec<f64>]>,
}

/// Solves a tree of two players on the 169 hand classes.
fn heads_up(
    args: &PreflopArgs,
    game: Game<'_>,
    settings: &mut Settings,
) -> Result<Solved, CliError> {
    for (given, name) in [
        (args.deals.is_some(), "--deals"),
        (args.seed.is_some(), "--seed"),
        (args.threads.is_some(), "--threads"),
        (args.memory_limit.is_some(), "--memory-limit"),
    ] {
        if given {
            return Err(CliError::MultiwayOption(name));
        }
    }
    let mut options = SolveOptions::new().with_stack_value(game.stack_value);
    if let Some(target) = args.target {
        options = options.with_target(target);
    }
    if let Some(limit) = args.max_iterations {
        options = options.with_max_iterations(limit);
    }
    settings.target = options.target();
    settings.max_iterations = options.max_iterations();
    let solution = match game.strategy {
        Some(strategy) => evaluate_heads_up(game.tree, strategy, game.values, &options)?,
        None => solve_heads_up(game.tree, game.values, &options)?,
    };
    Ok(Solved {
        solver: if game.strategy.is_some() {
            "evaluated"
        } else {
            "classes"
        },
        values: solution.values().to_vec(),
        gains: solution.gains().to_vec(),
        exploitability: solution.exploitability(),
        iterations: solution.iterations(),
        converged: solution.converged(),
        leaves: solution.leaves(),
        prize_equity: solution.is_prize_equity(),
        decisions: decisions(game.tree, game.selected, |node| solution.decision(node)),
    })
}

/// Solves a tree of three or more players on a sample of deals.
fn multiway(
    args: &PreflopArgs,
    game: Game<'_>,
    settings: &mut Settings,
) -> Result<Solved, CliError> {
    let mut options = MultiwayOptions::new().with_stack_value(game.stack_value);
    if let Some(target) = args.target {
        options = options.with_target(target);
    }
    if let Some(limit) = args.max_iterations {
        options = options.with_max_iterations(limit);
    }
    if let Some(deals) = args.deals {
        options = options.with_deals(usize::try_from(deals).unwrap_or(usize::MAX));
    }
    if let Some(seed) = args.seed {
        options = options.with_seed(seed);
    }
    if let Some(threads) = args.threads {
        options = options.with_threads(usize::try_from(threads).unwrap_or(usize::MAX));
    }
    if let Some(limit) = args.memory_limit {
        options = options.with_memory_limit(usize::try_from(limit).unwrap_or(usize::MAX));
    }
    settings.target = options.target();
    settings.max_iterations = options.max_iterations();
    settings.deals = Some(options.deals());
    settings.seed = Some(options.seed());
    let solution = solve_multiway(game.tree, game.values, &options)?;
    Ok(Solved {
        solver: "sample",
        values: solution.values().to_vec(),
        gains: solution.gains().to_vec(),
        exploitability: solution.largest_gain(),
        iterations: solution.iterations(),
        converged: solution.converged(),
        leaves: solution.leaves(),
        prize_equity: solution.is_prize_equity(),
        decisions: decisions(game.tree, game.selected, |node| solution.decision(node)),
    })
}

/// Returns the model of the arguments, which values the lines that reach
/// the flop.
pub(crate) fn model(args: &PreflopArgs) -> Result<EquityModel, CliError> {
    // The settings of the model were checked when the command line was
    // read. A rake without a cap has an infinite cap.
    let model = EquityModel::new()
        .with_position_edge(args.position_edge)
        .and_then(|model| model.with_rake(args.rake, args.rake_cap.unwrap_or(f64::INFINITY)))
        .map_err(PreflopError::Values)?;
    Ok(model)
}

/// Solves the tree that the arguments describe.
pub(crate) fn solve(args: &PreflopArgs) -> Result<PreflopOutput, CliError> {
    let model = model(args)?;
    solve_with(args, &model, None).map(|(output, _)| output)
}

/// Solves the tree that the arguments describe with a given source of the
/// values of the lines that reach the flop. Returns the result and the
/// tree.
///
/// With a strategy, a tree of two players is not solved: the strategy is
/// evaluated, and the result holds its values and what each seat gains
/// with a best response against it. The strategy has one entry for every
/// node, as `reisko_preflop::evaluate_heads_up` takes it. The result names
/// its solver `evaluated` and states no iterations.
pub(crate) fn solve_with(
    args: &PreflopArgs,
    values: &(dyn PositionValues + Sync),
    strategy: Option<&[Vec<f64>]>,
) -> Result<(PreflopOutput, PreflopTree), CliError> {
    let config = config(args)?;
    let tree = PreflopTree::build(&config)?;
    // The line is checked before the solve, which can take long.
    let selected = match &args.line {
        Some(PreflopLine(steps)) => Some(follow(&tree, steps).map_err(CliError::PreflopLine)?),
        None => None,
    };
    let game = Game {
        tree: &tree,
        values,
        stack_value: match &args.payouts {
            Some(payouts) => StackValue::Icm {
                other_stacks: args.other_stacks.clone(),
                payouts: payouts.clone(),
            },
            None => StackValue::Chips,
        },
        selected,
        strategy,
    };
    let mut settings = settings(args, &config);
    let solved = if config.players() == 2 {
        heads_up(args, game, &mut settings)?
    } else {
        multiway(args, game, &mut settings)?
    };

    let count = |wanted: fn(&PreflopNodeKind) -> bool| {
        tree.nodes()
            .iter()
            .filter(|node| wanted(node.kind()))
            .count()
    };
    let leaves = solved.leaves;
    let output = PreflopOutput {
        schema: SCHEMA,
        kind: "preflop",
        settings,
        tree: TreeView {
            nodes: tree.len(),
            decisions: count(|kind| matches!(kind, PreflopNodeKind::Decision { .. })),
            folds: count(|kind| matches!(kind, PreflopNodeKind::Fold { .. })),
            showdowns: count(|kind| matches!(kind, PreflopNodeKind::Showdown)),
            flops: count(|kind| matches!(kind, PreflopNodeKind::Flop)),
        },
        report: Report {
            solver: solved.solver,
            iterations: solved.iterations,
            converged: solved.converged,
            unit: if solved.prize_equity {
                "prize_equity"
            } else {
                "chips"
            },
            values: solved.values,
            gains: solved.gains,
            exploitability: solved.exploitability,
            flop_values: match (leaves.solved, leaves.modeled) {
                (0, 0) => "none",
                (0, _) => "modeled",
                (_, 0) => "solved",
                _ => "mixed",
            },
            leaves: LeavesView {
                exact: leaves.exact,
                solved: leaves.solved,
                modeled: leaves.modeled,
            },
        },
        hands: HandClass::all().iter().map(ToString::to_string).collect(),
        decisions: solved.decisions,
        selected: selected.is_some(),
    };
    Ok((output, tree))
}

/// What a solve reached, for a command that reports it in its own form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reached {
    /// The number of iterations that were run.
    pub(crate) iterations: u64,
    /// Whether the target was reached.
    pub(crate) converged: bool,
    /// The exploitability in chips.
    pub(crate) exploitability: f64,
    /// What each seat gains with a best response, in chips.
    pub(crate) gains: [f64; 2],
}

impl PreflopOutput {
    /// Returns what the solve reached.
    pub(crate) fn reached(&self) -> Reached {
        Reached {
            iterations: self.report.iterations,
            converged: self.report.converged,
            exploitability: self.report.exploitability,
            gains: [
                self.report.gains.first().copied().unwrap_or(0.0),
                self.report.gains.get(1).copied().unwrap_or(0.0),
            ],
        }
    }

    /// Returns, for every action of the decision at a node, how often each
    /// hand class takes it, or `None` if the result does not hold the
    /// decision.
    pub(crate) fn frequencies(&self, node: usize) -> Option<&[Vec<f64>]> {
        self.decisions
            .iter()
            .find(|decision| decision.node == node)
            .map(|decision| decision.frequencies.as_slice())
    }
}

/// Appends a line to a text.
fn put(text: &mut String, content: std::fmt::Arguments<'_>) {
    // Writing to a `String` cannot fail.
    let _ = writeln!(text, "{content}");
}

/// Writes numbers with spaces between them.
fn listed<T: ToString>(numbers: &[T]) -> String {
    let texts: Vec<String> = numbers.iter().map(ToString::to_string).collect();
    texts.join(" ")
}

/// Writes a line of actions, or a hyphen for the start of the hand.
fn line_text(moves: &[Move]) -> String {
    if moves.is_empty() {
        return String::from("-");
    }
    let texts: Vec<String> = moves.iter().map(|action| action.text()).collect();
    texts.join(",")
}

impl DecisionView {
    /// Returns `true` for a decision that only folds lead to: the first
    /// decision of a seat when nobody has entered the pot.
    fn is_opening(&self) -> bool {
        self.line.iter().all(|action| action.action == "fold")
    }

    /// Writes the decision: for every action, the share of all hands that
    /// take it, and the hand classes that take it more than half of the
    /// time, in range notation.
    fn write(&self, text: &mut String, classes: &[HandClass]) {
        put(
            text,
            format_args!(
                "node {}, line {}: seat {} acts, pot {}",
                self.node,
                line_text(&self.line),
                self.seat,
                self.pot
            ),
        );
        let width = self
            .actions
            .iter()
            .map(|action| action.text().len())
            .max()
            .unwrap_or(0);
        for (action, frequencies) in self.actions.iter().zip(&self.frequencies) {
            let mut taken = 0.0;
            let mut mostly = Vec::new();
            for (class, frequency) in classes.iter().zip(frequencies) {
                let hands = class.combos();
                taken += frequency * f64::from(u8::try_from(hands.len()).unwrap_or(u8::MAX));
                if *frequency > 0.5 {
                    mostly.extend(hands.into_iter().map(|hand| (hand, 1.0)));
                }
            }
            let range = HandRange::from_weights(mostly)
                .map_or_else(|_| String::new(), |range| range.to_string());
            put(
                text,
                format_args!(
                    "  {:<width$}  {:>5.1} percent  {}",
                    action.text(),
                    100.0 * taken / HANDS,
                    if range.is_empty() { "-" } else { &range }
                ),
            );
        }
    }
}

impl PreflopOutput {
    /// Writes the table, the tree and what the solve reached.
    fn write_summary(&self, text: &mut String) {
        let settings = &self.settings;
        let mut table = format!(
            "table: {} players, stacks {}, blinds {}/{}",
            settings.stacks.len(),
            listed(&settings.stacks),
            settings.small_blind,
            settings.big_blind
        );
        if settings.ante > 0 {
            let _ = write!(table, ", ante {}", settings.ante);
        }
        if let Some(straddle) = settings.straddle {
            let _ = write!(table, ", straddle {straddle}");
        }
        put(text, format_args!("{table}"));
        let sizes = |sizes: &[f64]| {
            if sizes.is_empty() {
                String::from("none")
            } else {
                listed(sizes)
            }
        };
        put(
            text,
            format_args!(
                "raises: open {}, 3-bet {}, 4-bet {}, {} per caller; all-in {}, limping {}",
                sizes(&settings.open_sizes),
                sizes(&settings.three_bet_sizes),
                sizes(&settings.four_bet_sizes),
                settings.per_caller,
                if settings.all_in { "on" } else { "off" },
                if settings.limp { "on" } else { "off" }
            ),
        );
        let tree = &self.tree;
        put(
            text,
            format_args!(
                "tree: {} nodes, {} decisions; the lines end in {} folds, {} showdowns and {} \
                 flops",
                tree.nodes, tree.decisions, tree.folds, tree.showdowns, tree.flops
            ),
        );
        let report = &self.report;
        let solver = match (settings.deals, settings.seed) {
            (Some(deals), Some(seed)) => {
                format!("a sample of {deals} deals with the seed {seed}")
            }
            _ => String::from("the 169 hand classes"),
        };
        put(
            text,
            format_args!(
                "solver: {solver}; {} iterations, target of {} big blinds {}",
                report.iterations,
                settings.target,
                if report.converged {
                    "reached"
                } else {
                    "missed"
                }
            ),
        );
    }

    /// Writes the values, the gains and how the ends of the lines were
    /// valued.
    fn write_report(&self, text: &mut String) {
        let report = &self.report;
        // Prize equity is in the unit of the payouts, which can be small.
        let (unit, digits) = if report.unit == "chips" {
            ("chips", 3)
        } else {
            ("prize equity", 6)
        };
        let rounded = |numbers: &[f64]| {
            let texts: Vec<String> = numbers
                .iter()
                .map(|number| format!("{number:.digits$}"))
                .collect();
            texts.join(" ")
        };
        put(
            text,
            format_args!("values by seat in {unit}: {}", rounded(&report.values)),
        );
        let what = if report.solver == "sample" {
            "largest gain"
        } else {
            "exploitability, the mean of the two gains"
        };
        put(
            text,
            format_args!(
                "gains from deviating by seat: {}; {what}: {}",
                rounded(&report.gains),
                rounded(&[report.exploitability])
            ),
        );
        let leaves = &report.leaves;
        let flops = match report.flop_values {
            "none" => "no line reaches the flop",
            "modeled" => {
                "the flops are valued by the equity model, which is a model and not a solution"
            }
            "solved" => "the flops are valued by solved play",
            _ => "some flops are valued by a model and some by solved play",
        };
        put(
            text,
            format_args!(
                "leaves: {} exact, {} solved, {} modeled; {flops}",
                leaves.exact, leaves.solved, leaves.modeled
            ),
        );
    }

    /// Writes the result as text. Of the decisions it shows the one that
    /// was asked for, or the first decision of each seat, and says how many
    /// it leaves out.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        self.write_summary(&mut text);
        self.write_report(&mut text);
        put(
            &mut text,
            format_args!(
                "decisions: for each action the share of all hands that take it, and the hand \
                 classes that take it more than half of the time"
            ),
        );
        let classes = HandClass::all();
        let mut left_out = None;
        let mut hidden = 0_usize;
        for decision in &self.decisions {
            if self.selected || decision.is_opening() {
                decision.write(&mut text, &classes);
            } else {
                hidden += 1;
                left_out.get_or_insert(decision);
            }
        }
        if let Some(first) = left_out {
            let more = if hidden == 1 {
                String::from("1 more decision is")
            } else {
                format!("{hidden} more decisions are")
            };
            put(
                &mut text,
                format_args!(
                    "{more} not shown; show one with --line, such as --line {}, or all of them \
                     with --json",
                    line_text(&first.line)
                ),
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raise_sizes_are_above_one() {
        assert_eq!(raise_sizes("2.5, 3"), Ok(RaiseList(vec![2.5, 3.0])));
        assert_eq!(raise_sizes(" None "), Ok(RaiseList(Vec::new())));
        // A size has an upper bound, and so has the growth per caller.
        assert_eq!(raise_sizes("1000"), Ok(RaiseList(vec![1_000.0])));
        for text in ["1000.5", "2,1001", "1e300", "1e9"] {
            assert!(raise_sizes(text).is_err(), "{text}");
        }
        for (text, number) in [("0", 0.0), ("1", 1.0), ("0.5", 0.5), ("1000", 1_000.0)] {
            assert_eq!(per_caller(text), Ok(number), "{text}");
        }
        for text in ["-1", "1000.5", "1e300", "inf", "nan", "x", ""] {
            assert!(per_caller(text).is_err(), "{text}");
        }
        for text in ["", "1", "0.5", "2,x", "2,,3", "inf", "-2"] {
            assert!(raise_sizes(text).is_err(), "{text}");
        }
        assert_eq!(share("0"), Ok(0.0));
        assert_eq!(share("1"), Ok(1.0));
        for text in ["-0.1", "1.1", "nan", "x"] {
            assert!(share(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_line_is_read_and_followed() {
        let PreflopLine(steps) = line(" Raise:250, ALL-IN ,allin:2000,,call").unwrap();
        let read: Vec<(&str, Option<u32>)> =
            steps.iter().map(|step| (step.name, step.amount)).collect();
        assert_eq!(
            read,
            [
                ("raise", Some(250)),
                ("all_in", None),
                ("all_in", Some(2_000)),
                ("call", None)
            ]
        );
        assert_eq!(line(""), Ok(PreflopLine(Vec::new())));
        for (text, reason) in [
            (
                "bet",
                "the action 1 is not fold, check, call, raise or all_in",
            ),
            ("fold,raise:x", "the chips of the action 2 are not a number"),
            ("call:100", "the action 1 takes no chips"),
        ] {
            assert_eq!(line(text), Err(String::from(reason)));
        }

        // Two players with 20 big blinds: the small blind folds, raises to
        // 250 or moves all-in.
        let tree = PreflopTree::build(&PreflopConfig::new(2, 2_000, 50, 100).unwrap()).unwrap();
        let steps = |text: &str| line(text).unwrap().0;
        assert_eq!(follow(&tree, &steps("")), Ok(0));
        let after_raise = follow(&tree, &steps("raise")).unwrap();
        assert_eq!(follow(&tree, &steps("raise:250")), Ok(after_raise));
        assert_eq!(lines(&tree)[after_raise], [PreflopAction::Raise(250)]);
        assert_eq!(
            follow(&tree, &steps("call")),
            Err(String::from(
                "the action 1 of the line, call, is not of the actions of the decision: fold, \
                 raise:250, all_in:2000"
            ))
        );
        assert_eq!(
            follow(&tree, &steps("fold")),
            Err(String::from(
                "the line ends the betting, so it leads to no decision"
            ))
        );
        assert_eq!(
            follow(&tree, &steps("fold,call")),
            Err(String::from(
                "the action 2 of the line, call, comes after the end of the betting"
            ))
        );
    }
}
