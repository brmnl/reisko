//! Property tests that compare the evaluator with a brute-force oracle.

mod common;

use common::naive;
use proptest::prelude::*;
use proptest::sample::subsequence;
use reisko_cards::{Card, Rank, SuitPermutation};
use reisko_eval::{HandValue, evaluate, evaluate_unchecked};

fn deck() -> Vec<Card> {
    Card::all().collect()
}

fn hand(sizes: impl Strategy<Value = usize>) -> impl Strategy<Value = Vec<Card>> {
    sizes
        .prop_flat_map(|size| subsequence(deck(), size))
        .prop_shuffle()
}

/// The oracle key of an evaluated hand: category index, then rank indices.
fn key(value: HandValue) -> Vec<u8> {
    let mut key = vec![value.category().index()];
    key.extend(value.ranks().into_iter().map(Rank::index));
    key
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn matches_the_naive_oracle(cards in hand(5usize..=7)) {
        let value = evaluate(&cards).unwrap();
        prop_assert_eq!(key(value), naive::best_key(&cards));
        prop_assert_eq!(evaluate_unchecked(&cards), value);
    }

    #[test]
    fn ordering_matches_the_oracle(a in hand(Just(7)), b in hand(Just(7))) {
        prop_assert_eq!(
            evaluate(&a).unwrap().cmp(&evaluate(&b).unwrap()),
            naive::best_key(&a).cmp(&naive::best_key(&b))
        );
    }

    #[test]
    fn the_value_does_not_depend_on_suit_names(
        cards in hand(5usize..=7),
        permutation in proptest::sample::select(SuitPermutation::ALL.to_vec()),
    ) {
        let renamed: Vec<Card> = cards.iter().map(|&card| permutation.apply(card)).collect();
        prop_assert_eq!(evaluate(&renamed), evaluate(&cards));
    }

    #[test]
    fn more_cards_never_make_a_hand_weaker(cards in hand(Just(7))) {
        let five = evaluate(&cards[..5]).unwrap();
        let six = evaluate(&cards[..6]).unwrap();
        let seven = evaluate(&cards).unwrap();
        prop_assert!(five <= six);
        prop_assert!(six <= seven);
    }

    #[test]
    fn the_number_of_ranks_matches_the_category(cards in hand(5usize..=7)) {
        let value = evaluate(&cards).unwrap();
        prop_assert_eq!(value.ranks().len(), value.category().rank_count());
    }

    #[test]
    fn unchecked_evaluation_never_panics(
        cards in proptest::collection::vec(proptest::sample::select(deck()), 0..20),
    ) {
        let _ = evaluate_unchecked(&cards);
        let _ = evaluate(&cards);
    }
}
