//! Tests of `reisko solve postflop`. They run the built command.

mod common;

use common::{Run, TestResult, list, number, numbers, reisko, reisko_args, shape, solve, text};
use serde_json::{Value, json};

/// A river subgame with an empty range, a pot and a stack still to add.
const RIVER: &str = "solve postflop --board Ks7d4c3h2s";

/// A small turn subgame with one bet size and one raise size.
const TURN: &str = "postflop --board Ks7d4c3h --oop KK,77,AK,QJs --ip AA,44,KQ,T9s --pot 60 \
                    --stack 180 --bet-sizes 0.5 --raise-sizes 1 --max-raises 1";

/// Returns the arguments of a river subgame in which only the player out of
/// position can bet, with one size and no raises: the half-street game.
fn half_street(range: &str, pot: &str, bet: &str) -> String {
    format!(
        "postflop --board Ks7d4c3h2s --oop {range} --ip AhKh --pot {pot} --stack 100000 \
         --oop-bet-sizes {bet} --ip-bet-sizes none --raise-sizes none --max-raises 0 --no-all-in"
    )
}

/// Returns the index of the hand of a player that holds the given card.
fn hand_with(result: &Value, player: &str, card: &str) -> TestResult<usize> {
    list(result, &format!("/hands/{player}"))?
        .iter()
        .position(|hand| {
            hand["hand"]
                .as_str()
                .is_some_and(|name| name.contains(card))
        })
        .ok_or_else(|| format!("no hand with {card}").into())
}

/// Returns the decision that is reached by the given actions.
fn decision<'a>(result: &'a Value, path: &Value) -> TestResult<&'a Value> {
    list(result, "/decisions")?
        .iter()
        .find(|decision| decision["path"] == *path)
        .ok_or_else(|| format!("no decision after {path}").into())
}

#[test]
fn the_half_street_game_matches_its_closed_form() -> TestResult {
    // The player out of position holds three kings with probability q and
    // queen high otherwise. The player in position holds top pair. With pot
    // P and bet B the closed form is: bluff with probability
    // q / (1 - q) * B / (P + B), call with probability P / (P + B), and the
    // bettor wins q * P + q * P * B / (P + B) on average.
    let cases = [
        ("KcKd:0.5,QhJh:0.5", "100", "1", 0.5),
        ("KcKd:0.5,QhJh:0.5", "100", "0.5", 0.5),
        ("KcKd:0.25,QhJh:0.75", "300", "2", 0.25),
        ("KcKd:0.4,QhJh:0.6", "90", "0.33", 0.4),
    ];
    for (range, pot_text, bet_text, nuts) in cases {
        let line = half_street(range, pot_text, bet_text);
        let result = solve(&format!("{line} --target 0.0001 --max-iterations 4000"))?;
        assert_eq!(result["kind"], json!("postflop"), "{range}");
        assert_eq!(result["settings"]["street"], json!("river"));
        assert_eq!(result["report"]["converged"], json!(true), "{range}");
        assert!(number(&result, "/report/exploitability_share")? <= 1e-4);

        let root = decision(&result, &json!([]))?;
        assert_eq!(root["node"], json!(0));
        assert_eq!(root["player"], json!("out_of_position"));
        assert_eq!(root["actions"][0]["action"], json!("check"));
        assert_eq!(root["actions"][0]["amount"], Value::Null);
        assert_eq!(root["actions"][1]["action"], json!("bet"));
        assert_eq!(list(root, "/actions")?.len(), 2);

        let pot = number(&result, "/settings/pot")?;
        let bet = number(root, "/actions/1/amount")?;
        let bluff = nuts / (1.0 - nuts) * bet / (pot + bet);
        let call = pot / (pot + bet);
        let value = nuts * pot + nuts * pot * bet / (pot + bet);

        let tolerance = 5e-3;
        let kings = hand_with(&result, "out_of_position", "Kc")?;
        let queen_high = hand_with(&result, "out_of_position", "Qh")?;
        let bets = numbers(root, "/actions/1/frequencies")?;
        assert!(bets[kings] > 1.0 - tolerance, "{range}: {bets:?}");
        assert!(
            (bets[queen_high] - bluff).abs() < tolerance,
            "{range}: {bets:?}"
        );

        let path = json!([{ "action": "bet", "amount": root["actions"][1]["amount"] }]);
        let facing_bet = decision(&result, &path)?;
        assert_eq!(facing_bet["player"], json!("in_position"));
        assert_eq!(facing_bet["actions"][0]["action"], json!("fold"));
        assert_eq!(facing_bet["actions"][1]["action"], json!("call"));
        let calls = number(facing_bet, "/actions/1/frequencies/0")?;
        assert!((calls - call).abs() < tolerance, "{range}: {calls}");

        let reached = number(&result, "/report/values/out_of_position")?;
        assert!(
            (reached - value).abs() < tolerance * pot,
            "{range}: {reached}"
        );
        let other = number(&result, "/report/values/in_position")?;
        assert!((reached + other - pot).abs() < 1e-6, "{range}");

        // The value of the range is the mean of the values of its hands.
        let hands = list(&result, "/hands/out_of_position")?;
        let mean = number(&hands[kings], "/value")? * nuts
            + number(&hands[queen_high], "/value")? * (1.0 - nuts);
        assert!((mean - reached).abs() < 1e-6, "{range}: {mean}");
        assert_eq!(hands[kings]["weight"], json!(nuts));
    }
    Ok(())
}

#[test]
fn a_turn_subgame_lists_every_decision_of_the_turn() -> TestResult {
    let run = reisko(&format!("solve {TURN}"))?;
    let result = run.json()?;
    assert_eq!(result["settings"]["street"], json!("turn"));
    assert_eq!(result["settings"]["board"], json!(["Ks", "7d", "4c", "3h"]));
    let ranges = json!({ "out_of_position": "KK,77,AK,QJs", "in_position": "AA,44,KQ,T9s" });
    assert_eq!(result["settings"]["ranges"], ranges);
    assert_eq!(result["report"]["converged"], json!(true));
    assert!(number(&result, "/report/exploitability_share")? <= 0.003);

    // Hands that hold a board card are left out. Three of the six pairs of
    // kings are left, three pairs of sevens, twelve of the sixteen hands of
    // ace-king and four of queen-jack suited.
    let first = list(&result, "/hands/out_of_position")?;
    assert_eq!(first.len(), 3 + 3 + 12 + 4);

    // Without rake the two values sum to the starting pot.
    let values = [
        number(&result, "/report/values/out_of_position")?,
        number(&result, "/report/values/in_position")?,
    ];
    assert!((values[0] + values[1] - 60.0).abs() < 1e-6);
    assert!(number(&result, "/report/memory_bytes")? > 0.0);

    // Every decision has a frequency and a value for every hand of the
    // player who acts, and the frequencies of a hand sum to one.
    let decisions = list(&result, "/decisions")?;
    let mut last_node = None;
    let mut paths = Vec::new();
    for decision in decisions {
        let player = text(decision, "/player")?;
        let hands = list(&result, &format!("/hands/{player}"))?.len();
        let mut sums = vec![0.0; hands];
        for action in list(decision, "/actions")? {
            let frequencies = numbers(action, "/frequencies")?;
            assert_eq!(frequencies.len(), hands);
            assert_eq!(numbers(action, "/values")?.len(), hands);
            for (sum, frequency) in sums.iter_mut().zip(frequencies) {
                assert!((0.0..=1.0).contains(&frequency));
                *sum += frequency;
            }
        }
        assert!(sums.iter().all(|sum| (sum - 1.0).abs() < 1e-6), "{sums:?}");

        // The decisions are in the order of the tree, and the players
        // alternate along a path.
        let node = decision["node"].as_u64();
        assert!(node > last_node);
        last_node = node;
        let path: Vec<&str> = list(decision, "/path")?
            .iter()
            .map(|step| step["action"].as_str().unwrap_or("?"))
            .collect();
        let acts_first = path.len().is_multiple_of(2);
        assert_eq!(player == "out_of_position", acts_first, "{path:?}");
        paths.push(path.join(" "));
    }

    // A bet is half the pot, 30 chips. A raise of the pot would put in 150
    // of the 180 chips, which is above the all-in threshold of the tree, so
    // the only raise is the all-in. The decisions of the river are not
    // listed.
    let expected = [
        "",
        "check",
        "check bet",
        "check bet all_in",
        "check all_in",
        "bet",
        "bet all_in",
        "all_in",
    ];
    assert_eq!(paths, expected);

    // `--root-only` prints the first decision and nothing else changes.
    let root_only = solve(&format!("{TURN} --root-only"))?;
    assert_eq!(list(&root_only, "/decisions")?, &decisions[..1]);
    assert_eq!(root_only["report"], result["report"]);
    assert_eq!(root_only["hands"], result["hands"]);
    assert_eq!(root_only["settings"], result["settings"]);

    // The same arguments give the same bytes, with any number of threads.
    assert_eq!(reisko(&format!("solve {TURN}"))?.stdout, run.stdout);
    let threaded = reisko(&format!("solve {TURN} --threads 3"))?;
    assert_eq!(threaded.status, Some(0));
    assert_eq!(threaded.stdout, run.stdout);
    Ok(())
}

#[test]
fn rake_is_taken_from_the_pot() -> TestResult {
    // Without bets the hands are shown down for the pot of 100 chips. A
    // rake of 5 percent takes 5 chips, and a cap of 3 chips takes 3.
    let base = "postflop --board Ks7d4c3h2s --oop AA --ip QQ --pot 100 --stack 200 \
                --bet-sizes none --raise-sizes none --no-all-in";
    for (rake, paid) in [
        ("", 0.0),
        ("--rake 0.05", 5.0),
        ("--rake 0.05 --rake-cap 3", 3.0),
    ] {
        let result = solve(&format!("{base} {rake}"))?;
        let winner = number(&result, "/report/values/out_of_position")?;
        let loser = number(&result, "/report/values/in_position")?;
        assert!((winner - (100.0 - paid)).abs() < 1e-9, "{rake}: {winner}");
        assert!(loser.abs() < 1e-9, "{rake}: {loser}");
        assert_eq!(result["report"]["exploitability"], json!(0.0));
        assert_eq!(result["settings"]["all_in"], json!(false));
    }
    let capped = solve(&format!("{base} --rake 0.05 --rake-cap 3"))?;
    assert_eq!(capped["settings"]["rake"], json!(0.05));
    assert_eq!(capped["settings"]["rake_cap"], json!(3));
    let uncapped = solve(&format!("{base} --rake 0.05"))?;
    assert_eq!(uncapped["settings"]["rake_cap"], Value::Null);
    Ok(())
}

/// Parses the result of a solve that its iteration limit ended before the
/// target. The command succeeded, its result says `converged: false`, and
/// standard error has the one line that says so, with the limit and the
/// two numbers of the result. `target` is the target as that line writes
/// it.
fn at_limit(run: &Run, target: &str) -> TestResult<Value> {
    assert_eq!(run.status, Some(0), "{run:?}");
    let result: Value = serde_json::from_str(&run.stdout)?;
    assert_eq!(result["report"]["converged"], json!(false));
    let limit = number(&result, "/settings/max_iterations")?;
    assert_eq!(number(&result, "/report/iterations")?, limit);
    let reached = number(&result, "/report/exploitability_share")?;
    assert!(reached > number(&result, "/settings/target")?);
    // The games of these tests end above a tenth of a percent of the pot,
    // which is written with three decimals.
    assert!(reached >= 0.001, "{reached}");
    let iterations = if limit > 1.0 {
        "iterations"
    } else {
        "iteration"
    };
    let expected = format!(
        "warning: the solve ended at its limit of {limit} {iterations} with an exploitability of \
         {:.3} percent of the pot, above the target of {target}; the result is written and says \
         so with converged: false\n",
        reached * 100.0
    );
    assert_eq!(run.stderr, expected);
    Ok(result)
}

#[test]
fn the_shape_of_the_result_is_pinned() -> TestResult {
    // The target of 0 is never reached, so the solve runs all iterations
    // and says on standard error that its limit ended it.
    let game = half_street("KcKd:0.5,QhJh:0.5", "100", "0.75");
    let line = format!("solve {game} --target 0 --max-iterations 100");
    let pretty = reisko(&format!("{line} --pretty"))?;
    let result = at_limit(&pretty, "0.000 percent")?;
    let expected = include_str!("data/solve_postflop.json");
    assert_eq!(shape(&pretty.stdout), expected);

    // Without `--pretty` the same result is written on one line.
    let compact = reisko(&line)?;
    assert_eq!(compact.stdout.lines().count(), 1);
    assert_eq!(at_limit(&compact, "0.000 percent")?, result);
    Ok(())
}

#[test]
fn a_solve_that_its_limit_ends_says_so_on_standard_error() -> TestResult {
    let game = half_street("KcKd:0.5,QhJh:0.5", "100", "0.75");
    // The limit ends the solve: the status is 0, the result is written,
    // and one line on standard error names the limit, what was reached and
    // the target.
    let run = reisko(&format!("solve {game} --target 0 --max-iterations 100"))?;
    let ended = at_limit(&run, "0.000 percent")?;
    assert!(
        run.stderr.starts_with(
            "warning: the solve ended at its limit of 100 iterations with an exploitability of 0."
        ),
        "{}",
        run.stderr
    );
    assert_eq!(run.stderr.lines().count(), 1);
    // A target that three decimals would write as 0, and a limit of one
    // iteration.
    let run = reisko(&format!(
        "solve {game} --target 0.000001 --max-iterations 20"
    ))?;
    at_limit(&run, "0.000100 percent")?;
    let run = reisko(&format!("solve {game} --target 0.0005 --max-iterations 1"))?;
    at_limit(&run, "0.0500 percent")?;
    let run = reisko(&format!(
        "solve {game} --target 0 --max-iterations 100 --root-only --threads 2"
    ))?;
    let root = at_limit(&run, "0.000 percent")?;
    assert_eq!(root["report"], ended["report"]);

    // A solve that reaches its target writes nothing to standard error,
    // also when it reaches the target at its last iteration.
    let reached = reisko(&format!("solve {game} --target 0.01 --max-iterations 4000"))?;
    assert_eq!((reached.status, reached.stderr.as_str()), (Some(0), ""));
    let result = reached.json()?;
    assert_eq!(result["report"]["converged"], json!(true));
    let last = number(&result, "/report/iterations")?;
    assert!(last < 4000.0, "{last}");
    let exact = reisko(&format!(
        "solve {game} --target 0.01 --max-iterations {last}"
    ))?;
    assert_eq!(exact.stderr, "");
    assert_eq!(exact.json()?["report"], result["report"]);
    Ok(())
}

/// Returns the result of the half-street game with a schedule of the
/// checks: the count of `--check-interval`, or `None` for the predicted
/// checks. `limits` holds the target and the iteration limit.
fn checked(interval: Option<u64>, limits: &str) -> TestResult<Value> {
    let game = half_street("KcKd:0.5,QhJh:0.5", "100", "0.75");
    let schedule = interval.map_or_else(String::new, |count| format!("--check-interval {count}"));
    let run = reisko(&format!("solve {game} {limits} {schedule}"))?;
    assert_eq!(run.status, Some(0), "{run:?}");
    Ok(serde_json::from_str(&run.stdout)?)
}

#[test]
fn a_check_interval_ends_the_solve_at_the_first_of_its_multiples() -> TestResult {
    // The exploitability of the half-street game after every number of
    // iterations up to 70, as shares of the pot: a solve with a target of 0
    // runs to its limit and reports what it reached there. The schedule of
    // the checks does not change an iteration.
    const LIMIT: u64 = 70;
    const TARGET: f64 = 0.01;
    let mut curve = Vec::new();
    for iterations in 1..=LIMIT {
        let result = checked(
            Some(1),
            &format!("--target 0 --max-iterations {iterations}"),
        )?;
        assert_eq!(result["report"]["iterations"], json!(iterations));
        curve.push(result["report"]["exploitability_share"].clone());
    }
    let share = |iterations: u64| -> TestResult<f64> {
        let index = usize::try_from(iterations)? - 1;
        Ok(curve[index].as_f64().ok_or("a share")?)
    };
    // The game is above the target at its start, reaches it within the
    // limit, and does so between two multiples of 10.
    let first = (1..=LIMIT)
        .find(|&iterations| share(iterations).is_ok_and(|share| share <= TARGET))
        .ok_or("the target is reached")?;
    assert!(first > 1 && first % 10 != 0, "{first}");

    let limits = format!("--target {TARGET} --max-iterations {LIMIT}");
    let predicted = checked(None, &limits)?;
    assert_eq!(predicted["settings"]["check_interval"], Value::Null);
    for interval in [1, 2, 3, 7, 10, 20, 25, 64, 69, 70, 71, 5_000, u64::MAX] {
        let result = checked(Some(interval), &limits)?;
        assert_eq!(result["settings"]["check_interval"], json!(interval));
        // The first multiple of the interval at which the exploitability
        // is at most the target, or the limit.
        let multiples = (1..=LIMIT / interval).map(|step| step * interval);
        let mut end = LIMIT;
        for iterations in multiples {
            if share(iterations)? <= TARGET {
                end = iterations;
                break;
            }
        }
        let report = &result["report"];
        assert_eq!(report["iterations"], json!(end), "{interval}");
        assert_eq!(
            report["exploitability_share"],
            curve[usize::try_from(end)? - 1],
            "{interval}"
        );
        assert_eq!(
            report["converged"],
            json!(share(end)? <= TARGET),
            "{interval}"
        );
        // Nothing but the schedule differs in the settings.
        let mut settings = result["settings"].clone();
        settings["check_interval"] = Value::Null;
        assert_eq!(settings, predicted["settings"], "{interval}");
    }
    // A check after every iteration ends the solve where the target is
    // first reached.
    let every = checked(Some(1), &limits)?;
    assert_eq!(every["report"]["iterations"], json!(first));

    // The predicted checks are at multiples of 10. This solve ends where
    // a check every 10 iterations ends it, with the same numbers, and
    // later than a check after every iteration.
    let tenth = checked(Some(10), &limits)?;
    let end = number(&tenth, "/report/iterations")?;
    assert!(end > 0.0 && end % 10.0 == 0.0, "{end}");
    assert_eq!(predicted["report"], tenth["report"]);
    assert_eq!(predicted["hands"], tenth["hands"]);
    assert_eq!(predicted["decisions"], tenth["decisions"]);
    assert_ne!(predicted["report"], every["report"]);
    assert_ne!(predicted["decisions"], every["decisions"]);
    Ok(())
}

#[test]
fn a_check_interval_checks_at_the_start_and_at_the_limit() -> TestResult {
    // An interval above the limit leaves the check at the limit. A solve
    // that is at its target there says so, and one that is not gets the
    // line on standard error.
    let game = half_street("KcKd:0.5,QhJh:0.5", "100", "0.75");
    let line = format!("solve {game} --max-iterations 30 --check-interval 31");
    let run = reisko(&format!("{line} --target 0.01"))?;
    assert_eq!((run.status, run.stderr.as_str()), (Some(0), ""));
    let reached = run.json()?;
    assert_eq!(reached["report"]["iterations"], json!(30));
    assert_eq!(reached["report"]["converged"], json!(true));
    assert_eq!(reached["settings"]["check_interval"], json!(31));
    let run = reisko(&format!("{line} --target 0"))?;
    let missed = at_limit(&run, "0.000 percent")?;
    assert_eq!(missed["report"]["iterations"], json!(30));
    assert_eq!(missed["settings"]["check_interval"], json!(31));
    // The same iterations ran, with the same numbers.
    assert_eq!(
        missed["report"]["exploitability_share"],
        reached["report"]["exploitability_share"]
    );
    assert_eq!(missed["decisions"], reached["decisions"]);

    // The start is a multiple of every interval: a game without bets is
    // at its target before the first iteration.
    let flat = "postflop --board Ks7d4c3h2s --oop AA --ip QQ --pot 100 --stack 200 \
                --bet-sizes none --raise-sizes none --no-all-in";
    for schedule in ["", "--check-interval 1", "--check-interval 7"] {
        let result = solve(&format!("{flat} {schedule}"))?;
        assert_eq!(result["report"]["iterations"], json!(0), "{schedule}");
        assert_eq!(result["report"]["converged"], json!(true), "{schedule}");
    }
    Ok(())
}

#[test]
fn a_check_interval_does_not_depend_on_the_threads_or_the_output() -> TestResult {
    let line = format!("solve {TURN} --check-interval 7");
    let run = reisko(&line)?;
    let result = run.json()?;
    assert_eq!(result["settings"]["check_interval"], json!(7));
    let iterations = result["report"]["iterations"].as_u64().ok_or("a count")?;
    assert!(iterations > 0 && iterations % 7 == 0, "{iterations}");
    assert_eq!(result["report"]["converged"], json!(true));
    // The same bytes again, and with three threads.
    assert_eq!(reisko(&line)?.stdout, run.stdout);
    assert_eq!(reisko(&format!("{line} --threads 3"))?.stdout, run.stdout);
    let root_only = solve(&format!("{TURN} --check-interval 7 --root-only"))?;
    assert_eq!(root_only["settings"], result["settings"]);
    assert_eq!(root_only["report"], result["report"]);

    // The field is the last one of the settings, after the iteration
    // limit, with and without an interval.
    let plain = format!("solve {TURN}");
    for (line, written) in [
        (
            &line,
            "\"max_iterations\":1000,\"check_interval\":7},\"report\":",
        ),
        (
            &plain,
            "\"max_iterations\":1000,\"check_interval\":null},\"report\":",
        ),
    ] {
        let run = reisko(line)?;
        assert!(run.stdout.contains(written), "{line}");
    }
    Ok(())
}

#[test]
fn a_solve_above_the_memory_limit_is_refused() -> TestResult {
    let solved = solve(TURN)?;
    let needed = solved["report"]["memory_bytes"].as_u64().ok_or("memory")?;
    assert!(needed > 100_000);

    // One byte less than needed: refused with the needed bytes, before the
    // solve allocates.
    let below = needed - 1;
    let run = reisko(&format!("solve {TURN} --memory-limit {below}"))?;
    assert_eq!(run.status, Some(1));
    assert_eq!(run.stdout, "");
    let message = format!(
        "error: the solve needs {needed} bytes, above the memory limit of {below} bytes; raise \
         --memory-limit or use fewer sizes, fewer raises or narrower ranges\n"
    );
    assert_eq!(run.stderr, message);

    // Exactly the needed bytes are enough.
    let run = reisko(&format!("solve {TURN} --memory-limit {needed}"))?;
    assert_eq!(run.json()?, solved);

    // A limit below the size of the betting tree is refused before the
    // tree is built.
    let run = reisko(&format!("solve {TURN} --memory-limit 2kB"))?;
    assert_eq!(run.status, Some(1));
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.starts_with("error: the betting tree has "),
        "{run:?}"
    );
    assert!(
        run.stderr.contains("above the memory limit of 2000 bytes"),
        "{run:?}"
    );
    Ok(())
}

#[test]
fn invalid_spots_are_rejected() -> TestResult {
    let cases = [
        // Every hand of a range holds a board card.
        (
            "--oop KsKd --ip AK --pot 100 --stack 200",
            "the OOP range has no hands left after removing the board cards",
        ),
        (
            "--oop AK --ip 7d7h,7d7c --pot 100 --stack 200",
            "the IP range has no hands left after removing the board cards",
        ),
        // Both players hold the same two cards.
        (
            "--oop AhAd --ip AhAd --pot 100 --stack 200",
            "the two ranges have no pair of hands without a shared card",
        ),
        (
            "--oop AA --ip QQ --pot 0 --stack 200",
            "the betting tree is invalid: the starting pot must be at least 1 chip",
        ),
        (
            "--oop AA --ip QQ --pot 100 --stack 200 --rake 1.5",
            "the betting tree is invalid: the rake rate must be from 0 to 1",
        ),
        (
            "--oop AA --ip QQ --pot 100 --stack 200 --rake -0.1",
            "the betting tree is invalid: the rake rate must be from 0 to 1",
        ),
        (
            "--oop AA --ip QQ --pot 100 --stack 200 --bet-sizes 101",
            "a bet or raise size must be a positive number of at most 100 pots",
        ),
        (
            "--oop AA --ip QQ --pot 4000000000 --stack 4000000000",
            "the pot and the stacks exceed the largest supported chip count",
        ),
    ];
    for (line, message) in cases {
        let run = reisko(&format!("{RIVER} {line}"))?;
        assert_eq!(run.status, Some(1), "{line}: {run:?}");
        assert_eq!(run.stdout, "", "{line}");
        assert!(run.stderr.starts_with("error: "), "{line}: {run:?}");
        assert!(run.stderr.contains(message), "{line}: {run:?}");
        assert_eq!(run.stderr.lines().count(), 1, "{line}: {run:?}");
    }
    Ok(())
}

#[test]
fn a_check_interval_that_is_no_count_of_at_least_1_is_rejected() -> TestResult {
    let spot = "solve postflop --board Ks7d4c --oop AA --ip QQ --pot 100 --stack 200";
    let invalid = |value: &str| format!("invalid value '{value}' for '--check-interval <COUNT>'");
    let cases = [
        (
            "--check-interval 0",
            format!("{}: 0 is not in 1..", invalid("0")),
        ),
        ("--check-interval -10", invalid("-10")),
        ("--check-interval 2.5", invalid("2.5")),
        ("--check-interval 10.0", invalid("10.0")),
        ("--check-interval ten", invalid("ten")),
        ("--check-interval predicted", invalid("predicted")),
        // One above the largest count.
        (
            "--check-interval 18446744073709551616",
            invalid("18446744073709551616"),
        ),
        (
            "--check-interval",
            String::from("a value is required for '--check-interval <COUNT>'"),
        ),
        (
            "--check-interval 10 --check-interval 20",
            String::from("the argument '--check-interval <COUNT>' cannot be used multiple times"),
        ),
    ];
    for (option, message) in &cases {
        let run = reisko(&format!("{spot} {option}"))?;
        assert_eq!(run.status, Some(2), "{option}: {run:?}");
        assert_eq!(run.stdout, "", "{option}");
        assert!(run.stderr.starts_with("error: "), "{option}: {run:?}");
        assert!(run.stderr.contains(message), "{option}: {run:?}");
    }
    // An empty count.
    let mut arguments: Vec<&str> = spot.split_whitespace().collect();
    arguments.extend(["--check-interval", ""]);
    let run = reisko_args(&arguments)?;
    assert_eq!(run.status, Some(2), "{run:?}");
    assert!(run.stderr.contains(&invalid("")), "{run:?}");
    Ok(())
}

#[test]
fn invalid_command_lines_are_rejected() -> TestResult {
    let spot = "--oop AA --ip QQ --pot 100 --stack 200";
    let cases = [
        // A card that does not exist.
        (
            format!("--board Ks7d4x {spot}"),
            "invalid value 'Ks7d4x' for '--board <CARDS>'",
        ),
        // Boards that fit no street.
        (
            format!("--board Ks7d {spot}"),
            "a board has 3 cards for a flop, 4 for a turn or 5 for a river, got 2",
        ),
        (format!("--board Ks7d4c3h2s2d {spot}"), "got 6"),
        (
            format!("--board Ks7d4cKs {spot}"),
            "the card Ks is on the board twice",
        ),
        // Ranges that are not range notation.
        (
            "--board Ks7d4c --oop AA,AKx --ip QQ --pot 100 --stack 200".to_owned(),
            "invalid value 'AA,AKx' for '--oop <RANGE>'",
        ),
        (
            "--board Ks7d4c --oop AA --ip QQ:2 --pot 100 --stack 200".to_owned(),
            "invalid value 'QQ:2' for '--ip <RANGE>'",
        ),
        // Numbers that are out of range or not numbers.
        (
            "--board Ks7d4c --oop AA --ip QQ --pot -5 --stack 200".to_owned(),
            "--pot",
        ),
        (
            "--board Ks7d4c --oop AA --ip QQ --pot 100 --stack 1.5".to_owned(),
            "invalid value '1.5' for '--stack <CHIPS>'",
        ),
        (
            format!("--board Ks7d4c {spot} --bet-sizes 0.5,-1"),
            "expected sizes above 0",
        ),
        (
            format!("--board Ks7d4c {spot} --ip-raise-sizes 0"),
            "invalid value '0' for '--ip-raise-sizes <LIST>'",
        ),
        (
            format!("--board Ks7d4c {spot} --target -1"),
            "expected a number of at least 0",
        ),
        (
            format!("--board Ks7d4c {spot} --max-raises 256"),
            "invalid value '256' for '--max-raises <COUNT>'",
        ),
        (
            format!("--board Ks7d4c {spot} --threads 0"),
            "invalid value '0' for '--threads <COUNT>'",
        ),
        (
            format!("--board Ks7d4c {spot} --memory-limit 1TB"),
            "expected a number of bytes with an optional unit",
        ),
        (
            format!("--board Ks7d4c {spot} --rake-cap 5"),
            "--rake <RATE>",
        ),
        // Missing and unknown arguments.
        (
            "--board Ks7d4c --oop AA --ip QQ --pot 100".to_owned(),
            "--stack <CHIPS>",
        ),
        (
            format!("--board Ks7d4c {spot} --depth 3"),
            "unexpected argument '--depth'",
        ),
    ];
    for (line, message) in &cases {
        let run = reisko(&format!("solve postflop {line}"))?;
        assert_eq!(run.status, Some(2), "{line}: {run:?}");
        assert_eq!(run.stdout, "", "{line}");
        assert!(run.stderr.starts_with("error: "), "{line}: {run:?}");
        assert!(run.stderr.contains(message), "{line}: {run:?}");
    }

    // An empty range.
    let run = reisko_args(&[
        "solve", "postflop", "--board", "Ks7d4c", "--oop", "", "--ip", "QQ", "--pot", "100",
        "--stack", "200",
    ])?;
    assert_eq!(run.status, Some(2), "{run:?}");
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("for '--oop <RANGE>'"), "{run:?}");
    Ok(())
}
