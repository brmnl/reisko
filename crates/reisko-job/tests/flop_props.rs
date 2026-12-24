//! Property tests of the solve of a flop of a job.

use proptest::prelude::*;
use reisko_cards::{Card, SuitPermutation, canonical_flop};
use reisko_job::Job;
use reisko_store::{FrequencyBlock, HANDS_PER_FLOP, ValueBlock};
use serde_json::json;

/// A job with two pairs for each player and a small tree. Every flop leaves
/// hands of both ranges. The solve of a flop runs the given number of
/// iterations.
fn job(iterations: u64, frequency_bits: u8, value_bits: u8) -> Result<Job, TestCaseError> {
    let none = json!({ "bets": [], "raises": [] });
    let flop = json!({ "bets": [0.5], "raises": [] });
    let job = json!({
        "schema": 1,
        "name": "flop",
        "ranges": { "out_of_position": "AA, KK", "in_position": "QQ, JJ" },
        "pot": 100,
        "stack": 150,
        "tree": {
            "max_raises": 0,
            "all_in": false,
            "sizes": {
                "flop": { "out_of_position": flop, "in_position": flop },
                "turn": { "out_of_position": none, "in_position": none },
                "river": { "out_of_position": none, "in_position": none }
            }
        },
        "flops": ["Ks 7d 4c"],
        "solve": { "target": 0.0, "max_iterations": iterations },
        "pack": { "frequency_bits": frequency_bits, "value_bits": value_bits },
        "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
    });
    Job::parse(&job.to_string()).map_err(|error| TestCaseError::fail(error.to_string()))
}

/// Three different cards.
fn flop() -> impl Strategy<Value = [Card; 3]> {
    prop::sample::subsequence((0_u8..52).collect::<Vec<_>>(), 3).prop_filter_map(
        "three cards",
        |ids| {
            let cards: Vec<Card> = ids.iter().filter_map(|id| Card::from_id(*id)).collect();
            <[Card; 3]>::try_from(cards).ok()
        },
    )
}

/// 8 or 16 bits.
fn bits() -> impl Strategy<Value = u8> {
    prop::sample::select(vec![8_u8, 16])
}

proptest! {
    // Every case solves a flop twice, so the cases are few.
    #![proptest_config(ProptestConfig::with_cases(8))]

    #[test]
    fn a_solved_flop_is_valid_symmetric_and_reproducible(
        flop in flop(),
        renaming in prop::sample::select(SuitPermutation::ALL.to_vec()),
        iterations in 1_u64..=3,
        threads in 1_usize..=3,
        frequency_bits in bits(),
        value_bits in bits(),
    ) {
        let job = job(iterations, frequency_bits, value_bits)?;
        let solved = job.solve_flop(flop, threads);
        prop_assert!(solved.is_ok(), "{:?}", solved);
        let solved = solved.unwrap();
        prop_assert_eq!(solved.flop(), canonical_flop(flop).0);
        prop_assert!(solved.iterations() == iterations || solved.converged());
        prop_assert!(solved.exploitability_share() >= 0.0);

        // Strategies sum to one, and values are finite.
        prop_assert!(!solved.tables().is_empty());
        prop_assert!(solved.tables().windows(2).all(|pair| pair[0].node() < pair[1].node()));
        for table in solved.tables() {
            let actions = table.actions().len();
            prop_assert_eq!(table.frequencies().len(), HANDS_PER_FLOP * actions);
            for hand in table.frequencies().chunks(actions) {
                prop_assert!(hand.iter().all(|frequency| (0.0..=1.0).contains(frequency)));
                prop_assert!((hand.iter().sum::<f64>() - 1.0).abs() <= 1e-6);
            }
            prop_assert_eq!(table.values().len(), HANDS_PER_FLOP * actions);
            prop_assert!(table.values().iter().all(|value| value.is_finite()));
        }

        // The blocks hold the tables within the error of the quantization.
        let blocks = solved.blocks();
        prop_assert!(blocks.is_ok(), "{:?}", blocks);
        let blocks = blocks.unwrap();
        prop_assert_eq!(blocks.len(), 2 * solved.tables().len());
        prop_assert!(blocks.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (table, pair) in solved.tables().iter().zip(blocks.chunks(2)) {
            let actions = table.actions().len();
            let stored = FrequencyBlock::parse(&pair[0].1).unwrap().decode().unwrap();
            let bound = job.frequency_precision().frequency_error(actions) + 1e-12;
            for (stored, exact) in stored.iter().zip(table.frequencies()) {
                prop_assert!((stored - exact).abs() <= bound);
            }
            let stored = ValueBlock::parse(&pair[1].1).unwrap().decode().unwrap();
            let low = table.values().iter().copied().fold(f64::INFINITY, f64::min);
            let high = table.values().iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let bound = job.value_precision().value_error() * (high - low) + 1e-9;
            for (stored, exact) in stored.iter().zip(table.values()) {
                prop_assert!((stored - exact).abs() <= bound);
            }
        }

        // The same flop with its suits renamed gives the same result, on any
        // number of threads.
        let renamed = flop.map(|card| renaming.apply(card));
        let again = job.solve_flop(renamed, 1);
        prop_assert_eq!(again.as_ref(), Ok(&solved));
        prop_assert_eq!(again.unwrap().blocks(), Ok(blocks));
    }
}
