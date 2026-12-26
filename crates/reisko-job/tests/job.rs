//! Tests of job files: valid jobs, their defaults and invalid jobs.

use reisko_cards::Card;
use reisko_job::{JOB_SCHEMA, Job, JobError, MAX_JOB_BYTES};
use reisko_postflop::{SolveOptions, Storage};
use reisko_tree::{Position, Street};
use serde_json::{Value, json};

/// The result of a test or a helper that can fail in several ways.
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// A job with the required fields only.
const MINIMAL: &str = include_str!("data/jobs/minimal.json");

/// The same job with every default filled in.
const MINIMAL_RESOLVED: &str = include_str!("data/jobs/minimal.resolved.json");

/// A small job with three flops and a small tree.
const SMALL: &str = include_str!("data/jobs/small.json");

/// A job for all 1,755 flops.
const ALL_FLOPS: &str = include_str!("data/jobs/all-flops.json");

/// Returns a job with the value at a JSON pointer replaced or added.
/// Objects on the way that the job does not have are added.
fn with(text: &str, pointer: &str, value: Value) -> TestResult<String> {
    let mut job: Value = serde_json::from_str(text)?;
    let mut place = &mut job;
    for key in pointer.split('/').skip(1) {
        place = match place {
            Value::Object(fields) => fields.entry(key).or_insert_with(|| json!({})),
            Value::Array(entries) => {
                let index: usize = key.parse()?;
                entries.get_mut(index).ok_or("the entry exists")?
            }
            _ => return Err(format!("{pointer} does not lead through objects and lists").into()),
        };
    }
    *place = value;
    Ok(job.to_string())
}

/// Returns the small job with one value replaced or added.
fn small_with(pointer: &str, value: Value) -> TestResult<String> {
    with(SMALL, pointer, value)
}

/// Returns the field and the reason of the error of an invalid job.
fn field_error(json: &str) -> TestResult<(String, String)> {
    match Job::parse(json) {
        Err(JobError::Field { field, reason }) => Ok((field, reason)),
        other => Err(format!("expected an invalid field, got {other:?}").into()),
    }
}

/// Returns the message of the error of a text that is not a job file.
fn syntax_error(json: &str) -> TestResult<String> {
    match Job::parse(json) {
        Err(JobError::Syntax(message)) => Ok(message),
        other => Err(format!("expected a syntax error, got {other:?}").into()),
    }
}

/// Parses three cards.
fn flop(codes: &str) -> TestResult<[Card; 3]> {
    let cards = Card::parse_list(codes)?;
    Ok([cards[0], cards[1], cards[2]])
}

#[test]
fn a_minimal_job_gets_the_documented_defaults() -> TestResult {
    let job = Job::parse(MINIMAL)?;
    // The file pins every default. A change here changes what existing job
    // files mean and must be stated in the changelog and in docs/CLI.md.
    assert_eq!(format!("{}\n", job.to_json()), MINIMAL_RESOLVED);

    assert_eq!(JOB_SCHEMA, 1);
    assert_eq!(job.name(), "minimal");
    assert_eq!(job.description(), "");
    assert_eq!(job.flops().len(), 1_755);
    assert_eq!(job.solve_options().target().to_bits(), 0.003_f64.to_bits());
    assert_eq!(job.solve_options().max_iterations(), 1_000);
    // The checks of the exploitability are predicted, as in the default
    // options of the solver, and the full job does not name the field.
    assert_eq!(job.check_interval(), None);
    assert_eq!(job.solve_options(), SolveOptions::new());
    assert!(!MINIMAL_RESOLVED.contains("check_interval"));
    assert_eq!(job.storage(), Storage::Full);
    assert_eq!(job.memory_limit(), 1 << 30);
    assert_eq!((job.frequency_bits(), job.value_bits()), (16, 16));
    // The values for a safe re-solve of the turn are not stored unless
    // the job asks for them.
    assert!(!job.turn_values());
    assert_eq!(job.license(), "CC-BY-4.0");
    assert_eq!(job.generated_by(), "Example Lab");
    assert_eq!(job.range(Position::OutOfPosition).len(), 30 + 8 + 12);
    assert_eq!(job.tree().config().start_street(), Street::Flop);
    assert_eq!(job.tree().config().starting_pot(), 550);
    assert_eq!(job.tree().config().effective_stack(), 9_750);
    Ok(())
}

#[test]
fn the_example_of_the_documentation_is_a_valid_job() -> TestResult {
    let example = include_str!("data/jobs/example.json");
    let documentation = include_str!("../../../docs/CLI.md");
    assert!(documentation.contains(example));

    let job = Job::parse(example)?;
    assert_eq!(job.name(), "button-vs-big-blind-100bb");
    let expected = [flop("2c Kd Ah")?, flop("2c 7d 7h")?, flop("8c 9c Tc")?];
    assert_eq!(job.flops(), expected);
    assert_eq!(job.storage(), Storage::Compact);
    assert_eq!(job.memory_limit(), 8 << 30);
    assert_eq!((job.frequency_bits(), job.value_bits()), (8, 16));
    assert_eq!(job.solve_options().max_iterations(), 500);
    let config = job.tree().config();
    assert_eq!(config.previous_aggressor(), Some(Position::InPosition));
    assert_eq!(config.rake().cap(), 300);
    assert_eq!(
        config.sizes(Street::River, Position::OutOfPosition).bets(),
        [0.75]
    );
    job.check_memory()?;
    Ok(())
}

#[test]
fn the_full_job_is_a_job_file_that_reads_back_the_same() -> TestResult {
    for text in [MINIMAL, MINIMAL_RESOLVED, SMALL, ALL_FLOPS] {
        let job = Job::parse(text)?;
        let full = job.to_json();
        let again = Job::parse(&full)?;
        assert_eq!(again, job);
        assert_eq!(again.to_json(), full);
        // The same job as a value and through serde.
        assert_eq!(serde_json::from_str::<Value>(&full)?, job.to_value());
        assert_eq!(serde_json::to_value(&job)?, job.to_value());
    }
    Ok(())
}

#[test]
fn flops_are_held_in_canonical_form() -> TestResult {
    let job = Job::parse(SMALL)?;
    // The job file says "Ks 7d 4c", "8h 8d 3c" and "Ts 9s 2s".
    let expected = [flop("4c 7d Kh")?, flop("3c 8d 8h")?, flop("2c 9c Tc")?];
    assert_eq!(job.flops(), expected);
    assert_eq!(
        job.to_value()["flops"],
        json!(["4c7dKh", "3c8d8h", "2c9cTc"])
    );
    assert!(job.description().starts_with("A small job for tests"));

    // Any order of the cards, any suits and any spacing give the same job.
    let renamed = small_with("/flops", json!(["4h,Kd,7s", "3s8c8h", " Td 9d 2d "]))?;
    assert_eq!(Job::parse(&renamed)?, job);

    assert_eq!(Job::parse(ALL_FLOPS)?.flops().len(), 1_755);
    let written = small_with("/flops", json!("all"))?;
    assert_eq!(Job::parse(&written)?.to_value()["flops"], json!("all"));
    Ok(())
}

#[test]
fn the_tree_follows_the_sizes_of_every_street() -> TestResult {
    let job = Job::parse(SMALL)?;
    let stats = job.tree().stats();
    // One bet size and the all-in on the flop, and only the all-in on the
    // turn and the river.
    assert_eq!(stats.decisions(Street::Flop), 6);
    assert_eq!(stats.actions(Street::Flop), 14);
    let config = job.tree().config();
    assert_eq!(config.max_raises(), 0);
    assert_eq!(
        config.sizes(Street::Flop, Position::InPosition).bets(),
        [0.5]
    );
    assert_eq!(
        config.sizes(Street::Turn, Position::InPosition).bets(),
        [0.0; 0]
    );

    // A coarser turn makes a smaller tree than the same sizes everywhere.
    let finer = small_with(
        "/tree/sizes/turn",
        json!({ "out_of_position": { "bets": [0.5], "raises": [] } }),
    )?;
    let finer = Job::parse(&finer)?;
    assert!(finer.tree().len() > job.tree().len());
    // The player that the job does not name keeps the default sizes.
    let turn = finer
        .tree()
        .config()
        .sizes(Street::Turn, Position::InPosition);
    assert_eq!(turn.bets(), [0.33, 0.75]);

    // The other settings of the tree reach the tree.
    let changed = small_with(
        "/tree",
        json!({
            "max_raises": 2,
            "all_in": false,
            "all_in_threshold": 0.5,
            "min_bet": 2,
            "donk_bets": true,
            "previous_aggressor": "in_position"
        }),
    )?;
    let changed = Job::parse(&changed)?;
    let config = changed.tree().config();
    assert_eq!(config.max_raises(), 2);
    assert!(!config.all_in());
    assert_eq!(config.all_in_threshold().to_bits(), 0.5_f64.to_bits());
    assert_eq!(config.min_bet(), 2);
    assert!(config.donk_bets());
    assert_eq!(config.previous_aggressor(), Some(Position::InPosition));

    let raked = small_with("/rake", json!({ "rate": 0.05, "cap": 3 }))?;
    let rake = Job::parse(&raked)?.tree().config().rake();
    assert_eq!((rake.rate().to_bits(), rake.cap()), (0.05_f64.to_bits(), 3));
    Ok(())
}

#[test]
fn the_memory_limit_is_checked_against_the_largest_flop() -> TestResult {
    let job = Job::parse(SMALL)?;
    job.check_memory()?;

    // The bound is exact for the flop of three ranks in three suits, which
    // has no symmetry, and above the exact number for the other two.
    let [rainbow, paired, monotone] = [flop("4c 7d Kh")?, flop("3c 8d 8h")?, flop("2c 9c Tc")?];
    let exact = |flop| job.subgame(flop).map(|subgame| subgame.memory_bytes());
    assert_eq!(job.memory_bound(rainbow), 9_197_776);
    assert_eq!(exact(rainbow)?, 9_197_776);
    // With 22 hands for each player: 8 bytes for 14 actions on the flop,
    // 21 on each of 49 turns and 24 on each of 2,352 turns and rivers.
    assert_eq!(
        job.memory_bound(paired),
        8 * 22 * (14 + 21 * 49 + 24 * 2_352)
    );
    assert!(exact(paired)? < job.memory_bound(paired));
    assert!(exact(monotone)? < job.memory_bound(monotone));

    // The compact storage has 4 bytes for every action and 2 bytes for
    // every hand of a decision. The bound is again exact without symmetry.
    let compact = Job::parse(&small_with("/solve/storage", json!("compact"))?)?;
    assert_eq!(compact.storage(), Storage::Compact);
    assert_eq!(compact.to_value()["solve"]["storage"], json!("compact"));
    let decisions = (4 * 14 + 2 * 6) + 49 * (4 * 21 + 2 * 11) + 2_352 * (4 * 24 + 2 * 12);
    assert_eq!(compact.memory_bound(paired), 22 * decisions);
    let subgame = compact.subgame(rainbow)?;
    assert_eq!(subgame.storage(), Storage::Compact);
    assert_eq!(subgame.memory_bytes(), compact.memory_bound(rainbow));
    assert!(subgame.memory_bytes() < 9_197_776 * 65 / 100);
    assert!(compact.subgame(paired)?.memory_bytes() < compact.memory_bound(paired));

    // A limit that the largest flop exceeds is rejected with the flop and
    // its bytes.
    let low = Job::parse(&small_with("/solve/memory_limit", json!(9_197_775))?)?;
    let error = low.check_memory();
    let expected = JobError::Field {
        field: String::from("solve.memory_limit"),
        reason: String::from(
            "the flop 4c7dKh needs 9197776 bytes, above the limit of 9197775 bytes",
        ),
    };
    assert_eq!(error, Err(expected));

    // The paired flop has a bound above this limit, but needs less.
    let exact_fit = Job::parse(&small_with("/solve/memory_limit", json!(9_197_776))?)?;
    assert!(exact_fit.memory_bound(paired) > exact_fit.memory_limit());
    exact_fit.check_memory()?;

    // The default limit of 1 GiB is too low for the default tree.
    let (field, reason) = match Job::parse(MINIMAL)?.check_memory() {
        Err(JobError::Field { field, reason }) => (field, reason),
        other => return Err(format!("expected a refusal, got {other:?}").into()),
    };
    assert_eq!(field, "solve.memory_limit");
    assert!(
        reason.ends_with("above the limit of 1073741824 bytes"),
        "{reason}"
    );
    Ok(())
}

/// A change to the small job with the field and a part of the reason of
/// the error that it must give.
type Case = (&'static str, Value, &'static str, &'static str);

/// Checks that each change to the small job is rejected with its field.
fn check_rejected(cases: &[Case]) -> TestResult {
    for (pointer, value, expected_field, expected_reason) in cases {
        let text = small_with(pointer, value.clone())?;
        let (field, reason) = field_error(&text).map_err(|error| format!("{pointer}: {error}"))?;
        assert_eq!(field, *expected_field, "{pointer} = {value}: {reason}");
        assert!(
            reason.contains(expected_reason),
            "{pointer} = {value}: {reason}"
        );
    }
    Ok(())
}

#[test]
fn invalid_texts_and_ranges_are_rejected_with_their_field() -> TestResult {
    let long_name = "n".repeat(65);
    let long_text = "t".repeat(1_001);
    check_rejected(&[
        ("/schema", json!(2), "schema", "version 2 is not supported"),
        ("/schema", json!(0), "schema", "this version reads 1"),
        ("/name", json!(""), "name", "a name has 1 to 64"),
        ("/name", json!("../secret"), "name", "a name has 1 to 64"),
        (
            "/name",
            json!(".hidden"),
            "name",
            "does not start with a period",
        ),
        ("/name", json!("two words"), "name", "a name has 1 to 64"),
        ("/name", json!(long_name), "name", "a name has 1 to 64"),
        (
            "/description",
            json!(long_text),
            "description",
            "more than 1000",
        ),
        (
            "/description",
            json!("a\u{7}b"),
            "description",
            "control character",
        ),
        (
            "/description",
            json!("  "),
            "description",
            "the text is empty",
        ),
        (
            "/data/license",
            json!(""),
            "data.license",
            "the text is empty",
        ),
        (
            "/data/generated_by",
            json!(" "),
            "data.generated_by",
            "the text is empty",
        ),
        (
            "/ranges/out_of_position",
            json!("QQ+, AKx"),
            "ranges.out_of_position",
            "AKx",
        ),
        ("/ranges/in_position", json!(""), "ranges.in_position", ""),
        // A single hand of a class: the suits are not treated alike.
        (
            "/ranges/in_position",
            json!("JJ-99, AsQs"),
            "ranges.in_position",
            "must treat all suits alike",
        ),
        (
            "/ranges/out_of_position",
            json!("QQ+, AKs, AhKh:0.5"),
            "ranges.out_of_position",
            "must treat all suits alike",
        ),
    ])
}

#[test]
fn invalid_chips_and_trees_are_rejected_with_their_field() -> TestResult {
    check_rejected(&[
        ("/pot", json!(0), "pot", "at least 1 chip"),
        (
            "/stack",
            json!(4_294_967_295_u32),
            "stack",
            "largest supported chip count",
        ),
        ("/rake", json!({ "rate": 1.5 }), "rake.rate", "from 0 to 1"),
        ("/rake", json!({ "rate": -0.1 }), "rake.rate", "from 0 to 1"),
        (
            "/rake",
            json!({ "cap": 5 }),
            "rake.cap",
            "a cap needs a rate above 0",
        ),
        (
            "/tree/all_in_threshold",
            json!(0.0),
            "tree.all_in_threshold",
            "above 0 and at most 1",
        ),
        ("/tree/min_bet", json!(0), "tree.min_bet", "at least 1 chip"),
        (
            "/tree/sizes/turn/in_position/bets",
            json!([0.5, -1.0]),
            "tree.sizes.turn.in_position.bets",
            "above 0 and at most 100 pots",
        ),
        (
            "/tree/sizes/river/out_of_position/raises",
            json!([101.0]),
            "tree.sizes.river.out_of_position.raises",
            "above 0 and at most 100 pots",
        ),
        // Seventeen sizes, also if they are all the same.
        (
            "/tree/sizes/flop/in_position/bets",
            json!(vec![0.5; 17]),
            "tree.sizes.flop.in_position.bets",
            "at most 16 sizes",
        ),
    ])?;
    // Sixteen sizes are read.
    let sizes: Vec<f64> = (1..=16).map(|size| f64::from(size) / 100.0).collect();
    let text = small_with("/tree/sizes/river/in_position/bets", json!(sizes))?;
    assert!(Job::parse(&text).is_ok());
    Ok(())
}

#[test]
fn invalid_flops_and_limits_are_rejected_with_their_field() -> TestResult {
    check_rejected(&[
        ("/flops", json!([]), "flops", "the list is empty"),
        ("/flops/0", json!("Ks7d"), "flops[0]", "three cards"),
        ("/flops/1", json!("Ks7d4c3h"), "flops[1]", "three cards"),
        ("/flops/2", json!("Ks7d4x"), "flops[2]", "4x"),
        (
            "/flops/2",
            json!("Ks 7d Ks"),
            "flops[2]",
            "three different cards",
        ),
        (
            "/flops/2",
            json!("K".repeat(500)),
            "flops[2]",
            "three cards",
        ),
        // The same flop as the first one with other suits.
        (
            "/flops/1",
            json!("Kh 4s 7c"),
            "flops[1]",
            "the same as flops[0] after the suits are renamed: 4c7dKh",
        ),
        ("/solve/target", json!(-0.1), "solve.target", "at least 0"),
        (
            "/solve/max_iterations",
            json!(0),
            "solve.max_iterations",
            "at least 1",
        ),
        (
            "/solve/check_interval",
            json!(0),
            "solve.check_interval",
            "the interval is at least 1 iteration",
        ),
        (
            "/solve/memory_limit",
            json!(0),
            "solve.memory_limit",
            "at least 1 byte",
        ),
        // The tree of 66 nodes alone needs about 8,448 bytes.
        (
            "/solve/memory_limit",
            json!(8_000),
            "solve.memory_limit",
            "the betting tree has 66 nodes and needs about 8448 bytes",
        ),
        // With one hand for each player and the most symmetry, the 14
        // actions of the flop, 21 on 49 turns and 24 on 2,352 turns and
        // rivers still need 8 * 57,491 / 24 bytes.
        (
            "/solve/memory_limit",
            json!(19_000),
            "solve.memory_limit",
            "needs at least 19163 bytes, above the limit of 19000 bytes",
        ),
        (
            "/pack/frequency_bits",
            json!(12),
            "pack.frequency_bits",
            "8 or 16 bits",
        ),
        (
            "/pack/value_bits",
            json!(0),
            "pack.value_bits",
            "8 or 16 bits",
        ),
    ])
}

#[test]
fn ranges_need_hands_on_every_flop() -> TestResult {
    // Three kings on the flop leave no pair of kings.
    let text = small_with("/ranges/out_of_position", json!("KK"))?;
    let text = with(&text, "/flops", json!(["7s 7d 2c", "Ks Kd Kc"]))?;
    let (field, reason) = field_error(&text)?;
    assert_eq!(field, "ranges.out_of_position");
    assert_eq!(
        reason,
        "the range has no hands left on the flop KcKdKh (flops[1])"
    );

    // With all flops the message names the flop without a place in a list.
    let text = small_with("/ranges/in_position", json!("22"))?;
    let text = with(&text, "/flops", json!("all"))?;
    let (field, reason) = field_error(&text)?;
    assert_eq!(field, "ranges.in_position");
    assert_eq!(reason, "the range has no hands left on the flop 2c2d2h");

    // Two aces on the flop leave one pair of aces, which both players
    // cannot hold at once.
    let text = small_with(
        "/ranges",
        json!({ "out_of_position": "AA", "in_position": "AA" }),
    )?;
    let text = with(&text, "/flops", json!(["As Ad 2c"]))?;
    let (field, reason) = field_error(&text)?;
    assert_eq!(field, "ranges");
    assert!(reason.starts_with("no hand of one range can be dealt with a hand of the other"));
    Ok(())
}

#[test]
fn a_tree_above_the_node_limit_is_rejected() -> TestResult {
    // Many sizes, many raises and deep stacks: more than 10,000,000 nodes.
    let sizes: Vec<f64> = (1..=12).map(|step| f64::from(step) / 4.0).collect();
    let players = json!({
        "out_of_position": { "bets": sizes, "raises": sizes },
        "in_position": { "bets": sizes, "raises": sizes }
    });
    let tree = json!({
        "max_raises": 6,
        "sizes": { "flop": players, "turn": players, "river": players }
    });
    let text = with(&small_with("/tree", tree)?, "/stack", json!(1_000_000))?;
    let (field, reason) = field_error(&text)?;
    assert_eq!(field, "tree");
    assert_eq!(reason, "the tree has more than 10000000 nodes");
    Ok(())
}

#[test]
fn texts_that_are_not_job_files_are_rejected() -> TestResult {
    for text in ["", "not json", "[", "nul", "{", "{\"schema\": 1"] {
        assert_ne!(syntax_error(text)?, "", "{text}");
    }

    // A missing field, an unknown field at each level and a wrong type.
    let mut without: Value = serde_json::from_str(SMALL)?;
    without.as_object_mut().ok_or("an object")?.remove("data");
    assert!(syntax_error(&without.to_string())?.contains("missing field `data`"));
    for required in ["schema", "name", "ranges", "pot", "stack"] {
        let mut without: Value = serde_json::from_str(SMALL)?;
        without.as_object_mut().ok_or("an object")?.remove(required);
        let message = syntax_error(&without.to_string())?;
        assert!(
            message.contains(&format!("missing field `{required}`")),
            "{message}"
        );
    }
    let unknown = [
        ("/pott", "unknown field `pott`"),
        ("/ranges/button", "unknown field `button`"),
        ("/rake/percent", "unknown field `percent`"),
        ("/tree/max_bets", "unknown field `max_bets`"),
        ("/tree/sizes/preflop", "unknown field `preflop`"),
        ("/tree/sizes/flop/both", "unknown field `both`"),
        ("/tree/sizes/flop/in_position/bet", "unknown field `bet`"),
        ("/solve/time_limit", "unknown field `time_limit`"),
        // The interval of the checks under names that it does not have.
        ("/solve/check_intervals", "unknown field `check_intervals`"),
        ("/solve/check-interval", "unknown field `check-interval`"),
        ("/solve/checkInterval", "unknown field `checkInterval`"),
        ("/check_interval", "unknown field `check_interval`"),
        ("/tree/check_interval", "unknown field `check_interval`"),
        // A job has no number of threads. An earlier form of the job file
        // had this field.
        ("/solve/threads", "unknown field `threads`"),
        ("/pack/compression", "unknown field `compression`"),
        ("/pack/turn_value_bits", "unknown field `turn_value_bits`"),
        ("/data/author", "unknown field `author`"),
    ];
    for (pointer, expected) in unknown {
        let message = syntax_error(&small_with(pointer, json!(1))?)?;
        assert!(message.contains(expected), "{pointer}: {message}");
    }
    let wrong_types = [
        ("/schema", json!("1")),
        ("/pot", json!(100.5)),
        ("/pot", json!(-1)),
        ("/stack", json!(4_294_967_296_u64)),
        ("/ranges/in_position", json!(["QQ+"])),
        ("/flops", json!("some")),
        ("/flops", json!([1, 2, 3])),
        ("/flops", json!({ "list": [] })),
        ("/tree/all_in", json!("yes")),
        ("/tree/previous_aggressor", json!("button")),
        ("/tree/max_raises", json!(256)),
        ("/solve/target", json!("0.3%")),
        ("/solve/storage", json!("tiny")),
        ("/solve/storage", json!(16)),
        ("/solve/memory_limit", json!("1GiB")),
        ("/solve/check_interval", json!("10")),
        ("/solve/check_interval", json!("predicted")),
        ("/solve/check_interval", json!(10.0)),
        ("/solve/check_interval", json!(2.5)),
        ("/solve/check_interval", json!(-1)),
        ("/solve/check_interval", json!(true)),
        ("/solve/check_interval", json!([10])),
        ("/solve/check_interval", json!({ "every": 10 })),
        ("/solve/check_interval", json!(18_446_744_073_709_551_616.0)),
        ("/pack/value_bits", json!(16.0)),
        ("/pack/turn_values", json!("yes")),
        ("/pack/turn_values", json!(1)),
    ];
    for (pointer, value) in wrong_types {
        let text = small_with(pointer, value.clone())?;
        let message = syntax_error(&text).map_err(|error| format!("{pointer}: {error}"))?;
        assert_ne!(message, "", "{pointer} = {value}");
    }
    assert!(syntax_error(&small_with("/flops", json!("some"))?)?.contains("\"all\" or a list"));
    // The message of an unknown field of the solve names the fields that
    // there are, the interval of the checks among them.
    let message = syntax_error(&small_with("/solve/time_limit", json!(1))?)?;
    let fields = "expected one of `target`, `max_iterations`, `check_interval`, `storage`, \
                  `memory_limit`";
    assert!(message.contains(fields), "{message}");

    // A field that is written twice.
    let twice = SMALL.replacen("\"pot\": 100,", "\"pot\": 100, \"pot\": 200,", 1);
    assert!(syntax_error(&twice)?.contains("duplicate field `pot`"));
    Ok(())
}

/// Adds the JSON pointer of every object of a value to a list, each after
/// the object that holds it. The pointer of the value itself is empty.
fn objects(value: &Value, pointer: &str, found: &mut Vec<String>) {
    if let Value::Object(fields) = value {
        found.push(pointer.to_owned());
        for (name, field) in fields {
            objects(field, &format!("{pointer}/{name}"), found);
        }
    }
}

#[test]
fn a_list_in_place_of_an_object_is_refused_with_its_field() -> TestResult {
    const REASON: &str = "expected an object with named fields";
    // The values of a section in the order of its fields, without their
    // names. A reader of structs alone takes each of these lists for the
    // section.
    let positional = [
        ("/ranges", json!(["QQ+, AKs", "JJ-88, AQs"]), "ranges"),
        ("/rake", json!([0.05, 10]), "rake"),
        ("/tree", json!([1, true, 0.67, 1, false, null, {}]), "tree"),
        ("/tree/sizes", json!([{}, {}, {}]), "tree.sizes"),
        ("/tree/sizes/turn", json!([{}, {}]), "tree.sizes.turn"),
        (
            "/tree/sizes/river/in_position",
            json!([[0.5], []]),
            "tree.sizes.river.in_position",
        ),
        (
            "/solve",
            json!([0.01, 100, "full", 1_073_741_824_u64]),
            "solve",
        ),
        ("/pack", json!([16, 16, false]), "pack"),
        ("/data", json!(["CC-BY-4.0", "Example Lab"]), "data"),
    ];
    for (pointer, list, expected) in positional {
        let (field, reason) = field_error(&small_with(pointer, list)?)?;
        assert_eq!((field.as_str(), reason.as_str()), (expected, REASON));
    }
    let message = Job::parse(&small_with("/ranges", json!(["QQ+", "JJ"]))?)
        .err()
        .ok_or("a list was read as the ranges")?
        .to_string();
    assert_eq!(message, format!("ranges: {REASON}"));

    // Every object of the full job: the file, its sections, the sizes, the
    // three streets and the two players of each. In its place, the list of
    // its values, an empty list and a value that is neither are refused
    // with the path of the field.
    let full = Job::parse(SMALL)?.to_json();
    let whole: Value = serde_json::from_str(&full)?;
    let mut pointers = Vec::new();
    objects(&whole, "", &mut pointers);
    assert_eq!(pointers.len(), 17, "{pointers:?}");
    for pointer in &pointers {
        let fields = whole.pointer(pointer).and_then(Value::as_object);
        let values: Vec<Value> = fields.ok_or("an object")?.values().cloned().collect();
        let expected = match pointer.strip_prefix('/') {
            Some(path) => path.replace('/', "."),
            None => String::from("the file"),
        };
        for value in [json!(values), json!([]), json!(null), json!(7), json!("x")] {
            let text = with(&full, pointer, value.clone())?;
            let (field, reason) =
                field_error(&text).map_err(|error| format!("{pointer} = {value}: {error}"))?;
            assert_eq!((field, reason.as_str()), (expected.clone(), REASON));
        }
        // The object itself is taken, with its fields or without them
        // where every field has a default.
        let text = with(&full, pointer, json!(fields))?;
        assert_eq!(Job::parse(&text)?, Job::parse(SMALL)?, "{pointer}");
    }
    for pointer in pointers.iter().filter(|pointer| {
        pointer.starts_with("/tree") || ["/rake", "/solve", "/pack"].contains(&pointer.as_str())
    }) {
        Job::parse(&small_with(pointer, json!({}))?)?;
    }
    // A list where a job file has one stays a list.
    assert_eq!(Job::parse(&full)?.flops().len(), 3);
    assert_eq!(JOB_SCHEMA, 1);
    Ok(())
}

#[test]
fn control_characters_of_the_input_are_written_as_escapes() -> TestResult {
    // An escape sequence that colors a terminal, a bell, a line break and
    // the control sequence introducer of the second control block.
    let steering = "\u{1b}[31mred\u{7}\n\u{9b}";
    assert_eq!(
        steering
            .chars()
            .filter(|letter| letter.is_control())
            .count(),
        4
    );
    let quoted = [
        // The name of an unknown field, at each level.
        small_with(&format!("/{steering}"), json!(1))?,
        small_with(&format!("/ranges/{steering}"), json!("QQ+"))?,
        small_with(&format!("/rake/{steering}"), json!(1))?,
        small_with(&format!("/tree/{steering}"), json!(1))?,
        small_with(&format!("/tree/sizes/{steering}"), json!(1))?,
        small_with(&format!("/tree/sizes/flop/{steering}"), json!(1))?,
        small_with(
            &format!("/tree/sizes/flop/in_position/{steering}"),
            json!(1),
        )?,
        small_with(&format!("/solve/{steering}"), json!(1))?,
        small_with(&format!("/pack/{steering}"), json!(1))?,
        small_with(&format!("/data/{steering}"), json!(1))?,
        // A value that is one of a few names.
        small_with("/solve/storage", json!(steering))?,
        small_with("/tree/previous_aggressor", json!(steering))?,
        small_with("/flops", json!(steering))?,
        // A text of the wrong type and texts that are checked.
        small_with("/pot", json!(steering))?,
        small_with("/schema", json!([steering]))?,
        small_with("/name", json!(steering))?,
        small_with("/description", json!(steering))?,
        small_with("/data/license", json!(steering))?,
        small_with("/data/generated_by", json!(steering))?,
        small_with("/ranges/out_of_position", json!(steering))?,
        small_with("/ranges/in_position", json!(format!("QQ+, {steering}")))?,
        small_with("/flops/0", json!(steering))?,
        small_with("/flops/1", json!("Ks\u{1b}7d4c"))?,
    ];
    for text in &quoted {
        let error = Job::parse(text).err().ok_or("the job was accepted")?;
        let message = error.to_string();
        assert!(!message.chars().any(char::is_control), "{message:?}");
    }

    // The escapes are those of a text of Rust, and the rest of the message
    // is as before.
    let message = syntax_error(&small_with("/\u{1b}[31mpott", json!(1))?)?;
    assert!(
        message.starts_with("unknown field `\\u{1b}[31mpott`, expected one of `schema`, "),
        "{message}"
    );
    let message = syntax_error(&small_with("/solve/storage", json!("a\nb\tc\u{9b}"))?)?;
    assert!(
        message.starts_with("unknown variant `a\\nb\\tc\\u{9b}`, expected `full` or `compact`"),
        "{message}"
    );
    let message = syntax_error(&small_with("/pott", json!(1))?)?;
    assert!(message.starts_with("unknown field `pott`, expected one of `schema`, "));

    // A long name of control characters is cut, also after its escapes.
    let text = small_with(&format!("/{}", "\u{7}".repeat(10_000)), json!(1))?;
    let message = syntax_error(&text)?;
    assert_eq!(message.chars().count(), 200);
    assert!(
        message.starts_with("unknown field `\\u{7}\\u{7}"),
        "{message}"
    );
    assert!(!message.chars().any(char::is_control));
    Ok(())
}

#[test]
fn errors_keep_a_bounded_part_of_the_input() -> TestResult {
    // A long unknown field would be quoted in full by the JSON parser.
    let text = small_with(&format!("/{}", "x".repeat(10_000)), json!(1))?;
    let message = syntax_error(&text)?;
    assert!(message.starts_with("unknown field `xxxx"));
    assert_eq!(message.chars().count(), 200);

    // A long token of a range is cut by the parser of ranges.
    let text = small_with("/ranges/in_position", json!("Q".repeat(10_000)))?;
    let (_, reason) = field_error(&text)?;
    assert!(reason.len() < 200, "{}", reason.len());

    // A text above the limit is not parsed at all.
    let long = format!("{}{}", SMALL, " ".repeat(MAX_JOB_BYTES));
    assert_eq!(Job::parse(&long), Err(JobError::TooLong));
    let fits = format!("{}{}", SMALL, " ".repeat(MAX_JOB_BYTES - SMALL.len()));
    assert_eq!(fits.len(), MAX_JOB_BYTES);
    assert_eq!(Job::parse(&fits)?, Job::parse(SMALL)?);
    Ok(())
}

#[test]
fn errors_have_messages() {
    let field = JobError::Field {
        field: String::from("flops[3]"),
        reason: String::from("a flop has three cards"),
    };
    assert_eq!(field.to_string(), "flops[3]: a flop has three cards");
    let syntax = JobError::Syntax(String::from("expected value at line 1 column 1"));
    assert_eq!(
        syntax.to_string(),
        "the job file cannot be read: expected value at line 1 column 1"
    );
    assert_eq!(
        JobError::TooLong.to_string(),
        "the job file is longer than 1048576 bytes"
    );
}

#[test]
fn a_job_can_ask_for_a_fixed_check_interval() -> TestResult {
    let plain = Job::parse(SMALL)?;
    assert_eq!(plain.check_interval(), None);
    assert!(plain.solve_options().predicts_checks());
    // The full form of a job without the field does not name it, as a
    // value and as text.
    assert_eq!(plain.to_value()["solve"].get("check_interval"), None);
    assert!(!plain.to_json().contains("check_interval"));

    for interval in [1, 7, 10, 25, 1_000_000, u64::MAX] {
        let job = Job::parse(&small_with("/solve/check_interval", json!(interval))?)?;
        assert_eq!(job.check_interval(), Some(interval));
        // The options are those of the job without the field, with the
        // fixed interval in place of the predicted checks. An interval of
        // 10 is a fixed interval too.
        let options = job.solve_options();
        assert!(!options.predicts_checks(), "{interval}");
        assert_eq!(options.check_interval(), interval);
        assert_eq!(options, plain.solve_options().with_check_interval(interval));
        assert_ne!(options, plain.solve_options());
        assert_ne!(job, plain, "{interval}");

        // The interval is a field of the full job, so the manifest of a
        // pack states it. Nothing else of the full job changes, and the
        // full job reads back to the same job.
        let mut value = job.to_value();
        assert_eq!(value["solve"]["check_interval"], json!(interval));
        value["solve"]
            .as_object_mut()
            .ok_or("an object")?
            .remove("check_interval");
        assert_eq!(value, plain.to_value());
        let full = job.to_json();
        let again = Job::parse(&full)?;
        assert_eq!(again, job);
        assert_eq!(again.to_json(), full);
        assert_eq!(serde_json::from_str::<Value>(&full)?, job.to_value());
        // The field follows the iteration limit, as in docs/CLI.md.
        let written = format!(
            "    \"max_iterations\": 200,\n    \"check_interval\": {interval},\n    \"storage\":"
        );
        assert!(full.contains(&written), "{full}");
    }

    // `null` is the default written out: the predicted checks. The full
    // job leaves the field out again.
    let null = Job::parse(&small_with("/solve/check_interval", Value::Null)?)?;
    assert_eq!(null, plain);
    assert_eq!(null.to_json(), plain.to_json());

    // The other limits of a job do not bound the interval: one above the
    // iteration limit leaves the checks at the start and at the limit.
    let text = small_with("/solve/check_interval", json!(201))?;
    assert_eq!(Job::parse(&text)?.check_interval(), Some(201));
    Ok(())
}

#[test]
fn a_job_can_ask_for_the_values_at_the_start_of_the_turn() -> TestResult {
    let job = Job::parse(&small_with("/pack/turn_values", json!(true))?)?;
    assert!(job.turn_values());
    // The setting is a field of the full job, so the manifest of a pack
    // states it.
    assert_eq!(job.to_value()["pack"]["turn_values"], json!(true));
    assert_eq!(Job::parse(&job.to_json())?, job);
    let plain = Job::parse(SMALL)?;
    assert!(!plain.turn_values());
    assert_eq!(plain.to_value()["pack"]["turn_values"], json!(false));
    assert_ne!(plain, job);

    // The nodes at which the turn card is dealt are the ends of the lines
    // of the flop that lead to the turn. They do not depend on the setting.
    let nodes = job.turn_nodes();
    assert_eq!(nodes, plain.turn_nodes());
    assert!(nodes.len() >= 2, "{nodes:?}");
    let tree = job.tree();
    let dealt = tree
        .nodes()
        .iter()
        .filter(|node| matches!(node.kind(), reisko_tree::NodeKind::Chance { .. }))
        .count();
    // The other chance nodes deal the river card.
    assert!(nodes.len() < dealt, "{} of {dealt}", nodes.len());
    for node in nodes {
        let reisko_tree::NodeKind::Chance { child } = tree.nodes()[node].kind() else {
            return Err("a chance node".into());
        };
        assert_eq!(tree.nodes()[node].street(), Street::Flop);
        assert_eq!(tree.nodes()[*child].street(), Street::Turn);
    }
    Ok(())
}
