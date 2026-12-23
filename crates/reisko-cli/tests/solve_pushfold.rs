//! Tests of `reisko solve pushfold`. They run the built command.

mod common;

use common::{TestResult, combos, list, number, numbers, reisko, shape, solve, text};
use serde_json::{Value, json};

/// Returns the share of all 1,326 hands with which a decision takes its
/// action, from the frequencies of the 169 hand classes.
fn share(result: &Value, decision: usize) -> TestResult<f64> {
    let frequencies = numbers(result, &format!("/decisions/{decision}/frequencies"))?;
    let hands = list(result, "/hands")?;
    if frequencies.len() != hands.len() {
        return Err("one frequency per hand class is expected".into());
    }
    let mut total = 0.0;
    for (frequency, hand) in frequencies.iter().zip(hands) {
        total += frequency * combos(hand.as_str().ok_or("a hand class is a text")?);
    }
    Ok(total / 1_326.0)
}

/// Returns the frequency of a hand class at a decision.
fn frequency(result: &Value, decision: usize, class: &str) -> TestResult<f64> {
    let hands = list(result, "/hands")?;
    let index = hands
        .iter()
        .position(|hand| hand.as_str() == Some(class))
        .ok_or("the hand class is listed")?;
    let pointer = format!("/decisions/{decision}/frequencies/{index}");
    number(result, &pointer)
}

#[test]
fn heads_up_with_ten_big_blinds_matches_the_known_equilibrium() -> TestResult {
    let result = solve("pushfold --stacks 10,10")?;

    assert_eq!(result["schema"], json!(1));
    assert_eq!(result["kind"], json!("pushfold"));
    assert_eq!(
        result["settings"],
        json!({
            "stacks": [10.0, 10.0],
            "small_blind": 0.5,
            "big_blind": 1.0,
            "ante": 0.0,
            "payouts": null,
            "other_stacks": [],
            "target": 1e-6,
            "max_iterations": 10_000,
            "deals": null,
            "seed": null,
        })
    );

    // The first seat, the small blind, moves all-in or folds. The second
    // seat calls or folds.
    let decisions = list(&result, "/decisions")?;
    assert_eq!(decisions.len(), 2);
    assert_eq!(decisions[0]["seat"], json!(0));
    assert_eq!(decisions[0]["all_in"], json!([]));
    assert_eq!(decisions[0]["action"], json!("all_in"));
    assert_eq!(decisions[1]["seat"], json!(1));
    assert_eq!(decisions[1]["all_in"], json!([0]));
    assert_eq!(decisions[1]["action"], json!("call"));

    // The equilibrium of this game is known: the small blind moves all-in
    // with about 58.3 percent of the hands, the big blind calls with about
    // 37.4 percent, and the small blind ends with about 9.9546 chips.
    assert!((share(&result, 0)? - 0.583).abs() < 0.003);
    assert!((share(&result, 1)? - 0.374).abs() < 0.003);
    let values = numbers(&result, "/report/values")?;
    assert!((values[0] - 9.9546).abs() < 1e-3);
    assert!((values[0] + values[1] - 20.0).abs() < 1e-9);

    assert_eq!(list(&result, "/hands")?.len(), 169);
    assert_eq!(text(&result, "/hands/0")?, "AA");
    assert_eq!(text(&result, "/hands/168")?, "22");
    assert!(frequency(&result, 0, "AA")? > 0.99);
    assert!(frequency(&result, 1, "AA")? > 0.99);
    assert!(frequency(&result, 0, "32o")? < 0.01);
    assert!(frequency(&result, 1, "32o")? < 0.01);

    // The report states what was reached. The exploitability is the mean
    // of the two gains, and the target is a share of the blinds.
    assert_eq!(result["report"]["converged"], json!(true));
    assert_eq!(result["report"]["standard_errors"], Value::Null);
    assert_eq!(result["report"]["pot_value"], json!(1.5));
    let gains = numbers(&result, "/report/gains")?;
    let exploitability = number(&result, "/report/exploitability")?;
    assert!((exploitability - f64::midpoint(gains[0], gains[1])).abs() < 1e-15);
    let reached = number(&result, "/report/exploitability_share")?;
    assert!((reached - exploitability / 1.5).abs() < 1e-15);
    assert!(reached <= 1e-6);
    assert!(number(&result, "/report/iterations")? >= 10.0);
    Ok(())
}

#[test]
fn the_iteration_limit_stops_a_solve() -> TestResult {
    let result = solve("pushfold --stacks 10,10 --target 0 --max-iterations 20")?;
    assert_eq!(result["settings"]["target"], json!(0.0));
    assert_eq!(result["settings"]["max_iterations"], json!(20));
    assert_eq!(result["report"]["iterations"], json!(20));
    assert_eq!(result["report"]["converged"], json!(false));
    assert!(number(&result, "/report/exploitability")? > 0.0);
    Ok(())
}

#[test]
fn two_prizes_shift_the_values_of_two_players() -> TestResult {
    // With two players and the prizes 60 and 40, the prize equity of a
    // stack is 40 plus 20 times its share of the 20 chips: 40 plus the
    // stack. So the game is the chip game with every value raised by 40.
    let chips = solve("pushfold --stacks 10,10")?;
    let prizes = solve("pushfold --stacks 10,10 --payouts 60,40")?;
    assert_eq!(prizes["settings"]["payouts"], json!([60.0, 40.0]));

    let chip_values = numbers(&chips, "/report/values")?;
    let prize_values = numbers(&prizes, "/report/values")?;
    for (chip, prize) in chip_values.iter().zip(&prize_values) {
        assert!((prize - chip - 40.0).abs() < 1e-4, "{prize} and {chip}");
    }
    assert!((prize_values[0] + prize_values[1] - 100.0).abs() < 1e-9);
    assert!((share(&prizes, 0)? - share(&chips, 0)?).abs() < 0.003);

    // A third player who is not in the hand takes a part of the prizes.
    let third = solve("pushfold --stacks 10,10 --payouts 60,40 --other-stacks 20")?;
    assert_eq!(third["settings"]["other_stacks"], json!([20.0]));
    let values = numbers(&third, "/report/values")?;
    assert!(values[0] + values[1] < 100.0);
    assert!(values.iter().all(|&value| value > 0.0 && value < 60.0));
    Ok(())
}

#[test]
fn three_players_are_solved_on_a_seeded_sample() -> TestResult {
    let line = "solve pushfold --stacks 10,10,10 --deals 4000 --seed 7";
    let run = reisko(line)?;
    let result = run.json()?;

    assert_eq!(result["settings"]["deals"], json!(4_000));
    assert_eq!(result["settings"]["seed"], json!(7));
    assert_eq!(result["settings"]["target"], json!(0.01));
    assert_eq!(result["settings"]["max_iterations"], json!(200));

    // Every seat with every set of earlier seats that are all-in. The big
    // blind has no decision after two folds.
    let decisions = list(&result, "/decisions")?;
    let expected = [
        (0, json!([]), "all_in"),
        (1, json!([]), "all_in"),
        (1, json!([0]), "call"),
        (2, json!([0]), "call"),
        (2, json!([1]), "call"),
        (2, json!([0, 1]), "call"),
    ];
    assert_eq!(decisions.len(), expected.len());
    for (decision, (seat, all_in, action)) in decisions.iter().zip(&expected) {
        assert_eq!(decision["seat"], json!(seat));
        assert_eq!(decision["all_in"], *all_in);
        assert_eq!(decision["action"], json!(action));
        let frequencies = numbers(decision, "/frequencies")?;
        assert_eq!(frequencies.len(), 169);
        assert!(frequencies.iter().all(|share| (0.0..=1.0).contains(share)));
    }
    assert!(frequency(&result, 0, "AA")? > 0.95);
    // The first seat has two players behind and moves all-in with fewer
    // hands than the small blind after a fold.
    assert!(share(&result, 0)? < share(&result, 1)?);

    // Chips are conserved. Each seat has a gain from deviating and a
    // standard error, and the exploitability is the largest gain.
    let values = numbers(&result, "/report/values")?;
    assert_eq!(values.len(), 3);
    assert!((values.iter().sum::<f64>() - 30.0).abs() < 1e-9);
    let gains = numbers(&result, "/report/gains")?;
    assert_eq!(gains.len(), 3);
    assert!(gains.iter().all(|&gain| gain >= 0.0));
    let largest = gains.iter().copied().fold(0.0, f64::max);
    let exploitability = number(&result, "/report/exploitability")?;
    assert_eq!(exploitability.to_bits(), largest.to_bits());
    let errors = numbers(&result, "/report/standard_errors")?;
    assert_eq!(errors.len(), 3);
    assert!(errors.iter().all(|&error| error > 0.0 && error < 0.1));

    // The same arguments give the same bytes. Another seed gives another
    // sample and another result.
    assert_eq!(reisko(line)?.stdout, run.stdout);
    let other = reisko("solve pushfold --stacks 10,10,10 --deals 4000 --seed 8")?;
    assert_eq!(other.status, Some(0));
    assert_ne!(other.stdout, run.stdout);
    Ok(())
}

#[test]
fn the_shape_of_the_result_is_pinned() -> TestResult {
    // The target of 0 is never reached, so the solve runs all iterations.
    let line = "solve pushfold --stacks 12,8.5 --ante 0.1 --target 0 --max-iterations 30";
    let pretty = reisko(&format!("{line} --pretty"))?;
    pretty.json()?;
    let expected = include_str!("data/solve_pushfold.json");
    assert_eq!(shape(&pretty.stdout), expected);

    // Without `--pretty` the same result is written on one line.
    let compact = reisko(line)?;
    assert_eq!(compact.stdout.lines().count(), 1);
    assert_eq!(compact.json()?, pretty.json()?);
    Ok(())
}

#[test]
fn invalid_games_are_rejected() -> TestResult {
    let cases = [
        ("--stacks 10", "needs 2 to 9 seats, got 1"),
        (
            "--stacks 1,2,3,4,5,6,7,8,9,10",
            "needs 2 to 9 seats, got 10",
        ),
        ("--stacks 10,0.5", "the stack of player 1 does not cover"),
        ("--stacks 10,-3,10", "the stack of seat 1 is not a finite"),
        ("--stacks 10,10 --small-blind 2", "small blind <= big blind"),
        ("--stacks 10,10 --ante -1", "the ante is negative"),
        ("--stacks 10,10 --seed 3", "--seed applies to three or more"),
        (
            "--stacks 10,10 --deals 9",
            "--deals applies to three or more",
        ),
        (
            "--stacks 10,10 --payouts 60,40 --other-stacks -5",
            "the tournament is invalid: the stack of player 2 is negative",
        ),
        (
            "--stacks 10,10 --payouts 60,-40",
            "the tournament is invalid: payout 1 is negative",
        ),
        (
            "--stacks 10,10,10 --payouts 60,40 --other-stacks 5,5,5,5,5,5,5",
            "the tournament is invalid: ICM needs 2 to 9 players, got 10",
        ),
    ];
    for (line, message) in cases {
        let run = reisko(&format!("solve pushfold {line}"))?;
        assert_eq!(run.status, Some(1), "{line}: {run:?}");
        assert_eq!(run.stdout, "", "{line}");
        assert!(run.stderr.starts_with("error: "), "{line}: {run:?}");
        assert!(run.stderr.contains(message), "{line}: {run:?}");
        assert_eq!(run.stderr.lines().count(), 1, "{line}: {run:?}");
    }
    Ok(())
}

#[test]
fn invalid_command_lines_are_rejected() -> TestResult {
    let cases = [
        ("", "--stacks <LIST>"),
        ("--stacks 10,x", "invalid value 'x' for '--stacks <LIST>'"),
        ("--stacks 10,inf", "expected a finite number"),
        (
            "--stacks 10,10 --target -0.5",
            "expected a number of at least 0",
        ),
        (
            "--stacks 10,10 --max-iterations 0",
            "'--max-iterations <COUNT>'",
        ),
        ("--stacks 10,10,10 --deals 0", "'--deals <COUNT>'"),
        ("--stacks 10,10,10 --deals 1000001", "'--deals <COUNT>'"),
        ("--stacks 10,10 --other-stacks 5", "--payouts <LIST>"),
        ("--stacks 10,10 --rake 0.05", "unexpected argument '--rake'"),
    ];
    for (line, message) in cases {
        let run = reisko(&format!("solve pushfold {line}"))?;
        assert_eq!(run.status, Some(2), "{line}: {run:?}");
        assert_eq!(run.stdout, "", "{line}");
        assert!(run.stderr.starts_with("error: "), "{line}: {run:?}");
        assert!(run.stderr.contains(message), "{line}: {run:?}");
    }
    Ok(())
}
