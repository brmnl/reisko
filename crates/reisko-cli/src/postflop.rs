//! The command `solve postflop`.

use reisko_cfr::Discount;
use reisko_postflop::{PostflopError, SolveOptions, Solver, Subgame};
use reisko_tree::{
    Action, BetSizes, BetTree, NodeId, NodeKind, Position, Rake, Street, TreeConfig,
};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::PostflopArgs;
use crate::error::CliError;
use crate::parse::SizeList;

/// The estimated memory of one node of a betting tree in bytes: the node
/// with its lists of actions and children. It is used to refuse a tree that
/// alone is larger than the memory limit before the tree is built.
const NODE_BYTES: u64 = 128;

/// The result of `solve postflop` as it is written.
#[derive(Debug, Serialize)]
pub(crate) struct PostflopOutput {
    schema: u32,
    kind: &'static str,
    settings: Settings,
    report: Report,
    hands: PerPlayer<Vec<Holding>>,
    decisions: Vec<Decision>,
}

/// One entry for each player.
#[derive(Debug, Serialize)]
struct PerPlayer<T> {
    out_of_position: T,
    in_position: T,
}

impl<T> PerPlayer<T> {
    fn new(mut entry: impl FnMut(Position) -> T) -> PerPlayer<T> {
        PerPlayer {
            out_of_position: entry(Position::OutOfPosition),
            in_position: entry(Position::InPosition),
        }
    }
}

impl From<[f64; 2]> for PerPlayer<f64> {
    fn from([out_of_position, in_position]: [f64; 2]) -> PerPlayer<f64> {
        PerPlayer {
            out_of_position: unsigned_zero(out_of_position),
            in_position: unsigned_zero(in_position),
        }
    }
}

/// The settings that the result depends on.
#[derive(Debug, Serialize)]
struct Settings {
    board: Vec<String>,
    street: &'static str,
    ranges: PerPlayer<String>,
    pot: u32,
    stack: u32,
    sizes: PerPlayer<Sizes>,
    max_raises: u8,
    all_in: bool,
    rake: f64,
    /// `None` when the rake has no cap.
    rake_cap: Option<u32>,
    target: f64,
    max_iterations: u64,
}

/// The bet and raise sizes of one player.
#[derive(Debug, Serialize)]
struct Sizes {
    bets: Vec<f64>,
    raises: Vec<f64>,
}

/// What the solve reached.
#[derive(Debug, Serialize)]
struct Report {
    iterations: u64,
    converged: bool,
    exploitability: f64,
    exploitability_share: f64,
    values: PerPlayer<f64>,
    gains: PerPlayer<f64>,
    memory_bytes: u64,
}

/// A hand of a range with its weight and its value at the start.
#[derive(Debug, Serialize)]
struct Holding {
    hand: String,
    weight: f64,
    value: f64,
}

/// A decision of the starting street.
#[derive(Debug, Serialize)]
struct Decision {
    node: NodeId,
    path: Vec<Move>,
    player: &'static str,
    pot: u32,
    actions: Vec<ActionEntry>,
}

/// An action as it is written.
#[derive(Debug, Clone, Serialize)]
struct Move {
    action: &'static str,
    /// `None` for a fold, a check and a call.
    amount: Option<u32>,
}

impl From<Action> for Move {
    fn from(action: Action) -> Move {
        let (action, amount) = match action {
            Action::Fold => ("fold", None),
            Action::Check => ("check", None),
            Action::Call => ("call", None),
            Action::Bet(chips) => ("bet", Some(chips)),
            Action::Raise(chips) => ("raise", Some(chips)),
            Action::AllIn(chips) => ("all_in", Some(chips)),
        };
        Move { action, amount }
    }
}

/// An action of a decision with its frequency and value for every hand of
/// the player who acts.
#[derive(Debug, Serialize)]
struct ActionEntry {
    action: &'static str,
    amount: Option<u32>,
    frequencies: Vec<f64>,
    values: Vec<f64>,
}

/// Returns a number with a zero written as `0.0`. A result of the solver
/// can be a negative zero, which would be written as `-0.0`.
fn unsigned_zero(number: f64) -> f64 {
    if number == 0.0 { 0.0 } else { number }
}

/// Returns the name of a player as it is written.
const fn player_name(position: Position) -> &'static str {
    match position {
        Position::OutOfPosition => "out_of_position",
        Position::InPosition => "in_position",
    }
}

/// Returns the name of a street as it is written.
const fn street_name(street: Street) -> &'static str {
    match street {
        Street::Flop => "flop",
        Street::Turn => "turn",
        Street::River => "river",
    }
}

/// Returns the sizes of one player: the player's own lists where they were
/// given, and the lists for both players otherwise.
fn sizes(args: &PostflopArgs, bets: Option<&SizeList>, raises: Option<&SizeList>) -> Sizes {
    Sizes {
        bets: bets.unwrap_or(&args.bet_sizes).0.clone(),
        raises: raises.unwrap_or(&args.raise_sizes).0.clone(),
    }
}

/// Builds the betting tree, unless the tree alone is larger than the memory
/// limit.
fn tree(args: &PostflopArgs, sizes: &PerPlayer<Sizes>) -> Result<BetTree, CliError> {
    // A flop was dealt in every postflop spot, so the rule "no flop, no
    // drop" has no effect.
    let rake = Rake::new(args.rake, args.rake_cap.unwrap_or(u32::MAX), false)?;
    let mut config = TreeConfig::new(args.board.street, args.pot, args.stack)
        .with_max_raises(args.max_raises)
        .with_all_in(!args.no_all_in)
        .with_rake(rake);
    for street in Street::ALL {
        for (position, sizes) in [
            (Position::OutOfPosition, &sizes.out_of_position),
            (Position::InPosition, &sizes.in_position),
        ] {
            let sizes = BetSizes::new(&sizes.bets, &sizes.raises);
            config = config.with_sizes_for(street, position, sizes);
        }
    }

    // The size of the tree is counted without building it.
    let nodes = config.stats()?.nodes();
    let needed = u64::try_from(nodes)
        .unwrap_or(u64::MAX)
        .saturating_mul(NODE_BYTES);
    if needed > args.memory_limit {
        return Err(CliError::TreeMemory {
            nodes,
            needed,
            limit: args.memory_limit,
        });
    }
    Ok(BetTree::build(&config)?)
}

/// Solves the subgame that the arguments describe.
pub(crate) fn solve(args: &PostflopArgs) -> Result<PostflopOutput, CliError> {
    let sizes = PerPlayer {
        out_of_position: sizes(
            args,
            args.oop_bet_sizes.as_ref(),
            args.oop_raise_sizes.as_ref(),
        ),
        in_position: sizes(
            args,
            args.ip_bet_sizes.as_ref(),
            args.ip_raise_sizes.as_ref(),
        ),
    };
    let tree = tree(args, &sizes)?;

    let out_of_position: Vec<_> = args.oop.range.iter().collect();
    let in_position: Vec<_> = args.ip.range.iter().collect();
    let subgame = Subgame::new(&args.board.cards, &out_of_position, &in_position, tree)?;
    let memory_bytes = subgame.memory_bytes();
    let solver = Solver::with_memory_limit(subgame, Discount::dcfr(), args.memory_limit).map_err(
        |error| match error {
            PostflopError::MemoryLimit { needed, limit } => CliError::SolveMemory { needed, limit },
            other => CliError::Subgame(other),
        },
    )?;
    let mut solver = solver.with_threads(usize::try_from(args.threads).unwrap_or(usize::MAX));
    let options = SolveOptions::new()
        .with_target(args.target)
        .with_max_iterations(args.max_iterations);
    let reached = solver.solve(&options);

    let settings = Settings {
        board: args.board.cards.iter().map(ToString::to_string).collect(),
        street: street_name(args.board.street),
        ranges: PerPlayer {
            out_of_position: args.oop.notation.clone(),
            in_position: args.ip.notation.clone(),
        },
        pot: args.pot,
        stack: args.stack,
        sizes,
        max_raises: args.max_raises,
        all_in: !args.no_all_in,
        rake: args.rake,
        rake_cap: args.rake_cap,
        target: args.target,
        max_iterations: args.max_iterations,
    };
    let report = Report {
        iterations: reached.iterations(),
        converged: reached.converged(),
        exploitability: reached.exploitability(),
        exploitability_share: reached.exploitability_share(),
        values: reached.values().into(),
        gains: reached.gains().into(),
        memory_bytes,
    };
    Ok(PostflopOutput {
        schema: SCHEMA,
        kind: "postflop",
        settings,
        report,
        hands: PerPlayer::new(|position| hands(&solver, position)),
        decisions: decisions(&solver, args.root_only),
    })
}

/// Returns the hands of a player in the order of the solver, each with its
/// weight and its value under the solved strategy.
fn hands(solver: &Solver, position: Position) -> Vec<Holding> {
    let subgame = solver.subgame();
    subgame
        .hands(position)
        .iter()
        .zip(subgame.weights(position))
        .zip(solver.hand_values(position))
        .map(|((cards, &weight), value)| Holding {
            hand: format!("{}{}", cards[0], cards[1]),
            weight,
            value: unsigned_zero(value),
        })
        .collect()
}

/// Returns the decisions of the starting street in the order of the tree,
/// or only the first one.
fn decisions(solver: &Solver, root_only: bool) -> Vec<Decision> {
    let tree = solver.subgame().tree();
    let mut found = Vec::new();
    // The nodes still to visit with the actions that lead to them. The
    // children of a node are pushed in reverse, so the walk is depth first
    // in the order of the actions, which is the order of the node numbers.
    let mut pending: Vec<(NodeId, Vec<Move>)> = vec![(0, Vec::new())];
    while let Some((id, path)) = pending.pop() {
        let Some(node) = tree.node(id) else {
            continue;
        };
        // A node after a dealt card is reached only through a chance node,
        // which is not a decision. So every decision found here is on the
        // starting street.
        let NodeKind::Decision {
            player,
            actions,
            children,
        } = node.kind()
        else {
            continue;
        };
        let (Some(strategy), Some(values)) = (solver.strategy(id), solver.action_values(id)) else {
            continue;
        };
        let entries = actions
            .iter()
            .enumerate()
            .map(|(index, &action)| {
                let Move { action, amount } = Move::from(action);
                ActionEntry {
                    action,
                    amount,
                    frequencies: strategy.action(index).unwrap_or_default().to_vec(),
                    values: values
                        .action(index)
                        .unwrap_or_default()
                        .iter()
                        .map(|&value| unsigned_zero(value))
                        .collect(),
                }
            })
            .collect();
        found.push(Decision {
            node: id,
            path: path.clone(),
            player: player_name(*player),
            pot: node.pot(),
            actions: entries,
        });
        if root_only {
            break;
        }
        for (&action, &child) in actions.iter().zip(children).rev() {
            let mut next = path.clone();
            next.push(Move::from(action));
            pending.push((child, next));
        }
    }
    found
}
