//! A test of the line of the equity model against solved flops of two
//! players: the numbers that the documentation of the model and decision
//! record 0028 state.

mod common;

use common::TestResult;
use reisko_cards::Card;
use reisko_job::Job;
use reisko_ranges::HandClass;
use reisko_reader::PackReader;
use reisko_store::{PackInfo, PackWriter};
use reisko_study::{ClassValues, FlopSample, Library};
use reisko_tree::Position;
use reisko_values::EquityModel;

/// The job of the test: a raise of the button and a call of the big blind,
/// with every hand class in both ranges.
const JOB: &str = include_str!("data/job-realization.json");

/// The streets and the players of the bet sizes of a job.
const STREETS: [&str; 3] = ["flop", "turn", "river"];
const PLAYERS: [&str; 2] = ["out_of_position", "in_position"];

/// Returns the job with another stack. `swapped` gives the range of the
/// raiser to the player out of position. Without `bets` no player can bet,
/// and the value of a hand is its share of the pot at a showdown.
fn job_text(stack: u32, swapped: bool, bets: bool) -> Result<String, Box<dyn std::error::Error>> {
    let mut job: serde_json::Value = serde_json::from_str(JOB)?;
    job["stack"] = stack.into();
    if swapped {
        let caller = job["ranges"]["out_of_position"].take();
        job["ranges"]["out_of_position"] = job["ranges"]["in_position"].take();
        job["ranges"]["in_position"] = caller;
        job["tree"]["previous_aggressor"] = "out_of_position".into();
    }
    if !bets {
        for street in STREETS {
            for player in PLAYERS {
                job["tree"]["sizes"][street][player]["bets"] = serde_json::json!([]);
            }
        }
    }
    Ok(job.to_string())
}

/// Solves a job as the command `generate` does, writes its pack and reads
/// the value of every hand class of both players at the start of the flop.
fn solved(
    name: &str,
    text: &str,
    threads: usize,
) -> Result<(Job, ClassValues), Box<dyn std::error::Error>> {
    let job = Job::parse(text)?;
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new("0.1.0", "2026-12-26")
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), "job-realization.json");
    for &flop in job.flops() {
        let solved = job.solve_flop(flop, threads)?;
        if solved.exploitability_share() > 0.01 {
            return Err(format!("the flop {flop:?} missed its target").into());
        }
        info = info.with_exploitability(flop.map(Card::id), solved.exploitability_share());
        for (key, block) in solved.blocks()? {
            writer.add(key, block)?;
        }
    }
    let path = common::path(name);
    common::write(&path, &writer.finish(&info)?)?;
    let library = Library::new(PackReader::open(&path)?)?;
    let sample = FlopSample::new(job.flops().len(), 1_755).ok_or("a sample")?;
    let values = library.class_values(sample)?;
    Ok((job, values))
}

/// How far the solved shares of the hand classes of a range are from the
/// line of a model and from the showdown shares, as mean distances in pots.
/// A class counts with the number of its hands.
struct Distances {
    on_line: f64,
    showdown: f64,
}

/// Compares the line of a model in its form for two players with the
/// solved values of a player, over the hand classes that the range of the
/// job holds with more than the smallest weight.
fn distances(
    model: &EquityModel,
    job: &Job,
    position: Position,
    with_bets: &ClassValues,
    without: &ClassValues,
) -> Option<Distances> {
    let pot = with_bets.pot();
    let stack_to_pot = with_bets.stack() / pot;
    let place = usize::from(position == Position::InPosition);
    let (mut on_line, mut showdown, mut hands) = (0.0, 0.0, 0.0);
    for class in HandClass::all() {
        if job.range(position).weight(*class.combos().first()?) < 0.001 {
            continue;
        }
        let share = without.value(position, class)? / pot;
        let solved = with_bets.value(position, class)? / pot;
        let line = model.realized_share(share, 2, place, stack_to_pot)?;
        let count = f64::from(u8::try_from(class.combo_count()).ok()?);
        on_line += count * (line - solved).abs();
        showdown += count * (share - solved).abs();
        hands += count;
    }
    Some(Distances {
        on_line: on_line / hands,
        showdown: showdown / hands,
    })
}

/// Solves the job of a spot with and without bets and returns the
/// distances of both players, first the player out of position. The pot is
/// 550 chips. `swapped` puts the raiser out of position.
fn spot(
    name: &str,
    stack: u32,
    swapped: bool,
) -> Result<[Distances; 2], Box<dyn std::error::Error>> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let model = EquityModel::new();
    let with_bets = job_text(stack, swapped, true)?;
    let without = job_text(stack, swapped, false)?;
    let (job, with_bets) = solved(&format!("realization-{name}-bets"), &with_bets, threads)?;
    let (_, without) = solved(&format!("realization-{name}-showdown"), &without, threads)?;
    let of = |position: Position| {
        distances(&model, &job, position, &with_bets, &without).ok_or("a value for every class")
    };
    Ok([of(Position::OutOfPosition)?, of(Position::InPosition)?])
}

/// How far a distance may be from the number that the documentation
/// states.
const TOLERANCE: f64 = 0.01;

/// Checks the distances of a spot against the documented ones: for both
/// players the distance on the line and the distance of the showdown
/// shares. The line is closer to the solved values than the showdown
/// shares are, and both numbers are the documented ones.
fn check(found: &[Distances; 2], documented: [(f64, f64); 2]) {
    for (found, (on_line, showdown)) in found.iter().zip(documented) {
        assert!(found.on_line < found.showdown);
        assert!((found.on_line - on_line).abs() <= TOLERANCE);
        assert!((found.showdown - showdown).abs() <= TOLERANCE);
    }
}

/// The text of the distances of a spot.
fn text(found: &[Distances; 2]) -> String {
    format!(
        "out of position: on the line {:.4}, showdown shares {:.4}; in position: {:.4}, {:.4}",
        found[0].on_line, found[0].showdown, found[1].on_line, found[1].showdown
    )
}

// The three tests below are the three spots of the reference of decision
// record 0028. Each solves six flops with and six without bets.

#[test]
#[ignore = "solves 12 flops of two players with all hands: minutes"]
fn the_line_is_closer_to_solved_flops_than_the_showdown_share_with_a_deep_stack() -> TestResult {
    // The big blind called a raise of the button: 17.73 pots behind.
    let found = spot("caller-out-17", 9_750, false)?;
    println!("{}", text(&found));
    check(&found, [(0.097, 0.135), (0.088, 0.123)]);
    Ok(())
}

#[test]
#[ignore = "solves 12 flops of two players with all hands: minutes"]
fn the_line_is_closer_to_solved_flops_than_the_showdown_share_with_a_short_stack() -> TestResult {
    // The same ranges with one pot behind.
    let found = spot("caller-out-1", 550, false)?;
    println!("{}", text(&found));
    check(&found, [(0.053, 0.078), (0.057, 0.085)]);
    Ok(())
}

#[test]
#[ignore = "solves 12 flops of two players with all hands: minutes"]
fn the_line_is_closer_to_solved_flops_than_the_showdown_share_for_a_raiser_out_of_position()
-> TestResult {
    // The ranges change seats: the raiser acts first after the flop.
    let found = spot("raiser-out-17", 9_750, true)?;
    println!("{}", text(&found));
    check(&found, [(0.130, 0.166), (0.106, 0.120)]);
    Ok(())
}
