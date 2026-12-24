//! Lines of actions on the command line, such as `check,bet:50`.
//!
//! A line is the actions from the start of a street, separated by commas:
//! `fold`, `check`, `call`, `bet`, `raise` or `all_in`. The chips of an
//! action follow a colon. They can be left out if the decision has one
//! action of that name.
//!
//! Every command resolves the steps of a line with [`fitting`], so the
//! commands agree on what a step stands for.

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
    /// Returns `true` if the step names an action of a tree: the name is
    /// the same, and so are the chips if the step has them.
    fn names(&self, action: Action) -> bool {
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

    /// Returns the step as a result names an action, with the name and the
    /// chips as they were written.
    pub(crate) fn written(&self) -> Move {
        let action = NAMES
            .iter()
            .copied()
            .find(|name| *name == self.name)
            .unwrap_or("unknown");
        Move {
            action,
            amount: self.amount,
        }
    }
}

/// Returns the chips of a bet, a raise or an all-in.
const fn chips(action: Action) -> Option<u32> {
    match action {
        Action::Bet(chips) | Action::Raise(chips) | Action::AllIn(chips) => Some(chips),
        Action::Fold | Action::Check | Action::Call => None,
    }
}

/// Returns the places of the actions of a decision that a step stands for.
/// Every command that takes a line resolves its steps with this function.
///
/// A step stands for the actions of its name, and of its chips if it has
/// them. If there is none, a step with chips stands for the action of the
/// same chips under another name. That is how a bet or a raise of all chips
/// is found: the tree names it an all-in, so `bet:200` is `all_in:200`.
pub(crate) fn fitting(step: &Step, actions: &[Action]) -> Vec<usize> {
    let places = |fits: &dyn Fn(Action) -> bool| -> Vec<usize> {
        (0..actions.len())
            .filter(|place| fits(actions[*place]))
            .collect()
    };
    let named = places(&|action| step.names(action));
    let sized = step.literal().and_then(chips);
    if named.is_empty() && sized.is_some() {
        return places(&|action| chips(action) == sized);
    }
    named
}

/// Checks that no step of a line is empty, as in `check,` or `check,,bet`.
/// A text without any action is the empty line. Returns the text.
///
/// # Errors
///
/// Returns the reason as text for a line with an empty step.
pub(crate) fn complete(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(text.to_owned());
    }
    match text.split(',').position(|token| token.trim().is_empty()) {
        Some(place) => Err(format!(
            "the action {} of the line is empty; write one comma between two actions and \
             none at the ends",
            place + 1
        )),
        None => Ok(text.to_owned()),
    }
}

/// Splits a line into its steps. A text without any action is the empty
/// line. The names are not checked here.
///
/// # Errors
///
/// Returns the reason as text for an empty step and for chips that are not
/// a number.
pub(crate) fn steps(text: &str) -> Result<Vec<Step>, String> {
    complete(text)?;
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

/// Parses a line and checks the names and the chips of its actions.
///
/// # Errors
///
/// Returns the reason as text for an empty step, a name that is not an
/// action, chips of an action that takes none, and a size of 0 chips.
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
        // A bet of no chips is no bet.
        if step.amount == Some(0) {
            return Err(format!(
                "the chips of the action {} are 0; a bet or a raise has at least 1 chip",
                place + 1
            ));
        }
    }
    Ok(LineArg(steps))
}

/// Parses one action, such as `bet:50`. It is the selected action of a
/// command, and a message speaks of it under that name.
///
/// # Errors
///
/// Returns the reason as text for a text that is not one action, and for
/// what [`line()`] refuses in an action.
pub(crate) fn action(text: &str) -> Result<Step, String> {
    let one = || String::from("expected one action, such as call or bet:50");
    if text.contains(',') {
        return Err(one());
    }
    // The messages of a line count the actions. Here there is one.
    let selected = |reason: String| reason.replacen("the action 1", "the selected action", 1);
    let LineArg(steps) = line(text).map_err(selected)?;
    match <[Step; 1]>::try_from(steps) {
        Ok([step]) => Ok(step),
        Err(_) => Err(one()),
    }
}

/// The actions of a line, and the node that the line leads to if every
/// action is an action of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Walked {
    pub(crate) actions: Vec<Action>,
    pub(crate) node: Option<NodeId>,
    /// The first step that is not an action of the tree. `None` if every
    /// step is one.
    pub(crate) left: Option<Left>,
}

/// Where a line leaves a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Left {
    /// Why the step is not an action of the tree, as a sentence that names
    /// the step.
    pub(crate) reason: String,
    /// Whether the step is a bet or a raise of a size that the decision
    /// does not have, at a decision that has other sizes.
    pub(crate) size: bool,
}

/// Turns the steps of a line into actions by walking a betting tree from a
/// node. `start` is `None` if the place in the tree is not known.
///
/// A step that stands for one action of the decision becomes that action:
/// see [`fitting`]. A step that stands for none becomes the action that it
/// names, and the walk goes on without the tree. The result says where
/// that happened. Whether such a line is covered is for the study
/// functions to say. `name` names the step at a place, counted from 0, in
/// a message: see [`of_the_line`].
///
/// # Errors
///
/// Returns the reason as text if a step stands for more than one action,
/// or if it has no chips and the tree cannot supply them.
pub(crate) fn walk(
    tree: &BetTree,
    start: Option<NodeId>,
    steps: &[Step],
    name: &dyn Fn(usize) -> String,
) -> Result<Walked, String> {
    let mut node = start;
    let mut actions = Vec::with_capacity(steps.len());
    let mut left = None;
    for (place, step) in steps.iter().enumerate() {
        let decision = node
            .and_then(|node| tree.node(node))
            .and_then(|node| match node.kind() {
                NodeKind::Decision {
                    actions, children, ..
                } => Some((actions, children)),
                _ => None,
            });
        let fitting = decision.map_or_else(Vec::new, |(actions, _)| fitting(step, actions));
        let available = || {
            let moves: Vec<String> = decision
                .map(|(actions, _)| actions.iter().map(|action| Move::from(*action).text()))
                .into_iter()
                .flatten()
                .collect();
            moves.join(", ")
        };
        let named = format!("{}, {}", name(place), step.text);
        match (decision, &fitting[..]) {
            (Some((tree_actions, children)), [index]) => {
                actions.push(tree_actions[*index]);
                node = Some(children[*index]);
            }
            (Some(_), [_, _, ..]) => {
                return Err(format!(
                    "{named}, is more than one of the actions of the decision: {}",
                    available()
                ));
            }
            _ => {
                let reason = if decision.is_some() {
                    format!("is not of the actions of the decision: {}", available())
                } else if node.is_some() {
                    String::from("comes after the last action of the street")
                } else {
                    String::from(
                        "needs its chips, as in bet:50, because the line has left the tree \
                         before it",
                    )
                };
                let Some(action) = step.literal() else {
                    return Err(format!("{named}, {reason}"));
                };
                if left.is_none() && node.is_some() {
                    let sizes = decision.is_some_and(|(actions, _)| {
                        actions.iter().any(|action| chips(*action).is_some())
                    });
                    left = Some(Left {
                        reason: format!("{named}, {reason}"),
                        size: sizes && chips(action).is_some(),
                    });
                }
                actions.push(action);
                node = None;
            }
        }
    }
    Ok(Walked {
        actions,
        node,
        left,
    })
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
        let LineArg(steps) = line(" check, Bet:33 ,ALL-IN:400,allin,call").unwrap();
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
        // A text without any action is the empty line.
        assert_eq!(line("").unwrap(), LineArg(Vec::new()));
        assert_eq!(line("  ").unwrap(), LineArg(Vec::new()));
        let written: Vec<String> = steps.iter().map(|step| step.written().text()).collect();
        assert_eq!(written, ["check", "bet:33", "all_in:400", "all_in", "call"]);
    }

    #[test]
    fn an_empty_step_is_rejected() {
        for (text, place) in [
            (",", 1),
            (" , ", 1),
            (",,", 1),
            ("check,", 2),
            (",check", 1),
            ("check,,bet:33", 2),
            ("check, ,bet:33", 2),
            ("check,bet:33,", 3),
        ] {
            let reason = format!("the action {place} of the line is empty");
            for error in [
                line(text).unwrap_err(),
                steps(text).unwrap_err(),
                complete(text).unwrap_err(),
            ] {
                assert!(error.starts_with(&reason), "{text}: {error}");
            }
        }
        for text in ["", " ", "check", "check, bet:33"] {
            assert_eq!(complete(text).unwrap(), text);
        }
    }

    #[test]
    fn a_size_of_no_chips_is_rejected() {
        for (text, place) in [("bet:0", 1), ("check,raise:0", 2), ("all_in:0", 1)] {
            let error = line(text).unwrap_err();
            let reason = format!("the chips of the action {place} are 0");
            assert!(error.starts_with(&reason), "{text}: {error}");
        }
        assert!(action("bet:0").is_err());
        assert!(line("bet:1").is_ok());
    }

    #[test]
    fn the_same_chips_under_another_name_are_the_action_of_the_tree() {
        // The first decision: check, bet:33, bet:100, all_in:400.
        let all_in = [Action::AllIn(400)];
        for text in ["all_in", "all_in:400", "bet:400", "raise:400", "allin"] {
            let found = walked(text).unwrap();
            assert_eq!(found.actions, all_in, "{text}");
            assert!(found.node.is_some() && found.left.is_none(), "{text}");
        }
        // After a bet, the all-in is a raise of all chips.
        for text in ["bet:100,raise:400", "bet:100,bet:400", "bet:100,all_in"] {
            let found = walked(text).unwrap();
            assert_eq!(found.actions, [Action::Bet(100), Action::AllIn(400)]);
            assert!(found.node.is_some(), "{text}");
        }
        // A name wins over the chips, and other chips are no action.
        assert_eq!(walked("bet:100").unwrap().actions, [Action::Bet(100)]);
        let found = walked("all_in:100").unwrap();
        assert_eq!(found.actions, [Action::Bet(100)]);
        let found = walked("all_in:399").unwrap();
        assert_eq!(
            (found.actions, found.node),
            (vec![Action::AllIn(399)], None)
        );

        let tree = tree();
        let actions = match tree.node(0).unwrap().kind() {
            NodeKind::Decision { actions, .. } => actions.clone(),
            _ => Vec::new(),
        };
        assert_eq!(actions.len(), 4);
        let step = |text: &str| line(text).unwrap().0.remove(0);
        let places = |text: &str| fitting(&step(text), &actions);
        assert_eq!(places("bet"), [1, 2]);
        assert_eq!(places("bet:33"), [1]);
        assert_eq!(places("bet:400"), [3]);
        assert_eq!(places("check"), [0]);
        assert_eq!(places("call"), Vec::<usize>::new());
        assert_eq!(places("bet:40"), Vec::<usize>::new());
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
        // A message of the selected action speaks of it, and not of a line.
        for (text, reason) in [
            ("", "expected one action, such as call or bet:50"),
            (" ", "expected one action, such as call or bet:50"),
            ("check,bet", "expected one action, such as call or bet:50"),
            ("bet,", "expected one action, such as call or bet:50"),
            (",", "expected one action, such as call or bet:50"),
            (
                "limp",
                "the selected action is not fold, check, call, bet, raise or all_in",
            ),
            ("check:5", "the selected action takes no chips"),
            ("bet:x", "the chips of the selected action are not a number"),
            (
                "bet:99999999999",
                "the chips of the selected action are not a number",
            ),
            (
                "bet:0",
                "the chips of the selected action are 0; a bet or a raise has at least 1 chip",
            ),
        ] {
            assert_eq!(action(text).unwrap_err(), reason, "{text}");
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
        // The result says where the line left the tree, and that a size of
        // the tree could stand for the step.
        let left = found.left.unwrap();
        assert_eq!(
            left.reason,
            "the action 2 of the line, bet:40, is not of the actions of the decision: check, \
             bet:33, bet:100, all_in:400"
        );
        assert!(left.size);
        // A step after the last action of the street.
        let found = walked("check,check,bet:40").unwrap();
        let left = found.left.unwrap();
        assert_eq!(
            left.reason,
            "the action 3 of the line, bet:40, comes after the last action of the street"
        );
        assert!(!left.size);
        assert!(walked("check,bet:33").unwrap().left.is_none());
        // Without the tree, the chips cannot be left out.
        let error = walked("check,bet:40,raise").unwrap_err();
        assert!(error.contains("needs its chips"), "{error}");
        // The caller names the step.
        let name = |_| String::from("the selected action");
        let error = walk(&tree(), None, &line("bet").unwrap().0, &name).unwrap_err();
        assert!(error.starts_with("the selected action, bet,"), "{error}");
    }
}
