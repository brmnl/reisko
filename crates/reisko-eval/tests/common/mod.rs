//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

/// A deliberately simple reference evaluator used as a test oracle.
///
/// It is slow, because it tries every five-card subset, and it shares no code
/// with the evaluator under test.
pub(crate) mod naive {
    use reisko_cards::Card;

    /// Returns the key of the best five-card hand among the given cards: the
    /// category index followed by the tie-breaking rank indices. Keys compare
    /// like hand strength.
    pub(crate) fn best_key(cards: &[Card]) -> Vec<u8> {
        let n = cards.len();
        let mut best = Vec::new();
        for a in 0..n {
            for b in a + 1..n {
                for c in b + 1..n {
                    for d in c + 1..n {
                        for e in d + 1..n {
                            let candidate = key([cards[a], cards[b], cards[c], cards[d], cards[e]]);
                            if candidate > best {
                                best = candidate;
                            }
                        }
                    }
                }
            }
        }
        best
    }

    /// Returns the key of one five-card hand.
    pub(crate) fn key(five: [Card; 5]) -> Vec<u8> {
        let mut counts = [0u8; 13];
        for card in five {
            counts[usize::from(card.rank().index())] += 1;
        }
        // Groups of equal rank, largest group first, then highest rank first.
        let mut groups: Vec<(u8, u8)> = (0..13u8)
            .filter(|&rank| counts[usize::from(rank)] > 0)
            .map(|rank| (counts[usize::from(rank)], rank))
            .collect();
        groups.sort_by(|a, b| b.cmp(a));
        let ranks: Vec<u8> = groups.iter().map(|group| group.1).collect();
        let shape: Vec<u8> = groups.iter().map(|group| group.0).collect();

        let flush = five.iter().all(|card| card.suit() == five[0].suit());
        let mut straight_high = None;
        if ranks.len() == 5 {
            if ranks[0] - ranks[4] == 4 {
                straight_high = Some(ranks[0]);
            }
            if ranks == [12, 3, 2, 1, 0] {
                straight_high = Some(3);
            }
        }

        let category = match (straight_high, flush, shape.as_slice()) {
            (Some(_), true, _) => 8,
            (_, _, [4, 1]) => 7,
            (_, _, [3, 2]) => 6,
            (_, true, _) => 5,
            (Some(_), _, _) => 4,
            (_, _, [3, 1, 1]) => 3,
            (_, _, [2, 2, 1]) => 2,
            (_, _, [2, 1, 1, 1]) => 1,
            _ => 0,
        };
        let mut key = vec![category];
        match straight_high {
            Some(high) => key.push(high),
            None => key.extend(ranks),
        }
        key
    }
}
