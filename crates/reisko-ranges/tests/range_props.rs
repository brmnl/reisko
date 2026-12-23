//! Property tests for range notation.

use proptest::prelude::*;
use reisko_cards::Card;
use reisko_ranges::{HandClass, HandRange};

/// Weights a chart can produce, plus odd ones.
const WEIGHTS: [f64; 7] = [0.0, 0.0, 0.0, 1.0, 0.5, 0.25, 0.1234];

/// A range built from a weight per class and a few single-hand overrides,
/// which make some classes mixed.
fn any_range() -> impl Strategy<Value = HandRange> {
    (
        prop::collection::vec(0..WEIGHTS.len(), 169),
        prop::collection::vec((0usize..169, 0usize..12, 0..WEIGHTS.len()), 0..8),
    )
        .prop_filter_map("the entries are valid", |(class_weights, single_combos)| {
            let classes = HandClass::all();
            let mut entries = Vec::new();
            for (class, &weight) in classes.iter().zip(&class_weights) {
                entries.extend(
                    class
                        .combos()
                        .into_iter()
                        .map(|combo| (combo, WEIGHTS[weight])),
                );
            }
            for (class, combo, weight) in single_combos {
                let combos = classes[class].combos();
                entries.push((combos[combo % combos.len()], WEIGHTS[weight]));
            }
            HandRange::from_weights(entries).ok()
        })
}

/// Text made of the characters that occur in range notation.
fn notation_like() -> impl Strategy<Value = String> {
    "[2-9TJQKAtjqkaSOCDHsocdh+:., -]{0,24}|(random|any|[2-9TJQKA]{2}[so]?[+]?(:0\\.[0-9]{1,4})?|, ){0,6}"
}

/// Checks that the notation of whatever a text parses to reads back as the
/// same range, as far as the notation promises.
fn round_trip(text: &str) -> Result<(), TestCaseError> {
    if let Ok(range) = text.parse::<HandRange>() {
        prop_assert!(range.len() <= 1326);
        // The notation writes weights with four decimals and leaves out
        // hands whose weight rounds to 0. A parsed weight can be finer.
        let expected: Vec<_> = range
            .iter()
            .map(|(combo, weight)| (combo, (weight * 10_000.0).round() / 10_000.0))
            .filter(|&(_, weight)| weight > 0.0)
            .collect();
        let notation = range.to_string();
        if expected.is_empty() {
            prop_assert_eq!(notation, "", "{}", text);
        } else {
            let parsed: HandRange = notation
                .parse()
                .map_err(|_| TestCaseError::fail(format!("{text} -> {notation} does not parse")))?;
            prop_assert_eq!(parsed.len(), expected.len(), "{} -> {}", text, notation);
            for ((combo, weight), (expected_combo, expected_weight)) in parsed.iter().zip(expected)
            {
                prop_assert_eq!(combo, expected_combo, "{} -> {}", text, notation);
                prop_assert!(
                    (weight - expected_weight).abs() < 1e-9,
                    "{} -> {}",
                    text,
                    notation
                );
            }
            // Writing the range again gives the same text.
            prop_assert_eq!(parsed.to_string(), notation);
        }
    }
    Ok(())
}

#[test]
fn weights_finer_than_the_notation_are_rounded() {
    // Four decimals are written. The fifth is rounded away.
    let range: HandRange = "2A:0.00022".parse().unwrap();
    assert!(!range.is_empty());
    assert!(range.to_string().ends_with(":0.0002"), "{range}");
    round_trip("2A:0.00022").unwrap();
    round_trip("AKs:0.12345, 77:0.99999").unwrap();
    // A weight that rounds to 0 is left out.
    let tiny: HandRange = "2A:0.00004".parse().unwrap();
    assert!(!tiny.is_empty());
    assert_eq!(tiny.to_string(), "");
    round_trip("2A:0.00004").unwrap();
    round_trip("2A:0.00004, KK").unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn canonical_notation_round_trips(range in any_range()) {
        let notation = range.to_string();
        if range.is_empty() {
            prop_assert_eq!(notation, "");
        } else {
            let parsed: HandRange = notation.parse().unwrap();
            prop_assert_eq!(parsed.combos(), range.combos(), "{}", notation);
            for (a, b) in parsed.weights().iter().zip(range.weights()) {
                prop_assert!((a - b).abs() < 1e-9, "{}", notation);
            }
            prop_assert_eq!(parsed.to_string(), notation);
        }
    }

    #[test]
    fn combos_are_canonical_sorted_and_weighted(range in any_range()) {
        prop_assert_eq!(range.combos().len(), range.weights().len());
        prop_assert_eq!(range.len(), range.combos().len());
        prop_assert!(range.combos().iter().all(|combo| combo[0] > combo[1]));
        prop_assert!(range.combos().windows(2).all(|pair| pair[0] > pair[1]));
        prop_assert!(range.weights().iter().all(|&weight| weight > 0.0 && weight <= 1.0));
        for (combo, weight) in range.iter() {
            prop_assert!((range.weight(combo) - weight).abs() < 1e-12);
            prop_assert!((range.weight([combo[1], combo[0]]) - weight).abs() < 1e-12);
            prop_assert!(range.contains(combo));
        }
        let total: f64 = range.weights().iter().sum();
        prop_assert!((range.total_weight() - total).abs() < 1e-9);
    }

    #[test]
    fn without_removes_exactly_the_blocked_hands(
        range in any_range(),
        blocked in proptest::sample::subsequence(Card::all().collect::<Vec<_>>(), 0..=7),
    ) {
        let rest = range.without(&blocked);
        let expected: Vec<_> = range
            .iter()
            .filter(|(combo, _)| !blocked.contains(&combo[0]) && !blocked.contains(&combo[1]))
            .collect();
        prop_assert_eq!(rest.iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn class_weights_sum_to_the_total_weight(range in any_range()) {
        let total: f64 = HandClass::all()
            .into_iter()
            .map(|class| range.class_weight(class) * f64::from(u8::try_from(class.combo_count()).unwrap()))
            .sum();
        prop_assert!((total - range.total_weight()).abs() < 1e-9);
    }

    #[test]
    fn parsing_arbitrary_text_never_panics(text in "\\PC{0,60}") {
        let _ = text.parse::<HandRange>();
        let _ = text.parse::<HandClass>();
    }

    #[test]
    fn whatever_parses_round_trips_through_the_canonical_notation(text in notation_like()) {
        round_trip(&text)?;
    }
}
