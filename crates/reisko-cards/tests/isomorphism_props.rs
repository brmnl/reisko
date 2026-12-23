//! Property tests for suit isomorphism.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use proptest::prelude::*;
use reisko_cards::{
    CanonicalFlop, Card, SuitPermutation, canonical_flop, canonical_flops, canonicalize,
};

static FLOPS: LazyLock<Vec<CanonicalFlop>> = LazyLock::new(canonical_flops);

fn distinct_cards(
    count: impl Into<proptest::sample::SizeRange>,
) -> impl Strategy<Value = Vec<Card>> {
    proptest::sample::subsequence(Card::all().collect::<Vec<_>>(), count).prop_shuffle()
}

fn any_permutation() -> impl Strategy<Value = SuitPermutation> {
    proptest::sample::select(SuitPermutation::ALL.to_vec())
}

/// Splits cards into a hand of up to two cards and a board.
fn split(cards: &[Card]) -> (&[Card], &[Card]) {
    cards.split_at(cards.len().min(2))
}

proptest! {
    #[test]
    fn canonical_form_is_the_same_for_every_suit_permutation(
        cards in distinct_cards(0..=7),
        permutation in any_permutation(),
    ) {
        let (hand, board) = split(&cards);
        let mapped: Vec<Card> = cards.iter().map(|&card| permutation.apply(card)).collect();
        let (mapped_hand, mapped_board) = split(&mapped);
        let (expected, _) = canonicalize(&[hand, board]);
        let (actual, _) = canonicalize(&[mapped_hand, mapped_board]);
        prop_assert_eq!(actual, expected);
    }

    #[test]
    fn canonical_form_does_not_depend_on_the_order_inside_a_group(
        cards in distinct_cards(0..=7),
    ) {
        let (hand, board) = split(&cards);
        let mut sorted_hand = hand.to_vec();
        sorted_hand.sort();
        let mut sorted_board = board.to_vec();
        sorted_board.sort();
        prop_assert_eq!(
            canonicalize(&[hand, board]),
            canonicalize(&[&sorted_hand, &sorted_board])
        );
    }

    #[test]
    fn canonicalization_is_idempotent(cards in distinct_cards(0..=7)) {
        let (hand, board) = split(&cards);
        let (groups, _) = canonicalize(&[hand, board]);
        let (again, permutation) = canonicalize(&[&groups[0], &groups[1]]);
        prop_assert_eq!(again, groups);
        prop_assert_eq!(permutation, SuitPermutation::IDENTITY);
    }

    #[test]
    fn the_reported_permutation_maps_the_input_to_the_canonical_form(
        cards in distinct_cards(0..=7),
    ) {
        let (hand, board) = split(&cards);
        let (groups, permutation) = canonicalize(&[hand, board]);
        for (group, canonical) in [hand, board].into_iter().zip(&groups) {
            let mut mapped: Vec<Card> = group.iter().map(|&card| permutation.apply(card)).collect();
            mapped.sort();
            prop_assert_eq!(&mapped, canonical);
        }
    }

    #[test]
    fn the_canonical_form_is_the_smallest_image(cards in distinct_cards(0..=7)) {
        let (hand, board) = split(&cards);
        let (groups, _) = canonicalize(&[hand, board]);
        for permutation in SuitPermutation::ALL {
            let image: Vec<Vec<Card>> = [hand, board]
                .into_iter()
                .map(|group| {
                    let mut mapped: Vec<Card> =
                        group.iter().map(|&card| permutation.apply(card)).collect();
                    mapped.sort();
                    mapped
                })
                .collect();
            prop_assert!(groups <= image);
        }
    }

    #[test]
    fn multiplicity_is_the_number_of_distinct_suit_images(cards in distinct_cards(3)) {
        let flop = [cards[0], cards[1], cards[2]];
        let (canonical, _) = canonical_flop(flop);
        let images: BTreeSet<[Card; 3]> = SuitPermutation::ALL
            .into_iter()
            .map(|permutation| {
                let mut image = flop.map(|card| permutation.apply(card));
                image.sort();
                image
            })
            .collect();
        prop_assert!(images.contains(&canonical));
        prop_assert_eq!(images.first(), Some(&canonical));

        let listed = FLOPS.iter().find(|listed| listed.cards() == canonical);
        prop_assert_eq!(
            listed.map(|listed| usize::from(listed.multiplicity())),
            Some(images.len())
        );
    }

    #[test]
    fn permutations_compose_with_their_inverse(
        permutation in any_permutation(),
        card in proptest::sample::select(Card::all().collect::<Vec<_>>()),
    ) {
        prop_assert_eq!(permutation.inverse().apply(permutation.apply(card)), card);
        prop_assert_eq!(permutation.apply(permutation.inverse().apply(card)), card);
        prop_assert_eq!(SuitPermutation::new(permutation.images()), Some(permutation));
    }
}
