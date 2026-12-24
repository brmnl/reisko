use reisko_cards::{Card, Rank};
use reisko_eval::{Category, HandValue, evaluate};

/// The kind of a pair that a hand has made with a board. The names are
/// those used on a flop. On a board of four or five cards they refer to
/// the cards of that board: after an ace on the turn, a pair of kings is
/// no longer the top pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PairKind {
    /// A pair below the second-highest card of the board.
    Low,
    /// A pair of the second-highest card of the board, or a pocket pair
    /// between the two highest cards of the board.
    Middle,
    /// A pair of the highest card of the board.
    Top,
    /// A pocket pair above the highest card of the board.
    Over,
}

/// What a hand has made on a board, beyond what the board holds on its
/// own.
///
/// The category of the hand with the board counts only if it beats that of
/// the board alone: on a board with a pair, a hand that adds nothing has
/// made nothing. See [`HandCategory::on_board`] for the exact rule. The
/// variants are in the order of their strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Made {
    /// Nothing beyond the flop.
    Nothing,
    /// A pair.
    Pair(PairKind),
    /// Two pairs. On a flop with a pair this is any other pair.
    TwoPair,
    /// Three of a kind.
    ThreeOfAKind,
    /// A straight.
    Straight,
    /// A flush.
    Flush,
    /// A full house.
    FullHouse,
    /// Four of a kind.
    FourOfAKind,
    /// A straight flush.
    StraightFlush,
}

/// A draw to a straight on a flop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StraightDraw {
    /// Cards of one rank complete a straight: four outs.
    Gutshot,
    /// Cards of two ranks complete a straight: eight outs. This is an
    /// open-ended draw or a double gutshot.
    OpenEnded,
}

/// The three groups that every hand on a flop falls into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// A pair or better beyond the flop, with or without a draw.
    Made,
    /// No made hand, and a draw to a flush or a straight.
    Draw,
    /// No made hand and no draw.
    Nothing,
}

impl Group {
    /// All groups.
    pub const ALL: [Group; 3] = [Group::Made, Group::Draw, Group::Nothing];

    /// Returns the position of the group in [`Group::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Group::Made => 0,
            Group::Draw => 1,
            Group::Nothing => 2,
        }
    }
}

/// The category of a hand on a flop: what it has made and what it draws
/// to.
///
/// A draw needs one more card. Draws that need two cards are not counted.
/// A flush draw is four cards of one suit. A hand that has a straight or
/// better has no straight draw, and a hand that has a flush or better has
/// no flush draw.
///
/// # Examples
///
/// ```
/// use reisko_study::{Group, HandCategory, Made, PairKind, StraightDraw};
///
/// let flop = ["Ks".parse()?, "7d".parse()?, "4c".parse()?];
/// let top_pair = HandCategory::on_flop(flop, ["Ah".parse()?, "Kd".parse()?]);
/// let top_pair = top_pair.ok_or("five different cards")?;
/// assert_eq!(top_pair.made(), Made::Pair(PairKind::Top));
/// assert_eq!(top_pair.group(), Group::Made);
///
/// let draw = HandCategory::on_flop(flop, ["6h".parse()?, "5h".parse()?]);
/// let draw = draw.ok_or("five different cards")?;
/// assert_eq!(draw.straight_draw(), Some(StraightDraw::OpenEnded));
/// assert_eq!(draw.group(), Group::Draw);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HandCategory {
    made: Made,
    flush_draw: bool,
    straight_draw: Option<StraightDraw>,
}

impl HandCategory {
    /// Returns the category of a hand on a flop, or `None` if the five
    /// cards are not all different.
    #[must_use]
    pub fn on_flop(flop: [Card; 3], hand: [Card; 2]) -> Option<HandCategory> {
        HandCategory::on_board(&flop, hand)
    }

    /// Returns the category of a hand on a board of three, four or five
    /// cards, or `None` if the board has another number of cards or the
    /// cards are not all different.
    ///
    /// What the hand has made counts if it beats what the board holds on
    /// its own in more than a kicker: a better category, or the same
    /// category with other ranks, such as a higher two pair on a board
    /// with two pairs or a higher flush on a board of one suit.
    ///
    /// A draw needs one more card, so a hand on a board of five cards has
    /// no draw. A draw to a straight counts only if the straight would be
    /// better than the one that the board and the new card make alone.
    #[must_use]
    pub fn on_board(board: &[Card], hand: [Card; 2]) -> Option<HandCategory> {
        if !(3..=5).contains(&board.len()) {
            return None;
        }
        let mut cards = board.to_vec();
        cards.extend_from_slice(&hand);
        let own = evaluate(&cards).ok()?;
        let made = made(board, own);
        let more_to_come = board.len() < 5;
        let suited = |suit| cards.iter().filter(|card| card.suit() == suit).count();
        let flush_draw =
            more_to_come && made < Made::Flush && hand.iter().any(|card| suited(card.suit()) == 4);
        let straight_draw = if more_to_come && made < Made::Straight {
            match completing_ranks(board, &cards) {
                0 => None,
                1 => Some(StraightDraw::Gutshot),
                _ => Some(StraightDraw::OpenEnded),
            }
        } else {
            None
        };
        Some(HandCategory {
            made,
            flush_draw,
            straight_draw,
        })
    }

    /// Returns what the hand has made.
    #[must_use]
    pub const fn made(&self) -> Made {
        self.made
    }

    /// Returns `true` if the hand has four cards of one suit.
    #[must_use]
    pub const fn flush_draw(&self) -> bool {
        self.flush_draw
    }

    /// Returns the draw to a straight, if the hand has one.
    #[must_use]
    pub const fn straight_draw(&self) -> Option<StraightDraw> {
        self.straight_draw
    }

    /// Returns `true` if the hand has a draw to a flush or to a straight.
    #[must_use]
    pub const fn has_draw(&self) -> bool {
        self.flush_draw || self.straight_draw.is_some()
    }

    /// Returns the group of the hand.
    #[must_use]
    pub const fn group(&self) -> Group {
        if !matches!(self.made, Made::Nothing) {
            Group::Made
        } else if self.has_draw() {
            Group::Draw
        } else {
            Group::Nothing
        }
    }
}

/// Returns the category of a board on its own and the ranks that define
/// it, without kickers.
fn alone(board: &[Card]) -> (Category, Vec<Rank>) {
    if board.len() >= 5 {
        return evaluate(board).map_or((Category::HighCard, Vec::new()), |value| {
            (value.category(), defining(value.category(), &value.ranks()))
        });
    }
    // Three or four cards: the ranks that occur more than once.
    let count = |rank: Rank| board.iter().filter(|card| card.rank() == rank).count();
    let mut repeated: Vec<(usize, Rank)> = board
        .iter()
        .map(|card| (count(card.rank()), card.rank()))
        .filter(|(count, _)| *count > 1)
        .collect();
    repeated.sort_unstable_by(|first, second| second.cmp(first));
    repeated.dedup();
    let ranks: Vec<Rank> = repeated.iter().map(|(_, rank)| *rank).collect();
    let category = match repeated.first() {
        Some((4, _)) => Category::FourOfAKind,
        Some((3, _)) => Category::ThreeOfAKind,
        Some(_) if repeated.len() == 2 => Category::TwoPair,
        Some(_) => Category::Pair,
        None => Category::HighCard,
    };
    (category, ranks)
}

/// Returns the ranks that define a hand of a category, without kickers,
/// from the ranks of its value.
fn defining(category: Category, ranks: &[Rank]) -> Vec<Rank> {
    let count = match category {
        Category::HighCard => 0,
        Category::Pair
        | Category::ThreeOfAKind
        | Category::Straight
        | Category::FourOfAKind
        | Category::StraightFlush => 1,
        Category::TwoPair | Category::FullHouse => 2,
        Category::Flush => 5,
    };
    ranks.iter().copied().take(count).collect()
}

/// Returns what a hand has made with a board, given the value of all
/// cards.
fn made(board: &[Card], own: HandValue) -> Made {
    let category = own.category();
    let ranks = defining(category, &own.ranks());
    let (on_its_own, board_ranks) = alone(board);
    if category < on_its_own || (category == on_its_own && ranks == board_ranks) {
        return Made::Nothing;
    }
    match category {
        Category::HighCard => Made::Nothing,
        Category::Pair => {
            // The board has no pair here, so the pair holds a card of the
            // hand.
            let mut on_board: Vec<Rank> = board.iter().map(|card| card.rank()).collect();
            on_board.sort_unstable_by(|first, second| second.cmp(first));
            let (top, second) = (on_board.first(), on_board.get(1));
            let pair = ranks.first();
            Made::Pair(if pair > top {
                PairKind::Over
            } else if pair == top {
                PairKind::Top
            } else if pair >= second {
                PairKind::Middle
            } else {
                PairKind::Low
            })
        }
        Category::TwoPair => Made::TwoPair,
        Category::ThreeOfAKind => Made::ThreeOfAKind,
        Category::Straight => Made::Straight,
        Category::Flush => Made::Flush,
        Category::FullHouse => Made::FullHouse,
        Category::FourOfAKind => Made::FourOfAKind,
        Category::StraightFlush => Made::StraightFlush,
    }
}

/// Returns the number of ranks of which one more card completes a straight
/// for the hand: a straight that is better than the one that the board and
/// the new card make alone.
fn completing_ranks(board: &[Card], cards: &[Card]) -> usize {
    // One bit per rank: bit 1 for the two up to bit 13 for the ace, and
    // bit 0 for the ace as the low card of the wheel.
    let bit = |rank: Rank| {
        let high = 1u16 << (rank.index() + 1);
        if rank == Rank::Ace { high | 1 } else { high }
    };
    let ranks = |cards: &[Card]| cards.iter().fold(0, |held, card| held | bit(card.rank()));
    // The lowest card of the best straight, counted from the ace as 0.
    let straight = |ranks: u16| {
        (0..=9)
            .rev()
            .find(|low| ranks >> low & 0b1_1111 == 0b1_1111)
    };
    let (held, shared) = (ranks(cards), ranks(board));
    (0..13)
        .filter_map(Rank::from_index)
        .filter(|&rank| {
            let with = straight(held | bit(rank));
            held & bit(rank) == 0 && with.is_some() && with > straight(shared | bit(rank))
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(flop: [&str; 3], hand: [&str; 2]) -> HandCategory {
        let flop = flop.map(|name| name.parse().unwrap());
        let hand = hand.map(|name| name.parse().unwrap());
        HandCategory::on_flop(flop, hand).unwrap()
    }

    #[test]
    fn pairs_are_named_by_their_place_on_the_flop() {
        let flop = ["Ks", "7d", "4c"];
        let made = |hand| category(flop, hand).made();
        assert_eq!(made(["Ah", "Ad"]), Made::Pair(PairKind::Over));
        assert_eq!(made(["Ah", "Kd"]), Made::Pair(PairKind::Top));
        assert_eq!(made(["Kh", "2d"]), Made::Pair(PairKind::Top));
        // Queens are between the king and the seven.
        assert_eq!(made(["Qh", "Qd"]), Made::Pair(PairKind::Middle));
        assert_eq!(made(["8h", "8d"]), Made::Pair(PairKind::Middle));
        assert_eq!(made(["Ah", "7h"]), Made::Pair(PairKind::Middle));
        assert_eq!(made(["6h", "6d"]), Made::Pair(PairKind::Low));
        assert_eq!(made(["Ah", "4h"]), Made::Pair(PairKind::Low));
        assert_eq!(made(["2h", "2d"]), Made::Pair(PairKind::Low));
        assert_eq!(made(["Ah", "Qd"]), Made::Nothing);
        assert_eq!(made(["Kh", "7h"]), Made::TwoPair);
        assert_eq!(made(["7h", "7s"]), Made::ThreeOfAKind);
        assert!(Made::Pair(PairKind::Over) > Made::Pair(PairKind::Top));
        assert!(Made::TwoPair > Made::Pair(PairKind::Over));
    }

    #[test]
    fn a_pair_of_the_flop_alone_is_nothing() {
        let flop = ["8h", "8d", "3c"];
        let made = |hand| category(flop, hand).made();
        assert_eq!(made(["Ah", "Kd"]), Made::Nothing);
        assert_eq!(category(flop, ["Ah", "Kd"]).group(), Group::Nothing);
        assert_eq!(made(["9h", "9d"]), Made::TwoPair);
        assert_eq!(made(["Ah", "3d"]), Made::TwoPair);
        assert_eq!(made(["Ah", "8s"]), Made::ThreeOfAKind);
        assert_eq!(made(["3h", "3d"]), Made::FullHouse);
        assert_eq!(made(["8s", "8c"]), Made::FourOfAKind);
        // Three of a kind on the flop.
        let flop = ["8h", "8d", "8c"];
        assert_eq!(category(flop, ["Ah", "Kd"]).made(), Made::Nothing);
        assert_eq!(category(flop, ["Ah", "Ad"]).made(), Made::FullHouse);
        assert_eq!(category(flop, ["Ah", "8s"]).made(), Made::FourOfAKind);
    }

    #[test]
    fn straights_and_their_draws_count_the_ranks_that_complete_them() {
        let flop = ["Ks", "7d", "4c"];
        // Six-five: a three or an eight completes a straight.
        let hand = category(flop, ["6h", "5h"]);
        assert_eq!(hand.straight_draw(), Some(StraightDraw::OpenEnded));
        assert_eq!((hand.made(), hand.group()), (Made::Nothing, Group::Draw));
        // Eight-six: only a five.
        assert_eq!(
            category(flop, ["8h", "6h"]).straight_draw(),
            Some(StraightDraw::Gutshot)
        );
        assert_eq!(category(flop, ["Ah", "Qd"]).straight_draw(), None);
        // A pair with a gutshot is a made hand with a draw.
        let hand = category(flop, ["6h", "4h"]);
        assert_eq!(hand.made(), Made::Pair(PairKind::Low));
        assert_eq!(hand.straight_draw(), None);
        let hand = category(flop, ["5h", "4h"]);
        assert_eq!(hand.straight_draw(), None);
        let hand = category(["9s", "7d", "5c"], ["8h", "7h"]);
        assert_eq!(hand.made(), Made::Pair(PairKind::Middle));
        assert_eq!(hand.straight_draw(), Some(StraightDraw::Gutshot));
        assert!(hand.has_draw() && hand.group() == Group::Made);

        // The wheel: ace to five.
        let flop = ["5s", "4d", "3c"];
        let wheel = category(flop, ["Ah", "2h"]);
        assert_eq!(
            (wheel.made(), wheel.straight_draw()),
            (Made::Straight, None)
        );
        // Ace-six: a two or a seven completes a straight.
        assert_eq!(
            category(flop, ["Ah", "6h"]).straight_draw(),
            Some(StraightDraw::OpenEnded)
        );
        // Ace-king: only a two, for the wheel.
        assert_eq!(
            category(flop, ["Ah", "Kh"]).straight_draw(),
            Some(StraightDraw::Gutshot)
        );
        // A double gutshot counts as open-ended: with 9-7-5 and J-8, a ten
        // or a six completes a straight.
        let double = category(["9s", "7d", "5c"], ["Jh", "8h"]);
        assert_eq!(double.straight_draw(), Some(StraightDraw::OpenEnded));
        // The ace does not connect the king with the two.
        assert_eq!(
            category(["Ks", "Qd", "2c"], ["Ah", "3h"]).straight_draw(),
            None
        );
    }

    #[test]
    fn flushes_and_their_draws_need_a_card_of_the_hand() {
        let flop = ["Ts", "9s", "2s"];
        let hand = category(flop, ["As", "Kd"]);
        assert!(hand.flush_draw() && hand.straight_draw().is_none());
        assert_eq!((hand.made(), hand.group()), (Made::Nothing, Group::Draw));
        // No spade in the hand: no draw, although the flop has three.
        let hand = category(flop, ["Ah", "Kd"]);
        assert!(!hand.flush_draw() && hand.group() == Group::Nothing);
        // Queen-jack without a spade: a king or an eight makes a straight.
        let hand = category(flop, ["Qd", "Jd"]);
        assert_eq!(
            (hand.flush_draw(), hand.straight_draw()),
            (false, Some(StraightDraw::OpenEnded))
        );
        // A flush has no flush draw.
        let hand = category(flop, ["As", "Qs"]);
        assert_eq!((hand.made(), hand.flush_draw()), (Made::Flush, false));
        // Top pair with the jack of spades: a made hand with a flush draw.
        let hand = category(flop, ["Js", "Td"]);
        assert_eq!(hand.made(), Made::Pair(PairKind::Top));
        assert!(hand.flush_draw() && hand.group() == Group::Made);
        // Two spades on the flop and two in the hand.
        let hand = category(["Ts", "9s", "2d"], ["As", "3s"]);
        assert!(hand.flush_draw());
        // One spade in the hand is not enough then.
        assert!(!category(["Ts", "9s", "2d"], ["As", "3d"]).flush_draw());
        // A straight flush.
        let hand = category(["9s", "8s", "7s"], ["Ts", "6s"]);
        assert_eq!((hand.made(), hand.has_draw()), (Made::StraightFlush, false));
    }

    #[test]
    fn repeated_cards_have_no_category() {
        let flop = ["Ks", "7d", "4c"].map(|name| name.parse().unwrap());
        let hand = ["Ks", "Ah"].map(|name| name.parse().unwrap());
        assert_eq!(HandCategory::on_flop(flop, hand), None);
        assert_eq!(Group::ALL.map(Group::index), [0, 1, 2]);
    }

    fn later(board: &[&str], hand: [&str; 2]) -> HandCategory {
        let board: Vec<Card> = board.iter().map(|name| name.parse().unwrap()).collect();
        HandCategory::on_board(&board, hand.map(|name| name.parse().unwrap())).unwrap()
    }

    #[test]
    fn the_turn_and_the_river_use_the_same_names() {
        // The turn pairs the board: a hand that adds nothing has nothing.
        let turn = ["Ks", "7d", "4c", "7h"];
        assert_eq!(later(&turn, ["Ah", "Qd"]).made(), Made::Nothing);
        assert_eq!(later(&turn, ["Ah", "Kd"]).made(), Made::TwoPair);
        assert_eq!(later(&turn, ["Ah", "7s"]).made(), Made::ThreeOfAKind);
        assert_eq!(later(&turn, ["Kh", "Kd"]).made(), Made::FullHouse);
        // A board without a pair: the pairs keep their names.
        let turn = ["Ks", "7d", "4c", "2h"];
        assert_eq!(
            later(&turn, ["Ah", "Ad"]).made(),
            Made::Pair(PairKind::Over)
        );
        assert_eq!(later(&turn, ["Ah", "Kd"]).made(), Made::Pair(PairKind::Top));
        assert_eq!(
            later(&turn, ["9h", "9d"]).made(),
            Made::Pair(PairKind::Middle)
        );
        assert_eq!(later(&turn, ["Ah", "2d"]).made(), Made::Pair(PairKind::Low));
        // Two pairs on the board: a pair in the hand above the lower pair
        // of the board counts, and a pair below it is only a kicker.
        let river = ["Ks", "Kd", "7c", "7h", "2s"];
        assert_eq!(later(&river, ["Ah", "Ad"]).made(), Made::TwoPair);
        assert_eq!(later(&river, ["9h", "9d"]).made(), Made::TwoPair);
        assert_eq!(later(&river, ["5h", "5d"]).made(), Made::Nothing);
        assert_eq!(later(&river, ["Ah", "Qd"]).made(), Made::Nothing);
        assert_eq!(later(&river, ["Ah", "7s"]).made(), Made::FullHouse);
        // A flush or a straight on the board counts for a hand only if the
        // hand makes a better one.
        let river = ["Qs", "9s", "7s", "4s", "2s"];
        assert_eq!(later(&river, ["Ah", "Kd"]).made(), Made::Nothing);
        // Any spade above the lowest one of the board makes a better flush.
        assert_eq!(later(&river, ["3s", "Kd"]).made(), Made::Flush);
        assert_eq!(later(&river, ["As", "Kd"]).made(), Made::Flush);
        let river = ["9s", "8d", "7c", "6h", "5s"];
        assert_eq!(later(&river, ["Ah", "Kd"]).made(), Made::Nothing);
        assert_eq!(later(&river, ["Th", "Kd"]).made(), Made::Straight);
        assert_eq!(later(&river, ["4h", "3d"]).made(), Made::Nothing);
    }

    #[test]
    fn draws_on_the_turn_need_a_card_of_the_hand_and_end_on_the_river() {
        // Four to a flush with one card of the hand.
        let turn = ["Ts", "9s", "2s", "4d"];
        assert!(later(&turn, ["As", "Kd"]).flush_draw());
        assert!(!later(&turn, ["Ah", "Kd"]).flush_draw());
        // Four spades on the board and none in the hand is no draw.
        assert!(!later(&["Ts", "9s", "2s", "4s"], ["Ah", "Kd"]).flush_draw());
        // Four to a straight on the board: a six or a jack gives everyone
        // a straight. Ace-king has no draw of its own. With a jack in the
        // hand a queen makes a better straight than the board: one rank.
        let turn = ["Ts", "9d", "8c", "7h"];
        assert_eq!(later(&turn, ["Ah", "Kd"]).straight_draw(), None);
        let jack = later(&turn, ["Jh", "Jd"]);
        assert_eq!((jack.made(), jack.straight_draw()), (Made::Straight, None));
        // King-queen: a jack gives the hand the straight to the king,
        // which beats the straight to the jack of the board.
        assert_eq!(
            later(&turn, ["Kh", "Qd"]).straight_draw(),
            Some(StraightDraw::Gutshot)
        );
        // An open-ended draw on the turn.
        let turn = ["Ks", "7d", "4c", "2h"];
        assert_eq!(
            later(&turn, ["6h", "5h"]).straight_draw(),
            Some(StraightDraw::OpenEnded)
        );
        // On the river nothing is left to draw to.
        let river = ["Ks", "7d", "4c", "2h", "Qs"];
        let missed = later(&river, ["6h", "5h"]);
        assert_eq!(
            (missed.made(), missed.has_draw(), missed.group()),
            (Made::Nothing, false, Group::Nothing)
        );
        let river = ["Ts", "9s", "2s", "4d", "Qh"];
        assert!(!later(&river, ["As", "Kd"]).flush_draw());

        // A board must have three to five cards.
        let hand = ["Ah", "Kd"].map(|name| name.parse().unwrap());
        let two: Vec<Card> = ["Ks", "7d"]
            .iter()
            .map(|name| name.parse().unwrap())
            .collect();
        assert_eq!(HandCategory::on_board(&two, hand), None);
        assert_eq!(HandCategory::on_board(&[], hand), None);
    }
}
