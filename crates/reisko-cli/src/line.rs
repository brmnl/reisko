//! Lines of actions on the command line, such as `check,bet:50`.
//!
//! A line is the actions from the start of a street, separated by commas:
//! `fold`, `check`, `call`, `bet`, `raise` or `all_in`. The chips of an
//! action follow a colon. They can be left out if the decision has one
//! action of that name.

use reisko_tree::{Action, BetTree, NodeId, NodeKind};

use crate::packs::Move;

/// The names of the actions as a line writes them.
const NAMES: [&str; 6] = ["fold", "check", "call", "bet", "raise", "all_in"];

/// One action of a line as it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    /// The name in lower case. `allin` and `all-in` are `all_in`.
    pub(crate) name: String,
    /// The chips, if they were given.
    pub(crate) amount: Option<u32>,
    /// The action as it was written.
    pub(crate) text: String,
}

impl Step {
    /// Returns `true` if the step can stand for an action of a tree: the
    /// name is the same, and so are the chips if the step has them.
    pub(crate) fn fits(&self, action: Action) -> bool {
        let found = Move::from(action);
        found.action == self.name && (self.amount.is_none() || found.amount == self.amount)
    }

    /// Returns the action that the step names on its own, or `None` for a
    /// bet, a raise or an all-in without chips and for an unknown name.
    fn literal(&self) -> Option<Action> {
        match (self.name.as_str(), self.amount) {
            ("fold", None) => Some(Action::Fold),
            ("check", None) => Some(Action::Check),
            ("call", None) => Some(Action::Call),
            ("bet", Some(chips)) => Some(Action::Bet(chips)),
            ("raise", Some(chips)) => Some(Action::Raise(chips)),
            ("all_in", Some(chips)) => Some(Action::AllIn(chips)),
            _ => None,
        }
    }
}

/// Splits a line into its steps. Empty steps are left out, so an empty
/// text is the empty line. The names are not checked here.
pub(crate) fn steps(text: &str) -> Result<Vec<Step>, String> {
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
        let name = name.to_ascii_lowercase().replace('-', "_");
        steps.push(Step {
            name: if name == "allin" {
                String::from("all_in")
            } else {
                name
            },
            amount,
            text: token.to_owned(),
        });
    }
    Ok(steps)
}

/// A line of actions of a command-line argument.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct LineArg(pub(crate) Vec<Step>);

/// Parses a line and checks the names of its actions.
pub(crate) fn line(text: &str) -> Result<LineArg, String> {
    let steps = steps(text)?;
    for (place, step) in steps.iter().enumerate() {
        if !NAMES.contains(&step.name.as_str()) {
            return Err(format!(
                "the action {} is not fold, check, call, bet, raise or all_in",
                place + 1
            ));
        }
        if step.amount.is_some() && step.literal().is_none() {
            return Err(format!("the action {} takes no chips", place + 1));
        }
    }
    Ok(LineArg(steps))
}

/// Parses one action, such as `bet:50`.
pub(crate) fn action(text: &str) -> Result<Step, String> {
    let LineArg(steps) = line(text)?;
    match <[Step; 1]>::try_from(steps) {
        Ok([step]) => Ok(step),
        Err(_) => Err(String::from("expected one action, such as call or bet:50")),
    }
}

/// The actions of a line, and the node that the line leads to if every
/// action is an action of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Walked {
    pub(crate) actions: Vec<Action>,
    pub(crate) node: Option<NodeId>,
}

/// Turns the steps of a line into actions by walking a betting tree from a
/// node. `start` is `None` if the place in the tree is not known.
///
/// A step that fits one action of the decision becomes that action. A step
/// that fits none becomes the action that it names, and the walk goes on
/// without the tree: whether such a line is covered is for the study
/// functions to say. `name` names the step at a place, counted from 0, in
/// a message: see [`of_the_line`].
///
/// # Errors
///
/// Returns the reason as text if a step fits more than one action, or if
/// it has no chips and the tree cannot supply them.
pub(crate) fn walk(
    tree: &BetTree,
    start: Option<NodeId>,
    steps: &[Step],
    name: &dyn Fn(usize) -> String,
) -> Result<Walked, String> {
    let mut node = start;
    let mut actions = Vec::with_capacity(steps.len());
    for (place, step) in steps.iter().enumerate() {
        let decision = node
            .and_then(|node| tree.node(node))
            .and_then(|node| match node.kind() {
                NodeKind::Decision {
                    actions, children, ..
                } => Some((actions, children)),
                _ => None,
            });
        let fitting: Vec<usize> = decision.map_or_else(Vec::new, |(actions, _)| {
            (0..actions.len())
                .filter(|index| step.fits(actions[*index]))
                .collect()
        });
        let available = || {
            let moves: Vec<String> = decision
                .map(|(actions, _)| actions.iter().map(|action| Move::from(*action).text()))
                .into_iter()
                .flatten()
                .collect();
            moves.join(", ")
        };
        match (decision, &fitting[..]) {
            (Some((tree_actions, children)), [index]) => {
                actions.push(tree_actions[*index]);
                node = Some(children[*index]);
            }
            (Some(_), [_, _, ..]) => {
                return Err(format!(
                    "{}, {}, is more than one of the actions of the decision: {}",
                    name(place),
                    step.text,
                    available()
                ));
            }
            _ => {
                let Some(action) = step.literal() else {
                    let reason = if decision.is_some() {
                        format!("is not of the actions of the decision: {}", available())
                    } else {
                        String::from(
                            "needs its chips, as in bet:50, because the line has left the tree \
                             before it",
                        )
                    };
                    return Err(format!("{}, {}, {reason}", name(place), step.text));
                };
                actions.push(action);
                node = None;
            }
        }
    }
    Ok(Walked { actions, node })
}

/// Names a step of a line in a message: `the action 2 of the line`.
pub(crate) fn of_the_line(place: usize) -> String {
    format!("the action {} of the line", place + 1)
}

/// Writes actions as a line: `check,bet:50`.
pub(crate) fn text(actions: &[Action]) -> String {
    let moves: Vec<String> = actions
        .iter()
        .map(|action| Move::from(*action).text())
        .collect();
    moves.join(",")
}

#[cfg(test)]
mod tests {
    use reisko_tree::{BetSizes, Street, TreeConfig};

    use super::*;

    /// A flop tree with two bet sizes, one raise size and an all-in.
    fn tree() -> BetTree {
        let config = TreeConfig::new(Street::Flop, 100, 400)
            .with_sizes(&BetSizes::new(&[0.33, 1.0], &[1.0]))
            .with_max_raises(1);
        BetTree::build(&config).unwrap()
    }

    fn walked(text: &str) -> Result<Walked, String> {
        walk(&tree(), Some(0), &line(text)?.0, &of_the_line)
    }

    #[test]
    fn a_line_is_split_into_steps() {
        let LineArg(steps) = line(" check, Bet:33 ,ALL-IN:400,allin,,call").unwrap();
        let read: Vec<(&str, Option<u32>, &str)> = steps
            .iter()
            .map(|step| (step.name.as_str(), step.amount, step.text.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                ("check", None, "check"),
                ("bet", Some(33), "Bet:33"),
                ("all_in", Some(400), "ALL-IN:400"),
                ("all_in", None, "allin"),
                ("call", None, "call"),
            ]
        );
        assert_eq!(line("").unwrap(), LineArg(Vec::new()));
        assert_eq!(line(" , ").unwrap(), LineArg(Vec::new()));
    }

    #[test]
    fn invalid_lines_are_rejected() {
        for (text, reason) in [
            ("limp", "the action 1 is not fold, check"),
            ("check,bet:x", "the chips of the action 2 are not a number"),
            ("check,bet:-5", "the chips of the action 2 are not a number"),
            ("check:5", "the action 1 takes no chips"),
            ("check,call:10", "the action 2 takes no chips"),
        ] {
            let error = line(text).unwrap_err();
            assert!(error.starts_with(reason), "{text}: {error}");
        }
        assert!(action("bet:50").is_ok());
        for text in ["", "check,bet", "limp"] {
            assert!(action(text).is_err(), "{text}");
        }
    }

    #[test]
    fn steps_of_the_tree_are_followed() {
        // The chips are needed where the decision has two bets.
        let found = walked("check,bet:33,raise").unwrap();
        assert_eq!(
            found.actions,
            [Action::Check, Action::Bet(33), Action::Raise(199)]
        );
        assert!(found.node.is_some());
        assert_eq!(text(&found.actions), "check,bet:33,raise:199");
        assert_eq!(text(&[]), "");

        let error = walked("check,bet").unwrap_err();
        assert_eq!(
            error,
            "the action 2 of the line, bet, is more than one of the actions of the decision: \
             check, bet:33, bet:100, all_in:400"
        );
        let error = walked("raise").unwrap_err();
        assert!(
            error.starts_with("the action 1 of the line, raise, is not of the actions"),
            "{error}"
        );
    }

    #[test]
    fn a_step_outside_the_tree_is_taken_as_it_is_written() {
        // A size that the tree does not have, and what follows it.
        let found = walked("check,bet:40,call").unwrap();
        assert_eq!(
            found.actions,
            [Action::Check, Action::Bet(40), Action::Call]
        );
        assert_eq!(found.node, None);
        // Without the tree, the chips cannot be left out.
        let error = walked("check,bet:40,raise").unwrap_err();
        assert!(error.contains("needs its chips"), "{error}");
        // The caller names the step.
        let name = |_| String::from("the selected action");
        let error = walk(&tree(), None, &line("bet").unwrap().0, &name).unwrap_err();
        assert!(error.starts_with("the selected action, bet,"), "{error}");
    }
}
