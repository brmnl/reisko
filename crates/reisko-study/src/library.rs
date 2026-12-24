use reisko_job::Job;

use crate::translate::bet_to_match;
use reisko_reader::{PackReader, ReaderError};
use reisko_tree::{Action, NodeId, NodeKind, Position, Street};

/// A reason why a pack cannot be studied.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StudyError {
    /// The pack could not be read, or the cards of a spot are not all
    /// different.
    #[error(transparent)]
    Reader(#[from] ReaderError),
    /// The settings in the manifest of the pack are not a job that this
    /// version reads. The text is the bounded message of the job reader.
    #[error("the settings of the manifest are not a job: {0}")]
    Settings(String),
    /// A live solve could not be set up or run.
    #[error("the live solve failed: {0}")]
    Live(#[from] reisko_postflop::PostflopError),
    /// The betting tree of a live solve could not be built.
    #[error("the tree of the live solve cannot be built: {0}")]
    Tree(#[from] reisko_tree::TreeError),
    /// A block of the pack does not have one number per action of its
    /// decision. The pack does not fit its own settings.
    #[error("the pack holds {found} numbers for the {expected} actions of the decision {node}")]
    Shape {
        /// The number of the decision node.
        node: NodeId,
        /// The number of actions of the decision.
        expected: usize,
        /// The number of values that the pack holds for a hand.
        found: usize,
    },
    /// A pack holds more flops than the sample that it is read as.
    #[error("the pack holds {held} flops, more than the {drawn} flops of the sample")]
    Sample {
        /// The number of flops of the pack.
        held: usize,
        /// The number of flops of the sample.
        drawn: usize,
    },
    /// The job of the pack states that the pack holds the values at the
    /// start of the turn, and the pack holds the flop without the block of
    /// these values for a line. The pack is damaged, or it was not written
    /// from its job. A live solve does not fall back to a solve from the
    /// ranges then, because the pack claims more than it holds.
    #[error(
        "the pack is damaged: its job states the values at the start of the turn, and the block \
         of the node {node} is missing"
    )]
    MissingTurnValues {
        /// The number of the node at which the turn card is dealt.
        node: NodeId,
    },
    /// A stored value at the start of the turn is not a value that a hand
    /// can have: it is not finite, below 0, or above the pot and both
    /// stacks of the job. The pack is damaged.
    #[error(
        "the pack is damaged: the value {value} at the start of the turn at the node {node} is \
         not from 0 to {limit} chips"
    )]
    InvalidTurnValue {
        /// The number of the node at which the turn card is dealt.
        node: NodeId,
        /// The value that the pack holds.
        value: f64,
        /// The largest value that a hand can have: the pot and both
        /// stacks of the job.
        limit: f64,
    },
    /// The line of a lock does not lead to a decision of the live solve.
    #[error("the lock {lock} does not name a decision of the turn or the river: {reason:?}")]
    Lock {
        /// The place of the lock in the list of locks, counted from 0.
        lock: usize,
        /// Why the line leads to no decision.
        reason: crate::NotCovered,
    },
}

/// A decision of the flop of a situation: a place in the betting tree that
/// a pack holds strategies for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionPoint {
    node: NodeId,
    player: Position,
    pot: u32,
    to_call: u32,
    facing: u32,
    actions: Vec<Action>,
    children: Vec<NodeId>,
    line: Vec<Action>,
}

impl DecisionPoint {
    /// Returns the number of the node in the betting tree.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }

    /// Returns the player who acts.
    #[must_use]
    pub const fn player(&self) -> Position {
        self.player
    }

    /// Returns the chips in the pot when the decision is reached.
    #[must_use]
    pub const fn pot(&self) -> u32 {
        self.pot
    }

    /// Returns the chips that the player has to add to call, or 0 if there
    /// is no bet to face.
    #[must_use]
    pub const fn to_call(&self) -> u32 {
        self.to_call
    }

    /// Returns the bet that the player has to match, as the chips that the
    /// other player has put in on the flop, or 0 if there is no bet to
    /// face. A raise of the tree states the chips of the player on the
    /// street after it, and is above this number.
    #[must_use]
    pub const fn facing(&self) -> u32 {
        self.facing
    }

    /// Returns the actions of the decision, in the order of the tree.
    #[must_use]
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// Returns the actions that lead to the decision from the start of the
    /// flop.
    #[must_use]
    pub fn line(&self) -> &[Action] {
        &self.line
    }

    /// Returns the node that each action leads to.
    pub(crate) fn children(&self) -> &[NodeId] {
        &self.children
    }
}

/// A pack that is open for study: the reader, the job that the pack was
/// made from, and the decisions of the flop of its betting tree.
#[derive(Debug)]
pub struct Library {
    reader: PackReader,
    job: Job,
    decisions: Vec<DecisionPoint>,
}

impl Library {
    /// Wraps an open pack. The job is read from the settings of the
    /// manifest, and its betting tree is built again.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Settings`] if the settings of the manifest are
    /// not a job that this version reads.
    pub fn new(reader: PackReader) -> Result<Library, StudyError> {
        let settings = reader.manifest().info().settings().to_string();
        let job = Job::parse(&settings).map_err(|error| {
            // A message of the job reader names a field and is short.
            StudyError::Settings(error.to_string().chars().take(200).collect())
        })?;
        let decisions = flop_decisions(&job);
        Ok(Library {
            reader,
            job,
            decisions,
        })
    }

    /// Returns the reader of the pack.
    #[must_use]
    pub const fn reader(&self) -> &PackReader {
        &self.reader
    }

    /// Returns the job that the pack was made from: the ranges, the pot,
    /// the stack, the betting tree and the settings of the solver.
    #[must_use]
    pub const fn job(&self) -> &Job {
        &self.job
    }

    /// Returns the decisions of the flop, in the order of their nodes. The
    /// first one is the start of the flop.
    #[must_use]
    pub fn decisions(&self) -> &[DecisionPoint] {
        &self.decisions
    }

    /// Returns the decision that a line of actions from the start of the
    /// flop leads to, or `None` if the tree has no such decision on the
    /// flop.
    #[must_use]
    pub fn decision(&self, line: &[Action]) -> Option<&DecisionPoint> {
        self.decisions.iter().find(|point| point.line == line)
    }

    /// Returns the decision at a node, or `None` if the node is not a
    /// decision of the flop.
    pub(crate) fn at(&self, node: NodeId) -> Option<&DecisionPoint> {
        self.decisions
            .binary_search_by(|point| point.node.cmp(&node))
            .ok()
            .map(|index| &self.decisions[index])
    }
}

/// Returns the decisions of the flop street of the tree of a job, in the
/// order of their nodes.
fn flop_decisions(job: &Job) -> Vec<DecisionPoint> {
    let tree = job.tree();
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
        for (action, child) in actions.iter().zip(children) {
            let mut next = line.clone();
            next.push(*action);
            pending.push((*child, next));
        }
        found.push(DecisionPoint {
            node: id,
            player: *player,
            pot: node.pot(),
            to_call: node
                .invested(player.opponent())
                .saturating_sub(node.invested(*player)),
            // The tree of a pack starts on the flop.
            facing: bet_to_match(node, *player, 0),
            actions: actions.clone(),
            children: children.clone(),
            line,
        });
    }
    found.sort_by_key(DecisionPoint::node);
    found
}
