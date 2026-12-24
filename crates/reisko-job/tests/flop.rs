//! Tests of the solve of a flop of a job: its tables against the solver, its
//! blocks against the tables, and its errors.

use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_job::{FlopError, Job, JobError, SolvedFlop};
use reisko_postflop::{PostflopError, Solver};
use reisko_store::{BlockKind, FrequencyBlock, HANDS_PER_FLOP, Precision, ValueBlock, hand_index};
use reisko_tree::{NodeKind, Street};
use serde_json::{Value, json};

/// The result of a test or a helper that can fail in several ways.
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// A job with few hands, a small tree and three flops: one with three
/// suits, one with a pair and one with one suit. The solve of a flop stops
/// after 4 iterations at the latest.
fn job_value() -> Value {
    let none = json!({ "bets": [], "raises": [] });
    let flop = json!({ "bets": [0.5], "raises": [] });
    json!({
        "schema": 1,
        "name": "flop",
        "ranges": { "out_of_position": "KK+, AKs, 76s", "in_position": "QQ-JJ, AQs, 98s" },
        "pot": 100,
        "stack": 150,
        "rake": { "rate": 0.05, "cap": 4 },
        "tree": {
            "max_raises": 0,
            "sizes": {
                "flop": { "out_of_position": flop, "in_position": flop },
                "turn": { "out_of_position": none, "in_position": none },
                "river": { "out_of_position": none, "in_position": none }
            }
        },
        "flops": ["Ks 7d 4c", "8h 8d 3c", "Ts 9s 2s"],
        "solve": { "target": 0.005, "max_iterations": 4 },
        "pack": { "frequency_bits": 8, "value_bits": 16 },
        "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
    })
}

fn job() -> TestResult<Job> {
    Ok(Job::parse(&job_value().to_string())?)
}

/// Returns the job with one field of an object replaced.
fn job_with(object: &str, field: &str, value: Value) -> TestResult<Job> {
    let mut job = job_value();
    job[object][field] = value;
    Ok(Job::parse(&job.to_string())?)
}

fn cards<const N: usize>(names: [&str; N]) -> TestResult<[Card; N]> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

/// Checks the tables of a solved flop against a solver that is run here in
/// the same way.
fn check_against_the_solver(job: &Job, flop: [Card; 3], solved: &SolvedFlop) -> TestResult {
    let mut reference =
        Solver::with_memory_limit(job.subgame(flop)?, Discount::dcfr(), job.memory_limit())?;
    let report = reference.solve(&job.solve_options());
    assert_eq!(solved.flop(), flop);
    assert_eq!(solved.iterations(), report.iterations());
    assert_eq!(
        solved.exploitability_share().to_bits(),
        report.exploitability_share().to_bits()
    );
    assert_eq!(solved.converged(), report.converged());

    let ids = flop.map(Card::id);
    let subgame = reference.subgame();
    let mut tables = solved.tables().iter();
    for (id, node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision { player, .. } = node.kind() else {
            continue;
        };
        if node.street() != Street::Flop {
            continue;
        }
        let table = tables.next().ok_or("a table for every decision")?;
        let strategy = reference.strategy(id).ok_or("a strategy")?;
        let values = reference.action_values(id).ok_or("values")?;
        assert_eq!(usize::try_from(table.node())?, id);
        assert_eq!(table.actions(), strategy.actions());
        let actions = table.actions().len();
        assert_eq!(table.frequencies().len(), HANDS_PER_FLOP * actions);
        assert_eq!(table.values().len(), HANDS_PER_FLOP * actions);

        // A hand of the range has the numbers of the solver.
        let mut in_range = vec![false; HANDS_PER_FLOP];
        for (hand, held) in subgame.hands(*player).iter().enumerate() {
            let place = hand_index(ids, held.map(Card::id)).ok_or("a hand off the flop")?;
            in_range[place] = true;
            assert_eq!(
                table.hand_frequencies(place),
                strategy.hand(hand).as_deref()
            );
            assert_eq!(table.hand_values(place), values.hand(hand).as_deref());
        }
        // Every other hand plays all actions equally often for the value 0.
        let uniform = 1.0 / f64::from(u32::try_from(actions)?);
        for place in (0..HANDS_PER_FLOP).filter(|place| !in_range[*place]) {
            let frequencies = table.hand_frequencies(place).ok_or("a row")?;
            assert_eq!(frequencies, vec![uniform; actions]);
            let worth = table.hand_values(place).ok_or("a row")?;
            assert_eq!(worth, vec![0.0; actions]);
        }
        assert_eq!(table.hand_frequencies(HANDS_PER_FLOP), None);
        assert_eq!(table.hand_values(HANDS_PER_FLOP), None);
    }
    assert!(tables.next().is_none(), "a table that is not a decision");
    Ok(())
}

/// Checks the blocks of a solved flop against its tables.
fn check_the_blocks(job: &Job, solved: &SolvedFlop) -> TestResult {
    let blocks = solved.blocks()?;
    assert_eq!(blocks.len(), 2 * solved.tables().len());
    assert!(blocks.windows(2).all(|pair| pair[0].0 < pair[1].0));
    let ids = solved.flop().map(Card::id);
    for (table, pair) in solved.tables().iter().zip(blocks.chunks(2)) {
        let [(first, frequencies), (second, values)] = pair else {
            return Err("two blocks for every decision".into());
        };
        let actions = table.actions().len();
        assert_eq!(
            (first.flop(), first.node(), first.kind()),
            (ids, table.node(), BlockKind::FREQUENCIES)
        );
        assert_eq!(
            (second.flop(), second.node(), second.kind()),
            (ids, table.node(), BlockKind::VALUES)
        );

        let block = FrequencyBlock::parse(frequencies)?;
        assert_eq!(block.precision(), job.frequency_precision());
        assert_eq!((block.actions(), block.hands()), (actions, HANDS_PER_FLOP));
        let bound = job.frequency_precision().frequency_error(actions);
        for (stored, exact) in block.decode()?.iter().zip(table.frequencies()) {
            assert!((stored - exact).abs() <= bound + 1e-12);
        }

        let block = ValueBlock::parse(values)?;
        assert_eq!(block.precision(), job.value_precision());
        assert_eq!((block.columns(), block.hands()), (actions, HANDS_PER_FLOP));
        let low = table.values().iter().copied().fold(f64::INFINITY, f64::min);
        let high = table
            .values()
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let bound = job.value_precision().value_error() * (high - low);
        for (stored, exact) in block.decode()?.iter().zip(table.values()) {
            assert!((stored - exact).abs() <= bound + 1e-9);
        }
    }
    Ok(())
}

#[test]
fn the_tables_are_those_of_the_solver_and_the_blocks_hold_them() -> TestResult {
    let job = job()?;
    assert_eq!(job.frequency_precision(), Precision::Bits8);
    assert_eq!(job.value_precision(), Precision::Bits16);
    for &flop in job.flops() {
        let solved = job.solve_flop(flop, 1)?;
        // The first decision of each player, and the answers of each
        // player to a bet and to an all-in.
        assert_eq!(solved.tables().len(), 6);
        check_against_the_solver(&job, flop, &solved)?;
        check_the_blocks(&job, &solved)?;
    }
    Ok(())
}

#[test]
fn the_precision_of_the_blocks_is_that_of_the_job() -> TestResult {
    let job = job_with("pack", "frequency_bits", json!(16))?;
    let job = Job::parse(&{
        let mut value = job.to_value();
        value["pack"]["value_bits"] = json!(8);
        value.to_string()
    })?;
    assert_eq!(job.frequency_precision(), Precision::Bits16);
    assert_eq!(job.value_precision(), Precision::Bits8);
    let solved = job.solve_flop(job.flops()[2], 1)?;
    check_the_blocks(&job, &solved)
}

#[test]
fn the_result_does_not_depend_on_the_number_of_threads() -> TestResult {
    let job = job()?;
    let flop = job.flops()[2];
    let one = job.solve_flop(flop, 1)?;
    // A number of 0 counts as 1.
    assert_eq!(job.solve_flop(flop, 0)?, one);
    let three = job.solve_flop(flop, 3)?;
    assert_eq!(three, one);
    assert_eq!(three.blocks()?, one.blocks()?);
    Ok(())
}

#[test]
fn a_flop_is_solved_in_its_canonical_form() -> TestResult {
    let job = job()?;
    let canonical = job.flops()[2];
    let solved = job.solve_flop(cards(["2d", "Td", "9d"])?, 1)?;
    assert_eq!(solved.flop(), canonical);
    assert_eq!(solved, job.solve_flop(canonical, 1)?);
    Ok(())
}

#[test]
fn the_solve_stops_at_the_target_or_at_the_iteration_limit() -> TestResult {
    // The flop of one suit reaches the target of the job.
    let job = job_with("solve", "max_iterations", json!(200))?;
    let reached = job.solve_flop(job.flops()[2], 1)?;
    assert!(reached.converged());
    assert!(reached.exploitability_share() <= 0.005);
    assert!(reached.iterations() < 200);

    // Two iterations are not enough for it.
    let job = job_with("solve", "max_iterations", json!(2))?;
    let stopped = job.solve_flop(job.flops()[2], 1)?;
    assert!(!stopped.converged());
    assert_eq!(stopped.iterations(), 2);
    assert!(stopped.exploitability_share() > 0.005);
    Ok(())
}

#[test]
fn a_solve_above_the_memory_limit_is_refused() -> TestResult {
    let job = job_with("solve", "memory_limit", json!(20_000))?;
    let flop = job.flops()[0];
    let needed = job.subgame(flop)?.memory_bytes();
    assert!(needed > 20_000);
    assert_eq!(
        job.solve_flop(flop, 1),
        Err(FlopError::Solver(PostflopError::MemoryLimit {
            needed,
            limit: 20_000
        }))
    );
    Ok(())
}

#[test]
fn a_flop_without_hands_of_a_range_is_refused() -> TestResult {
    // Three aces and three kings leave no hand of two aces or two kings.
    let job = job_with("ranges", "out_of_position", json!("AA"))?;
    let error = job.solve_flop(cards(["As", "Ah", "Ad"])?, 1);
    let Err(FlopError::Subgame(JobError::Field { field, reason })) = error else {
        return Err(format!("another result: {error:?}").into());
    };
    assert_eq!(field, "ranges.out_of_position");
    assert!(reason.contains("on the flop"), "{reason}");
    Ok(())
}
