//! Validates the evaluator against every one of the 2,598,960 five-card
//! hands.

mod common;

use std::collections::HashSet;

use common::naive;
use reisko_cards::{Card, Rank};
use reisko_eval::{Category, HandValue, evaluate_unchecked};

/// Calls `visit` for every five-card combination of the deck.
fn for_each_five_card_hand(mut visit: impl FnMut(&[Card; 5])) {
    let all: Vec<Card> = Card::all().collect();
    for a in 0..52 {
        for b in a + 1..52 {
            for c in b + 1..52 {
                for d in c + 1..52 {
                    for e in d + 1..52 {
                        visit(&[all[a], all[b], all[c], all[d], all[e]]);
                    }
                }
            }
        }
    }
}

#[test]
fn category_frequencies_and_distinct_values_over_all_five_card_hands() {
    let mut counts = [0u64; Category::COUNT];
    let mut distinct: HashSet<HandValue> = HashSet::new();
    for_each_five_card_hand(|hand| {
        let value = evaluate_unchecked(hand);
        counts[usize::from(value.category().index())] += 1;
        distinct.insert(value);
    });

    // Standard combinatorial frequencies of five-card poker hands.
    let expected = [
        (Category::HighCard, 1_302_540),
        (Category::Pair, 1_098_240),
        (Category::TwoPair, 123_552),
        (Category::ThreeOfAKind, 54_912),
        (Category::Straight, 10_200),
        (Category::Flush, 5_108),
        (Category::FullHouse, 3_744),
        (Category::FourOfAKind, 624),
        (Category::StraightFlush, 40),
    ];
    for (category, count) in expected {
        assert_eq!(counts[usize::from(category.index())], count, "{category}");
    }
    assert_eq!(counts.iter().sum::<u64>(), 2_598_960);
    // The number of distinct five-card hand strengths.
    assert_eq!(distinct.len(), 7_462);
}

#[test]
fn every_five_card_hand_matches_the_naive_oracle() {
    let mut checked = 0u64;
    for_each_five_card_hand(|hand| {
        let value = evaluate_unchecked(hand);
        let mut key = vec![value.category().index()];
        key.extend(value.ranks().into_iter().map(Rank::index));
        assert_eq!(key, naive::key(*hand), "{hand:?}");
        checked += 1;
    });
    assert_eq!(checked, 2_598_960);
}
