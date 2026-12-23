//! Property tests for decks and shuffles.

#![cfg(feature = "shuffle")]

use proptest::prelude::*;
use reisko_cards::{Card, Deck};

proptest! {
    #[test]
    fn seeded_shuffle_is_a_reproducible_permutation(seed: u64) {
        let deck = Deck::shuffled_seeded(seed);
        let mut sorted = deck.cards().to_vec();
        sorted.sort();
        prop_assert_eq!(sorted, Card::all().collect::<Vec<_>>());
        prop_assert_eq!(deck, Deck::shuffled_seeded(seed));
    }

    #[test]
    fn drawing_preserves_every_card_once(seed: u64, count in 0usize..=52) {
        let deck = Deck::shuffled_seeded(seed);
        let mut rest = deck.clone();
        let mut drawn = rest.draw(count).unwrap();
        prop_assert_eq!(drawn.len(), count);
        prop_assert_eq!(rest.len(), 52 - count);
        drawn.extend_from_slice(rest.cards());
        prop_assert_eq!(drawn, deck.cards().to_vec());
    }

    #[test]
    fn drawing_more_than_the_deck_holds_fails(seed: u64, held in 0usize..=52, extra in 1usize..100) {
        let mut deck = Deck::shuffled_seeded(seed);
        deck.draw(52 - held).unwrap();
        let before = deck.clone();
        let error = deck.draw(held + extra).unwrap_err();
        prop_assert_eq!(error.requested(), held + extra);
        prop_assert_eq!(error.available(), held);
        prop_assert_eq!(deck, before);
    }

    #[test]
    fn codes_round_trip(seed: u64, count in 0usize..=52) {
        let mut deck = Deck::shuffled_seeded(seed);
        deck.draw(count).unwrap();
        prop_assert_eq!(Deck::from_codes(&deck.codes()), Ok(deck));
    }

    #[test]
    fn without_removes_exactly_the_given_cards(
        seed: u64,
        removed in proptest::sample::subsequence(Card::all().collect::<Vec<_>>(), 0..=52),
    ) {
        let deck = Deck::shuffled_seeded(seed);
        let rest = deck.without(&removed);
        prop_assert_eq!(rest.len(), 52 - removed.len());
        let expected: Vec<Card> = deck
            .cards()
            .iter()
            .copied()
            .filter(|card| !removed.contains(card))
            .collect();
        prop_assert_eq!(rest.cards(), expected.as_slice());
    }

    #[test]
    fn from_cards_accepts_exactly_the_duplicate_free_lists(
        cards in proptest::collection::vec(proptest::sample::select(Card::all().collect::<Vec<_>>()), 0..20),
    ) {
        let mut distinct = cards.clone();
        distinct.sort();
        distinct.dedup();
        let result = Deck::from_cards(cards.clone());
        prop_assert_eq!(result.is_ok(), distinct.len() == cards.len());
    }
}
