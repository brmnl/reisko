//! Property tests for lookups in a pack file.

mod common;

use common::{
    ACTIONS, FLOPS, NODES, TempFile, TestResult, flop, ids, pack_bytes, value_bound,
    written_frequencies, written_values,
};
use proptest::prelude::*;
use proptest::sample::subsequence;
use proptest::test_runner::{Config, TestRunner};
use reisko_cards::Card;
use reisko_reader::{HandPlace, Lookup, PackReader};
use reisko_store::Precision;

/// Five different cards in any order: a flop and a hand.
fn five_cards() -> impl Strategy<Value = Vec<Card>> {
    subsequence(Card::all().collect::<Vec<Card>>(), 5).prop_shuffle()
}

/// Runs a property on five different cards with the test pack open.
fn check(
    name: &str,
    property: impl Fn(&PackReader, &[[u8; 3]], [Card; 3], [Card; 2]) -> Result<(), TestCaseError>,
) -> TestResult {
    let file = TempFile::new(name, &pack_bytes()?)?;
    let reader = PackReader::open(file.path())?;
    let mut covered = Vec::new();
    for codes in FLOPS {
        covered.push(ids(flop(codes)?));
    }
    let mut runner = TestRunner::new(Config::with_cases(2_000));
    runner.run(&five_cards(), |cards| {
        property(
            &reader,
            &covered,
            [cards[0], cards[1], cards[2]],
            [cards[3], cards[4]],
        )
    })?;
    Ok(())
}

/// Turns an error into a failed test case.
fn fail(error: impl std::fmt::Display) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

#[test]
fn a_lookup_is_found_exactly_when_the_pack_holds_the_flop() -> TestResult {
    check("props-covered", |reader, covered, flop, hand| {
        let place = HandPlace::locate(flop, hand).map_err(fail)?;
        let holds = covered.contains(&place.flop());
        for node in 0..7 {
            let frequencies = reader.frequencies(flop, node, hand).map_err(fail)?;
            let values = reader.values(flop, node, hand).map_err(fail)?;
            prop_assert_eq!(frequencies.is_found(), holds && NODES.contains(&node));
            prop_assert_eq!(values.is_found(), holds && node == NODES[0]);
            if !frequencies.is_found() {
                prop_assert_eq!(frequencies, Lookup::NotCovered);
            }
            if !values.is_found() {
                prop_assert_eq!(values, Lookup::NotCovered);
            }
        }
        Ok(())
    })
}

#[test]
fn a_hand_on_a_flop_of_the_pack_reads_back_what_was_written() -> TestResult {
    // Random cards rarely hit one of the five flops of the pack, so the
    // flop is taken from the pack: the three cards choose the flop and the
    // way its suits are renamed.
    check("props-values", |reader, covered, chooser, hand| {
        let seed = chooser.map(|card| usize::from(card.id()));
        let canonical = covered[seed[0] % covered.len()];
        let permutation = reisko_cards::SuitPermutation::ALL[seed[1] % 24];
        let mut flop = [chooser[0]; 3];
        for (card, id) in flop.iter_mut().zip(canonical) {
            *card = permutation.apply(Card::from_id(id).ok_or_else(|| fail("card"))?);
        }
        // The hand must not use a card of the flop.
        let Ok(place) = HandPlace::locate(flop, hand) else {
            return Ok(());
        };
        prop_assert_eq!(place.flop(), canonical);

        for (node, precision) in NODES.into_iter().zip([Precision::Bits8, Precision::Bits16]) {
            let found = reader.frequencies(flop, node, hand).map_err(fail)?.found();
            let found = found.ok_or_else(|| fail("not found"))?;
            let written = written_frequencies(canonical, node, place.position());
            let bound = precision.frequency_error(ACTIONS) + 1e-12;
            for (found, written) in found.iter().zip(&written) {
                prop_assert!((found - written).abs() <= bound);
            }
            prop_assert_eq!(found.iter().sum::<f64>().to_bits(), 1.0_f64.to_bits());
        }
        let found = reader.values(flop, NODES[0], hand).map_err(fail)?.found();
        let found = found.ok_or_else(|| fail("not found"))?;
        let written = written_values(canonical, NODES[0], place.position());
        for (found, written) in found.iter().zip(&written) {
            prop_assert!((found - written).abs() <= value_bound());
        }
        Ok(())
    })
}
