//! Property tests of job files.

use proptest::prelude::*;
use reisko_cards::{Card, canonical_flop};
use reisko_job::{Job, JobError};
use serde_json::{Value, json};

/// Ranges that treat all suits alike and have hands on every flop.
const RANGES: [&str; 6] = [
    "22+, AKs",
    "TT+, AQs+, AKo",
    "random",
    "99-66, A5s-A2s, KQo:0.5",
    "QQ+:0.25, JJ-22, AJs+, KQs:0.3333",
    "A2s+, K2s+, Q2s+, 22+",
];

/// A list of zero to two bet or raise sizes.
fn sizes() -> impl Strategy<Value = Vec<f64>> {
    prop::collection::vec(0.05_f64..=5.0, 0..=2)
}

/// The sizes of both players on one street.
fn street() -> impl Strategy<Value = Value> {
    (sizes(), sizes(), sizes(), sizes()).prop_map(|(first, second, third, fourth)| {
        json!({
            "out_of_position": { "bets": first, "raises": second },
            "in_position": { "bets": third, "raises": fourth }
        })
    })
}

/// A betting tree with every field.
fn tree() -> impl Strategy<Value = Value> {
    (
        0_u8..=1,
        any::<bool>(),
        0.1_f64..=1.0,
        1_u32..=5,
        any::<bool>(),
        prop::sample::select(vec![
            json!(null),
            json!("out_of_position"),
            json!("in_position"),
        ]),
        (street(), street(), street()),
    )
        .prop_map(
            |(max_raises, all_in, threshold, min_bet, donk_bets, aggressor, streets)| {
                json!({
                    "max_raises": max_raises,
                    "all_in": all_in,
                    "all_in_threshold": threshold,
                    "min_bet": min_bet,
                    "donk_bets": donk_bets,
                    "previous_aggressor": aggressor,
                    "sizes": { "flop": streets.0, "turn": streets.1, "river": streets.2 }
                })
            },
        )
}

/// One to four flops as three card identifiers each. Flops that are the
/// same after a renaming of suits are left out.
fn flops() -> impl Strategy<Value = Vec<[Card; 3]>> {
    prop::collection::vec(
        prop::sample::subsequence((0_u8..52).collect::<Vec<_>>(), 3),
        1..=4,
    )
    .prop_map(|lists| {
        let mut flops: Vec<[Card; 3]> = Vec::new();
        for ids in lists {
            let cards: Vec<Card> = ids.iter().filter_map(|id| Card::from_id(*id)).collect();
            if let [first, second, third] = cards[..] {
                let flop = [first, second, third];
                let canonical = canonical_flop(flop).0;
                if flops
                    .iter()
                    .all(|other| canonical_flop(*other).0 != canonical)
                {
                    flops.push(flop);
                }
            }
        }
        flops
    })
}

/// Writes a flop as a job file does.
fn text([first, second, third]: [Card; 3]) -> String {
    format!("{first}{second}{third}")
}

/// A valid job file with every field. The flops are as they were drawn,
/// not in canonical form.
fn job() -> impl Strategy<Value = (Value, Vec<[Card; 3]>)> {
    let texts = (
        "[a-z][a-z0-9_.-]{0,20}",
        "([a-zA-Z][ -~]{0,39})?",
        "[A-Z][ -~]{0,19}",
        "[A-Z][ -~]{0,19}",
    );
    let numbers = (
        1_u32..=1_000,
        1_u32..=5_000,
        prop::option::of((0.001_f64..=0.2, prop::option::of(0_u32..=50))),
        0.0_f64..=0.1,
        1_u64..=5_000,
        (1_u64 << 30)..=(1_u64 << 40),
        any::<bool>(),
        prop::option::of(prop_oneof![
            1_u64..=100,
            any::<u64>().prop_map(|n| n.max(1))
        ]),
    );
    let choices = (
        prop::sample::select(RANGES.to_vec()),
        prop::sample::select(RANGES.to_vec()),
        prop::sample::select(vec![8_u8, 16]),
        prop::sample::select(vec![8_u8, 16]),
        prop::sample::select(vec!["full", "compact"]),
    );
    (texts, numbers, choices, tree(), flops()).prop_map(|(texts, numbers, choices, tree, flops)| {
        let (name, description, license, generated_by) = texts;
        let (pot, stack, rake, target, max_iterations, memory_limit, turn_values, interval) =
            numbers;
        let (first, second, frequency_bits, value_bits, storage) = choices;
        let rake = match rake {
            Some((share, cap)) => json!({ "rate": share, "cap": cap }),
            None => json!({ "rate": 0.0, "cap": null }),
        };
        let mut job = json!({
            "schema": 1,
            "name": name,
            "description": description,
            "ranges": { "out_of_position": first, "in_position": second },
            "pot": pot,
            "stack": stack,
            "rake": rake,
            "tree": tree,
            "flops": flops.iter().map(|flop| text(*flop)).collect::<Vec<_>>(),
            "solve": {
                "target": target,
                "max_iterations": max_iterations,
                "storage": storage,
                "memory_limit": memory_limit
            },
            "pack": {
                "frequency_bits": frequency_bits,
                "value_bits": value_bits,
                "turn_values": turn_values
            },
            "data": { "license": license, "generated_by": generated_by }
        });
        // A job with predicted checks does not have the field of the
        // interval, and its full form does not either.
        if let Some(interval) = interval {
            job["solve"]["check_interval"] = json!(interval);
        }
        (job, flops)
    })
}

/// A text of up to 24 characters of which about half are control
/// characters, among them the escape character and the characters of the
/// second control block.
fn steering() -> impl Strategy<Value = String> {
    let control = prop_oneof![
        (0_u32..0x20).prop_filter_map("a character", char::from_u32),
        (0x7f_u32..0xa0).prop_filter_map("a character", char::from_u32),
        Just('\u{1b}'),
    ];
    prop::collection::vec(prop_oneof![control, any::<char>()], 0..24)
        .prop_map(|letters| letters.into_iter().collect())
}

/// The places of a job file that a text is put into: the pointer of a
/// value that is replaced, or of an object that gets the text as the name
/// of a field.
const PLACES: [(&str, bool); 20] = [
    ("", true),
    ("/ranges", true),
    ("/rake", true),
    ("/tree", true),
    ("/tree/sizes", true),
    ("/tree/sizes/turn", true),
    ("/tree/sizes/river/out_of_position", true),
    ("/solve", true),
    ("/pack", true),
    ("/data", true),
    ("/name", false),
    ("/description", false),
    ("/ranges/in_position", false),
    ("/flops", false),
    ("/flops/0", false),
    ("/pot", false),
    ("/tree/previous_aggressor", false),
    ("/solve/storage", false),
    ("/data/license", false),
    ("/data/generated_by", false),
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn no_message_of_the_reader_has_a_control_character(
        (mut written, _) in job(),
        (pointer, as_name) in prop::sample::select(PLACES.to_vec()),
        text in steering(),
    ) {
        let place = written.pointer_mut(pointer);
        prop_assert!(place.is_some(), "{}", pointer);
        let place = place.unwrap();
        if as_name {
            let fields = place.as_object_mut();
            prop_assert!(fields.is_some(), "{}", pointer);
            fields.unwrap().insert(text, json!(1));
        } else {
            *place = json!(text);
        }
        // Whatever the text is, a message quotes it without a character
        // that steers a terminal, and a message of the parser is bounded.
        if let Err(error) = Job::parse(&written.to_string()) {
            let message = error.to_string();
            prop_assert!(!message.chars().any(char::is_control), "{:?}", message);
            if let JobError::Syntax(reason) = &error {
                prop_assert!(reason.chars().count() <= 200, "{:?}", reason);
            }
        }
    }

    #[test]
    fn a_job_with_every_field_is_kept_as_it_is_written((written, flops) in job()) {
        let job = Job::parse(&written.to_string());
        prop_assert!(job.is_ok(), "{:?}", job);
        let job = job.unwrap();

        // The flops are in canonical form, in the order of the file.
        let canonical: Vec<[Card; 3]> =
            flops.iter().map(|flop| canonical_flop(*flop).0).collect();
        prop_assert_eq!(job.flops(), &canonical[..]);

        // Nothing else changes: the full job is the file with the
        // canonical flops.
        let mut expected = written.clone();
        expected["flops"] = canonical.iter().map(|flop| text(*flop)).collect();
        prop_assert_eq!(job.to_value(), expected);

        // The full job is a job file that reads back to the same job.
        let full = job.to_json();
        let again = Job::parse(&full);
        prop_assert_eq!(again.as_ref(), Ok(&job));
        prop_assert_eq!(&again.unwrap().to_json(), &full);

        // The schedule of the checks is that of the file: a fixed interval
        // if it has the field, and predicted checks if not.
        let interval = written["solve"].get("check_interval").and_then(Value::as_u64);
        prop_assert_eq!(job.check_interval(), interval);
        let options = job.solve_options();
        prop_assert_eq!(options.predicts_checks(), interval.is_none());
        prop_assert_eq!(options.check_interval(), interval.unwrap_or(10));
        prop_assert_eq!(full.contains("check_interval"), interval.is_some());
    }

    #[test]
    fn any_text_is_a_job_or_an_error(text in ".{0,200}") {
        // The parser returns for any input and does not panic.
        let _ = Job::parse(&text);
    }

    #[test]
    fn a_damaged_job_file_is_a_job_or_an_error(
        (written, _) in job(),
        start in 0_usize..2_000,
        length in 0_usize..40,
        patch in "[ -~]{0,12}",
    ) {
        // The file is printable ASCII, so any place is between characters.
        let mut text = written.to_string();
        let start = start % text.len();
        let end = (start + length).min(text.len());
        text.replace_range(start..end, &patch);
        if let Ok(job) = Job::parse(&text) {
            prop_assert_eq!(Job::parse(&job.to_json()), Ok(job));
        }
    }
}
