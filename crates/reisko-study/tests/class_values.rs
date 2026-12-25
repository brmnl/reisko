//! Tests of the class values of a pack that holds a sample of the flops:
//! the standard error that is stated is compared with the error that a
//! sample has against all flops of its set.

mod common;

use std::path::{Path, PathBuf};

use common::TestResult;
use reisko_cards::{Card, canonical_flops};
use reisko_job::Job;
use reisko_ranges::HandClass;
use reisko_reader::PackReader;
use reisko_store::{Key, PackInfo, PackWriter};
use reisko_study::{ClassValues, FlopSample, Library, StudyError};
use reisko_tree::Position;

/// The number of flops of the set that the samples are drawn from.
const POPULATION: usize = 45;

/// The number of flops of a sample.
const DRAWN: usize = 25;

/// The number of samples.
const SAMPLES: u64 = 40;

/// The blocks of a solved flop with their keys.
type Blocks = Vec<(Key, Vec<u8>)>;

/// Returns the job of the tests on a list of flops: narrow ranges and one
/// bet size on the flop, so that a flop solves in a moment.
fn job(flops: &[[Card; 3]]) -> Result<Job, Box<dyn std::error::Error>> {
    Ok(Job::parse(&job_text(flops))?)
}

/// Returns the text of the job of [`job`].
fn job_text(flops: &[[Card; 3]]) -> String {
    let flops: Vec<String> = flops
        .iter()
        .map(|[first, second, third]| format!("\"{first}{second}{third}\""))
        .collect();
    format!(
        r#"{{
            "schema": 1,
            "name": "sample",
            "ranges": {{
                "out_of_position": "KK+, AKs, 76s",
                "in_position": "QQ-JJ, AQs, 98s:0.5"
            }},
            "pot": 100,
            "stack": 150,
            "tree": {{
                "max_raises": 0,
                "all_in": false,
                "sizes": {{
                    "flop": {{
                        "out_of_position": {{ "bets": [0.5], "raises": [] }},
                        "in_position": {{ "bets": [0.5], "raises": [] }}
                    }},
                    "turn": {{
                        "out_of_position": {{ "bets": [], "raises": [] }},
                        "in_position": {{ "bets": [], "raises": [] }}
                    }},
                    "river": {{
                        "out_of_position": {{ "bets": [], "raises": [] }},
                        "in_position": {{ "bets": [], "raises": [] }}
                    }}
                }}
            }},
            "flops": [{}],
            "solve": {{ "target": 0.01, "max_iterations": 60 }},
            "data": {{ "license": "CC-BY-4.0", "generated_by": "Example Lab" }}
        }}"#,
        flops.join(", ")
    )
}

/// Returns the set of flops of the tests: every 39th of the 1,755
/// strategically distinct flops.
fn population() -> Vec<[Card; 3]> {
    canonical_flops()
        .iter()
        .step_by(39)
        .map(|flop| flop.cards())
        .collect()
}

/// Writes the pack of some solved flops of the set to a file of one test
/// and opens it. `picked` holds the places of the flops in the set.
fn library(
    name: &str,
    flops: &[[Card; 3]],
    solved: &[(f64, Blocks)],
    picked: &[usize],
) -> Result<Library, Box<dyn std::error::Error>> {
    let held: Vec<[Card; 3]> = picked.iter().map(|&place| flops[place]).collect();
    library_of(name, &job(&held)?, flops, solved, picked)
}

/// Writes the pack of [`library`] for a job that lists the picked flops.
fn library_of(
    name: &str,
    job: &Job,
    flops: &[[Card; 3]],
    solved: &[(f64, Blocks)],
    picked: &[usize],
) -> Result<Library, Box<dyn std::error::Error>> {
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new("0.1.0", "2026-12-24")
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), "job.json");
    for &place in picked {
        let (share, blocks) = &solved[place];
        for (key, block) in blocks {
            writer.add(*key, block.clone())?;
        }
        info = info.with_exploitability(flops[place].map(Card::id), *share);
    }
    let path: PathBuf =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("reisko-study-{name}.pack"));
    common::write(&path, &writer.finish(&info)?)?;
    Ok(Library::new(PackReader::open(&path)?)?)
}

/// Solves every flop of the set once.
fn solve(flops: &[[Card; 3]]) -> Result<Vec<(f64, Blocks)>, Box<dyn std::error::Error>> {
    let job = job(flops)?;
    let mut solved = Vec::with_capacity(flops.len());
    for &flop in flops {
        let flop = job.solve_flop(flop, 1)?;
        solved.push((flop.exploitability_share(), flop.blocks()?));
    }
    Ok(solved)
}

/// A small seeded generator for the draws of the tests.
struct Draws(u64);

impl Draws {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// Draws `count` of `from` places, each place with the same chance and
    /// no place twice, in rising order.
    fn sample(&mut self, count: usize, from: usize) -> Vec<usize> {
        let mut places: Vec<usize> = (0..from).collect();
        for done in 0..count {
            let left = u64::try_from(from - done).unwrap_or(1);
            let pick = done + usize::try_from(self.next() % left).unwrap_or(0);
            places.swap(done, pick);
        }
        places.truncate(count);
        places.sort_unstable();
        places
    }
}

/// Returns every class of a player with its value and its standard error.
fn stated(values: &ClassValues, position: Position) -> Vec<(HandClass, f64, Option<f64>)> {
    HandClass::all()
        .into_iter()
        .filter_map(|class| {
            let value = values.value(position, class)?;
            Some((class, value, values.standard_error(position, class)))
        })
        .collect()
}

#[test]
fn the_stated_error_is_the_error_of_a_sample() -> TestResult {
    let flops = population();
    assert_eq!(flops.len(), POPULATION);
    let solved = solve(&flops)?;
    let all: Vec<usize> = (0..POPULATION).collect();
    let whole = library("error-whole", &flops, &solved, &all)?;
    let complete = FlopSample::new(POPULATION, POPULATION).ok_or("a sample")?;
    let exact = whole.class_values(complete)?;
    assert_eq!(exact.flops(), POPULATION);

    // The values of all flops of the set have no sampling error, and they
    // are the values of the source of position values.
    let model = reisko_values::EquityModel::new();
    let source = whole.position_values(&model)?;
    for position in [Position::OutOfPosition, Position::InPosition] {
        let classes = stated(&exact, position);
        assert_eq!(classes.len(), 4, "{position:?}");
        for (class, value, error) in classes {
            assert_eq!(error, Some(0.0), "{class}");
            let other = source.class(position, class).ok_or("a stored value")?;
            assert!((value - other).abs() < 1e-9, "{class}: {value} {other}");
        }
        let shares: f64 = HandClass::all()
            .into_iter()
            .map(|class| exact.share(position, class))
            .sum();
        assert!((shares - 1.0).abs() < 1e-12);
        assert_eq!(exact.largest_error(position), Some(0.0));
        assert_eq!(exact.mean_error(position), Some(0.0));
    }

    // Many samples of the set. For every class of every sample: how far
    // the value is from the value of all flops, in stated standard errors.
    let distances = distances(&flops, &solved, &exact, DRAWN, "error-sample")?;
    let count = f64::from(u32::try_from(distances.len())?);
    assert!(count >= 300.0, "{count}");
    let squares = distances
        .iter()
        .map(|distance| distance * distance)
        .sum::<f64>()
        / count;
    let bias = distances.iter().sum::<f64>() / count;
    let mut sizes: Vec<f64> = distances.iter().map(|distance| distance.abs()).collect();
    sizes.sort_by(f64::total_cmp);
    let median = sizes[sizes.len() / 2];
    // With an error of the right size, about two thirds of the values are
    // within one error of the value of all flops, half of them within 0.67
    // errors and nearly all within three, and the squared distances have a
    // mean of about one. An error that is too small or too large by a
    // third fails these bounds: without the correction for a sample
    // without replacement it is too large by half.
    let within = |limit: f64| within(&distances, limit);
    assert!(
        (0.55..=0.72).contains(&within(1.0)),
        "within one error: {}",
        within(1.0)
    );
    assert!(within(2.0) >= 0.90, "within two errors: {}", within(2.0));
    assert!(within(3.0) >= 0.97, "within three errors: {}", within(3.0));
    assert!((0.60..=0.85).contains(&median), "median: {median}");
    assert!((0.75..=1.60).contains(&squares), "mean square: {squares}");
    assert!(bias.abs() < 0.25, "mean distance: {bias}");
    Ok(())
}

/// Returns the share of the distances within a number of standard errors.
fn within(distances: &[f64], limit: f64) -> f64 {
    let inside = distances
        .iter()
        .filter(|distance| distance.abs() <= limit)
        .count();
    f64::from(u32::try_from(inside).unwrap_or(0))
        / f64::from(u32::try_from(distances.len()).unwrap_or(1))
}

/// Draws 40 samples of a size from the set and returns, for every class of
/// every sample that states an error, how far its value is from the value
/// of all flops, in stated standard errors.
fn distances(
    flops: &[[Card; 3]],
    solved: &[(f64, Blocks)],
    exact: &ClassValues,
    drawn: usize,
    name: &str,
) -> Result<Vec<f64>, Box<dyn std::error::Error>> {
    let sample = FlopSample::new(drawn, POPULATION).ok_or("a sample")?;
    let mut source = Draws(161);
    let mut distances = Vec::new();
    for _ in 0..SAMPLES {
        let picked = source.sample(drawn, POPULATION);
        let part = library(name, flops, solved, &picked)?;
        let found = part.class_values(sample)?;
        assert_eq!(found.flops(), drawn);
        for position in [Position::OutOfPosition, Position::InPosition] {
            for (class, value, error) in stated(&found, position) {
                let Some(error) = error else {
                    // The sample shows no spread for the class.
                    assert!(found.unstated(position).contains(&class));
                    continue;
                };
                let truth = exact.value(position, class).ok_or("the value")?;
                // An error of 0 is the error of a sample that holds every
                // flop, and of no other one.
                assert!(error > 0.0, "{class}");
                distances.push((value - truth) / error);
            }
            if let Some(largest) = found.largest_error(position) {
                let mean = found.mean_error(position).ok_or("an error")?;
                assert!(mean > 0.0 && mean <= largest);
            }
        }
    }
    Ok(distances)
}

#[test]
fn the_error_of_a_small_sample_is_too_small() -> TestResult {
    // The shares of the class values within one, two and three stated
    // errors of the value of all 45 flops, for 40 samples of each size. A
    // normal error gives 68, 95 and 99.7 percent. From 10 flops on the
    // stated error is of about the right size, and below it is too small:
    // that is where `FlopSample::RELIABLE` draws its line.
    let flops = population();
    let solved = solve(&flops)?;
    let all: Vec<usize> = (0..POPULATION).collect();
    let whole = library("small-whole", &flops, &solved, &all)?;
    let exact = whole.class_values(FlopSample::new(POPULATION, POPULATION).ok_or("a sample")?)?;
    let mut table = Vec::new();
    for drawn in [10, 5, 2] {
        let distances = distances(&flops, &solved, &exact, drawn, "small-sample")?;
        let shares = [1.0, 2.0, 3.0].map(|limit| (within(&distances, limit) * 100.0).round());
        table.push((drawn, distances.len(), shares));
    }
    // What was measured: 66, 90 and 96 percent with 10 flops, 60, 82 and
    // 92 percent with 5, and 38, 55 and 63 percent with 2. The test of the
    // sample of 25 flops has 63, 93 and 99 percent. The pins leave three
    // points to each side.
    let pinned = [
        (10, [66.0, 90.0, 96.0]),
        (5, [60.0, 82.0, 92.0]),
        (2, [38.0, 55.0, 63.0]),
    ];
    for ((drawn, count, shares), (expected, pins)) in table.iter().zip(pinned) {
        assert_eq!((*drawn, *count), (expected, 320));
        for (share, pin) in shares.iter().zip(pins) {
            assert!((share - pin).abs() <= 3.0, "{drawn} flops: {shares:?}");
        }
    }
    assert_eq!(FlopSample::RELIABLE, 10);
    for (drawn, small) in [(25, false), (10, false), (9, true), (2, true), (1, true)] {
        let sample = FlopSample::new(drawn, POPULATION).ok_or("a sample")?;
        assert_eq!(sample.is_small(), small, "{drawn}");
    }
    // A sample that holds every flop is not small, whatever its size.
    assert!(!FlopSample::new(3, 3).ok_or("a sample")?.is_small());
    Ok(())
}

#[test]
fn a_sample_is_read_as_what_it_is() -> TestResult {
    let flops: Vec<[Card; 3]> = population().into_iter().take(3).collect();
    let solved = solve(&flops)?;
    let part = library("shape", &flops, &solved, &[0, 1, 2])?;
    // The pack holds three flops: a sample of two cannot be it.
    let two = FlopSample::new(2, 10).ok_or("a sample")?;
    assert!(matches!(
        part.class_values(two),
        Err(StudyError::Sample { held: 3, drawn: 2 })
    ));
    // A sample of five flops of which the pack holds three: the two that
    // are missing count without weight. They are a part of the number of
    // flops, so the error is smaller than that of three flops of five by
    // the factor of the formula.
    let three = part.class_values(FlopSample::new(3, 5).ok_or("a sample")?)?;
    let five = part.class_values(FlopSample::new(5, 5).ok_or("a sample")?)?;
    let four = part.class_values(FlopSample::new(4, 5).ok_or("a sample")?)?;
    let aces = "AA".parse::<HandClass>()?;
    let position = Position::OutOfPosition;
    assert_eq!(three.value(position, aces), five.value(position, aces));
    assert_eq!(five.standard_error(position, aces), Some(0.0));
    let (of_three, of_four) = (
        three.standard_error(position, aces).ok_or("an error")?,
        four.standard_error(position, aces).ok_or("an error")?,
    );
    let expected = f64::sqrt((1.0 - 0.8) * (4.0 / 3.0) / ((1.0 - 0.6) * (3.0 / 2.0)));
    assert!((of_four / of_three - expected).abs() < 1e-12);
    // A class with hands on one flop of the sample only has a value and no
    // error: the pack holds one flop of a sample of two. An error of 0
    // would say that the value is that of all flops.
    let lonely = library("shape-lonely", &flops, &solved, &[0])?;
    let seen_once = lonely.class_values(FlopSample::new(2, 45).ok_or("a sample")?)?;
    assert!(seen_once.value(position, aces).is_some());
    assert_eq!(seen_once.standard_error(position, aces), None);
    assert_eq!(seen_once.unstated(position).len(), 4);
    assert!(seen_once.unstated(position).contains(&aces));
    assert_eq!(seen_once.largest_error(position), None);
    // With the second flop, the classes have an error, and none is 0.
    let pair = library("shape-pair", &flops, &solved, &[0, 1])?;
    let seen_twice = pair.class_values(FlopSample::new(2, 45).ok_or("a sample")?)?;
    assert!(
        seen_twice
            .standard_error(position, aces)
            .is_some_and(|error| error > 0.0)
    );
    assert_eq!(seen_twice.unstated(position), Vec::<HandClass>::new());
    assert_eq!(three.unstated(position), Vec::<HandClass>::new());
    assert_eq!(five.unstated(position), Vec::<HandClass>::new());
    // One flop of several has a value and no error.
    let one = library("shape-one", &flops, &solved, &[1])?;
    let alone = one.class_values(FlopSample::new(1, 5).ok_or("a sample")?)?;
    assert!(alone.value(position, aces).is_some());
    assert_eq!(alone.standard_error(position, aces), None);
    assert_eq!(alone.largest_error(position), None);
    assert_eq!(alone.mean_error(position), None);
    assert_eq!(alone.unstated(position).len(), 4);
    assert_eq!((alone.pot(), alone.stack()), (100.0, 150.0));
    assert_eq!(alone.sample().drawn(), 1);
    Ok(())
}

/// Returns the job of a class without spread on a list of flops: aces
/// against twos, with no bet on any street. On a flop with two aces the
/// twos lose every showdown.
fn job_without_bets(flops: &[[Card; 3]]) -> Result<Job, Box<dyn std::error::Error>> {
    let text = job_text(flops)
        .replace("\"KK+, AKs, 76s\"", "\"AA\"")
        .replace("\"QQ-JJ, AQs, 98s:0.5\"", "\"22\"")
        .replace("\"bets\": [0.5]", "\"bets\": []");
    assert!(!text.contains("0.5"), "{text}");
    Ok(Job::parse(&text)?)
}

#[test]
fn a_class_with_the_same_value_on_every_flop_of_a_sample_has_no_error() -> TestResult {
    // Three flops with two aces and a card from six up: the two other
    // aces are four of a kind, and a pair of twos does not beat or tie
    // them. With a three, a four or a five on the flop, a two could still
    // make a straight flush.
    let flops: Vec<[Card; 3]> = canonical_flops()
        .iter()
        .map(|flop| flop.cards())
        .filter(|cards| {
            let text = cards.map(|card| card.to_string()).concat();
            text.matches('A').count() == 2 && !text.contains(['2', '3', '4', '5'])
        })
        .take(3)
        .collect();
    assert_eq!(flops.len(), 3);
    let whole = job_without_bets(&flops)?;
    let mut solved = Vec::new();
    for &flop in &flops {
        let flop = whole.solve_flop(flop, 1)?;
        solved.push((flop.exploitability_share(), flop.blocks()?));
    }
    let (aces, twos) = ("AA".parse::<HandClass>()?, "22".parse::<HandClass>()?);
    let (first, second) = (Position::OutOfPosition, Position::InPosition);

    // Two of the three flops as a sample of two of 45: the twos are worth
    // nothing on both. The formula of the error gives 0 for them, and that
    // would say that they are worth nothing on all 45 flops. The sample
    // shows no spread, so no error is stated, and the class is named.
    let held = job_without_bets(&flops[..2])?;
    let pair = library_of("same-pair", &held, &flops, &solved, &[0, 1])?;
    let sample = pair.class_values(FlopSample::new(2, 45).ok_or("a sample")?)?;
    assert_eq!(sample.flops(), 2);
    assert_eq!(sample.value(second, twos), Some(0.0));
    assert_eq!(sample.standard_error(second, twos), None);
    assert_eq!(sample.unstated(second), [twos]);
    assert_eq!(sample.largest_error(second), None);
    assert_eq!(sample.mean_error(second), None);
    // No error of a sample that leaves flops out is 0.
    let error = sample.standard_error(first, aces);
    assert!(error.is_none_or(|error| error > 0.0), "{error:?}");
    assert_eq!(error.is_none(), sample.unstated(first) == [aces]);

    // All three flops as a sample that holds its set: the error is 0, and
    // every class has it.
    let all = library_of("same-all", &whole, &flops, &solved, &[0, 1, 2])?;
    let exact = all.class_values(FlopSample::new(3, 3).ok_or("a sample")?)?;
    assert_eq!(exact.value(second, twos), Some(0.0));
    assert_eq!(exact.standard_error(second, twos), Some(0.0));
    assert_eq!(exact.standard_error(first, aces), Some(0.0));
    assert_eq!(exact.unstated(second), Vec::<HandClass>::new());
    Ok(())
}
