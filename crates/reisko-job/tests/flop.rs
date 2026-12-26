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
fn the_solve_checks_at_the_interval_of_the_job() -> TestResult {
    // The predicted checks are at multiples of 10 iterations.
    let job = job_with("solve", "max_iterations", json!(200))?;
    let flop = job.flops()[2];
    let predicted = job.solve_flop(flop, 1)?;
    assert!(predicted.converged());
    assert!(predicted.iterations() > 0 && predicted.iterations() % 10 == 0);

    // A check after every iteration ends the solve at the first iteration
    // that reaches the target. On this flop that is between two multiples
    // of 10, so the solve ends earlier and with other numbers.
    let mut value = job_value();
    value["solve"] = json!({ "target": 0.005, "max_iterations": 200, "check_interval": 1 });
    let every = Job::parse(&value.to_string())?;
    let first = every.solve_flop(flop, 1)?;
    assert!(first.converged());
    assert!(first.exploitability_share() <= 0.005);
    assert!(first.iterations() > 1 && first.iterations() % 10 != 0);
    assert!(first.iterations() < predicted.iterations());
    assert_ne!(first.tables(), predicted.tables());
    check_against_the_solver(&every, flop, &first)?;
    // One iteration less is not enough.
    value["solve"]["max_iterations"] = json!(first.iterations() - 1);
    let short = Job::parse(&value.to_string())?.solve_flop(flop, 1)?;
    assert!(!short.converged());
    assert_eq!(short.iterations(), first.iterations() - 1);

    for interval in [3_u64, 7, 10] {
        value["solve"] = json!({
            "target": 0.005, "max_iterations": 200, "check_interval": interval
        });
        let job = Job::parse(&value.to_string())?;
        let solved = job.solve_flop(flop, 2)?;
        // The solve ends at a multiple of the interval, not before the
        // target is first reached, and with the numbers of a solver that
        // checks at that interval.
        assert!(solved.converged(), "{interval}");
        assert_eq!(solved.iterations() % interval, 0, "{interval}");
        assert!(solved.iterations() >= first.iterations(), "{interval}");
        check_against_the_solver(&job, flop, &solved)?;
        if interval == 10 {
            // The predicted checks are some of the checks of this
            // schedule, so they do not end the solve earlier. Here both
            // end it at the same iteration, with the same numbers.
            assert_eq!(solved, predicted);
        }
    }

    // An interval above the limit: the solve runs to the limit and is
    // checked there.
    let limit = first.iterations() + 1;
    value["solve"] = json!({
        "target": 0.005, "max_iterations": limit, "check_interval": limit + 1
    });
    let solved = Job::parse(&value.to_string())?.solve_flop(flop, 1)?;
    assert_eq!(solved.iterations(), limit);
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

#[test]
fn the_values_at_the_start_of_the_turn_are_the_best_responses_of_the_solver() -> TestResult {
    use reisko_store::{TURN_CARDS, TURN_VALUE_COLUMNS, turn_index};
    use reisko_tree::Position;

    // Without the setting a solved flop has no such values, and its blocks
    // are those of its decisions.
    let plain = job()?;
    let flop = cards(["4c", "7d", "Kh"])?;
    let without = plain.solve_flop(flop, 1)?;
    assert_eq!(without.turn_values(), []);
    assert_eq!(without.blocks()?.len(), 2 * without.tables().len());

    let job = job_with("pack", "turn_values", json!(true))?;
    let solved = job.solve_flop(flop, 1)?;
    // The decisions are the same with the setting.
    assert_eq!(solved.tables(), without.tables());
    let nodes = job.turn_nodes();
    assert_eq!(solved.turn_values().len(), nodes.len());
    assert!(nodes.len() >= 2);

    // A solver that is run here in the same way gives the values.
    let mut reference =
        Solver::with_memory_limit(job.subgame(flop)?, Discount::dcfr(), job.memory_limit())?;
    reference.solve(&job.solve_options());
    let subgame = reference.subgame();
    let ids = flop.map(Card::id);
    let mut compared = 0;
    for (table, dealt_at) in solved.turn_values().iter().zip(&nodes) {
        assert_eq!(usize::try_from(table.node())?, *dealt_at);
        assert_eq!(table.values().len(), HANDS_PER_FLOP * TURN_VALUE_COLUMNS);
        let NodeKind::Chance { child } = subgame.tree().nodes()[*dealt_at].kind() else {
            return Err("the turn card is dealt at a chance node".into());
        };
        let start = &subgame.tree().nodes()[*child];
        let mut written = vec![false; table.values().len()];
        for (side, player) in [Position::OutOfPosition, Position::InPosition]
            .into_iter()
            .enumerate()
        {
            // The chips that the player put in on the flop count back in.
            let before = f64::from(start.invested(player));
            for turn in (0..52).filter_map(Card::from_id) {
                let Some(column) = turn_index(ids, turn.id()) else {
                    assert!(flop.contains(&turn));
                    continue;
                };
                let values = reference
                    .best_response_hand_values_at(*child, &[turn], player)
                    .ok_or("the solver has the values")?;
                for (hand, value) in subgame.hands(player).iter().zip(values) {
                    let row = hand_index(ids, hand.map(Card::id)).ok_or("a hand")?;
                    let place = row * TURN_VALUE_COLUMNS + side * TURN_CARDS + column;
                    let stored = table.hand_values(row).ok_or("a row")?[side * TURN_CARDS + column];
                    if hand.contains(&turn) {
                        // A hand that holds the turn card has no value.
                        assert_eq!(stored.to_bits(), 0.0_f64.to_bits());
                        continue;
                    }
                    assert_eq!(stored.to_bits(), (value + before).to_bits());
                    written[place] = true;
                    compared += 1;
                }
            }
        }
        // Every other number is that of a hand outside the range: 0.
        for (place, value) in table.values().iter().enumerate() {
            if !written[place] {
                assert_eq!(value.to_bits(), 0.0_f64.to_bits(), "{place}");
            }
        }
        assert!(table.hand_values(HANDS_PER_FLOP).is_none());
    }
    assert!(compared > 1_000, "{compared}");
    // A best response value is not the same for all hands and lines.
    let all: Vec<f64> = solved
        .turn_values()
        .iter()
        .flat_map(|table| table.values().iter().copied())
        .filter(|value| *value != 0.0)
        .collect();
    assert!(all.iter().any(|value| (value - all[0]).abs() > 1.0));

    // The blocks: those of the decisions, then one of the new kind for
    // every line to the turn, with the precision of the values of the job.
    let blocks = solved.blocks()?;
    assert_eq!(blocks.len(), 2 * solved.tables().len() + nodes.len());
    assert_eq!(blocks[..2 * solved.tables().len()], without.blocks()?[..]);
    for ((key, bytes), table) in blocks[2 * solved.tables().len()..]
        .iter()
        .zip(solved.turn_values())
    {
        assert_eq!(key.kind(), BlockKind::TURN_VALUES);
        assert_eq!((key.flop(), key.node()), (ids, table.node()));
        let block = ValueBlock::parse(bytes)?;
        assert_eq!(block.columns(), TURN_VALUE_COLUMNS);
        assert_eq!(block.hands(), HANDS_PER_FLOP);
        assert_eq!(block.precision(), Precision::Bits16);
        let low = table.values().iter().copied().fold(f64::INFINITY, f64::min);
        let high = table
            .values()
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let bound = Precision::Bits16.value_error() * (high - low) * 1.000_001;
        for (decoded, written) in block.decode()?.iter().zip(table.values()) {
            assert!((decoded - written).abs() <= bound);
        }
    }
    Ok(())
}
