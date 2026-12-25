//! The command `evaluate`: a decision for one hand against a pack.

use std::slice;

use reisko_cards::Card;
use reisko_study::{
    Evaluated, Evaluation, LaterSpot, LiveOptions, NotCovered, OffTree, ReferenceKind, Spot,
    TurnSolve, TurnSolved,
};
use reisko_tree::{Action, BetTree, NodeId, NodeKind};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::EvaluateArgs;
use crate::error::CliError;
use crate::line::{LineArg, Step, Walked, walk};
use crate::packs::{Move, line, percent, player_name, rejected};
use crate::study::{Reason, cards, failed, flop_line, line_words, moves, open, table};
use crate::work::shown;

/// The result of `evaluate`.
#[derive(Debug, Serialize)]
pub(crate) struct EvaluateOutput {
    schema: u32,
    kind: &'static str,
    pack: String,
    flop: String,
    hand: String,
    line: Vec<Move>,
    /// `None` for a decision of the flop.
    turn: Option<String>,
    turn_line: Option<Vec<Move>>,
    river: Option<String>,
    river_line: Option<Vec<Move>>,
    covered: bool,
    /// `None` for a spot that is covered.
    not_covered: Option<Reason>,
    /// `None` for a spot that is not covered.
    evaluation: Option<EvaluationView>,
}

/// The evaluation of a decision.
#[derive(Debug, Serialize)]
struct EvaluationView {
    node: NodeId,
    player: &'static str,
    pot: u32,
    actions: Vec<ActionView>,
    /// The index of the action with the highest value.
    best: usize,
    /// The value of the hand at the decision.
    value: f64,
    selected: Option<SelectedView>,
    translations: Vec<TranslationView>,
    approximate: bool,
    reference: ReferenceView,
}

/// An action of the decision for the hand.
#[derive(Debug, Serialize)]
struct ActionView {
    action: &'static str,
    amount: Option<u32>,
    frequency: f64,
    value: f64,
}

/// The selected action and what it loses against the best action.
#[derive(Debug, Serialize)]
struct SelectedView {
    index: usize,
    loss_chips: f64,
    loss_big_blinds: Option<f64>,
    loss_pot_share: f64,
}

/// A size that was replaced by a size of the tree.
#[derive(Debug, Serialize)]
struct TranslationView {
    /// The place of the action in the line, counted from 0. `None` for the
    /// selected action.
    place: Option<usize>,
    played: Move,
    used: Move,
}

/// The strategy that the evaluation compares with.
#[derive(Debug, Serialize)]
struct ReferenceView {
    kind: &'static str,
    job: String,
    solver_version: String,
    generated: String,
    exploitability_share: Option<f64>,
    /// The accuracy of a safe re-solve: the larger exploitability of its
    /// two solves, each in its own game, or that of the one solve of a
    /// safe re-solve of one player. `None` for every other kind.
    re_solve_accuracy_share: Option<f64>,
    /// For a safe re-solve of one player: how much of the range of the
    /// other player plays on in the game of the re-solve. `None` for every
    /// other kind.
    plays_on_share: Option<f64>,
    /// The iterations of a live solve. `None` for a stored solution.
    iterations: Option<u64>,
    /// Whether a live solve reached its target.
    converged: Option<bool>,
}

/// What a live solve reached.
type Live = Option<(u64, bool)>;

/// The result of the library, or a reason that names the street of a line.
enum Outcome {
    Library(Evaluated, Live),
    NotCovered(Reason),
}

/// Evaluates a decision of the flop against the stored strategy, or a
/// decision of the turn or the river against a live solve.
pub(crate) fn evaluate(args: &EvaluateArgs) -> Result<EvaluateOutput, CliError> {
    let library = open(&args.pack)?;
    let mut seen: Vec<Card> = Vec::with_capacity(7);
    let given = args.flop.0.iter().chain(&args.hand.0);
    for card in given.chain(&args.turn).chain(&args.river) {
        if seen.contains(card) {
            let reason = format!("the card {card} is given more than once");
            return Err(rejected(&args.pack, reason));
        }
        seen.push(*card);
    }
    let flop = flop_line(&library, &args.pack, args.line.as_ref())?;
    let off_tree = if args.translate {
        OffTree::Translate
    } else {
        OffTree::NotCovered
    };
    let mut output = EvaluateOutput {
        schema: SCHEMA,
        kind: "evaluation",
        pack: shown(&args.pack),
        flop: cards(&args.flop.0),
        hand: cards(&args.hand.0),
        line: moves(&flop.actions),
        turn: args.turn.map(|card| card.to_string()),
        turn_line: None,
        river: args.river.map(|card| card.to_string()),
        river_line: None,
        covered: false,
        not_covered: None,
        evaluation: None,
    };
    let outcome = match args.turn {
        None => {
            let tree = library.job().tree();
            let mut spot = Spot::new(args.flop.0, args.hand.0)
                .after(&flop.actions)
                .with_off_tree(off_tree);
            if let Some(selected) = selected(args, tree, flop.node)? {
                spot = spot.selecting(selected);
            }
            if let Some(chips) = args.big_blind {
                spot = spot.with_big_blind(chips);
            }
            let evaluated = library.evaluate(&spot);
            Outcome::Library(evaluated.map_err(|error| failed(&args.pack, &error))?, None)
        }
        Some(turn) => {
            // The solve of the turn starts from the hands that take the
            // line of the flop as it is in the tree. A size that would need
            // translating there is an error, not a spot.
            if let Some(left) = flop
                .left
                .as_ref()
                .filter(|left| args.translate && left.size)
            {
                let reason = format!(
                    "{}; --translate does not replace a size of the line of the flop when --turn \
                     is given",
                    left.reason
                );
                return Err(rejected(&args.pack, reason));
            }
            let mut options = LiveOptions::new();
            let mut solve = options.solve_options();
            if let Some(target) = args.target {
                solve = solve.with_target(target);
            }
            if let Some(limit) = args.max_iterations {
                solve = solve.with_max_iterations(limit);
            }
            options = options.with_solve_options(solve);
            if let Some(limit) = args.memory_limit {
                options = options.with_memory_limit(limit);
            }
            options = options.with_ranges_only(args.from_ranges);
            // The command has no time limit, so the solve is never stopped.
            let solved = library
                .solve_turn(args.flop.0, &flop.actions, turn, &options, |_| false)
                .map_err(|error| failed(&args.pack, &error))?;
            match solved {
                // The line of the flop is the one that the library walked.
                TurnSolved::NotCovered(NotCovered::Line(place)) => {
                    Outcome::NotCovered(Reason::in_line("flop", place, flop.actions.len()))
                }
                TurnSolved::NotCovered(reason) => Outcome::NotCovered(Reason::from(reason)),
                TurnSolved::Covered(solve) => later(args, &solve, off_tree, &mut output)?,
            }
        }
    };
    match outcome {
        Outcome::Library(Evaluated::Covered(evaluation), live) => {
            output.covered = true;
            output.evaluation = Some(view(&evaluation, live));
        }
        Outcome::Library(Evaluated::NotCovered(reason), _) => {
            output.not_covered = Some(Reason::from(reason));
        }
        Outcome::NotCovered(reason) => output.not_covered = Some(reason),
    }
    Ok(output)
}

/// Returns the selected action of the arguments as an action at a node.
fn selected(
    args: &EvaluateArgs,
    tree: &BetTree,
    node: Option<NodeId>,
) -> Result<Option<Action>, CliError> {
    let Some(step) = &args.select else {
        return Ok(None);
    };
    let name = |_| String::from("the selected action");
    let walked = walk(tree, node, slice::from_ref(step), &name)
        .map_err(|reason| rejected(&args.pack, reason))?;
    Ok(walked.actions.first().copied())
}

/// Evaluates a decision of the turn or the river against a live solve.
fn later(
    args: &EvaluateArgs,
    solve: &TurnSolve,
    off_tree: OffTree,
    output: &mut EvaluateOutput,
) -> Result<Outcome, CliError> {
    let refused = |reason: String| rejected(&args.pack, reason);
    let steps = |line: &Option<LineArg>| line.as_ref().map_or_else(Vec::new, |line| line.0.clone());
    let (turn_steps, river_steps): (Vec<Step>, Vec<Step>) =
        (steps(&args.turn_line), steps(&args.river_line));
    let tree = solve.solver().subgame().tree();
    let name = |place| format!("the action {} of the line of the turn", place + 1);
    let turn = walk(tree, Some(0), &turn_steps, &name).map_err(refused)?;
    // The line of the river starts below the node at which the river card
    // is dealt.
    let dealt = turn.node.and_then(|node| match tree.node(node)?.kind() {
        NodeKind::Chance { child } => Some(*child),
        _ => None,
    });
    // The line of the turn stays in the tree and ends before the river card
    // is dealt. The line of the river then has no place in the tree. The
    // answer is that of the line of the turn alone, whatever the line of
    // the river and the selected action are.
    let ends_early = args.river.is_some() && turn.node.is_some() && dealt.is_none();
    let name = |place| format!("the action {} of the line of the river", place + 1);
    let river = if ends_early {
        Walked {
            actions: Vec::new(),
            node: None,
            left: None,
        }
    } else {
        walk(tree, dealt, &river_steps, &name).map_err(refused)?
    };

    let mut spot = LaterSpot::new(args.hand.0)
        .after(&turn.actions)
        .with_off_tree(off_tree);
    output.turn_line = Some(moves(&turn.actions));
    let mut last = turn.node;
    if let Some(card) = args.river {
        spot = spot.on_river(card, &river.actions);
        output.river_line = Some(if ends_early {
            river_steps.iter().map(Step::written).collect()
        } else {
            moves(&river.actions)
        });
        last = river.node;
    }
    if !ends_early && let Some(selected) = selected(args, tree, last)? {
        spot = spot.selecting(selected);
    }
    if let Some(chips) = args.big_blind {
        spot = spot.with_big_blind(chips);
    }
    let evaluated = solve
        .evaluate(&spot)
        .map_err(|error| failed(&args.pack, &error))?;
    // The library counts the place of an action through the lines of the
    // turn and the river.
    if let Evaluated::NotCovered(NotCovered::Line(place)) = evaluated {
        let (on_turn, on_river) = (turn.actions.len(), river.actions.len());
        return Ok(Outcome::NotCovered(if place < on_turn {
            Reason::in_line("turn", place, on_turn)
        } else if place - on_turn < on_river {
            Reason::in_line("river", place - on_turn, on_river)
        } else {
            Reason::in_line("turn", on_turn, on_turn)
        }));
    }
    if ends_early {
        let on_turn = turn.actions.len();
        return Ok(Outcome::NotCovered(match evaluated {
            Evaluated::NotCovered(reason) => Reason::from(reason),
            Evaluated::Covered(_) => Reason::in_line("turn", on_turn, on_turn),
        }));
    }
    let report = solve.report();
    Ok(Outcome::Library(
        evaluated,
        Some((report.iterations(), report.converged())),
    ))
}

/// Returns an evaluation of the library as the result writes it.
fn view(evaluation: &Evaluation, live: Live) -> EvaluationView {
    let reference = evaluation.reference();
    EvaluationView {
        node: evaluation.node(),
        player: player_name(evaluation.player()),
        pot: evaluation.pot(),
        actions: evaluation
            .actions()
            .iter()
            .map(|result| {
                let Move { action, amount } = Move::from(result.action());
                ActionView {
                    action,
                    amount,
                    frequency: result.frequency(),
                    value: result.value(),
                }
            })
            .collect(),
        best: evaluation.best(),
        value: evaluation.value(),
        selected: evaluation.selected().map(|selected| SelectedView {
            index: selected.index(),
            loss_chips: selected.loss().chips(),
            loss_big_blinds: selected.loss().big_blinds(),
            loss_pot_share: selected.loss().pot_share(),
        }),
        translations: evaluation
            .translations()
            .iter()
            .map(|translation| TranslationView {
                place: translation.place(),
                played: Move::from(translation.played()),
                used: Move::from(translation.used()),
            })
            .collect(),
        approximate: evaluation.is_approximate(),
        reference: ReferenceView {
            kind: match reference.kind() {
                ReferenceKind::Stored => "stored",
                ReferenceKind::LiveSolve => "live_solve",
                ReferenceKind::SafeResolve => "safe_resolve",
                ReferenceKind::SafeResolveOfOnePlayer => "safe_resolve_of_one_player",
                // The library can name more kinds in a later version.
                _ => "other",
            },
            job: reference.job().to_owned(),
            solver_version: reference.solver_version().to_owned(),
            generated: reference.generated().to_owned(),
            exploitability_share: reference.exploitability_share(),
            re_solve_accuracy_share: reference.re_solve_accuracy_share(),
            plays_on_share: reference.plays_on_share(),
            iterations: live.map(|(iterations, _)| iterations),
            converged: live.map(|(_, converged)| converged),
        },
    }
}

impl EvaluateOutput {
    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("pack: {}", self.pack));
        line(
            &mut text,
            format_args!(
                "flop {}, hand {}, line {}",
                self.flop,
                self.hand,
                line_words(&self.line)
            ),
        );
        if let (Some(turn), Some(moves)) = (&self.turn, &self.turn_line) {
            line(
                &mut text,
                format_args!("turn {turn}, line {}", line_words(moves)),
            );
        } else if let Some(turn) = &self.turn {
            line(&mut text, format_args!("turn {turn}"));
        }
        if let (Some(river), Some(moves)) = (&self.river, &self.river_line) {
            line(
                &mut text,
                format_args!("river {river}, line {}", line_words(moves)),
            );
        }
        if let Some(reason) = &self.not_covered {
            text.push_str(&reason.line());
        }
        if let Some(evaluation) = &self.evaluation {
            evaluation.write(&mut text);
        }
        text
    }
}

impl EvaluationView {
    fn write(&self, text: &mut String) {
        line(
            text,
            format_args!("node {}: {} acts, pot {}", self.node, self.player, self.pot),
        );
        let name = |action: &ActionView| {
            Move {
                action: action.action,
                amount: action.amount,
            }
            .text()
        };
        let mut rows = vec![vec![
            String::from("action"),
            String::from("frequency"),
            String::from("value"),
            String::new(),
        ]];
        for (index, action) in self.actions.iter().enumerate() {
            let mut marks = Vec::new();
            if index == self.best {
                marks.push("best");
            }
            if self
                .selected
                .as_ref()
                .is_some_and(|found| found.index == index)
            {
                marks.push("selected");
            }
            rows.push(vec![
                name(action),
                format!("{:.4}", action.frequency),
                format!("{:.3}", action.value),
                marks.join(", "),
            ]);
        }
        text.push_str(&table(&rows));
        line(
            text,
            format_args!("value of the hand: {:.3} chips", self.value),
        );
        if let Some(selected) = &self.selected {
            let big_blinds = selected
                .loss_big_blinds
                .map_or_else(String::new, |loss| format!(", {loss:.3} big blinds"));
            line(
                text,
                format_args!(
                    "loss of the selected action: {:.3} chips{big_blinds}, {} of the pot",
                    selected.loss_chips,
                    percent(selected.loss_pot_share)
                ),
            );
        }
        for translation in &self.translations {
            let place = translation.place.map_or_else(
                || String::from("the selected action"),
                |place| format!("the action {} of the line", place + 1),
            );
            line(
                text,
                format_args!(
                    "translated: {place}, {}, counts as {}",
                    translation.played.text(),
                    translation.used.text()
                ),
            );
        }
        if self.approximate {
            line(
                text,
                format_args!("approximate: the numbers belong to the translated sizes"),
            );
        }
        self.reference.write(text, self.player);
    }
}

impl ReferenceView {
    /// Writes what the evaluation compares with, and how accurate it is.
    /// `player` is the player who acts at the decision.
    fn write(&self, text: &mut String, player: &str) {
        let reference = self;
        // The exploitability is that of the game that the numbers above
        // are of. A safe re-solve names that game, because the number is
        // not what its target is compared with. A safe re-solve of one
        // player has no such game and says so.
        let accuracy = match (reference.exploitability_share, reference.plays_on_share) {
            (None, Some(_)) => String::from(
                "no exploitability from the ranges, because the other player has no range on \
                 this line",
            ),
            (None, None) => String::from("exploitability not stated"),
            (Some(share), _) => match reference.re_solve_accuracy_share {
                Some(_) => format!(
                    "exploitability of the two strategies against each other from the ranges \
                     {} of the pot",
                    percent(share)
                ),
                None => format!("exploitability {} of the pot", percent(share)),
            },
        };
        let source = match (reference.iterations, reference.converged) {
            (Some(iterations), Some(converged)) => {
                let target = if converged { "reached" } else { "missed" };
                match (reference.re_solve_accuracy_share, reference.plays_on_share) {
                    (Some(share), Some(_)) => format!(
                        "a safe re-solve of one player, {player}, with the values of the pack, \
                         {iterations} iterations, target {target}, accuracy of the re-solve in \
                         its own game {} of the pot",
                        percent(share)
                    ),
                    (Some(share), None) => format!(
                        "a safe re-solve with the values of the pack, {iterations} iterations, \
                         target {target}, accuracy of the re-solve in its own game {} of the pot",
                        percent(share)
                    ),
                    (None, _) => format!(
                        "a live solve from ranges, not a safe re-solve, {iterations} \
                         iterations, target {target}"
                    ),
                }
            }
            _ => String::from("the stored solution"),
        };
        line(
            text,
            format_args!(
                "reference: {source}; job {}, solver {}, generated {}, {accuracy}",
                reference.job, reference.solver_version, reference.generated
            ),
        );
        match (reference.re_solve_accuracy_share, reference.plays_on_share) {
            (Some(_), Some(share)) => {
                line(
                    text,
                    format_args!(
                        "covers: {player} only; the stored strategy never takes this line of \
                         the flop with the other player, so a decision of the other player is \
                         not covered"
                    ),
                );
                line(
                    text,
                    format_args!(
                        "values: those of the actions against the hands with which the other \
                         player plays on in the game of the re-solve, {} of the range of that \
                         player; the fewer these hands are, the less the values say, and \
                         actions that a hand mixes can differ in value",
                        percent(share)
                    ),
                );
            }
            (Some(_), None) => line(
                text,
                format_args!(
                    "values: those of the actions against the re-solved strategy of the other \
                     player; a safe strategy need not be a best response to it, so actions that \
                     it mixes can differ in value"
                ),
            ),
            (None, _) => {}
        }
    }
}
