//! Packs as the commands that check and show them see them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use reisko_cards::Card;
use reisko_cli::Job;
use reisko_reader::PackReader;
use reisko_store::{IndexEntry, PackInfo};
use reisko_tree::{Action, BetTree, NodeId, NodeKind, Position, Street};
use serde::Serialize;
use serde_json::Value;

use crate::error::CliError;
use crate::generate::{Report, report_path};
use crate::work::{flop_name, shown};

/// The longest piece of the content of a file that a message quotes.
pub(crate) const MAX_QUOTE_CHARS: usize = 200;

/// Returns at most [`MAX_QUOTE_CHARS`] characters of a text that comes from
/// a file, for a message.
pub(crate) fn quoted(text: &str) -> String {
    text.chars().take(MAX_QUOTE_CHARS).collect()
}

/// The reason for a block that is stored in a form that this version does
/// not read.
pub(crate) const UNREADABLE: &str = "the block is stored in an encoding that this version does \
                                     not read";

/// Returns the first entry of an index whose block is stored in an encoding
/// that this version does not read. Such a block cannot be decoded, and its
/// bytes must not be stored again as if they were plain.
pub(crate) fn unreadable<'a>(
    entries: impl IntoIterator<Item = &'a IndexEntry>,
) -> Option<&'a IndexEntry> {
    entries
        .into_iter()
        .find(|entry| !entry.encoding().is_known())
}

/// Returns the error of a pack that cannot be used.
pub(crate) fn rejected(path: &Path, reason: impl Into<String>) -> CliError {
    CliError::Pack {
        path: shown(path),
        reason: reason.into(),
    }
}

/// Reads the job that made a pack from the settings of its manifest.
pub(crate) fn job_of(info: &PackInfo) -> Result<Job, String> {
    Job::parse(&info.settings().to_string())
        .map_err(|error| format!("the settings of the manifest are not a job: {error}"))
}

/// Returns the cards of a flop of a key, or `None` if an identifier is not
/// a card.
pub(crate) fn flop_cards(ids: [u8; 3]) -> Option<[Card; 3]> {
    let [first, second, third] = ids;
    Some([
        Card::from_id(first)?,
        Card::from_id(second)?,
        Card::from_id(third)?,
    ])
}

/// Returns the flops that the entries of an index hold, in the order of
/// their cards, each with its entries.
pub(crate) fn by_flop(entries: &[IndexEntry]) -> BTreeMap<[u8; 3], Vec<&IndexEntry>> {
    let mut flops: BTreeMap<[u8; 3], Vec<&IndexEntry>> = BTreeMap::new();
    for entry in entries {
        flops.entry(entry.key().flop()).or_default().push(entry);
    }
    flops
}

/// A pack that is open for lookups, with the job that made it.
#[derive(Debug)]
pub(crate) struct Opened {
    /// The path as it was given.
    pub(crate) path: PathBuf,
    /// The reader, which holds the index and the manifest.
    pub(crate) reader: PackReader,
    /// The job of the manifest.
    pub(crate) job: Job,
}

impl Opened {
    /// Opens a pack: checks its header, its index and its manifest, and
    /// reads the job from the manifest.
    pub(crate) fn open(path: &Path) -> Result<Opened, CliError> {
        let reader = PackReader::open(path).map_err(|error| rejected(path, error.to_string()))?;
        let job = job_of(reader.manifest().info()).map_err(|reason| rejected(path, reason))?;
        Ok(Opened {
            path: path.to_owned(),
            reader,
            job,
        })
    }

    /// Returns the statement of the manifest.
    pub(crate) fn info(&self) -> &PackInfo {
        self.reader.manifest().info()
    }

    /// Returns the flops of the pack in the order of their cards.
    pub(crate) fn flops(&self) -> Vec<[Card; 3]> {
        by_flop(self.reader.entries())
            .keys()
            .filter_map(|ids| flop_cards(*ids))
            .collect()
    }
}

/// The largest report in bytes that is read. A report has about 150 bytes
/// for a flop, so the report of a job with all 1,755 flops is far below.
const MAX_REPORT_BYTES: u64 = 16 << 20;

/// Reads the report next to a pack. Returns `None` if there is none.
///
/// A message about a report that is refused quotes a bounded part of it.
pub(crate) fn read_report(pack: &Path) -> Result<Option<Report>, String> {
    let path = report_path(pack);
    let file = match fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", shown(&path))),
    };
    let mut text = String::new();
    file.take(MAX_REPORT_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| format!("{}: {error}", shown(&path)))?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_REPORT_BYTES {
        return Err(format!(
            "{} is longer than the {MAX_REPORT_BYTES} bytes of the largest report",
            shown(&path)
        ));
    }
    let report: Report = serde_json::from_str(&text).map_err(|error| {
        let error = quoted(&error.to_string());
        format!("{} is not a report: {error}", shown(&path))
    })?;
    if report.schema != crate::SCHEMA || report.kind != "report" {
        return Err(format!("{} is not a report of this version", shown(&path)));
    }
    Ok(Some(report))
}

/// Checks that a report agrees with the job and the manifest of its pack:
/// the job, the date and the version of the solver, the flops, and for
/// every flop the exploitability, whether the target was reached and the
/// iterations. `shares` holds the flops of the pack, each with the
/// exploitability that the manifest states.
///
/// Returns what is wrong, each with its flop if it is about one.
pub(crate) fn report_problems(
    report: &Report,
    job: &Job,
    info: &PackInfo,
    shares: &[([Card; 3], f64)],
) -> Vec<(Option<[Card; 3]>, String)> {
    let mut problems = Vec::new();
    let options = job.solve_options();
    let same_job = report.job == job.name()
        && report.target.to_bits() == options.target().to_bits()
        && report.max_iterations == options.max_iterations();
    if !same_job {
        let reason = String::from("the report is of another job than the manifest");
        problems.push((None, reason));
    }
    for (what, reported, stated) in [
        ("date", &report.generated, info.generated()),
        (
            "solver version",
            &report.solver_version,
            info.solver_version(),
        ),
    ] {
        if reported != stated {
            let reason = format!(
                "the report states the {what} {}, and the manifest states {}",
                quoted(reported),
                quoted(stated)
            );
            problems.push((None, reason));
        }
    }
    if report.flops.len() != shares.len() {
        let reason = format!(
            "the report lists {} flops, and the pack holds {}",
            report.flops.len(),
            shares.len()
        );
        problems.push((None, reason));
    }
    for (flop, share) in shares {
        let name = flop_name(*flop);
        let Some(reported) = report.flops.iter().find(|reported| reported.flop == name) else {
            let reason = String::from("the report does not list the flop");
            problems.push((Some(*flop), reason));
            continue;
        };
        if reported.exploitability_share.to_bits() != share.to_bits() {
            let reason = format!(
                "the report states an exploitability of {} and the manifest states {}",
                reported.exploitability_share, share
            );
            problems.push((Some(*flop), reason));
        }
        if reported.converged != (*share <= options.target()) {
            let reason = String::from(
                "the report does not say the same as the manifest about reaching the target",
            );
            problems.push((Some(*flop), reason));
        }
        if reported.iterations > options.max_iterations() {
            let reason = format!(
                "the report states {} iterations, and the limit of the job is {}",
                reported.iterations,
                options.max_iterations()
            );
            problems.push((Some(*flop), reason));
        }
    }
    problems
}

/// An action as a result names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Move {
    pub(crate) action: &'static str,
    /// `None` for a fold, a check and a call.
    pub(crate) amount: Option<u32>,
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

impl Move {
    /// Writes the action as a line of actions does: `check` or `bet:30`.
    pub(crate) fn text(&self) -> String {
        match self.amount {
            Some(amount) => format!("{}:{amount}", self.action),
            None => self.action.to_owned(),
        }
    }
}

/// Returns the name of a player as a result writes it.
pub(crate) const fn player_name(position: Position) -> &'static str {
    match position {
        Position::OutOfPosition => "out_of_position",
        Position::InPosition => "in_position",
    }
}

/// A decision of the flop street of a betting tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decision {
    /// The number of the node.
    pub(crate) node: NodeId,
    /// The player who acts.
    pub(crate) player: Position,
    /// The chips in the pot when the decision is reached.
    pub(crate) pot: u32,
    /// The actions of the decision.
    pub(crate) actions: Vec<Action>,
    /// The node that each action leads to.
    pub(crate) children: Vec<NodeId>,
    /// The actions that lead to the decision from the start of the flop.
    pub(crate) line: Vec<Action>,
}

/// Returns the decisions of the flop street of a tree in the order of
/// their nodes. A pack holds two blocks for each of them on every flop.
pub(crate) fn flop_decisions(tree: &BetTree) -> Vec<Decision> {
    let mut found = Vec::new();
    let mut pending: Vec<(NodeId, Vec<Action>)> = vec![(0, Vec::new())];
    while let Some((id, line)) = pending.pop() {
        let Some(node) = tree.node(id) else {
            continue;
        };
        let NodeKind::Decision {
            player,
            actions,
            children,
        } = node.kind()
        else {
            continue;
        };
        if node.street() != Street::Flop {
            continue;
        }
        for (action, child) in actions.iter().zip(children).rev() {
            let mut next = line.clone();
            next.push(*action);
            pending.push((*child, next));
        }
        found.push(Decision {
            node: id,
            player: *player,
            pot: node.pot(),
            actions: actions.clone(),
            children: children.clone(),
            line,
        });
    }
    found.sort_by_key(|decision| decision.node);
    found
}

/// Flattens a JSON value into its leaves by path, such as
/// `tree.sizes.flop.in_position.bets`. A list is one leaf.
pub(crate) fn leaves(value: &Value) -> BTreeMap<String, Value> {
    fn walk(value: &Value, path: &str, leaves: &mut BTreeMap<String, Value>) {
        match value {
            Value::Object(fields) if !fields.is_empty() => {
                for (name, field) in fields {
                    let mut inner = path.to_owned();
                    if !inner.is_empty() {
                        inner.push('.');
                    }
                    inner.push_str(name);
                    walk(field, &inner, leaves);
                }
            }
            other => {
                leaves.insert(path.to_owned(), other.clone());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(value, "", &mut found);
    found
}

/// Writes a share as a percentage with three decimals, such as
/// `0.284 percent`.
pub(crate) fn percent(share: f64) -> String {
    format!("{:.3} percent", share * 100.0)
}

/// Appends a line to a text.
pub(crate) fn line(text: &mut String, content: std::fmt::Arguments<'_>) {
    // Writing to a `String` cannot fail.
    let _ = writeln!(text, "{content}");
}

#[cfg(test)]
mod tests {
    use reisko_tree::TreeConfig;
    use serde_json::json;

    use super::*;

    #[test]
    fn leaves_are_named_by_their_path() {
        let value = json!({
            "name": "tiny",
            "rake": { "rate": 0.05, "cap": null },
            "flops": ["2cKdAh"],
            "empty": {},
        });
        let found = leaves(&value);
        let paths: Vec<&str> = found.keys().map(String::as_str).collect();
        assert_eq!(paths, ["empty", "flops", "name", "rake.cap", "rake.rate"]);
        assert_eq!(found["rake.rate"], json!(0.05));
        assert_eq!(found["flops"], json!(["2cKdAh"]));
    }

    #[test]
    fn the_decisions_of_the_flop_have_their_lines() {
        // Check or bet half the pot, without raises: four decisions on the
        // flop and none of a later street.
        let config = TreeConfig::new(Street::Flop, 100, 150)
            .with_sizes(&reisko_tree::BetSizes::new(&[0.5], &[]))
            .with_all_in(false)
            .with_max_raises(0);
        let tree = BetTree::build(&config).unwrap();
        let decisions = flop_decisions(&tree);
        let lines: Vec<String> = decisions
            .iter()
            .map(|decision| {
                let moves: Vec<String> = decision
                    .line
                    .iter()
                    .map(|action| Move::from(*action).text())
                    .collect();
                moves.join(",")
            })
            .collect();
        assert_eq!(lines, ["", "check", "check,bet:50", "bet:50"]);
        assert!(decisions.windows(2).all(|pair| pair[0].node < pair[1].node));
        assert_eq!(decisions[0].player, Position::OutOfPosition);
        assert_eq!(decisions[1].player, Position::InPosition);
        assert_eq!(decisions[2].pot, 150);
        assert_eq!(decisions[3].actions, [Action::Fold, Action::Call]);
        for decision in &decisions {
            assert_eq!(decision.actions.len(), decision.children.len());
        }
    }

    #[test]
    fn moves_are_written_as_a_line_writes_them() {
        assert_eq!(Move::from(Action::Check).text(), "check");
        assert_eq!(Move::from(Action::Bet(30)).text(), "bet:30");
        assert_eq!(Move::from(Action::AllIn(180)).text(), "all_in:180");
        assert_eq!(percent(0.002_84), "0.284 percent");
    }
}
