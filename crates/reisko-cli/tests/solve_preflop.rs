//! Tests of `reisko solve preflop`. They run the built command on small
//! tables: short stacks, few sizes, few iterations and few deals.

mod common;

use common::{Run, TestResult, combos, list, number, numbers, reisko, shape, solve};
use serde_json::{Value, json};

/// A table of two players on which the only raise is the all-in.
const ALL_IN_OR_FOLD: &str = "--open-sizes none --three-bet-sizes none --four-bet-sizes none";

/// Runs `solve preflop` and returns its result as JSON.
fn preflop(arguments: &str) -> TestResult<Value> {
    solve(&format!("preflop {arguments} --json"))
}

/// Runs `solve preflop` and returns the run.
fn run(arguments: &str) -> TestResult<Run> {
    reisko(&format!("solve preflop {arguments}"))
}

/// Returns the names of the hand classes of a result.
fn hands(result: &Value) -> TestResult<Vec<&str>> {
    list(result, "/hands")?
        .iter()
        .map(|hand| hand.as_str().ok_or_else(|| "a hand class is a text".into()))
        .collect()
}

/// Returns the frequencies of an action of a decision, by hand class.
fn frequencies(result: &Value, decision: usize, action: &str) -> TestResult<Vec<f64>> {
    let actions = list(result, &format!("/decisions/{decision}/actions"))?;
    let index = actions
        .iter()
        .position(|found| found["action"] == action)
        .ok_or_else(|| format!("the decision {decision} has no action {action}"))?;
    numbers(
        result,
        &format!("/decisions/{decision}/frequencies/{index}"),
    )
}

/// Returns the share of all 1,326 hands that the frequencies of the hand
/// classes stand for.
fn share(result: &Value, frequencies: &[f64]) -> TestResult<f64> {
    let mut total = 0.0;
    for (frequency, hand) in frequencies.iter().zip(hands(result)?) {
        total += frequency * combos(hand);
    }
    Ok(total / 1_326.0)
}

/// Checks that every hand class has frequencies that sum to one at every
/// decision of a result.
fn check_sums(result: &Value) -> TestResult {
    for (index, decision) in list(result, "/decisions")?.iter().enumerate() {
        let actions = list(decision, "/actions")?.len();
        assert_eq!(list(decision, "/frequencies")?.len(), actions);
        assert_eq!(list(decision, "/values")?.len(), actions);
        let mut sums = [0.0_f64; 169];
        for action in 0..actions {
            let of_action = numbers(decision, &format!("/frequencies/{action}"))?;
            assert_eq!(of_action.len(), 169, "decision {index}");
            assert_eq!(numbers(decision, &format!("/values/{action}"))?.len(), 169);
            for (sum, frequency) in sums.iter_mut().zip(&of_action) {
                assert!((0.0..=1.0).contains(frequency), "decision {index}");
                *sum += frequency;
            }
        }
        for sum in sums {
            assert!((sum - 1.0).abs() < 1e-9, "decision {index}: {sum}");
        }
    }
    Ok(())
}

#[test]
fn an_all_in_or_fold_tree_agrees_with_solve_pushfold() -> TestResult {
    // Two players with 10 big blinds. Without raise sizes the small blind
    // folds or moves all-in, and the big blind folds or calls: the game of
    // `solve pushfold`. Both solves run to a tight target.
    let arguments = format!("--stack 1000 {ALL_IN_OR_FOLD} --target 0.00001");
    let result = preflop(&arguments)?;
    let pushfold = solve("pushfold --stacks 10,10")?;
    assert_eq!(result["report"]["converged"], json!(true));
    assert_eq!(pushfold["report"]["converged"], json!(true));

    assert_eq!(
        result["tree"],
        json!({ "nodes": 5, "decisions": 2, "folds": 2, "showdowns": 1, "flops": 0 })
    );
    // No line reaches the flop, so nothing is modeled.
    assert_eq!(result["report"]["flop_values"], json!("none"));
    assert_eq!(
        result["report"]["leaves"],
        json!({ "exact": 3, "solved": 0, "modeled": 0 })
    );

    // The value of the small blind. `solve preflop` states what a seat wins
    // in chips, with 100 chips to the big blind. `solve pushfold` states the
    // stack after the hand in big blinds.
    //
    // The tolerance: the preflop solve stops at an exploitability of
    // 0.00001 big blinds, which is 0.001 chips, so each gain is at most
    // 0.002 chips, and the value of a seat is within the gains of the value
    // of the game. The push/fold solve stops at a millionth of the blinds,
    // 0.00015 chips. A hundredth of a chip covers both with room.
    let value = number(&result, "/report/values/0")?;
    let expected = (number(&pushfold, "/report/values/0")? - 10.0) * 100.0;
    assert!((value - expected).abs() < 0.01, "{value} and {expected}");
    let other = number(&result, "/report/values/1")?;
    assert!((value + other).abs() < 1e-9, "the game is zero-sum");
    assert!(number(&result, "/report/exploitability")? <= 0.001);

    // The strategies. A hand class that is close to indifferent can be
    // mixed in different ways by two solvers, so the classes are compared
    // where the push/fold solver plays them pure, and the ranges by their
    // share of all hands. At these targets a class moves by less than a
    // hundredth, and a range by less than half a percent of all hands.
    assert_eq!(hands(&result)?, hands(&pushfold)?);
    for (decision, action) in [(0, "all_in"), (1, "call")] {
        let found = frequencies(&result, decision, action)?;
        let known = numbers(&pushfold, &format!("/decisions/{decision}/frequencies"))?;
        let mut pure = 0;
        for ((found, known), hand) in found.iter().zip(&known).zip(hands(&result)?) {
            if !(0.001..=0.999).contains(known) {
                pure += 1;
                assert!((found - known).abs() < 0.01, "{action} {hand}: {found}");
            }
        }
        assert!(pure > 150, "{pure}");
        let (found, known) = (share(&result, &found)?, share(&pushfold, &known)?);
        assert!(
            (found - known).abs() < 0.005,
            "{action}: {found} and {known}"
        );
    }
    // Aces move all-in and call, and seven-two offsuit folds.
    for (decision, action) in [(0, "all_in"), (1, "call")] {
        let found = frequencies(&result, decision, action)?;
        let class = |name: &str| -> TestResult<f64> {
            let place = hands(&result)?.iter().position(|hand| *hand == name);
            Ok(found[place.ok_or("the class")?])
        };
        assert!(class("AA")? > 0.999);
        assert!(class("72o")? < 0.001);
    }
    check_sums(&result)?;

    let shown = run(&arguments)?;
    assert!(
        shown
            .stdout
            .contains("leaves: 3 exact, 0 solved, 0 modeled; no line reaches the flop\n"),
        "{shown:?}"
    );
    Ok(())
}

#[test]
fn a_tree_with_a_raise_size_is_solved_on_the_hand_classes() -> TestResult {
    // Two players with 20 big blinds and the default sizes.
    let arguments = "--stack 2000 --max-iterations 30";
    let result = preflop(arguments)?;
    assert_eq!(result["schema"], json!(1));
    assert_eq!(result["kind"], json!("preflop"));
    assert_eq!(
        result["settings"],
        json!({
            "stacks": [2000, 2000],
            "small_blind": 50,
            "big_blind": 100,
            "ante": 0,
            "straddle": null,
            "limp": false,
            "all_in": true,
            "open_sizes": [2.5],
            "three_bet_sizes": [3.0],
            "four_bet_sizes": [2.3],
            "per_caller": 1.0,
            "max_nodes": 2_000_000,
            "payouts": null,
            "other_stacks": [],
            "position_edge": 0.0,
            "rake": 0.0,
            "rake_cap": null,
            "target": 0.001,
            "max_iterations": 30,
            "deals": null,
            "seed": null,
        })
    );
    assert_eq!(
        result["tree"],
        json!({ "nodes": 23, "decisions": 8, "folds": 8, "showdowns": 4, "flops": 3 })
    );
    assert_eq!(result["report"]["solver"], json!("classes"));
    assert_eq!(result["report"]["unit"], json!("chips"));
    assert_eq!(numbers(&result, "/report/values")?.len(), 2);
    assert_eq!(numbers(&result, "/report/gains")?.len(), 2);
    assert!(number(&result, "/report/iterations")? <= 30.0);

    // Three lines reach the flop. They are valued by the model, and the
    // result says so.
    assert_eq!(result["report"]["flop_values"], json!("modeled"));
    assert_eq!(
        result["report"]["leaves"],
        json!({ "exact": 12, "solved": 0, "modeled": 3 })
    );

    // Every decision, with frequencies that sum to one for every class.
    let decisions = list(&result, "/decisions")?;
    assert_eq!(decisions.len(), 8);
    check_sums(&result)?;
    let root = &decisions[0];
    assert_eq!(
        (&root["node"], &root["seat"], &root["pot"]),
        (&json!(0), &json!(0), &json!(150))
    );
    assert_eq!(root["line"], json!([]));
    assert_eq!(
        root["actions"],
        json!([
            { "action": "fold", "amount": null },
            { "action": "raise", "amount": 250 },
            { "action": "all_in", "amount": 2000 },
        ])
    );

    Ok(())
}

#[test]
fn the_same_command_gives_the_same_bytes_and_the_text_holds_the_numbers() -> TestResult {
    let arguments = "--stack 2000 --max-iterations 30";
    let result = preflop(arguments)?;

    // The same command gives the same bytes, as JSON and as text.
    let first = run(&format!("{arguments} --json"))?;
    assert_eq!(first.stdout, run(&format!("{arguments} --json"))?.stdout);
    assert_eq!(first.stdout.lines().count(), 1);
    let shown = run(arguments)?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    assert_eq!(shown.stdout, run(arguments)?.stdout);
    let pretty = run(&format!("{arguments} --pretty"))?;
    assert_eq!(pretty.json()?, result);

    // The text holds what the JSON holds.
    let exploitability = number(&result, "/report/exploitability")?;
    let values = numbers(&result, "/report/values")?;
    let gains = numbers(&result, "/report/gains")?;
    let lines: Vec<&str> = shown.stdout.lines().collect();
    assert_eq!(
        lines[0],
        "table: 2 players, stacks 2000 2000, blinds 50/100"
    );
    assert_eq!(
        lines[1],
        "raises: open 2.5, 3-bet 3, 4-bet 2.3, 1 per caller; all-in on, limping off"
    );
    assert_eq!(
        lines[2],
        "tree: 23 nodes, 8 decisions; the lines end in 8 folds, 4 showdowns and 3 flops"
    );
    let iterations = &result["report"]["iterations"];
    let reached = if result["report"]["converged"] == json!(true) {
        "reached"
    } else {
        "missed"
    };
    assert_eq!(
        lines[3],
        format!(
            "solver: the 169 hand classes; {iterations} iterations, target of 0.001 big blinds \
             {reached}"
        )
    );
    assert_eq!(
        lines[4],
        format!("values by seat in chips: {:.3} {:.3}", values[0], values[1])
    );
    assert_eq!(
        lines[5],
        format!(
            "gains from deviating by seat: {:.3} {:.3}; exploitability, the mean of the two \
             gains: {exploitability:.3}",
            gains[0], gains[1]
        )
    );
    assert_eq!(
        lines[6],
        "leaves: 12 exact, 0 solved, 3 modeled; the flops are valued by the equity model, which \
         is a model and not a solution"
    );
    // The first decision of the small blind, each action with its share of
    // all hands.
    assert_eq!(lines[8], "node 0, line -: seat 0 acts, pot 150");
    for (line, action) in lines[9..12].iter().zip(["fold", "raise", "all_in"]) {
        let taken = 100.0 * share(&result, &frequencies(&result, 0, action)?)?;
        let name = match action {
            "raise" => "raise:250",
            "all_in" => "all_in:2000",
            other => other,
        };
        let start = format!("  {name:<11}  {taken:>5.1} percent  ");
        assert!(line.starts_with(&start), "{line}: {start}");
    }
    // The aces of the small blind raise or move all-in, so the fold does
    // not name them.
    assert!(!lines[9].contains("22+"), "{}", lines[9]);
    assert_eq!(
        lines[12],
        "7 more decisions are not shown; show one with --line, such as --line raise:250, or all \
         of them with --json"
    );
    assert_eq!(lines.len(), 13);
    Ok(())
}

#[test]
fn a_line_selects_one_decision() -> TestResult {
    let arguments = "--stack 2000 --max-iterations 30";
    let all = preflop(arguments)?;
    // The chips of the raise are not needed: the decision has one raise.
    let one = preflop(&format!("{arguments} --line raise"))?;
    let decisions = list(&one, "/decisions")?;
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0]["node"], json!(2));
    assert_eq!(decisions[0]["seat"], json!(1));
    assert_eq!(
        decisions[0]["line"],
        json!([{ "action": "raise", "amount": 250 }])
    );
    let same = list(&all, "/decisions")?
        .iter()
        .find(|decision| decision["node"] == json!(2));
    assert_eq!(same, Some(&decisions[0]));
    assert_eq!(one["report"], all["report"]);
    assert_eq!(one["tree"], all["tree"]);

    let shown = run(&format!("{arguments} --line raise:250,raise"))?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    let lines: Vec<&str> = shown.stdout.lines().collect();
    assert_eq!(lines.len(), 13, "{}", shown.stdout);
    assert!(
        lines[8].starts_with("node ")
            && lines[8].contains(", line raise:250,raise:750: seat 0 acts, pot 1000"),
        "{}",
        lines[8]
    );
    assert!(!shown.stdout.contains("not shown"));
    Ok(())
}

#[test]
fn three_players_are_solved_on_a_seeded_sample() -> TestResult {
    // Three players with 15 big blinds, on 2,000 deals.
    let arguments = "--stacks 1500,1500,1500 --deals 2000 --max-iterations 20 --seed 1";
    let first = run(&format!("{arguments} --json"))?;
    let result = first.json()?;
    assert_eq!(result["settings"]["stacks"], json!([1500, 1500, 1500]));
    assert_eq!(result["settings"]["deals"], json!(2000));
    assert_eq!(result["settings"]["seed"], json!(1));
    assert_eq!(result["settings"]["target"], json!(0.01));
    assert_eq!(result["report"]["solver"], json!("sample"));
    assert_eq!(result["report"]["flop_values"], json!("modeled"));
    assert!(number(&result, "/report/leaves/modeled")? > 0.0);
    assert_eq!(numbers(&result, "/report/values")?.len(), 3);
    let gains = numbers(&result, "/report/gains")?;
    assert_eq!(gains.len(), 3);
    assert!(gains.iter().all(|gain| *gain >= 0.0));
    // The exploitability is the largest gain.
    let largest = gains.iter().copied().fold(0.0, f64::max);
    assert_eq!(
        number(&result, "/report/exploitability")?.to_bits(),
        largest.to_bits()
    );
    let decisions = list(&result, "/decisions")?.len();
    assert_eq!(result["tree"]["decisions"], json!(decisions));
    check_sums(&result)?;

    // The same seed gives the same bytes, and another seed gives others.
    assert_eq!(run(&format!("{arguments} --json"))?.stdout, first.stdout);
    let other = arguments.replace("--seed 1", "--seed 2");
    assert_ne!(run(&format!("{other} --json"))?.stdout, first.stdout);
    // The number of threads does not change a byte.
    for threads in ["--threads 1", "--threads 3"] {
        let threaded = run(&format!("{arguments} {threads} --json"))?;
        assert_eq!(threaded.stdout, first.stdout, "{threads}");
    }

    // The text shows the first decision of the two seats that can open:
    // the first seat, and the small blind after a fold. The big blind has
    // no decision when both fold.
    let shown = run(arguments)?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    let nodes: Vec<&str> = shown
        .stdout
        .lines()
        .filter(|line| line.starts_with("node "))
        .collect();
    assert_eq!(nodes.len(), 2, "{}", shown.stdout);
    assert_eq!(nodes[0], "node 0, line -: seat 0 acts, pot 150");
    assert!(nodes[1].contains(", line fold: seat 1 acts, pot 150"));
    for part in [
        "table: 3 players, stacks 1500 1500 1500, blinds 50/100\n",
        "solver: a sample of 2000 deals with the seed 1; ",
        "; largest gain: ",
        "the flops are valued by the equity model, which is a model and not a solution\n",
        &format!(
            "{} more decisions are not shown; show one with --line, such as --line ",
            decisions - 2
        ),
    ] {
        assert!(shown.stdout.contains(part), "{part}: {}", shown.stdout);
    }
    Ok(())
}

#[test]
fn the_table_takes_antes_a_straddle_limping_and_prizes() -> TestResult {
    // Unequal stacks, an ante, limping, two open sizes and no all-in
    // option, with two prizes.
    let result = preflop(
        "--stacks 800,1200 --ante 10 --limp --no-all-in --open-sizes 2,3 --payouts 70,30 \
         --max-iterations 20",
    )?;
    assert_eq!(result["settings"]["stacks"], json!([800, 1200]));
    assert_eq!(result["settings"]["ante"], json!(10));
    assert_eq!(result["settings"]["limp"], json!(true));
    assert_eq!(result["settings"]["all_in"], json!(false));
    assert_eq!(result["settings"]["open_sizes"], json!([2.0, 3.0]));
    assert_eq!(result["settings"]["payouts"], json!([70.0, 30.0]));
    assert_eq!(result["report"]["unit"], json!("prize_equity"));
    assert_eq!(
        result["decisions"][0]["actions"],
        json!([
            { "action": "fold", "amount": null },
            { "action": "call", "amount": null },
            { "action": "raise", "amount": 200 },
            { "action": "raise", "amount": 300 },
        ])
    );
    assert_eq!(result["decisions"][0]["pot"], json!(170));
    check_sums(&result)?;

    // A straddle of the first of three seats, who then acts last, and the
    // settings of the model that values a flop.
    let result = preflop(
        "--players 3 --stack 1500 --straddle 200 --deals 500 --max-iterations 10 --seed 3 \
         --position-edge 0.1 --rake 0.05 --rake-cap 30 --memory-limit 1GiB --line fold",
    )?;
    assert_eq!(result["settings"]["stacks"], json!([1500, 1500, 1500]));
    assert_eq!(result["settings"]["straddle"], json!(200));
    assert_eq!(result["settings"]["position_edge"], json!(0.1));
    assert_eq!(result["settings"]["rake"], json!(0.05));
    assert_eq!(result["settings"]["rake_cap"], json!(30.0));
    let decision = &result["decisions"][0];
    assert_eq!(
        decision["line"],
        json!([{ "action": "fold", "amount": null }])
    );
    // The small blind folded, the big blind acts, and the pot holds the
    // blinds and the straddle.
    assert_eq!(
        (&decision["seat"], &decision["pot"]),
        (&json!(2), &json!(350))
    );
    Ok(())
}

#[test]
fn the_shape_of_the_result_is_pinned() -> TestResult {
    // The target of 0 is never reached, so the solve runs all iterations.
    let line = "solve preflop --stacks 2000,1500 --ante 10 --target 0 --max-iterations 30 --line \
                raise";
    let pretty = reisko(&format!("{line} --pretty"))?;
    pretty.json()?;
    let expected = include_str!("data/solve_preflop.json");
    assert_eq!(shape(&pretty.stdout), expected);

    // With `--json` the same result is written on one line.
    let compact = reisko(&format!("{line} --json"))?;
    assert_eq!(compact.stdout.lines().count(), 1);
    assert_eq!(compact.json()?, pretty.json()?);
    Ok(())
}

#[test]
fn invalid_tables_are_rejected() -> TestResult {
    let cases = [
        (
            "--stack 50",
            "the stack of seat 0 does not cover the ante and the blinds",
        ),
        (
            "--stacks 1000,90",
            "the stack of seat 1 does not cover the ante and the blinds",
        ),
        (
            "--stack 1000 --ante 950",
            "the stack of seat 0 does not cover the ante and the blinds",
        ),
        ("--stacks 1000", "a table has 1 players, but needs 2 to 9"),
        (
            "--stacks 1,2,3,4,5,6,7,8,9,10",
            "a table has 10 players, but needs 2 to 9",
        ),
        (
            "--stacks 1000,1000 --players 3",
            "there are 2 stacks for 3 players",
        ),
        (
            "--stack 1000 --small-blind 200",
            "the small blind must not be larger than the big blind, which must be positive",
        ),
        (
            "--stack 1000 --big-blind 0 --small-blind 0",
            "which must be positive",
        ),
        (
            "--stack 1000 --straddle 200",
            "a straddle must be larger than the big blind and needs three or more players",
        ),
        (
            "--players 3 --stack 1000 --straddle 100",
            "a straddle must be larger than the big blind",
        ),
        (
            "--stack 2000 --max-nodes 5",
            "the tree has more than 5 nodes",
        ),
        (
            "--stack 2000 --deals 5",
            "--deals applies to three or more players; the solver for two players does not use it",
        ),
        (
            "--stack 2000 --seed 5",
            "--seed applies to three or more players",
        ),
        (
            "--stack 2000 --threads 2",
            "--threads applies to three or more players",
        ),
        (
            "--stack 2000 --memory-limit 1GiB",
            "--memory-limit applies to three or more players",
        ),
        (
            "--stacks 1500,1500,1500 --deals 100 --memory-limit 10",
            "bytes, but the limit is 10 bytes",
        ),
        (
            "--stack 2000 --line call",
            "the action 1 of the line, call, is not of the actions of the decision: fold, \
             raise:250, all_in:2000",
        ),
        (
            "--stack 2000 --line fold",
            "the line ends the betting, so it leads to no decision",
        ),
        (
            "--stack 2000 --line fold,call",
            "the action 2 of the line, call, comes after the end of the betting",
        ),
        (
            "--stack 2000 --payouts 60,-40",
            "the tournament is not valid: ",
        ),
    ];
    for (line, message) in cases {
        let failed = run(line)?;
        assert_eq!(failed.status, Some(1), "{line}: {failed:?}");
        assert_eq!(failed.stdout, "", "{line}");
        assert!(failed.stderr.starts_with("error: "), "{line}: {failed:?}");
        assert!(failed.stderr.contains(message), "{line}: {failed:?}");
        assert_eq!(failed.stderr.lines().count(), 1, "{line}: {failed:?}");
    }
    Ok(())
}

#[test]
fn invalid_command_lines_are_rejected() -> TestResult {
    let cases = [
        ("", "--stack <CHIPS>"),
        ("--stack 2000 --stacks 2000,2000", "cannot be used with"),
        ("--stack x", "invalid value 'x' for '--stack <CHIPS>'"),
        ("--stack -5", "'--stack <CHIPS>'"),
        ("--stacks 1000,1.5", "'--stacks <LIST>'"),
        ("--stack 2000 --players 1", "'--players <COUNT>'"),
        ("--stack 2000 --players 10", "'--players <COUNT>'"),
        (
            "--stack 2000 --open-sizes 1",
            "expected sizes above 1 and of at most 1000, as multiples of the bet, separated by \
             commas, or `none`",
        ),
        // A size has an upper bound.
        ("--stack 2000 --open-sizes 1e300", "'--open-sizes <LIST>'"),
        ("--stack 2000 --open-sizes 2.5,1001", "of at most 1000"),
        (
            "--stack 2000 --three-bet-sizes 1e9",
            "'--three-bet-sizes <LIST>'",
        ),
        (
            "--stack 2000 --four-bet-sizes 1000.5",
            "'--four-bet-sizes <LIST>'",
        ),
        (
            "--stack 2000 --per-caller 1e300",
            "expected a number from 0 to 1000",
        ),
        ("--stack 2000 --per-caller 1001", "'--per-caller <NUMBER>'"),
        (
            "--stack 2000 --three-bet-sizes 2,x",
            "'--three-bet-sizes <LIST>'",
        ),
        (
            "--stack 2000 --four-bet-sizes 0.5",
            "'--four-bet-sizes <LIST>'",
        ),
        (
            "--stack 2000 --per-caller -1",
            "expected a number from 0 to 1000",
        ),
        ("--stack 2000 --max-nodes 0", "'--max-nodes <COUNT>'"),
        (
            "--stack 2000 --target -0.5",
            "expected a number of at least 0",
        ),
        (
            "--stack 2000 --max-iterations 0",
            "'--max-iterations <COUNT>'",
        ),
        ("--stacks 1500,1500,1500 --deals 0", "'--deals <COUNT>'"),
        ("--stacks 1500,1500,1500 --threads 0", "'--threads <COUNT>'"),
        (
            "--stacks 1500,1500,1500 --memory-limit lots",
            "'--memory-limit <SIZE>'",
        ),
        ("--stack 2000 --other-stacks 500", "--payouts <LIST>"),
        (
            "--stack 2000 --position-edge 2",
            "expected a number from 0 to 1",
        ),
        ("--stack 2000 --rake 1.5", "expected a number from 0 to 1"),
        ("--stack 2000 --rake-cap 3", "--rake <RATE>"),
        (
            "--stack 2000 --line bet",
            "the action 1 is not fold, check, call, raise or all_in",
        ),
        (
            "--stack 2000 --line raise:x",
            "the chips of the action 1 are not a number",
        ),
        (
            "--stack 2000 --line call:100",
            "the action 1 takes no chips",
        ),
        ("--stack 2000 --hands", "unexpected argument '--hands'"),
    ];
    for (line, message) in cases {
        let failed = run(line)?;
        assert_eq!(failed.status, Some(2), "{line}: {failed:?}");
        assert_eq!(failed.stdout, "", "{line}");
        assert!(failed.stderr.starts_with("error: "), "{line}: {failed:?}");
        assert!(failed.stderr.contains(message), "{line}: {failed:?}");
    }
    Ok(())
}

#[test]
fn minus_zero_is_written_as_zero() -> TestResult {
    let arguments = "--stack 1000 --players 2 --per-caller -0 --position-edge -0 --rake -0 \
                     --target -0 --max-iterations 2";
    let result = preflop(arguments)?;
    let settings = serde_json::to_string(&result["settings"])?;
    assert!(!settings.contains("-0"), "{settings}");
    assert!(settings.contains("\"per_caller\":0.0"), "{settings}");
    let shown = run(arguments)?;
    assert_eq!(shown.status, Some(0), "{shown:?}");
    assert!(shown.stdout.contains(", 0 per caller;"), "{}", shown.stdout);
    assert!(!shown.stdout.contains(" -0 "), "{}", shown.stdout);
    Ok(())
}
