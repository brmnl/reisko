//! The command `inspect`: show the manifest of a pack, or a decision on a
//! flop with the strategy of one hand or of the whole range.

use std::fmt::Write as _;

use reisko_cards::{Card, canonical_flop};
use reisko_cli::Job;
use reisko_reader::Lookup;
use reisko_tree::NodeKind;
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::InspectArgs;
use crate::error::CliError;
use crate::line::{Step, fitting};
use crate::packs::{
    Decision, Move, Opened, UNREADABLE, flop_decisions, line, percent, player_name, rejected,
};
use crate::work::{flop_name, shown};

/// The result of `inspect` as it is written.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum InspectOutput {
    /// The manifest of the pack.
    Manifest(Box<ManifestView>),
    /// A decision on a flop.
    Decision(Box<DecisionView>),
}

/// The manifest of a pack.
#[derive(Debug, Serialize)]
pub(crate) struct ManifestView {
    schema: u32,
    kind: &'static str,
    pack: String,
    format_version: u32,
    solver_version: String,
    generated: String,
    license: String,
    origin: Origin,
    content: Content,
    flops: usize,
    blocks: usize,
    /// Whether the pack carries the values for a safe re-solve of the turn,
    /// as its job says.
    turn_values: bool,
    exploitability_share: Option<Shares>,
    /// The job that made the pack, with every default filled in.
    job: Job,
}

/// Who made the data of a pack, and from which job file.
#[derive(Debug, Serialize)]
struct Origin {
    generated_by: String,
    job: String,
}

/// The content hashes of a pack.
#[derive(Debug, Serialize)]
struct Content {
    index_sha256: String,
    blocks_sha256: String,
}

/// The exploitability of the flops of a pack as a share of the pot.
#[derive(Debug, Serialize)]
struct Shares {
    target: f64,
    worst: f64,
    mean: f64,
    above_target: usize,
}

/// A decision on a flop with the strategy of hands.
#[derive(Debug, Serialize)]
pub(crate) struct DecisionView {
    schema: u32,
    kind: &'static str,
    pack: String,
    /// The flop as it was given, and as the pack holds it.
    flop: String,
    canonical_flop: String,
    node: usize,
    /// The actions that lead to the decision from the start of the flop.
    line: Vec<Move>,
    player: &'static str,
    pot: u32,
    actions: Vec<ActionView>,
    /// The hand that was asked for, or every hand of the range of the
    /// player who acts, with the suits of the flop as it was given.
    hands: Vec<HandView>,
}

/// An action of a decision and where it leads.
#[derive(Debug, Serialize)]
struct ActionView {
    action: &'static str,
    amount: Option<u32>,
    /// The node that the action leads to.
    node: usize,
    /// What happens there: `decision`, `next_card`, `fold` or `showdown`.
    leads_to: &'static str,
    /// Whether the pack holds the decision that the action leads to.
    stored: bool,
}

/// The strategy of one hand at a decision.
#[derive(Debug, Serialize)]
struct HandView {
    hand: String,
    /// The weight of the hand in the range of the job. 0 if the hand is
    /// not in the range.
    weight: f64,
    frequencies: Vec<f64>,
    values: Vec<f64>,
}

/// Shows the manifest of a pack or a decision on a flop.
pub(crate) fn inspect(args: &InspectArgs) -> Result<InspectOutput, CliError> {
    let pack = Opened::open(&args.pack)?;
    if let Some(flop) = &args.flop {
        let view = decision(args, &pack, flop.0)?;
        return Ok(InspectOutput::Decision(Box::new(view)));
    }
    if args.node.is_some() || args.line.is_some() || args.hand.is_some() {
        let reason = "a node, a line or a hand needs a flop; give one with --flop";
        return Err(rejected(&args.pack, reason));
    }
    Ok(InspectOutput::Manifest(Box::new(manifest(&pack))))
}

/// Returns the manifest of a pack.
fn manifest(pack: &Opened) -> ManifestView {
    let manifest = pack.reader.manifest();
    let info = pack.info();
    let target = pack.job.solve_options().target();
    let shares: Vec<f64> = info.exploitabilities().map(|(_, share)| share).collect();
    let count = f64::from(u32::try_from(shares.len()).unwrap_or(u32::MAX));
    ManifestView {
        schema: SCHEMA,
        kind: "manifest",
        pack: shown(&pack.path),
        format_version: manifest.format_version(),
        solver_version: info.solver_version().to_owned(),
        generated: info.generated().to_owned(),
        license: info.license().to_owned(),
        origin: Origin {
            generated_by: info.generated_by().to_owned(),
            job: info.job().to_owned(),
        },
        content: Content {
            index_sha256: manifest.index_sha256().to_owned(),
            blocks_sha256: manifest.blocks_sha256().to_owned(),
        },
        flops: pack.flops().len(),
        blocks: pack.reader.entries().len(),
        turn_values: pack.job.turn_values(),
        exploitability_share: (!shares.is_empty()).then(|| Shares {
            target,
            worst: shares.iter().copied().fold(0.0, f64::max),
            mean: shares.iter().sum::<f64>() / count,
            above_target: shares.iter().filter(|share| **share > target).count(),
        }),
        job: pack.job.clone(),
    }
}

/// Finds the decision that a line of actions leads to. An action is
/// written as `check`, `fold`, `call`, `bet`, `raise` or `all_in`, with
/// its chips after a colon if the decision has more than one action of
/// that name: `bet:30`.
///
/// The line is parsed as every command parses one, so the names and the
/// chips of its steps are checked already.
fn follow<'a>(decisions: &'a [Decision], steps: &[Step]) -> Result<&'a Decision, String> {
    let find = |node: usize| decisions.iter().find(|decision| decision.node == node);
    let mut current = find(0).ok_or_else(|| String::from("the tree has no decision"))?;
    for (step, written) in steps.iter().enumerate() {
        let token = &written.text;
        let matching = fitting(written, &current.actions);
        let available = || {
            let moves: Vec<String> = current
                .actions
                .iter()
                .map(|action| Move::from(*action).text())
                .collect();
            moves.join(", ")
        };
        let [index] = matching[..] else {
            let problem = if matching.is_empty() {
                "is not"
            } else {
                "is more than one"
            };
            return Err(format!(
                "the action {} of the line, {token}, {problem} of the actions of the decision: {}",
                step + 1,
                available()
            ));
        };
        current = find(current.children[index]).ok_or_else(|| {
            format!(
                "the action {} of the line, {token}, ends the betting of the flop; the pack \
                 holds the decisions of the flop only",
                step + 1
            )
        })?;
    }
    Ok(current)
}

/// Says why a lookup found no numbers: the pack does not hold the flop,
/// it holds the flop but not the node, or it holds the block in a form that
/// the reader skips.
fn not_shown<T>(pack: &Opened, canonical: [Card; 3], node: u32, found: &Lookup<T>) -> String {
    let flop = flop_name(canonical);
    let ids = canonical.map(Card::id);
    let held = pack.reader.entries();
    if matches!(found, Lookup::Unsupported) {
        format!("the pack holds the node {node} of the flop {flop}, but {UNREADABLE}")
    } else if held.iter().any(|entry| entry.key().flop() == ids) {
        format!("the pack holds the flop {flop}, but not the node {node} of it")
    } else {
        format!("the pack does not hold the flop {flop}")
    }
}

/// Returns a decision on a flop with the strategy of a hand or of the
/// range.
fn decision(args: &InspectArgs, pack: &Opened, flop: [Card; 3]) -> Result<DecisionView, CliError> {
    let refused = |reason: String| rejected(&args.pack, reason);
    let decisions = flop_decisions(pack.job.tree());
    let found = match (&args.line, args.node) {
        (Some(_), Some(_)) => return Err(refused(String::from("give --node or --line, not both"))),
        (Some(line), None) => follow(&decisions, &line.0).map_err(refused)?,
        (None, node) => {
            let node = usize::try_from(node.unwrap_or(0)).unwrap_or(usize::MAX);
            decisions
                .iter()
                .find(|decision| decision.node == node)
                .ok_or_else(|| {
                    let nodes: Vec<String> = decisions
                        .iter()
                        .map(|decision| decision.node.to_string())
                        .collect();
                    refused(format!(
                        "the node {node} is not a decision of the flop; the decisions of the \
                         flop are the nodes {}",
                        nodes.join(", ")
                    ))
                })?
        }
    };
    let (canonical, _) = canonical_flop(flop);
    let node = u32::try_from(found.node).unwrap_or(u32::MAX);
    let lookup = |hand: [Card; 2]| -> Result<(Vec<f64>, Vec<f64>), CliError> {
        let read = |found| match found {
            Ok(Lookup::Found(numbers)) => Ok(numbers),
            Ok(other) => Err(refused(not_shown(pack, canonical, node, &other))),
            Err(error) => Err(refused(format!("{error}"))),
        };
        Ok((
            read(pack.reader.frequencies(flop, node, hand))?,
            read(pack.reader.values(flop, node, hand))?,
        ))
    };
    let range = pack.job.range(found.player);
    let mut hands = Vec::new();
    let listed: Vec<([Card; 2], f64)> = match &args.hand {
        Some(hand) => vec![(hand.0, range.weight(hand.0))],
        None => range.without(&flop).iter().collect(),
    };
    for (hand, weight) in listed {
        let (frequencies, values) = lookup(hand)?;
        hands.push(HandView {
            hand: format!("{}{}", hand[0], hand[1]),
            weight,
            frequencies,
            values,
        });
    }

    let tree = pack.job.tree();
    let actions = found
        .actions
        .iter()
        .zip(&found.children)
        .map(|(action, child)| {
            let Move { action, amount } = Move::from(*action);
            let leads_to = match tree.node(*child).map(reisko_tree::Node::kind) {
                Some(NodeKind::Decision { .. }) => "decision",
                Some(NodeKind::Chance { .. }) => "next_card",
                Some(NodeKind::Fold { .. }) => "fold",
                _ => "showdown",
            };
            ActionView {
                action,
                amount,
                node: *child,
                leads_to,
                stored: decisions.iter().any(|decision| decision.node == *child),
            }
        })
        .collect();
    Ok(DecisionView {
        schema: SCHEMA,
        kind: "decision",
        pack: shown(&args.pack),
        flop: flop_name(flop),
        canonical_flop: flop_name(canonical),
        node: found.node,
        line: found
            .line
            .iter()
            .map(|action| Move::from(*action))
            .collect(),
        player: player_name(found.player),
        pot: found.pot,
        actions,
        hands,
    })
}

/// Returns the short name of an action for a column of a table.
fn column(action: &ActionView) -> String {
    match action.amount {
        Some(amount) => format!("{}:{amount}", action.action),
        None => action.action.to_owned(),
    }
}

impl InspectOutput {
    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        match self {
            InspectOutput::Manifest(view) => view.text(),
            InspectOutput::Decision(view) => view.text(),
        }
    }
}

impl ManifestView {
    fn text(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("pack: {}", self.pack));
        line(
            &mut text,
            format_args!(
                "format {}, solver {}, generated {}",
                self.format_version, self.solver_version, self.generated
            ),
        );
        line(&mut text, format_args!("license: {}", self.license));
        line(
            &mut text,
            format_args!(
                "origin: {}, job file {}",
                self.origin.generated_by, self.origin.job
            ),
        );
        line(
            &mut text,
            format_args!("index sha256: {}", self.content.index_sha256),
        );
        line(
            &mut text,
            format_args!("blocks sha256: {}", self.content.blocks_sha256),
        );
        line(
            &mut text,
            format_args!("content: {} blocks of {} flops", self.blocks, self.flops),
        );
        line(
            &mut text,
            format_args!(
                "values for a safe re-solve of the turn: {}",
                if self.turn_values {
                    "stored"
                } else {
                    "not stored"
                }
            ),
        );
        if let Some(shares) = &self.exploitability_share {
            line(
                &mut text,
                format_args!(
                    "exploitability: target {} of the pot, worst flop {}, mean {}, {} flops \
                     above the target",
                    percent(shares.target),
                    percent(shares.worst),
                    percent(shares.mean),
                    shares.above_target
                ),
            );
        }
        line(&mut text, format_args!("job:"));
        for row in self.job.to_json().lines() {
            line(&mut text, format_args!("  {row}"));
        }
        text
    }
}

impl DecisionView {
    fn text(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("pack: {}", self.pack));
        if self.flop == self.canonical_flop {
            line(&mut text, format_args!("flop: {}", self.flop));
        } else {
            line(
                &mut text,
                format_args!("flop: {} (stored as {})", self.flop, self.canonical_flop),
            );
        }
        let moves: Vec<String> = self.line.iter().map(Move::text).collect();
        let after = if moves.is_empty() {
            String::from("at the start of the flop")
        } else {
            format!("after {}", moves.join(","))
        };
        line(
            &mut text,
            format_args!(
                "node {} {after}: {} acts, pot {}",
                self.node, self.player, self.pot
            ),
        );
        for action in &self.actions {
            let stored = if action.stored { ", stored" } else { "" };
            line(
                &mut text,
                format_args!(
                    "  {} leads to node {} ({}{stored})",
                    column(action),
                    action.node,
                    action.leads_to
                ),
            );
        }
        let columns: Vec<String> = self.actions.iter().map(column).collect();
        let width = columns.iter().map(String::len).max().unwrap_or(0).max(9);
        // Writing to a `String` cannot fail.
        let mut header = format!("{:<6} {:>6}", "hand", "weight");
        for name in &columns {
            let _ = write!(header, " {name:>width$}");
        }
        header.push_str(" |");
        for name in &columns {
            let _ = write!(header, " {name:>width$}");
        }
        line(
            &mut text,
            format_args!("frequencies of the actions | values of the actions in chips"),
        );
        line(&mut text, format_args!("{header}"));
        for hand in &self.hands {
            let mut row = format!("{:<6} {:>6.3}", hand.hand, hand.weight);
            for frequency in &hand.frequencies {
                let _ = write!(row, " {frequency:>width$.4}");
            }
            row.push_str(" |");
            for value in &hand.values {
                let _ = write!(row, " {value:>width$.3}");
            }
            line(&mut text, format_args!("{row}"));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use reisko_tree::{Action, BetSizes, BetTree, Street, TreeConfig};

    use super::*;

    /// Writes actions as a line of actions.
    fn line_of(actions: &[Action]) -> String {
        let moves: Vec<String> = actions
            .iter()
            .map(|action| Move::from(*action).text())
            .collect();
        moves.join(",")
    }

    /// Parses a line as the command line does, and follows it.
    fn follow<'a>(decisions: &'a [Decision], text: &str) -> Result<&'a Decision, String> {
        super::follow(decisions, &crate::line::line(text)?.0)
    }

    fn decisions() -> Vec<Decision> {
        // Bet a third or the pot, with the all-in and one raise.
        let config = TreeConfig::new(Street::Flop, 90, 400)
            .with_sizes(&BetSizes::new(&[0.33, 1.0], &[1.0]))
            .with_max_raises(1);
        flop_decisions(&BetTree::build(&config).unwrap())
    }

    #[test]
    fn a_line_leads_to_its_decision() {
        let decisions = decisions();
        assert_eq!(follow(&decisions, "").unwrap().node, 0);
        assert_eq!(follow(&decisions, "  ").unwrap().node, 0);
        // An empty action is refused, as in every command that takes a line.
        for text in [" , ", "check,", "check,,all_in"] {
            let error = follow(&decisions, text).unwrap_err();
            assert!(error.contains("of the line is empty"), "{text}: {error}");
        }
        // A bet of all chips is the all-in of the tree.
        let found = follow(&decisions, "check,bet:400").unwrap();
        assert_eq!(line_of(&found.line), "check,all_in:400");
        for decision in &decisions {
            let text = line_of(&decision.line);
            assert_eq!(follow(&decisions, &text).unwrap(), decision, "{text}");
        }
        // Names in any case, and the all-in without its chips.
        let found = follow(&decisions, "Check, ALLIN").unwrap();
        assert_eq!(line_of(&found.line), "check,all_in:400");
        let found = follow(&decisions, "check,all-in").unwrap();
        assert_eq!(line_of(&found.line), "check,all_in:400");
        let found = follow(&decisions, "bet:90").unwrap();
        assert_eq!(found.actions[0], Action::Fold);
    }

    #[test]
    fn a_line_that_does_not_fit_is_rejected() {
        let decisions = decisions();
        // Two bet sizes: the chips are needed.
        let error = follow(&decisions, "bet").unwrap_err();
        assert!(error.contains("is more than one of the actions"), "{error}");
        assert!(
            error.contains("check, bet:30, bet:90, all_in:400"),
            "{error}"
        );
        let error = follow(&decisions, "fold").unwrap_err();
        assert!(error.contains("the action 1 of the line, fold, is not of the actions"));
        let error = follow(&decisions, "bet:50").unwrap_err();
        assert!(error.contains("bet:50, is not of the actions"), "{error}");
        let error = follow(&decisions, "bet:x").unwrap_err();
        assert!(error.contains("are not a number"), "{error}");
        // The flop ends after a check behind and after a call.
        let error = follow(&decisions, "check,check,check").unwrap_err();
        assert!(
            error.contains("the action 2 of the line, check, ends the betting"),
            "{error}"
        );
        let error = follow(&decisions, "bet:30,call").unwrap_err();
        assert!(error.contains("ends the betting of the flop"), "{error}");
    }
}
