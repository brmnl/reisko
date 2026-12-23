use reisko_cards::Card;
use reisko_eval::WeightedHand;
use reisko_tree::{BetTree, NodeKind, Position, Rake, Street};

use crate::PostflopError;
use crate::hands::{Hands, Ranking, Removal};

/// A board that the subgame can reach: the starting board plus the cards
/// dealt since.
#[derive(Debug, Clone)]
pub(crate) struct Context {
    /// The bits of the cards dealt after the start of the subgame.
    pub(crate) dealt: u64,
    /// The number of board cards.
    pub(crate) board_len: usize,
    /// The position of the context among the contexts with the same number
    /// of dealt cards.
    pub(crate) slot: usize,
    /// The contexts after the next card, one per card that is not on the
    /// board.
    pub(crate) children: Vec<usize>,
    /// The strength of both players' hands, for a board of five cards.
    pub(crate) rankings: Option<[Ranking; 2]>,
}

/// A heads-up subgame ready to be solved: a board, a range for each player
/// and a betting tree.
///
/// A range is a list of two-card hands with weights, as produced by
/// `HandRange::iter` of the `reisko-ranges` crate. Hands that contain a board
/// card and hands with weight 0 are dropped. The hands of each player are
/// kept in canonical order, highest first, and all results that are given
/// per hand use this order. See [`Subgame::hands`].
///
/// The betting tree decides where the subgame starts. A tree that starts on
/// the river needs five board cards, and a tree that starts on the turn needs
/// four. In a turn subgame every river card that is not on the board is
/// dealt as a chance event.
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_postflop::Subgame;
/// use reisko_tree::{BetTree, Position, Street, TreeConfig};
///
/// let hand = |codes: &str| -> Result<([Card; 2], f64), reisko_cards::ParseCardError> {
///     let cards = Card::parse_list(codes)?;
///     Ok(([cards[0], cards[1]], 1.0))
/// };
/// let board = Card::parse_list("Ks 7d 4c 3h 2s")?;
/// let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 200))?;
/// let subgame = Subgame::new(
///     &board,
///     &[hand("Kc Kd")?, hand("Qh Jh")?],
///     &[hand("Ah Kh")?],
///     tree,
/// )?;
/// assert_eq!(subgame.hands(Position::OutOfPosition).len(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct Subgame {
    board: Vec<Card>,
    pub(crate) hands: [Hands; 2],
    tree: BetTree,
    /// The sum over all pairs of hands without a shared card of the product
    /// of their weights.
    pub(crate) normalizer: f64,
    /// The boards the subgame can reach. The first one is the starting
    /// board.
    pub(crate) contexts: Vec<Context>,
    /// The number of contexts for each number of dealt cards.
    pub(crate) slots: Vec<usize>,
}

impl Subgame {
    /// Sets up a subgame from a board, the range of the player out of
    /// position, the range of the player in position and a betting tree.
    ///
    /// # Errors
    ///
    /// Returns a [`PostflopError`] if the tree starts on the flop or has
    /// rake, if the board does not have the number of different cards that
    /// the tree needs, if a range has an invalid hand, an invalid weight or
    /// a duplicate hand, if a range is empty after the board cards are
    /// removed, or if no hand of one player can be dealt together with a
    /// hand of the other.
    pub fn new(
        board: &[Card],
        out_of_position: &[WeightedHand],
        in_position: &[WeightedHand],
        tree: BetTree,
    ) -> Result<Subgame, PostflopError> {
        let street = tree.config().start_street();
        let expected = match street {
            Street::Flop => return Err(PostflopError::UnsupportedStreet(street)),
            Street::Turn => 4,
            Street::River => 5,
        };
        if tree.config().rake() != Rake::NONE {
            return Err(PostflopError::RakeNotSupported);
        }
        if board.len() != expected {
            return Err(PostflopError::BoardSize {
                expected,
                found: board.len(),
            });
        }
        let mut seen = 0u64;
        for card in board {
            if seen & card.mask() != 0 {
                return Err(PostflopError::DuplicateCard(*card));
            }
            seen |= card.mask();
        }

        let mut first = Hands::new(out_of_position, board, Position::OutOfPosition)?;
        let mut second = Hands::new(in_position, board, Position::InPosition)?;
        first.link(&second);
        second.link(&first);

        let removal = Removal::new(&second, &second.weights);
        let normalizer: f64 = (0..first.len())
            .map(|index| first.weights[index] * removal.compatible(&first, index, &second.weights))
            .sum();
        if normalizer <= 0.0 {
            return Err(PostflopError::NoCompatibleHands);
        }

        let hands = [first, second];
        let mut contexts = Vec::new();
        let mut slots = Vec::new();
        add_context(&mut contexts, &mut slots, &hands, board, 0, 0);
        Ok(Subgame {
            board: board.to_vec(),
            hands,
            tree,
            normalizer,
            contexts,
            slots,
        })
    }

    /// Returns the board cards at the start of the subgame.
    #[must_use]
    pub fn board(&self) -> &[Card] {
        &self.board
    }

    /// Returns the betting tree.
    #[must_use]
    pub const fn tree(&self) -> &BetTree {
        &self.tree
    }

    /// Returns the hands of a player that take part in the subgame, in
    /// canonical order: highest hand first, and each hand with its higher
    /// card first.
    #[must_use]
    pub fn hands(&self, position: Position) -> &[[Card; 2]] {
        &self.hands[position.index()].cards
    }

    /// Returns the weights of the hands of a player, in the order of
    /// [`Subgame::hands`].
    #[must_use]
    pub fn weights(&self, position: Position) -> &[f64] {
        &self.hands[position.index()].weights
    }

    /// Returns the pot at the start of the subgame in chips.
    #[must_use]
    pub fn starting_pot(&self) -> f64 {
        f64::from(self.tree.config().starting_pot())
    }

    /// Returns the number of boards on which a node of the tree can be
    /// reached: 1 on the starting street, and the number of possible cards
    /// for each street after it.
    pub(crate) fn slots_of(&self, street: Street) -> usize {
        let depth = street
            .index()
            .saturating_sub(self.tree.config().start_street().index());
        self.slots.get(depth).copied().unwrap_or(0)
    }

    /// Returns the number of stored values of a solve: one per action, hand
    /// and board of every decision node.
    pub(crate) fn entries(&self) -> usize {
        self.tree
            .nodes()
            .iter()
            .map(|node| match node.kind() {
                NodeKind::Decision {
                    player, children, ..
                } => children
                    .len()
                    .saturating_mul(self.hands[player.index()].len())
                    .saturating_mul(self.slots_of(node.street())),
                _ => 0,
            })
            .fold(0, usize::saturating_add)
    }

    /// Returns the memory in bytes that a solver allocates for this subgame:
    /// a regret and a strategy sum of 4 bytes each for every action, hand and
    /// board of every decision node.
    ///
    /// The working memory of a visit comes on top. It is small in
    /// comparison.
    #[must_use]
    pub fn memory_bytes(&self) -> u64 {
        u64::try_from(self.entries())
            .unwrap_or(u64::MAX)
            .saturating_mul(8)
    }
}

/// Adds the context of a board and of every board that follows it. Returns
/// the index of the context.
fn add_context(
    contexts: &mut Vec<Context>,
    slots: &mut Vec<usize>,
    hands: &[Hands; 2],
    board: &[Card],
    dealt: u64,
    depth: usize,
) -> usize {
    if slots.len() <= depth {
        slots.push(0);
    }
    let index = contexts.len();
    contexts.push(Context {
        dealt,
        board_len: board.len(),
        slot: slots[depth],
        children: Vec::new(),
        rankings: (board.len() == 5).then(|| {
            [
                Ranking::new(&hands[0], board),
                Ranking::new(&hands[1], board),
            ]
        }),
    });
    slots[depth] += 1;
    if board.len() < 5 {
        let mut next = board.to_vec();
        for card in Card::all() {
            if board.contains(&card) {
                continue;
            }
            next.push(card);
            let child = add_context(
                contexts,
                slots,
                hands,
                &next,
                dealt | card.mask(),
                depth + 1,
            );
            contexts[index].children.push(child);
            next.pop();
        }
    }
    index
}
