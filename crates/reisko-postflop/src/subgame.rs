use std::collections::BTreeMap;
use std::sync::Arc;

use reisko_cards::{Card, SuitPermutation};
use reisko_eval::WeightedHand;
use reisko_tree::{BetTree, NodeKind, Position, Street};

use crate::PostflopError;
use crate::hands::{Hands, Ranking, Removal, Sweep};
use crate::store::Storage;

/// A renaming of suits that leaves the subgame unchanged: it maps the
/// starting board to itself and each range to itself, with the same weights.
#[derive(Debug, Clone)]
pub(crate) struct Symmetry {
    pub(crate) permutation: SuitPermutation,
    /// For each player and hand, the index of the renamed hand.
    pub(crate) hands: [Vec<usize>; 2],
}

/// A fixed value for every hand of one player, who may take it instead of
/// playing the subgame.
#[derive(Debug, Clone)]
pub(crate) struct Fixed {
    pub(crate) player: Position,
    /// The value of each hand of the player in chips.
    pub(crate) values: Vec<f64>,
}

/// A board that the solver works on: the starting board plus the cards
/// dealt since. With suit isomorphism a board stands for every board that a
/// symmetry of the subgame maps to it.
#[derive(Debug, Clone)]
pub(crate) struct Context {
    /// The bits of the cards dealt after the start of the subgame.
    pub(crate) dealt: u64,
    /// The number of board cards.
    pub(crate) board_len: usize,
    /// The index of the first card dealt after the start among the first
    /// cards that are solved, or `None` for the starting board. All boards
    /// with the same first card form one branch.
    pub(crate) branch: Option<usize>,
    /// The index of the second dealt card among the second cards that are
    /// solved in the branch, or 0 if fewer than two cards are dealt.
    pub(crate) within: usize,
    /// The contexts after the next card, one per group of equivalent cards.
    /// The context is the one of the card with the lowest identifier.
    pub(crate) children: Vec<usize>,
    /// For each child, the cards it stands for: the bit of each card and
    /// the index of a symmetry that maps the card to the card of the child.
    /// The card of the child comes first, with the identity.
    pub(crate) members: Vec<Vec<(u64, usize)>>,
    /// For each player and hand, the lowest index among the hands that a
    /// symmetry of this board maps the hand to. These hands are in the same
    /// situation on this board. `None` if only the identity keeps the board.
    pub(crate) lowest: Option<Arc<[Vec<usize>; 2]>>,
    /// The prepared showdowns of each player against the other, for a board
    /// of five cards. Two boards with the same cards in a different order
    /// share them.
    pub(crate) sweeps: Option<Arc<[Sweep; 2]>>,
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
/// the river needs five board cards, a tree that starts on the turn needs
/// four, and a tree that starts on the flop needs three. Every later board
/// card that is not on the board is dealt as a chance event.
///
/// # Suit isomorphism
///
/// A renaming of suits is a symmetry of the subgame if it maps the starting
/// board to itself and the range of each player to itself, with the same
/// weights. On a flop of three spades with ranges that treat all suits
/// alike, any renaming of the other three suits is one. Two next cards that
/// a symmetry maps to each other lead to the same play with the suits
/// renamed. The subgame keeps one of them, and the solver solves it once
/// and counts it for the whole group. This saves time and memory and is on
/// by default. [`Subgame::with_isomorphism`] switches it off.
///
/// The solver reads strategies for every card from the card that was
/// solved. Hands that a symmetry maps to each other get exactly the same
/// strategy.
///
/// Both ways of solving run the same algorithm on the same game. Their
/// results can still differ slightly after the same number of iterations,
/// because rounding can break a tie between two actions differently. Both
/// converge to an equilibrium, and each reports its own exploitability.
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
    /// The fixed values of a re-solve, if any.
    pub(crate) fixed: Option<Fixed>,
    /// How a solver stores its numbers.
    storage: Storage,
    /// Whether equivalent cards are solved once.
    isomorphism: bool,
    /// The symmetries in use. The first one is the identity.
    pub(crate) symmetries: Vec<Symmetry>,
    /// The boards the solver works on. The first one is the starting board.
    pub(crate) contexts: Vec<Context>,
    /// The number of contexts for each number of dealt cards.
    pub(crate) slots: Vec<usize>,
    /// For each branch, the number of contexts with two dealt cards.
    pub(crate) rivers: Vec<usize>,
}

impl Subgame {
    /// Sets up a subgame from a board, the range of the player out of
    /// position, the range of the player in position and a betting tree.
    ///
    /// The scale of the weights of a range does not matter: a range and the
    /// same range times any factor give the same strategies and values.
    /// Inside one range, a weight that is more than about 300 orders of
    /// magnitude below the largest one cannot be told from 0 and is lost.
    ///
    /// # Errors
    ///
    /// Returns a [`PostflopError`] if the board does not have the number of
    /// different cards that the tree needs, if a range has an invalid hand,
    /// an invalid weight or a duplicate hand, if a range is empty after the
    /// board cards are removed, or if no hand of one player can be dealt
    /// together with a hand of the other.
    pub fn new(
        board: &[Card],
        out_of_position: &[WeightedHand],
        in_position: &[WeightedHand],
        tree: BetTree,
    ) -> Result<Subgame, PostflopError> {
        let street = tree.config().start_street();
        let expected = match street {
            Street::Flop => 3,
            Street::Turn => 4,
            Street::River => 5,
        };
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

        let mut subgame = Subgame {
            board: board.to_vec(),
            hands: [first, second],
            tree,
            normalizer,
            fixed: None,
            storage: Storage::Full,
            isomorphism: true,
            symmetries: Vec::new(),
            contexts: Vec::new(),
            slots: Vec::new(),
            rivers: Vec::new(),
        };
        subgame.lay_out();
        Ok(subgame)
    }

    /// Turns the subgame into a safe re-solve for the other player: the
    /// given player may end the hand for a fixed value instead of playing.
    ///
    /// This is the re-solving of Burch, Johanson and Bowling (2014). The
    /// subgame is the game below a node of a larger game that was solved
    /// before. `values` holds, for every hand of the given player, the best
    /// response value that the hand had at that node under the stored
    /// solution, in chips and relative to the start of this subgame. See
    /// `Solver::best_response_hand_values_at` and `BetTree::config_at` of
    /// the `reisko-tree` crate.
    ///
    /// Before the subgame starts, the given player chooses for each hand
    /// between the fixed value and playing. The solver solves this larger
    /// game. The strategy it finds for the other player is the result: played
    /// after the stored strategy above the node, it cannot be exploited more
    /// than the stored solution, up to the accuracy of the solve. The
    /// strategy of the player with the fixed values is not a result. For that
    /// one, re-solve again with the roles exchanged.
    ///
    /// The range of the other player is the weights with which that player
    /// comes to the node. The range of the given player holds every hand the
    /// player can have there, with the weights of the original range, also
    /// the hands that the stored strategy never brings to the node.
    ///
    /// Values for hands that are not in the range are ignored.
    ///
    /// # Errors
    ///
    /// Returns [`PostflopError::MissingValue`] if a hand of the range has no
    /// value, and [`PostflopError::InvalidValue`] if a value is not finite.
    pub fn with_fixed_values(
        mut self,
        player: Position,
        values: &[WeightedHand],
    ) -> Result<Subgame, PostflopError> {
        let hands = &self.hands[player.index()];
        let mut fixed = Vec::with_capacity(hands.len());
        for hand in &hands.cards {
            let found = values.iter().find(|(cards, _)| {
                (cards[0] == hand[0] && cards[1] == hand[1])
                    || (cards[0] == hand[1] && cards[1] == hand[0])
            });
            let Some(&(_, value)) = found else {
                return Err(PostflopError::MissingValue(player));
            };
            if !value.is_finite() {
                return Err(PostflopError::InvalidValue(player));
            }
            fixed.push(value);
        }
        self.fixed = Some(Fixed {
            player,
            values: fixed,
        });
        // A symmetry must keep the fixed values too.
        self.lay_out();
        Ok(self)
    }

    /// Returns the player who may take a fixed value instead of playing, or
    /// `None` if the subgame is not a re-solve.
    #[must_use]
    pub fn fixed_player(&self) -> Option<Position> {
        self.fixed.as_ref().map(|fixed| fixed.player)
    }

    /// Sets how a solver stores its numbers. The default is
    /// [`Storage::Full`]. [`Storage::Compact`] needs half the memory.
    #[must_use]
    pub fn with_storage(mut self, storage: Storage) -> Subgame {
        self.storage = storage;
        self
    }

    /// Returns how a solver stores its numbers.
    #[must_use]
    pub const fn storage(&self) -> Storage {
        self.storage
    }

    /// Switches suit isomorphism on or off. It is on by default.
    ///
    /// Without isomorphism every next card is solved on its own, and the
    /// solve needs more time and memory. See the section on suit isomorphism
    /// of [`Subgame`].
    #[must_use]
    pub fn with_isomorphism(mut self, isomorphism: bool) -> Subgame {
        if self.isomorphism != isomorphism {
            self.isomorphism = isomorphism;
            self.lay_out();
        }
        self
    }

    /// Returns `true` if equivalent cards are solved once.
    #[must_use]
    pub const fn isomorphism(&self) -> bool {
        self.isomorphism
    }

    /// Returns the number of renamings of suits that leave the subgame
    /// unchanged and that the solver makes use of. The identity counts, so
    /// the result is at least 1. It is 1 without isomorphism.
    #[must_use]
    pub fn symmetry_count(&self) -> usize {
        self.symmetries.len()
    }

    /// Returns the number of boards that are solved with the given number
    /// of cards dealt after the start: 1 for no card, and one board per
    /// group of equivalent cards after that.
    #[must_use]
    pub fn board_count(&self, dealt: usize) -> usize {
        self.slots.get(dealt).copied().unwrap_or(0)
    }

    /// Finds the symmetries and builds the contexts.
    fn lay_out(&mut self) {
        let mut symmetries = vec![Symmetry {
            permutation: SuitPermutation::IDENTITY,
            hands: [
                (0..self.hands[0].len()).collect(),
                (0..self.hands[1].len()).collect(),
            ],
        }];
        // A subgame that starts on the river deals no card.
        if self.isomorphism && self.board.len() < 5 {
            for permutation in SuitPermutation::ALL {
                let keeps_board = self
                    .board
                    .iter()
                    .all(|card| self.board.contains(&permutation.apply(*card)));
                if permutation == SuitPermutation::IDENTITY || !keeps_board {
                    continue;
                }
                let (Some(first), Some(second)) = (
                    self.hands[0].renamed(permutation),
                    self.hands[1].renamed(permutation),
                ) else {
                    continue;
                };
                // Fixed values must be the same for equivalent hands.
                let keeps_values = self.fixed.as_ref().is_none_or(|fixed| {
                    let renamed = [&first, &second][fixed.player.index()];
                    renamed
                        .iter()
                        .zip(&fixed.values)
                        .all(|(&image, value)| fixed.values[image].to_bits() == value.to_bits())
                });
                if !keeps_values {
                    continue;
                }
                symmetries.push(Symmetry {
                    permutation,
                    hands: [first, second],
                });
            }
        }
        let group: Vec<usize> = (0..symmetries.len()).collect();
        let mut builder = ContextBuilder {
            hands: &self.hands,
            symmetries: &symmetries,
            contexts: Vec::new(),
            slots: Vec::new(),
            lowest: BTreeMap::new(),
            sweeps: BTreeMap::new(),
        };
        builder.add(&self.board, 0, &group, None, 0);
        let ContextBuilder {
            contexts, slots, ..
        } = builder;
        self.rivers = contexts.first().map_or_else(Vec::new, |root| {
            root.children
                .iter()
                .map(|&child| contexts[child].children.len())
                .collect()
        });
        self.symmetries = symmetries;
        self.contexts = contexts;
        self.slots = slots;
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
        &self.hands[position.index()].given
    }

    /// Returns the pot at the start of the subgame in chips.
    #[must_use]
    pub fn starting_pot(&self) -> f64 {
        f64::from(self.tree.config().starting_pot())
    }

    /// Returns the number of boards on which a node of the tree is solved:
    /// 1 on the starting street, and the number of contexts for each street
    /// after it.
    pub(crate) fn slots_of(&self, street: Street) -> usize {
        let depth = street
            .index()
            .saturating_sub(self.tree.config().start_street().index());
        self.slots.get(depth).copied().unwrap_or(0)
    }

    /// Returns the number of cards dealt after the start when a node of the
    /// given street is reached.
    pub(crate) fn depth_of(&self, street: Street) -> usize {
        street
            .index()
            .saturating_sub(self.tree.config().start_street().index())
    }

    /// Returns two counts over every decision node and board: the actions
    /// times the hands, and the hands. The choice of a re-solve counts as a
    /// decision with two actions.
    pub(crate) fn entries(&self) -> (usize, usize) {
        let mut numbers = 0_usize;
        let mut hands = 0_usize;
        for node in self.tree.nodes() {
            if let NodeKind::Decision {
                player, children, ..
            } = node.kind()
            {
                let boards = self.slots_of(node.street());
                let per_board = self.hands[player.index()].len();
                hands = hands.saturating_add(per_board.saturating_mul(boards));
                numbers = numbers.saturating_add(
                    children
                        .len()
                        .saturating_mul(per_board)
                        .saturating_mul(boards),
                );
            }
        }
        if let Some(fixed) = &self.fixed {
            hands = hands.saturating_add(fixed.values.len());
            numbers = numbers.saturating_add(2 * fixed.values.len());
        }
        (numbers, hands)
    }

    /// Returns the memory in bytes that a solver allocates for the stored
    /// values of this subgame: a regret and a part of the average strategy
    /// for every action, hand and board of every decision node. With suit
    /// isomorphism only the boards that are solved count.
    ///
    /// With [`Storage::Full`] that is 8 bytes per action, hand and board.
    /// With [`Storage::Compact`] it is 4 bytes, plus 2 bytes per hand and
    /// board for the weight of the hand.
    ///
    /// # What a solve holds on top
    ///
    /// This number is what a memory limit counts: see
    /// [`Solver::with_memory_limit`](crate::Solver::with_memory_limit). A
    /// solve holds more memory than its stored values, and none of it is in
    /// this number:
    ///
    /// - The subgame: its hands, its boards and its betting tree, and for
    ///   every set of five board cards the prepared showdowns of both
    ///   players, with an entry for every hand. A flop has up to 1,176
    ///   such sets and a turn up to 48.
    /// - The working memory of the iterations: for every thread a stack of
    ///   32-bit numbers for the visits of the nodes, and the values below
    ///   every first dealt card, for all lines of the starting street that
    ///   reach it at once.
    /// - The working memory of a check of the exploitability, which a
    ///   check allocates and frees: the same lists with 64-bit numbers and
    ///   two values for every hand.
    ///
    /// The working memory grows with the number of threads and with the
    /// lines of the starting street. It does not depend on the storage.
    /// Against the stored values of a large subgame it is small, and
    /// against those of a small one it is not.
    ///
    /// Measured on one machine as the largest memory that the process
    /// held, less the stored values:
    ///
    /// | Subgame | Stored values | On one thread | On four threads |
    /// |---|---|---|---|
    /// | The river of the reference game | 0.2 MiB | 5.7 to 6.1 MiB | 6.2 to 6.6 MiB |
    /// | Its turn | 39.9 MiB | 10.5 to 11.4 MiB | 11.2 to 13.8 MiB |
    /// | Its flop without raises | 1,428.7 MiB | 38.0 to 39.0 MiB | 39.4 to 40.8 MiB |
    ///
    /// These numbers include the memory of the process itself, which the
    /// row of the river shows. The benchmarks page, `docs/BENCHMARKS.md`
    /// in the repository, has the runs and their conditions.
    #[must_use]
    pub fn memory_bytes(&self) -> u64 {
        let (numbers, hands) = self.entries();
        let count = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
        match self.storage {
            Storage::Full => count(numbers).saturating_mul(8),
            Storage::Compact => count(numbers)
                .saturating_mul(4)
                .saturating_add(count(hands).saturating_mul(2)),
        }
    }
}

/// Builds the contexts of a subgame.
struct ContextBuilder<'a> {
    hands: &'a [Hands; 2],
    symmetries: &'a [Symmetry],
    contexts: Vec<Context>,
    /// The number of contexts for each number of dealt cards.
    slots: Vec<usize>,
    /// The lowest equivalent hands by the list of symmetries of a board.
    lowest: BTreeMap<Vec<usize>, Arc<[Vec<usize>; 2]>>,
    /// The prepared showdowns by the set of dealt cards.
    sweeps: BTreeMap<u64, Arc<[Sweep; 2]>>,
}

impl ContextBuilder<'_> {
    /// Adds the context of a board and of every board that follows it.
    /// Returns the index of the context.
    ///
    /// `group` lists the symmetries that keep this board, the identity
    /// first. `branch` and `within` are those of the new context.
    fn add(
        &mut self,
        board: &[Card],
        dealt: u64,
        group: &[usize],
        branch: Option<usize>,
        within: usize,
    ) -> usize {
        let depth = dealt.count_ones() as usize;
        if self.slots.len() <= depth {
            self.slots.push(0);
        }
        self.slots[depth] += 1;
        let sweeps = (board.len() == 5).then(|| {
            let hands = self.hands;
            Arc::clone(self.sweeps.entry(dealt).or_insert_with(|| {
                let first = Ranking::new(&hands[0], board);
                let second = Ranking::new(&hands[1], board);
                Arc::new([
                    Sweep::new((&hands[0], &first), (&hands[1], &second)),
                    Sweep::new((&hands[1], &second), (&hands[0], &first)),
                ])
            }))
        });
        let lowest = (group.len() > 1).then(|| {
            let (hands, symmetries) = (self.hands, self.symmetries);
            Arc::clone(self.lowest.entry(group.to_vec()).or_insert_with(|| {
                Arc::new([0, 1].map(|player| {
                    (0..hands[player].len())
                        .map(|hand| {
                            group
                                .iter()
                                .map(|&symmetry| symmetries[symmetry].hands[player][hand])
                                .fold(hand, usize::min)
                        })
                        .collect()
                }))
            }))
        });
        let index = self.contexts.len();
        self.contexts.push(Context {
            dealt,
            board_len: board.len(),
            branch,
            within,
            children: Vec::new(),
            members: Vec::new(),
            lowest,
            sweeps,
        });
        if board.len() < 5 {
            let mut next = board.to_vec();
            // The cards that already belong to a group.
            let mut grouped = 0u64;
            let mut position = 0;
            for card in Card::all() {
                if board.contains(&card) || grouped & card.mask() != 0 {
                    continue;
                }
                // The card has the lowest identifier of a new group. The
                // group holds every card that a symmetry maps to it. The
                // symmetries that keep the card keep the next board.
                let mut members = Vec::new();
                let mut keeping = Vec::new();
                for &symmetry in group {
                    let permutation = self.symmetries[symmetry].permutation;
                    let member = permutation.inverse().apply(card);
                    if member == card {
                        keeping.push(symmetry);
                    }
                    if grouped & member.mask() == 0 {
                        grouped |= member.mask();
                        members.push((member.mask(), symmetry));
                    }
                }
                next.push(card);
                // The first dealt card opens a branch. The second one is
                // numbered inside its branch.
                let (child_branch, child_within) = match branch {
                    None => (Some(position), 0),
                    Some(_) => (branch, position),
                };
                let child = self.add(
                    &next,
                    dealt | card.mask(),
                    &keeping,
                    child_branch,
                    child_within,
                );
                self.contexts[index].children.push(child);
                self.contexts[index].members.push(members);
                next.pop();
                position += 1;
            }
        }
        index
    }
}
