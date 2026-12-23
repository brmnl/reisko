//! Property tests for card parsing and display.

use proptest::prelude::*;
use reisko_cards::{Card, Rank, Suit};

fn any_card() -> impl Strategy<Value = Card> {
    proptest::sample::select(Card::all().collect::<Vec<_>>())
}

proptest! {
    #[test]
    fn display_and_parse_round_trip(card in any_card()) {
        let code = card.to_string();
        prop_assert_eq!(code.parse::<Card>(), Ok(card));
        prop_assert_eq!(code.to_ascii_uppercase().parse::<Card>(), Ok(card));
        prop_assert_eq!(code.to_ascii_lowercase().parse::<Card>(), Ok(card));
    }

    #[test]
    fn rank_and_suit_rebuild_the_card(card in any_card()) {
        prop_assert_eq!(Card::new(card.rank(), card.suit()), card);
        prop_assert_eq!(card.id(), card.rank().index() * 4 + card.suit().index());
    }

    #[test]
    fn order_follows_rank_then_suit(a in any_card(), b in any_card()) {
        prop_assert_eq!(a.cmp(&b), (a.rank(), a.suit()).cmp(&(b.rank(), b.suit())));
    }

    #[test]
    fn lists_round_trip(cards in proptest::collection::vec(any_card(), 0..60), separator in "[ ,]{0,3}") {
        let text = cards
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(&separator);
        prop_assert_eq!(Card::parse_list(&text), Ok(cards));
    }

    #[test]
    fn parsing_arbitrary_text_never_panics(text in "\\PC{0,40}") {
        let _ = text.parse::<Card>();
        let _ = Card::parse_list(&text);
        for c in text.chars() {
            let _ = Rank::from_char(c);
            let _ = Suit::from_char(c);
        }
    }

    #[test]
    fn a_parsed_code_has_two_characters(text in "\\PC{0,6}") {
        if let Ok(card) = text.parse::<Card>() {
            prop_assert_eq!(text.chars().count(), 2);
            prop_assert_eq!(card.to_string().to_ascii_lowercase(), text.to_ascii_lowercase());
        }
    }
}
