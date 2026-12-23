use reisko_cards::{Card, Rank, Suit};

use crate::{Category, HandValue};

/// The error returned when cards cannot be evaluated as a hand.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EvaluateError {
    /// The number of cards is not 5, 6 or 7.
    #[error("a hand needs 5 to 7 cards, got {0}")]
    CardCount(usize),
    /// A card occurs more than once.
    #[error("duplicate card: {0}")]
    DuplicateCard(Card),
}

/// The rank bits of the straight from ace to five.
const WHEEL: u16 = (1 << 12) | 0b1111;

/// The index of the five, the highest card of the straight from ace to five.
const FIVE: u8 = 3;

/// Evaluates the best five-card hand among 5, 6 or 7 distinct cards.
///
/// # Errors
///
/// Returns [`EvaluateError::CardCount`] if the number of cards is not 5, 6 or
/// 7, and [`EvaluateError::DuplicateCard`] if a card occurs more than once.
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_eval::{Category, evaluate};
///
/// let value = evaluate(&Card::parse_list("Ad 2c 3h 4s 5d Ks")?)?;
/// assert_eq!(value.category(), Category::Straight);
/// assert_eq!(value.to_string(), "Straight, Five high");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn evaluate(cards: &[Card]) -> Result<HandValue, EvaluateError> {
    if !(5..=7).contains(&cards.len()) {
        return Err(EvaluateError::CardCount(cards.len()));
    }
    check_distinct(cards.iter().copied())?;
    Ok(evaluate_unchecked(cards))
}

/// Evaluates the best five-card hand without checking the input.
///
/// This is the fast path for callers that already know their cards are valid,
/// such as equity calculation. The result is meaningful only for 5, 6 or 7
/// distinct cards. For any other input the function returns an unspecified
/// value. It never panics.
#[must_use]
pub fn evaluate_unchecked(cards: &[Card]) -> HandValue {
    let mut counts = [0u8; Rank::COUNT];
    let mut suit_masks = [0u16; Suit::COUNT];
    let mut suit_counts = [0u8; Suit::COUNT];
    let mut rank_mask = 0u16;

    for card in cards {
        let rank = usize::from(card.rank().index());
        let suit = usize::from(card.suit().index());
        counts[rank] = counts[rank].saturating_add(1);
        suit_counts[suit] = suit_counts[suit].saturating_add(1);
        suit_masks[suit] |= 1 << rank;
        rank_mask |= 1 << rank;
    }

    // With at most seven cards, a flush rules out four of a kind and a full
    // house, because too few cards remain outside the flush suit.
    if let Some(flush_suit) = suit_counts.iter().position(|&count| count >= 5) {
        let flush_mask = suit_masks[flush_suit];
        if let Some(high) = straight_high(flush_mask) {
            return HandValue::new(Category::StraightFlush, &[high]);
        }
        return HandValue::new(Category::Flush, &top_ranks(flush_mask));
    }

    // Ranks grouped by how often they occur, each list from high to low.
    let mut quads = RankList::new();
    let mut trips = RankList::new();
    let mut pairs = RankList::new();
    let mut singles = RankList::new();
    for rank in (0..Rank::ALL.len()).rev() {
        let list = match counts[rank] {
            4 => &mut quads,
            3 => &mut trips,
            2 => &mut pairs,
            1 => &mut singles,
            _ => continue,
        };
        list.push(rank);
    }

    if let Some(quad) = quads.get(0) {
        let kicker = highest([trips.get(0), pairs.get(0), singles.get(0)]);
        return HandValue::new(Category::FourOfAKind, &[quad, kicker]);
    }
    if let Some(three) = trips.get(0)
        && (trips.get(1).is_some() || pairs.get(0).is_some())
    {
        let pair = highest([trips.get(1), pairs.get(0)]);
        return HandValue::new(Category::FullHouse, &[three, pair]);
    }
    if let Some(high) = straight_high(rank_mask) {
        return HandValue::new(Category::Straight, &[high]);
    }
    if let Some(three) = trips.get(0) {
        return HandValue::new(
            Category::ThreeOfAKind,
            &[three, singles.at(0), singles.at(1)],
        );
    }
    if pairs.len() >= 2 {
        let kicker = highest([pairs.get(2), singles.get(0)]);
        return HandValue::new(Category::TwoPair, &[pairs.at(0), pairs.at(1), kicker]);
    }
    if let Some(pair) = pairs.get(0) {
        return HandValue::new(
            Category::Pair,
            &[pair, singles.at(0), singles.at(1), singles.at(2)],
        );
    }
    HandValue::new(
        Category::HighCard,
        &[
            singles.at(0),
            singles.at(1),
            singles.at(2),
            singles.at(3),
            singles.at(4),
        ],
    )
}

/// Returns the indices of the hands that win on the given board.
///
/// Each hand is evaluated together with the board. Several indices are
/// returned for a split pot. The result is empty if `hands` is empty.
///
/// # Errors
///
/// Returns [`EvaluateError::CardCount`] if a hand and the board together are
/// not 5, 6 or 7 cards, and [`EvaluateError::DuplicateCard`] if a card occurs
/// more than once among the board and all hands.
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_eval::winners;
///
/// let board = Card::parse_list("2c 3d 4h 5s 6c")?;
/// let hand = |codes: &str| -> Result<[Card; 2], reisko_cards::ParseCardError> {
///     let cards = Card::parse_list(codes)?;
///     Ok([cards[0], cards[1]])
/// };
///
/// // Both players play the straight on the board.
/// assert_eq!(winners(&[hand("Ah Kd")?, hand("Ac Ks")?], &board)?, [0, 1]);
/// // A seven makes a higher straight.
/// assert_eq!(winners(&[hand("Ah Kd")?, hand("7d 8d")?], &board)?, [1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn winners(hands: &[[Card; 2]], board: &[Card]) -> Result<Vec<usize>, EvaluateError> {
    let count = board.len().saturating_add(2);
    if !(5..=7).contains(&count) {
        return Err(EvaluateError::CardCount(count));
    }
    check_distinct(board.iter().chain(hands.iter().flatten()).copied())?;

    let mut cards = Vec::with_capacity(count);
    let values: Vec<HandValue> = hands
        .iter()
        .map(|hand| {
            cards.clear();
            cards.extend_from_slice(hand);
            cards.extend_from_slice(board);
            evaluate_unchecked(&cards)
        })
        .collect();
    let Some(best) = values.iter().copied().max() else {
        return Ok(Vec::new());
    };
    Ok(values
        .iter()
        .enumerate()
        .filter(|&(_, &value)| value == best)
        .map(|(index, _)| index)
        .collect())
}

fn check_distinct(cards: impl Iterator<Item = Card>) -> Result<(), EvaluateError> {
    let mut seen = 0u64;
    for card in cards {
        if seen & card.mask() != 0 {
            return Err(EvaluateError::DuplicateCard(card));
        }
        seen |= card.mask();
    }
    Ok(())
}

/// Rank indices in insertion order. It holds up to 13 ranks, so pushing each
/// rank at most once cannot overflow.
struct RankList {
    ranks: [u8; Rank::COUNT],
    len: usize,
}

impl RankList {
    const fn new() -> RankList {
        RankList {
            ranks: [0; Rank::COUNT],
            len: 0,
        }
    }

    fn push(&mut self, rank: usize) {
        if let (Some(slot), Ok(rank)) = (self.ranks.get_mut(self.len), u8::try_from(rank)) {
            *slot = rank;
            self.len += 1;
        }
    }

    const fn len(&self) -> usize {
        self.len
    }

    fn get(&self, index: usize) -> Option<u8> {
        if index < self.len {
            self.ranks.get(index).copied()
        } else {
            None
        }
    }

    /// Returns the rank at `index`, or 0 if the list is shorter. A valid hand
    /// never reads past the end.
    fn at(&self, index: usize) -> u8 {
        self.get(index).unwrap_or(0)
    }
}

fn highest<const N: usize>(ranks: [Option<u8>; N]) -> u8 {
    ranks.into_iter().flatten().max().unwrap_or(0)
}

/// Returns the highest rank of the best straight in a set of rank bits.
fn straight_high(mask: u16) -> Option<u8> {
    for high in (4..=12u8).rev() {
        let straight = 0b1_1111u16 << (high - 4);
        if mask & straight == straight {
            return Some(high);
        }
    }
    (mask & WHEEL == WHEEL).then_some(FIVE)
}

/// Returns the five highest ranks in a set of rank bits, from high to low.
fn top_ranks(mask: u16) -> [u8; 5] {
    let mut ranks = [0u8; 5];
    let mut count = 0;
    for rank in (0..=12u8).rev() {
        if mask & (1 << rank) != 0
            && let Some(slot) = ranks.get_mut(count)
        {
            *slot = rank;
            count += 1;
        }
    }
    ranks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards(codes: &str) -> Vec<Card> {
        Card::parse_list(codes).unwrap()
    }

    fn eval(codes: &str) -> HandValue {
        evaluate(&cards(codes)).unwrap()
    }

    fn hand(codes: &str) -> [Card; 2] {
        cards(codes).try_into().unwrap()
    }

    fn ranks(codes: &str) -> Vec<Rank> {
        codes.chars().filter_map(Rank::from_char).collect()
    }

    #[test]
    fn recognizes_every_category() {
        let cases = [
            ("AsKsQsJsTs", Category::StraightFlush),
            ("9h9d9s9c2d", Category::FourOfAKind),
            ("KhKdKs4c4d", Category::FullHouse),
            ("Ah9h7h4h2h", Category::Flush),
            ("9c8d7h6s5c", Category::Straight),
            ("7c7d7hKs2c", Category::ThreeOfAKind),
            ("JcJdTcTd4s", Category::TwoPair),
            ("QcQd9s5h3c", Category::Pair),
            ("AcJd8s5h3c", Category::HighCard),
        ];
        for (codes, category) in cases {
            assert_eq!(eval(codes).category(), category, "{codes}");
        }
    }

    #[test]
    fn category_order() {
        let hands = [
            "AcJd8s5h3c",
            "QcQd9s5h3c",
            "JcJdTcTd4s",
            "7c7d7hKs2c",
            "9c8d7h6s5c",
            "Ah9h7h4h2h",
            "KhKdKs4c4d",
            "9h9d9s9c2d",
            "9s8s7s6s5s",
        ];
        let values: Vec<HandValue> = hands.iter().map(|codes| eval(codes)).collect();
        assert!(values.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn the_wheel_is_the_lowest_straight() {
        let wheel = eval("Ad2c3h4s5d");
        assert_eq!(wheel.category(), Category::Straight);
        assert_eq!(wheel.ranks(), [Rank::Five]);
        assert!(wheel < eval("2c3h4s5d6c"));
        assert!(wheel > eval("AcAdAhKsQc"));
        assert_eq!(eval("Ah2h3h4h5h").ranks(), [Rank::Five]);
        assert!(eval("Ah2h3h4h5h") < eval("2h3h4h5h6h"));
    }

    #[test]
    fn an_ace_does_not_wrap_around() {
        assert_eq!(eval("QcKdAh2s3c").category(), Category::HighCard);
        assert_eq!(eval("JcQdKhAs2c").category(), Category::HighCard);
    }

    #[test]
    fn kickers_decide_within_a_category() {
        assert!(eval("AcAdKs5h3c") > eval("AhAsQs5h3c"));
        assert!(eval("AcAdKsQh3c") > eval("AhAsKdJs3c"));
        assert!(eval("JcJdTcTdAs") > eval("JhJsThTsKs"));
        assert!(eval("Ah9h7h4h3h") > eval("As9s7s4s2s"));
        assert_eq!(eval("AcKdQh9s2c"), eval("AdKhQs9c2d"));
    }

    #[test]
    fn seven_card_edge_cases() {
        assert_eq!(
            eval("KhKdKs4c4d4h2c").to_string(),
            "Full house, Kings full of Fours"
        );
        assert_eq!(
            eval("9c9d9h5c5d5hAs").to_string(),
            "Full house, Nines full of Fives"
        );
        let three_pairs = eval("AcAdKcKdQcQd2s");
        assert_eq!(three_pairs.category(), Category::TwoPair);
        assert_eq!(three_pairs.ranks(), ranks("AKQ"));
        // Three pairs: the kicker is the highest remaining card.
        assert_eq!(eval("KcKdQcQd2c2dAs").ranks(), ranks("KQA"));
        // Four of a kind with a pair: the pair gives the kicker.
        assert_eq!(eval("5c5d5h5sKcKd2s").ranks(), ranks("5K"));
        // Four of a kind with three of a kind.
        assert_eq!(eval("5c5d5h5sKcKdKh").ranks(), ranks("5K"));
        assert_eq!(eval("2h5h9hKh6h7c8d").category(), Category::Flush);
        // A straight flush beats the higher plain straight in the same cards.
        assert_eq!(
            eval("5h6h7h8h9hTcJd").to_string(),
            "Straight flush, Nine high"
        );
        // Six cards of one suit: the best five count.
        assert_eq!(eval("AhKh9h7h4h2h3c").ranks(), ranks("AK974"));
        // A flush beats a straight in the same cards.
        assert_eq!(eval("5h6h7h8hKh9cTd").category(), Category::Flush);
    }

    #[test]
    fn six_cards_use_the_best_five() {
        assert_eq!(eval("AcAdKsQh3c2d").ranks(), ranks("AKQ3"));
        assert_eq!(eval("2c3d4h5s6c7d").ranks(), ranks("7"));
    }

    #[test]
    fn winners_handles_split_pots() {
        let board = cards("2c3d4h5s6c");
        assert_eq!(
            winners(&[hand("AhKd"), hand("AcKs")], &board),
            Ok(vec![0, 1])
        );
        assert_eq!(
            winners(&[hand("AhKd"), hand("AcKs"), hand("7d8d")], &board),
            Ok(vec![2])
        );
        assert_eq!(winners(&[], &board), Ok(vec![]));
        assert_eq!(winners(&[hand("AhKd")], &cards("2c3d4h")), Ok(vec![0]));
    }

    #[test]
    fn winners_rejects_invalid_input() {
        let board = cards("2c3d4h5s6c");
        assert_eq!(
            winners(&[hand("AhKd")], &cards("2c3d")),
            Err(EvaluateError::CardCount(4))
        );
        assert_eq!(
            winners(&[hand("AhKd")], &cards("2c3d4h5s6c7d")),
            Err(EvaluateError::CardCount(8))
        );
        assert_eq!(
            winners(&[hand("AhKd"), hand("AhQd")], &board),
            Err(EvaluateError::DuplicateCard(cards("Ah")[0]))
        );
        assert_eq!(
            winners(&[hand("2cKd")], &board),
            Err(EvaluateError::DuplicateCard(cards("2c")[0]))
        );
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(evaluate(&cards("AsKsQs")), Err(EvaluateError::CardCount(3)));
        assert_eq!(
            evaluate(&cards("AsKsQsJsTs9s8s7s")),
            Err(EvaluateError::CardCount(8))
        );
        assert_eq!(evaluate(&[]), Err(EvaluateError::CardCount(0)));
        let error = evaluate(&cards("AsAsQsJsTs")).unwrap_err();
        assert_eq!(error, EvaluateError::DuplicateCard(cards("As")[0]));
        assert_eq!(error.to_string(), "duplicate card: As");
        assert_eq!(
            EvaluateError::CardCount(3).to_string(),
            "a hand needs 5 to 7 cards, got 3"
        );
    }

    #[test]
    fn unchecked_evaluation_never_panics() {
        let deck: Vec<Card> = Card::all().collect();
        for len in 0..=deck.len() {
            let _ = evaluate_unchecked(&deck[..len]);
            let _ = evaluate_unchecked(&deck[deck.len() - len..]);
        }
        let ace = cards("As")[0];
        let _ = evaluate_unchecked(&vec![ace; 1000]);
    }
}
