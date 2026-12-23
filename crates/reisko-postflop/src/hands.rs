use std::collections::BTreeMap;

use reisko_cards::{Card, SuitPermutation};
use reisko_eval::{HandValue, WeightedHand, evaluate_unchecked};
use reisko_tree::Position;

use crate::PostflopError;

/// The hands of one player in a subgame, with everything the solver needs
/// per hand. All lists are parallel.
#[derive(Debug, Clone)]
pub(crate) struct Hands {
    /// The hands in canonical order, highest first. Each hand has its card
    /// with the higher identifier first.
    pub(crate) cards: Vec<[Card; 2]>,
    /// The weight of each hand in the range, above 0.
    pub(crate) weights: Vec<f64>,
    /// The identifiers of the two cards of each hand.
    pub(crate) ids: Vec<[usize; 2]>,
    /// The bits of the two cards of each hand.
    pub(crate) masks: Vec<u64>,
    /// For each hand, the index of the same hand in the other player's list.
    pub(crate) twin: Vec<Option<usize>>,
}

impl Hands {
    /// Validates a range and removes the hands blocked by the board.
    pub(crate) fn new(
        range: &[WeightedHand],
        board: &[Card],
        position: Position,
    ) -> Result<Hands, PostflopError> {
        let blocked = board.iter().fold(0u64, |mask, card| mask | card.mask());
        let mut by_hand: BTreeMap<[Card; 2], f64> = BTreeMap::new();
        for &([a, b], weight) in range {
            if a == b {
                return Err(PostflopError::InvalidHand(position));
            }
            if !weight.is_finite() || weight < 0.0 {
                return Err(PostflopError::InvalidWeight(position));
            }
            let hand = if a > b { [a, b] } else { [b, a] };
            if by_hand.insert(hand, weight).is_some() {
                return Err(PostflopError::DuplicateHand(position));
            }
        }
        let kept: Vec<([Card; 2], f64)> = by_hand
            .into_iter()
            .rev()
            .filter(|&(hand, weight)| {
                weight > 0.0 && blocked & (hand[0].mask() | hand[1].mask()) == 0
            })
            .collect();
        if kept.is_empty() {
            return Err(PostflopError::EmptyRange(position));
        }

        let cards: Vec<[Card; 2]> = kept.iter().map(|&(hand, _)| hand).collect();
        Ok(Hands {
            weights: kept.iter().map(|&(_, weight)| weight).collect(),
            ids: cards
                .iter()
                .map(|hand| [usize::from(hand[0].id()), usize::from(hand[1].id())])
                .collect(),
            masks: cards
                .iter()
                .map(|hand| hand[0].mask() | hand[1].mask())
                .collect(),
            twin: vec![None; cards.len()],
            cards,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.cards.len()
    }

    /// Returns, for each hand, the index of the hand after a renaming of
    /// suits. Returns `None` if the renaming changes the range: a renamed
    /// hand is missing or has a different weight.
    pub(crate) fn renamed(&self, permutation: SuitPermutation) -> Option<Vec<usize>> {
        let index: BTreeMap<[Card; 2], usize> = self
            .cards
            .iter()
            .enumerate()
            .map(|(index, &hand)| (hand, index))
            .collect();
        self.cards
            .iter()
            .zip(&self.weights)
            .map(|(hand, weight)| {
                let (a, b) = (permutation.apply(hand[0]), permutation.apply(hand[1]));
                let image = *index.get(&if a > b { [a, b] } else { [b, a] })?;
                // Weights are compared exactly: two hands are equivalent only
                // if the range treats them the same.
                (self.weights[image].to_bits() == weight.to_bits()).then_some(image)
            })
            .collect()
    }

    /// Records for each hand where the same hand is in the other player's
    /// list.
    pub(crate) fn link(&mut self, other: &Hands) {
        let index: BTreeMap<[Card; 2], usize> = other
            .cards
            .iter()
            .enumerate()
            .map(|(index, &hand)| (hand, index))
            .collect();
        self.twin = self
            .cards
            .iter()
            .map(|hand| index.get(hand).copied())
            .collect();
    }
}

/// The strength of the hands of one player on a board of five cards.
#[derive(Debug, Clone)]
pub(crate) struct Ranking {
    /// The strength of each hand. A hand that contains a board card has a
    /// meaningless strength and must have no reach.
    strength: Vec<HandValue>,
    /// The indices of the hands from the weakest to the strongest.
    by_strength: Vec<usize>,
}

impl Ranking {
    pub(crate) fn new(hands: &Hands, board: &[Card]) -> Ranking {
        let strength: Vec<HandValue> = hands
            .cards
            .iter()
            .map(|hand| {
                let mut seven = board.to_vec();
                seven.extend_from_slice(hand);
                evaluate_unchecked(&seven)
            })
            .collect();
        let mut by_strength: Vec<usize> = (0..strength.len()).collect();
        by_strength.sort_by_key(|&index| strength[index]);
        Ranking {
            strength,
            by_strength,
        }
    }
}

/// Sums of the other player's reach that account for card removal.
pub(crate) struct Removal {
    /// The sum over all hands.
    total: f64,
    /// The sum over the hands that contain each card.
    by_card: [f64; Card::COUNT],
}

impl Removal {
    pub(crate) fn new(other: &Hands, reach: &[f64]) -> Removal {
        let mut removal = Removal {
            total: 0.0,
            by_card: [0.0; Card::COUNT],
        };
        for (ids, &value) in other.ids.iter().zip(reach) {
            removal.total += value;
            removal.by_card[ids[0]] += value;
            removal.by_card[ids[1]] += value;
        }
        removal
    }

    /// Returns the reach of the other player's hands that share no card with
    /// the given hand of this player.
    ///
    /// A hand that shares both cards is the same hand. It is subtracted once
    /// for each card, so it is added back once.
    pub(crate) fn compatible(&self, own: &Hands, index: usize, reach: &[f64]) -> f64 {
        let [a, b] = own.ids[index];
        let twin = own.twin[index].map_or(0.0, |twin| reach[twin]);
        self.total - self.by_card[a] - self.by_card[b] + twin
    }
}

/// Writes the value of a fold for every hand of a player: the payoff times
/// the reach of the other player's hands that share no card.
pub(crate) fn fold_values(
    payoff: f64,
    own: &Hands,
    other: &Hands,
    reach: &[f64],
    values: &mut [f64],
) {
    let removal = Removal::new(other, reach);
    for (index, value) in values.iter_mut().enumerate() {
        *value = payoff * removal.compatible(own, index, reach);
    }
}

/// Writes the value of a showdown for every hand of a player.
///
/// `win`, `tie` and `lose` are the player's payoffs against a weaker, an
/// equal and a stronger hand. The hands of both players are walked in order
/// of strength, so the cost is linear in the number of hands.
pub(crate) fn showdown_values(
    payoffs: [f64; 3],
    own: (&Hands, &Ranking),
    other: (&Hands, &Ranking),
    reach: &[f64],
    values: &mut [f64],
) {
    let (own, own_ranking) = own;
    let (other, other_ranking) = other;
    let [win, tie, lose] = payoffs;
    let removal = Removal::new(other, reach);

    // The reach of the other player's weaker hands, from the weakest up.
    let mut weaker = vec![0.0; own.len()];
    let mut sum = 0.0;
    let mut by_card = [0.0; Card::COUNT];
    let mut next = 0;
    for &index in &own_ranking.by_strength {
        while let Some(&candidate) = other_ranking.by_strength.get(next) {
            if other_ranking.strength[candidate] >= own_ranking.strength[index] {
                break;
            }
            let [a, b] = other.ids[candidate];
            sum += reach[candidate];
            by_card[a] += reach[candidate];
            by_card[b] += reach[candidate];
            next += 1;
        }
        let [a, b] = own.ids[index];
        weaker[index] = sum - by_card[a] - by_card[b];
    }

    // The reach of the other player's stronger hands, from the strongest
    // down.
    let mut sum = 0.0;
    let mut by_card = [0.0; Card::COUNT];
    let mut remaining = other_ranking.by_strength.len();
    for &index in own_ranking.by_strength.iter().rev() {
        while remaining > 0 {
            let candidate = other_ranking.by_strength[remaining - 1];
            if other_ranking.strength[candidate] <= own_ranking.strength[index] {
                break;
            }
            let [a, b] = other.ids[candidate];
            sum += reach[candidate];
            by_card[a] += reach[candidate];
            by_card[b] += reach[candidate];
            remaining -= 1;
        }
        let [a, b] = own.ids[index];
        let stronger = sum - by_card[a] - by_card[b];
        let equal = removal.compatible(own, index, reach) - weaker[index] - stronger;
        values[index] = win * weaker[index] + tie * equal + lose * stronger;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OOP: Position = Position::OutOfPosition;
    const IP: Position = Position::InPosition;

    fn cards(codes: &str) -> Vec<Card> {
        Card::parse_list(codes).unwrap()
    }

    fn range(hands: &[(&str, f64)]) -> Vec<WeightedHand> {
        hands
            .iter()
            .map(|&(codes, weight)| {
                let cards = cards(codes);
                ([cards[0], cards[1]], weight)
            })
            .collect()
    }

    /// The hands of both players with their rankings on the board.
    struct Table {
        own: Hands,
        other: Hands,
        own_ranking: Ranking,
        other_ranking: Ranking,
    }

    impl Table {
        fn showdown(&self, payoffs: [f64; 3], reach: &[f64]) -> Vec<f64> {
            let mut values = vec![0.0; self.own.len()];
            showdown_values(
                payoffs,
                (&self.own, &self.own_ranking),
                (&self.other, &self.other_ranking),
                reach,
                &mut values,
            );
            values
        }
    }

    fn table(board: &str, first: &[WeightedHand], second: &[WeightedHand]) -> Table {
        let board = cards(board);
        let mut own = Hands::new(first, &board, OOP).unwrap();
        let mut other = Hands::new(second, &board, IP).unwrap();
        own.link(&other);
        other.link(&own);
        Table {
            own_ranking: Ranking::new(&own, &board),
            other_ranking: Ranking::new(&other, &board),
            own,
            other,
        }
    }

    fn linked(board: &str, first: &[(&str, f64)], second: &[(&str, f64)]) -> Table {
        table(board, &range(first), &range(second))
    }

    /// The value of every hand by comparing it with every hand of the other
    /// player.
    fn brute_force(payoffs: [f64; 3], table: &Table, reach: &[f64]) -> Vec<f64> {
        let (own, other) = (&table.own, &table.other);
        (0..own.len())
            .map(|i| {
                let mut value = 0.0;
                for j in 0..other.len() {
                    let shared = own.cards[i]
                        .iter()
                        .any(|card| other.cards[j].contains(card));
                    if shared {
                        continue;
                    }
                    let payoff =
                        match table.own_ranking.strength[i].cmp(&table.other_ranking.strength[j]) {
                            std::cmp::Ordering::Greater => payoffs[0],
                            std::cmp::Ordering::Equal => payoffs[1],
                            std::cmp::Ordering::Less => payoffs[2],
                        };
                    value += payoff * reach[j];
                }
                value
            })
            .collect()
    }

    fn assert_close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-9, "{actual:?} is not {expected:?}");
        }
    }

    #[test]
    fn hands_are_validated_and_sorted() {
        let board = cards("Ks 7d 4c 3h 2s");
        let hands = Hands::new(
            &range(&[
                ("7h 7c", 0.5),
                ("Ah Kh", 1.0),
                ("Kc Kd", 1.0),
                ("Ks Qs", 1.0),
                ("9h 8h", 0.0),
            ]),
            &board,
            OOP,
        )
        .unwrap();
        // The hand with the king of spades is blocked, and the hand with
        // weight 0 is dropped. The rest is sorted from high to low, each hand
        // with its higher card first.
        assert_eq!(
            hands.cards,
            [
                [cards("Ah")[0], cards("Kh")[0]],
                [cards("Kd")[0], cards("Kc")[0]],
                [cards("7h")[0], cards("7c")[0]]
            ]
        );
        assert_eq!(hands.weights, [1.0, 1.0, 0.5]);
        assert_eq!(
            hands.masks[0],
            cards("Ah")[0].mask() | cards("Kh")[0].mask()
        );
        // Weakest first: top pair, three sevens, three kings.
        assert_eq!(Ranking::new(&hands, &board).by_strength, [0, 2, 1]);

        let error = |hands: &[(&str, f64)]| Hands::new(&range(hands), &board, IP).unwrap_err();
        assert_eq!(error(&[("Ah Ah", 1.0)]), PostflopError::InvalidHand(IP));
        assert_eq!(error(&[("Ah Kh", -1.0)]), PostflopError::InvalidWeight(IP));
        assert_eq!(
            error(&[("Ah Kh", f64::NAN)]),
            PostflopError::InvalidWeight(IP)
        );
        assert_eq!(
            error(&[("Ah Kh", 1.0), ("Kh Ah", 0.5)]),
            PostflopError::DuplicateHand(IP)
        );
        assert_eq!(error(&[("Ks Qs", 1.0)]), PostflopError::EmptyRange(IP));
        assert_eq!(error(&[]), PostflopError::EmptyRange(IP));
    }

    #[test]
    fn fold_values_remove_shared_cards() {
        // The own hand Ah Kh shares a card with Ah Qh and is the same hand as
        // the third one, so only the first hand of the other player counts.
        let table = linked(
            "Ks 7d 4c 3h 2s",
            &[("Ah Kh", 1.0), ("9c 8c", 1.0)],
            &[("Qc Qd", 0.5), ("Ah Qh", 0.25), ("Ah Kh", 2.0)],
        );
        // The other player's hands in canonical order: Ah Kh, Ah Qh, Qd Qc.
        let reach = [2.0, 0.25, 0.5];
        let mut values = vec![0.0; table.own.len()];
        fold_values(10.0, &table.own, &table.other, &reach, &mut values);
        assert_close(&values, &[10.0 * 0.5, 10.0 * 2.75]);
    }

    #[test]
    fn showdown_values_by_hand() {
        // On Ks 7d 4c 3h 2s: three kings beat three sevens beat top pair beat
        // queen high.
        let table = linked(
            "Ks 7d 4c 3h 2s",
            &[("7h 7c", 1.0)],
            &[
                ("Kc Kd", 1.0),
                ("Ah Kh", 1.0),
                ("Qh Jh", 1.0),
                ("7s 7c", 1.0),
                ("7h 6h", 1.0),
            ],
        );
        // The other player's hands in canonical order: Ah Kh, Kd Kc, Qh Jh,
        // 7s 7c, 7h 6h. The last two share a card with the own hand.
        assert_eq!(table.other.cards[1], [cards("Kd")[0], cards("Kc")[0]]);
        let reach = [0.5, 0.25, 2.0, 4.0, 8.0];
        // Wins against Ah Kh (0.5) and Qh Jh (2.0), loses against Kd Kc
        // (0.25): 3 * 2.5 - 2 * 0.25 = 7.
        assert_close(&table.showdown([3.0, 1.0, -2.0], &reach), &[7.0]);
    }

    #[test]
    fn showdown_values_count_ties() {
        // The board is a straight, and no hand improves it except the ten.
        let table = linked(
            "9s 8d 7c 6h 5s",
            &[("Ah Ad", 1.0), ("Tc 2c", 1.0)],
            &[("Kh Kd", 1.0), ("Th 3d", 1.0), ("Ac Ks", 1.0)],
        );
        // The other player's hands in canonical order: Ac Ks, Kh Kd, Th 3d.
        let reach = [1.0, 2.0, 4.0];
        // Ah Ad ties with Ac Ks and Kh Kd and loses to the ten:
        // 1 * 3 - 2 * 4 = -5.
        // Tc 2c beats Ac Ks and Kh Kd and ties with the other ten:
        // 3 * 3 + 1 * 4 = 13.
        assert_close(&table.showdown([3.0, 1.0, -2.0], &reach), &[-5.0, 13.0]);
    }

    #[test]
    fn showdown_values_match_brute_force_on_full_ranges() {
        let all: Vec<WeightedHand> = {
            let deck: Vec<Card> = Card::all().collect();
            let mut hands = Vec::new();
            for (i, &a) in deck.iter().enumerate() {
                for &b in &deck[i + 1..] {
                    hands.push(([a, b], 1.0));
                }
            }
            hands
        };
        let table = table("Ks 7d 4c 3h 2s", &all, &all);
        assert_eq!(table.own.len(), 47 * 46 / 2);

        // Reaches that differ per hand, so that an error cannot cancel out.
        let reach: Vec<f64> = (0..table.other.len())
            .map(|index| 0.25 + f64::from(u16::try_from(index % 17).unwrap()))
            .collect();
        let payoffs = [3.0, 1.0, -2.0];
        assert_close(
            &table.showdown(payoffs, &reach),
            &brute_force(payoffs, &table, &reach),
        );

        // A fold is a showdown with the same payoff in every case.
        let mut folded = vec![0.0; table.own.len()];
        fold_values(5.0, &table.own, &table.other, &reach, &mut folded);
        assert_close(&folded, &brute_force([5.0; 3], &table, &reach));
    }
}
