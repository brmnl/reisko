use reisko_cards::Card;
use reisko_eval::WeightedHand;
use reisko_tree::{BetTree, Position, Rake, Street};

use crate::PostflopError;
use crate::hands::{Hands, Removal};

/// A heads-up subgame ready to be solved: a board, a range for each player
/// and a betting tree.
///
/// A range is a list of two-card hands with weights, as produced by
/// `HandRange::iter` of the `reisko-ranges` crate. Hands that contain a board
/// card and hands with weight 0 are dropped. The hands of each player are
/// kept in canonical order, highest first, and all results that are given
/// per hand use this order. See [`Subgame::hands`].
///
/// This version supports subgames that start on the river.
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
}

impl Subgame {
    /// Sets up a subgame from a board, the range of the player out of
    /// position, the range of the player in position and a betting tree.
    ///
    /// # Errors
    ///
    /// Returns a [`PostflopError`] if the tree does not start on the river
    /// or has rake, if the board does not have five different cards, if a
    /// range has an invalid hand, an invalid weight or a duplicate hand, if
    /// a range is empty after the board cards are removed, or if no hand of
    /// one player can be dealt together with a hand of the other.
    pub fn new(
        board: &[Card],
        out_of_position: &[WeightedHand],
        in_position: &[WeightedHand],
        tree: BetTree,
    ) -> Result<Subgame, PostflopError> {
        let street = tree.config().start_street();
        if street != Street::River {
            return Err(PostflopError::UnsupportedStreet(street));
        }
        if tree.config().rake() != Rake::NONE {
            return Err(PostflopError::RakeNotSupported);
        }
        if board.len() != 5 {
            return Err(PostflopError::BoardSize {
                expected: 5,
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
        Ok(Subgame {
            board: board.to_vec(),
            hands: [first, second],
            tree,
            normalizer,
        })
    }

    /// Returns the board cards.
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
}
