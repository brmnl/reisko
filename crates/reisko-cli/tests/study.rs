//! Tests of `reisko evaluate`, `range`, `report` and `sample`. They run the
//! built command on the pack of a tiny job and compare its numbers with the
//! study functions called directly.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use common::{
    Run, TINY, TestResult, generate, list, number, numbers, reisko_args, result, text, with_suffix,
};
use reisko_cards::Card;
use reisko_reader::PackReader;
use reisko_study::{
    Evaluated, Evaluation, FlopType, Group, LaterSpot, Library, LiveOptions, OffTree, Spot,
    SpotFilter,
};
use reisko_tree::{Action, Position};
use serde_json::Value;

use Action::{Bet, Call, Check};

/// Returns the pack of the tiny job. It is generated once per process, under
/// a name of this process, and then moved to the name that all tests read.
/// A test runner can run every test in a process of its own, and a pack
/// that is moved into place is never read half written.
fn pack() -> TestResult<PathBuf> {
    static PACK: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let written = PACK.get_or_init(|| written().map_err(|error| error.to_string()));
    Ok(written.clone()?)
}

fn written() -> TestResult<PathBuf> {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reisko-study");
    fs::create_dir_all(&directory)?;
    let own = directory.join(format!("tiny-{}.pack", std::process::id()));
    result(&generate(TINY, &own, "--overwrite")?)?;
    fs::remove_file(with_suffix(&own, ".report.json"))?;
    let shared = directory.join("tiny.pack");
    fs::rename(&own, &shared)?;
    Ok(shared)
}

fn library() -> TestResult<Library> {
    Ok(Library::new(PackReader::open(pack()?)?)?)
}

/// Runs a command on the pack with more arguments, which are separated by
/// whitespace.
fn run(command: &str, arguments: &str) -> TestResult<Run> {
    let pack = pack()?;
    let pack = pack.to_string_lossy();
    let mut all = vec![command, &pack];
    all.extend(arguments.split_whitespace());
    reisko_args(&all)
}

/// Runs a command on the pack and parses its result.
fn json(command: &str, arguments: &str) -> TestResult<Value> {
    run(command, &format!("{arguments} --json"))?.json()
}

fn cards<const N: usize>(codes: &str) -> TestResult<[Card; N]> {
    let cards = Card::parse_list(codes)?;
    Ok(<[Card; N]>::try_from(cards).map_err(|_| "another number of cards")?)
}

/// Returns `true` if a line of a text starts with the given words.
fn has_line(text: &str, start: &str) -> bool {
    text.lines().any(|line| line.starts_with(start))
}

/// Returns numbers as their bits, so that they are compared exactly.
fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// Returns the list of numbers that every entry of a list has under a key.
fn column(value: &Value, pointer: &str, key: &str) -> TestResult<Vec<f64>> {
    list(value, pointer)?
        .iter()
        .map(|entry| {
            entry[key]
                .as_f64()
                .ok_or_else(|| format!("no number {key} in {pointer}").into())
        })
        .collect()
}

/// Returns an action as a result writes it.
fn written_as(action: Action) -> (&'static str, Option<u64>) {
    match action {
        Action::Fold => ("fold", None),
        Action::Check => ("check", None),
        Action::Call => ("call", None),
        Action::Bet(chips) => ("bet", Some(u64::from(chips))),
        Action::Raise(chips) => ("raise", Some(u64::from(chips))),
        Action::AllIn(chips) => ("all_in", Some(u64::from(chips))),
    }
}

/// Checks the evaluation of a result against an evaluation of the library.
fn check_evaluation(found: &Value, expected: &Evaluation) -> TestResult {
    assert_eq!(found["schema"], 1);
    assert_eq!(found["kind"], "evaluation");
    assert_eq!(found["covered"], true);
    assert_eq!(found["not_covered"], Value::Null);
    let view = &found["evaluation"];
    assert_eq!(view["node"], expected.node());
    let player = match expected.player() {
        Position::OutOfPosition => "out_of_position",
        Position::InPosition => "in_position",
    };
    assert_eq!(view["player"], player);
    assert_eq!(view["pot"], expected.pot());
    let actions = list(view, "/actions")?;
    assert_eq!(actions.len(), expected.actions().len());
    for (action, result) in actions.iter().zip(expected.actions()) {
        let (name, amount) = written_as(result.action());
        assert_eq!(action["action"], name);
        assert_eq!(action["amount"].as_u64(), amount);
    }
    let frequencies: Vec<f64> = expected
        .actions()
        .iter()
        .map(reisko_study::ActionResult::frequency)
        .collect();
    let values: Vec<f64> = expected
        .actions()
        .iter()
        .map(reisko_study::ActionResult::value)
        .collect();
    assert_eq!(
        bits(&column(view, "/actions", "frequency")?),
        bits(&frequencies)
    );
    assert_eq!(bits(&column(view, "/actions", "value")?), bits(&values));
    assert_eq!(view["best"], expected.best());
    assert_eq!(
        number(view, "/value")?.to_bits(),
        expected.value().to_bits()
    );
    match expected.selected() {
        None => assert_eq!(view["selected"], Value::Null),
        Some(selected) => {
            let loss = selected.loss();
            assert_eq!(view["selected"]["index"], selected.index());
            assert_eq!(
                number(view, "/selected/loss_chips")?.to_bits(),
                loss.chips().to_bits()
            );
            assert_eq!(
                view["selected"]["loss_big_blinds"]
                    .as_f64()
                    .map(f64::to_bits),
                loss.big_blinds().map(f64::to_bits)
            );
            assert_eq!(
                number(view, "/selected/loss_pot_share")?.to_bits(),
                loss.pot_share().to_bits()
            );
        }
    }
    assert_eq!(view["approximate"], expected.is_approximate());
    assert_eq!(
        list(view, "/translations")?.len(),
        expected.translations().len()
    );
    let reference = expected.reference();
    assert_eq!(view["reference"]["job"], reference.job());
    assert_eq!(view["reference"]["generated"], reference.generated());
    assert_eq!(
        view["reference"]["solver_version"],
        reference.solver_version()
    );
    assert_eq!(
        view["reference"]["exploitability_share"]
            .as_f64()
            .map(f64::to_bits),
        reference.exploitability_share().map(f64::to_bits)
    );
    Ok(())
}

fn covered(library: &Library, spot: &Spot) -> TestResult<Evaluation> {
    match library.evaluate(spot)? {
        Evaluated::Covered(evaluation) => Ok(evaluation),
        Evaluated::NotCovered(reason) => Err(format!("not covered: {reason:?}").into()),
    }
}

#[test]
fn evaluate_gives_the_numbers_of_the_library() -> TestResult {
    let library = library()?;
    let flop = cards("Ks 7d 4c")?;

    // The start of the flop, without a selected action.
    let found = json("evaluate", "--flop Ks7d4c --hand AhAd")?;
    let expected = covered(&library, &Spot::new(flop, cards("Ah Ad")?))?;
    check_evaluation(&found, &expected)?;
    assert_eq!(
        (text(&found, "/flop")?, text(&found, "/hand")?),
        ("Ks7d4c", "AhAd")
    );
    assert_eq!(list(&found, "/line")?.len(), 0);
    assert_eq!(found["turn"], Value::Null);
    assert_eq!(found["evaluation"]["reference"]["kind"], "stored");
    assert_eq!(found["evaluation"]["reference"]["iterations"], Value::Null);

    // After a check, with a selected action and the size of a big blind.
    // The chips of the bet are not needed: the decision has one bet.
    let arguments = "--flop Ks7d4c --hand QhQd --line check --select bet --big-blind 10";
    let found = json("evaluate", arguments)?;
    let spot = Spot::new(flop, cards("Qh Qd")?)
        .after(&[Check])
        .selecting(Bet(50))
        .with_big_blind(10.0);
    let expected = covered(&library, &spot)?;
    check_evaluation(&found, &expected)?;
    let loss = number(&found, "/evaluation/selected/loss_chips")?;
    assert!(loss > 0.0);
    let in_big_blinds = number(&found, "/evaluation/selected/loss_big_blinds")?;
    assert_eq!(in_big_blinds.to_bits(), (loss / 10.0).to_bits());

    // The flop with other suits is the same spot.
    let renamed = json("evaluate", "--flop Kh7s4d --hand QcQs --line check")?;
    assert_eq!(
        bits(&column(&renamed, "/evaluation/actions", "value")?),
        bits(&column(&found, "/evaluation/actions", "value")?)
    );

    // The text names the best action, the loss and the reference.
    let shown = run("evaluate", arguments)?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    for part in [
        "flop Ks7d4c, hand QhQd, line check\n",
        "node 1: in_position acts, pot 100\n",
        "best\n",
        "selected\n",
        &format!("loss of the selected action: {loss:.3} chips, {in_big_blinds:.3} big blinds"),
        "reference: the stored solution; job tiny,",
    ] {
        assert!(shown.stdout.contains(part), "{part}: {shown:?}");
    }
    Ok(())
}

#[test]
fn a_spot_that_is_not_covered_is_a_result() -> TestResult {
    for (arguments, reason, place) in [
        ("--flop As7d4c --hand KhKd", "flop", None),
        ("--flop Ks7d4c --hand QhQd", "hand", None),
        (
            "--flop Ks7d4c --hand QhQd --line check,bet:40",
            "line",
            Some(1),
        ),
        (
            "--flop Ks7d4c --hand AhAd --select bet:70",
            "selected",
            None,
        ),
        (
            "--flop Ks7d4c --hand AhAd --line check,check",
            "after_the_flop",
            None,
        ),
    ] {
        let found = json("evaluate", arguments)?;
        assert_eq!(found["kind"], "evaluation", "{arguments}");
        assert_eq!(found["covered"], false, "{arguments}");
        assert_eq!(found["evaluation"], Value::Null, "{arguments}");
        assert_eq!(found["not_covered"]["reason"], reason, "{arguments}");
        assert_eq!(found["not_covered"]["place"].as_u64(), place, "{arguments}");
        let street = place.map(|_| "flop");
        assert_eq!(found["not_covered"]["street"].as_str(), street);

        // The exit status is 0, and the text says why.
        let shown = run("evaluate", arguments)?;
        assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
        let sentence = text(&found, "/not_covered/text")?;
        assert!(
            shown
                .stdout
                .ends_with(&format!("not covered: {sentence}\n")),
            "{shown:?}"
        );
    }
    Ok(())
}

#[test]
fn evaluate_translates_a_size_on_request() -> TestResult {
    let library = library()?;
    let flop = cards("Ks 7d 4c")?;
    let arguments = "--flop Ks7d4c --hand AhAd --line check,bet:40 --select call --translate";
    let found = json("evaluate", arguments)?;
    let spot = Spot::new(flop, cards("Ah Ad")?)
        .after(&[Check, Bet(40)])
        .selecting(Call)
        .with_off_tree(OffTree::Translate);
    check_evaluation(&found, &covered(&library, &spot)?)?;
    assert_eq!(found["evaluation"]["approximate"], true);
    let translation = &found["evaluation"]["translations"][0];
    assert_eq!(translation["place"], 1);
    assert_eq!(
        (
            &translation["played"]["action"],
            &translation["played"]["amount"]
        ),
        (&Value::from("bet"), &Value::from(40))
    );
    assert_eq!(translation["used"]["amount"], 50);
    // The line is written as it was played.
    assert_eq!(found["line"][1]["amount"], 40);

    // A selected size that the tree does not have.
    let found = json(
        "evaluate",
        "--flop Ks7d4c --hand AhAd --select bet:60 --translate",
    )?;
    let translation = &found["evaluation"]["translations"][0];
    assert_eq!(translation["place"], Value::Null);
    assert_eq!(translation["used"]["amount"], 50);
    assert_eq!(found["evaluation"]["selected"]["index"], 1);

    let shown = run("evaluate", arguments)?;
    assert!(
        shown
            .stdout
            .contains("translated: the action 2 of the line, bet:40, counts as bet:50\n"),
        "{shown:?}"
    );
    assert!(shown.stdout.contains("approximate: "), "{shown:?}");
    Ok(())
}

#[test]
fn evaluate_solves_the_turn_and_the_river_on_request() -> TestResult {
    let library = library()?;
    let flop = cards("Ks 7d 4c")?;
    let [turn] = cards("2h")?;
    let [river] = cards("3s")?;
    let solve = library
        .solve_turn(flop, &[Check, Check], turn, &LiveOptions::new(), |_| false)?
        .covered()
        .ok_or("the line leads to the turn")?;

    // A decision of the turn.
    let arguments = "--flop Ks7d4c --hand QhQd --line check,check --turn 2h --turn-line check \
                     --select check";
    let found = json("evaluate", arguments)?;
    let spot = LaterSpot::new(cards("Qh Qd")?)
        .after(&[Check])
        .selecting(Check);
    let expected = solve.evaluate(&spot)?.covered().ok_or("covered")?;
    check_evaluation(&found, &expected)?;
    let reference = &found["evaluation"]["reference"];
    assert_eq!(reference["kind"], "live_solve");
    assert_eq!(reference["iterations"], solve.report().iterations());
    assert_eq!(reference["converged"], solve.report().converged());
    assert_eq!(found["turn"], "2h");
    assert_eq!(found["turn_line"][0]["action"], "check");
    assert_eq!(found["river"], Value::Null);
    let shown = run("evaluate", arguments)?;
    assert!(shown.stdout.contains("turn 2h, line check\n"), "{shown:?}");
    let source = "reference: a live solve from ranges, not a safe re-solve,";
    assert!(shown.stdout.contains(source), "{shown:?}");

    // A decision of the river, with the limits of the solve given.
    let found = json(
        "evaluate",
        "--flop Ks7d4c --hand AhAd --line check,check --turn 2h --turn-line check,check \
         --river 3s --target 0.003 --max-iterations 1000 --memory-limit 1GiB",
    )?;
    let spot = LaterSpot::new(cards("Ah Ad")?)
        .after(&[Check, Check])
        .on_river(river, &[]);
    let expected = solve.evaluate(&spot)?.covered().ok_or("covered")?;
    check_evaluation(&found, &expected)?;
    assert_eq!(found["river"], "3s");
    assert_eq!(list(&found, "/river_line")?.len(), 0);

    // Lines that do not lead to the decision name their street.
    for (arguments, reason, street, place) in [
        ("--line check --turn 2h", "line", Some("flop"), Some(1)),
        (
            "--line bet:40,call --turn 2h",
            "line",
            Some("flop"),
            Some(0),
        ),
        (
            "--line check,check --turn 2h --turn-line bet:50",
            "line",
            Some("turn"),
            Some(0),
        ),
        (
            "--line check,check --turn 2h --river 3s",
            "line",
            Some("turn"),
            Some(0),
        ),
        (
            "--line check,check --turn 2h --turn-line check,check",
            "river",
            None,
            None,
        ),
        ("--line bet,fold --turn 2h", "ended", None, None),
    ] {
        let found = json(
            "evaluate",
            &format!("--flop Ks7d4c --hand AhAd {arguments}"),
        )?;
        assert_eq!(found["covered"], false, "{arguments}");
        let not_covered = &found["not_covered"];
        assert_eq!(not_covered["reason"], reason, "{arguments}");
        assert_eq!(not_covered["street"].as_str(), street, "{arguments}");
        assert_eq!(not_covered["place"].as_u64(), place, "{arguments}");
    }
    Ok(())
}

#[test]
fn range_gives_the_view_of_the_library() -> TestResult {
    let library = library()?;
    let view = library
        .range_view(cards("Ts 9s 2s")?, &[Check])?
        .covered()
        .ok_or("the pack holds the flop")?;
    let found = json("range", "--flop Ts9s2s --line check --hands")?;
    assert_eq!(
        (&found["schema"], &found["kind"]),
        (&Value::from(1), &Value::from("range"))
    );
    assert_eq!(found["covered"], true);
    let range = &found["range"];
    assert_eq!(range["node"], view.node());
    assert_eq!(range["player"], "in_position");
    assert_eq!(range["pot"], view.pot());
    assert_eq!(number(range, "/weight")?.to_bits(), view.weight().to_bits());
    assert_eq!(range["actions"][1]["amount"], 50);

    let summary = view.summary();
    for (index, row) in summary.iter().enumerate() {
        let written = &range["summary"][index];
        assert_eq!(written["action"], written_as(row.action()).0);
        for (key, expected) in [
            ("frequency", row.frequency()),
            ("made", row.share(Group::Made)),
            ("draw", row.share(Group::Draw)),
            ("nothing", row.share(Group::Nothing)),
        ] {
            let number = written[key].as_f64().ok_or("a number")?;
            assert_eq!(number.to_bits(), expected.to_bits(), "{key}");
        }
    }
    assert_eq!(list(range, "/summary")?.len(), summary.len());

    let classes = list(range, "/classes")?;
    assert_eq!(classes.len(), view.classes().len());
    for (written, row) in classes.iter().zip(view.classes()) {
        assert_eq!(written["class"], row.class().to_string());
        assert_eq!(written["hands"], row.hands());
        assert_eq!(
            bits(&numbers(written, "/frequencies")?),
            bits(row.frequencies())
        );
        assert_eq!(bits(&numbers(written, "/values")?), bits(row.values()));
        assert_eq!(
            number(written, "/weight")?.to_bits(),
            row.weight().to_bits()
        );
    }

    let hands = list(range, "/hands")?;
    assert_eq!(hands.len(), view.hands().len());
    for (written, row) in hands.iter().zip(view.hands()) {
        let [first, second] = row.hand();
        assert_eq!(written["hand"], format!("{first}{second}"));
        assert_eq!(
            bits(&numbers(written, "/frequencies")?),
            bits(row.frequencies())
        );
        assert_eq!(bits(&numbers(written, "/values")?), bits(row.values()));
        assert_eq!(written["flush_draw"], row.category().flush_draw());
    }
    // Two queens with the queen of spades have a pair and a flush draw.
    let queens = hands
        .iter()
        .find(|hand| hand["hand"] == "QsQh")
        .ok_or("the hand is in the range")?;
    assert_eq!(
        (&queens["group"], &queens["made"], &queens["flush_draw"]),
        (
            &Value::from("made"),
            &Value::from("overpair"),
            &Value::from(true)
        )
    );

    // Without --hands the hands are left out, and the text has the tables.
    let found = json("range", "--flop Ts9s2s --line check")?;
    assert_eq!(found["range"]["hands"], Value::Null);
    let shown = run("range", "--flop Ts9s2s --line check")?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    for part in [
        "flop Ts9s2s, line check\n",
        "node 1: in_position acts, pot 100, weight of the range 16.000\n",
        "how the range takes each action\n",
        "by hand class: frequencies of the actions | values in chips\n",
        "class  hands  weight",
    ] {
        assert!(shown.stdout.contains(part), "{part}: {shown:?}");
    }
    assert!(has_line(&shown.stdout, "AQs "), "{shown:?}");
    assert!(!shown.stdout.contains("by hand:"), "{shown:?}");
    let shown = run("range", "--flop Ts9s2s --line check --hands")?;
    assert!(shown.stdout.contains("by hand:"), "{shown:?}");
    assert!(has_line(&shown.stdout, "QsQh "), "{shown:?}");
    Ok(())
}

#[test]
fn range_and_report_say_what_is_not_covered() -> TestResult {
    for (command, arguments, reason) in [
        ("range", "--flop As7d4c", "flop"),
        ("range", "--flop Ks7d4c --line bet:40", "line"),
        (
            "range",
            "--flop Ks7d4c --line check,check",
            "after_the_flop",
        ),
        ("report", "--line bet:40", "line"),
        ("report", "--line check,check", "after_the_flop"),
    ] {
        let found = json(command, arguments)?;
        assert_eq!(found["covered"], false, "{command} {arguments}");
        assert_eq!(found["not_covered"]["reason"], reason);
        let key = if command == "range" {
            "range"
        } else {
            "report"
        };
        assert_eq!(found[key], Value::Null);
        let shown = run(command, arguments)?;
        assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
        assert!(has_line(&shown.stdout, "not covered: "), "{shown:?}");
    }
    Ok(())
}

#[test]
fn report_gives_the_sums_of_the_library() -> TestResult {
    let library = library()?;
    let report = library
        .report(&[Check])?
        .covered()
        .ok_or("the pack holds the decision")?;
    let found = json("report", "--line check --flops")?;
    assert_eq!(found["kind"], "decision_report");
    assert_eq!(found["covered"], true);
    let view = &found["report"];
    assert_eq!(view["node"], report.node());
    assert_eq!(view["player"], "in_position");
    assert_eq!(view["actions"][1]["action"], "bet");

    let check = |written: &Value, totals: &reisko_study::Totals| -> TestResult {
        let frequencies: Vec<f64> = (0..report.actions().len())
            .filter_map(|action| totals.frequency(action))
            .collect();
        assert_eq!(bits(&numbers(written, "/frequencies")?), bits(&frequencies));
        assert_eq!(
            written["mean_value"].as_f64().map(f64::to_bits),
            totals.mean_value().map(f64::to_bits)
        );
        assert_eq!(
            number(written, "/weight")?.to_bits(),
            totals.weight().to_bits()
        );
        Ok(())
    };
    check(&view["total"], &report.total())?;
    assert_eq!(view["total"]["flops"], 3);
    // The three flops stand for 24, 12 and 4 actual flops.
    assert_eq!(view["total"]["stands_for"], 40);

    let rows = list(view, "/by_type")?;
    let row = |feature: &str, value: &str| {
        rows.iter()
            .find(|row| row["feature"] == feature && row["value"] == value)
            .ok_or_else(|| format!("no row {feature} {value}"))
    };
    check(row("paired", "yes")?, &report.over(FlopType::is_paired))?;
    check(row("paired", "no")?, &report.over(|flop| !flop.is_paired()))?;
    check(
        row("suits", "monotone")?,
        &report.over(FlopType::is_monotone),
    )?;
    check(
        row("connected", "no")?,
        &report.over(|flop| !flop.is_connected()),
    )?;
    assert_eq!(row("paired", "yes")?["flops"], 1);
    assert_eq!(row("paired", "no")?["stands_for"], 28);
    // A type without a flop in the pack has no row.
    assert!(row("suits", "two_tone").is_err());
    assert!(row("connected", "yes").is_err());
    let high_cards: Vec<&str> = rows
        .iter()
        .filter(|row| row["feature"] == "high_card")
        .filter_map(|row| row["value"].as_str())
        .collect();
    assert_eq!(high_cards, ["K", "T", "8"]);

    let flops = list(view, "/flops")?;
    assert_eq!(flops.len(), report.flops().len());
    for (written, line) in flops.iter().zip(report.flops()) {
        let [first, second, third] = line.flop();
        assert_eq!(written["flop"], format!("{first}{second}{third}"));
        assert_eq!(written["stands_for"], line.stands_for());
        assert_eq!(written["paired"], line.flop_type().is_paired());
        check(written, line.totals())?;
    }

    let found = json("report", "--line check")?;
    assert_eq!(found["report"]["flops"], Value::Null);
    let shown = run("report", "")?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    for part in ["line -\n", "node 0: out_of_position acts, pot 100\n"] {
        assert!(shown.stdout.contains(part), "{part}: {shown:?}");
    }
    assert!(has_line(&shown.stdout, "all "), "{shown:?}");
    assert!(has_line(&shown.stdout, "high_card K "), "{shown:?}");
    assert!(!shown.stdout.contains("4c7dKh"), "{shown:?}");
    let shown = run("report", "--flops")?;
    assert!(has_line(&shown.stdout, "4c7dKh "), "{shown:?}");
    Ok(())
}

#[test]
fn sample_draws_the_spots_of_the_library() -> TestResult {
    let library = library()?;
    let found = json("sample", "--count 8 --seed 5")?;
    assert_eq!(
        (&found["kind"], &found["seed"], &found["count"]),
        (&Value::from("sample"), &Value::from(5), &Value::from(8))
    );
    let expected = library.sample(&SpotFilter::new(), 8, 5)?;
    let spots = list(&found, "/spots")?;
    assert_eq!(spots.len(), 8);
    for (written, sampled) in spots.iter().zip(&expected) {
        let spot = sampled.spot();
        let [first, second, third] = spot.flop();
        assert_eq!(written["flop"], format!("{first}{second}{third}"));
        let [first, second] = spot.hand();
        assert_eq!(written["hand"], format!("{first}{second}"));
        assert_eq!(list(written, "/line")?.len(), spot.line().len());
        assert_eq!(written["node"], sampled.node());
        assert_eq!(
            written["gap"].as_f64().map(f64::to_bits),
            sampled.gap().map(f64::to_bits)
        );
    }
    // The same seed gives the same spots, and another seed gives others.
    assert_eq!(json("sample", "--count 8 --seed 5")?, found);
    assert_ne!(
        json("sample", "--count 8 --seed 6")?["spots"],
        found["spots"]
    );

    // The filters are those of the library.
    let arguments = "--count 6 --seed 2 --position ip --line check --line bet --paired false \
                     --monotone true --connected false --high-card 9-T --min-gap 0.01 \
                     --max-gap 0.5";
    let found = json("sample", arguments)?;
    let filter = SpotFilter::new()
        .with_position(Position::InPosition)
        .with_lines(&[vec![Check], vec![Bet(50)]])
        .with_paired(false)
        .with_monotone(true)
        .with_connected(false)
        .with_high_card(reisko_cards::Rank::Nine, reisko_cards::Rank::Ten)
        .with_gap(0.01, 0.5);
    let expected = library.sample(&filter, 6, 2)?;
    let spots = list(&found, "/spots")?;
    assert_eq!(spots.len(), expected.len());
    assert_ne!(spots.len(), 0);
    for (written, sampled) in spots.iter().zip(&expected) {
        assert_eq!(written["flop"], "2c9cTc");
        assert_eq!(written["player"], "in_position");
        let [first, second] = sampled.spot().hand();
        assert_eq!(written["hand"], format!("{first}{second}"));
        let gap = written["gap"].as_f64().ok_or("a gap")?;
        assert!((0.01..=0.5).contains(&gap));
    }

    // No flop of the pack has an ace as its highest card.
    let shown = run("sample", "--count 4 --high-card A")?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    assert_eq!(shown.stdout, "# 0 of 4 spots were found\n");
    Ok(())
}

#[test]
fn a_sampled_spot_is_the_arguments_of_evaluate() -> TestResult {
    let shown = run("sample", "--count 5 --seed 9")?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    let found = json("sample", "--count 5 --seed 9")?;
    let lines: Vec<&str> = shown.stdout.lines().collect();
    assert_eq!(lines.len(), 5);
    for (line, spot) in lines.iter().zip(list(&found, "/spots")?) {
        let (arguments, comment) = line.split_once('#').ok_or("a comment")?;
        assert_eq!(arguments.trim(), text(spot, "/arguments")?);
        assert!(comment.contains("gap ") && comment.ends_with(" of the pot"));
        let evaluated = json("evaluate", arguments)?;
        assert_eq!(evaluated["covered"], true, "{line}");
        assert_eq!(evaluated["evaluation"]["node"], spot["node"]);
        // The gap is that between the two highest values of the hand.
        let mut values = column(&evaluated, "/evaluation/actions", "value")?;
        values.sort_by(|first, second| second.total_cmp(first));
        let pot = number(&evaluated, "/evaluation/pot")?;
        let gap = number(spot, "/gap")?;
        assert!(
            ((values[0] - values[1]) / pot - gap).abs() < 1e-12,
            "{line}"
        );
    }
    Ok(())
}

#[test]
fn invalid_arguments_are_rejected() -> TestResult {
    // The command line is invalid: exit status 2 and a pointer to the help.
    for (command, arguments) in [
        ("evaluate", "--hand AhAd"),
        ("evaluate", "--flop Ks7d4c"),
        ("evaluate", "--flop Ks7d --hand AhAd"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --line limp"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --line check:5"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --select check,bet"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --big-blind 0"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --turn-line check"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --river 3s"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --target 0.01"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --turn 2h3h"),
        ("range", ""),
        ("range", "--flop Ks7d4c --line bet:x"),
        ("report", "--line raise:"),
        ("report", "--flop Ks7d4c"),
        ("sample", "--count 0"),
        ("sample", "--count 10001"),
        ("sample", "--paired maybe"),
        ("sample", "--high-card 1"),
        ("sample", "--position button"),
        ("sample", "--min-gap -0.1"),
    ] {
        let shown = run(command, arguments)?;
        assert_eq!(shown.status, Some(2), "{command} {arguments}: {shown:?}");
        assert_eq!(shown.stdout, "", "{command} {arguments}");
        assert!(shown.stderr.contains("try '--help'"), "{shown:?}");
    }

    // The arguments do not fit the pack: exit status 1 and the reason.
    for (command, arguments, reason) in [
        (
            "evaluate",
            "--flop Ks7d4c --hand AhKs",
            "the card Ks is given more than once",
        ),
        (
            "evaluate",
            "--flop Ks7d4c --hand AhAd --line check,check --turn 2h --river 2h",
            "the card 2h is given more than once",
        ),
        (
            "evaluate",
            "--flop Ks7d4c --hand AhAd --line check,raise",
            "the action 2 of the line, raise, is not of the actions of the decision: check, \
             bet:50",
        ),
        (
            "evaluate",
            "--flop Ks7d4c --hand AhAd --line bet:40 --translate --select bet",
            "the selected action, bet, needs its chips",
        ),
        (
            "evaluate",
            "--flop Ks7d4c --hand AhAd --line check,check --turn 2h --memory-limit 10",
            "the live solve failed: the solve needs",
        ),
        (
            "range",
            "--flop Ks7d4c --line raise",
            "the action 1 of the line, raise, is not of the actions of the decision",
        ),
        (
            "sample",
            "--line check,bet:40,raise",
            "the action 3 of the line, raise, needs its chips",
        ),
    ] {
        let shown = run(command, arguments)?;
        assert_eq!(shown.status, Some(1), "{command} {arguments}: {shown:?}");
        assert_eq!(shown.stdout, "", "{command} {arguments}");
        assert!(shown.stderr.starts_with("error: "), "{shown:?}");
        assert!(shown.stderr.contains(reason), "{reason}: {shown:?}");
    }

    // A file that is not a pack.
    let missing = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reisko-study-no-such.pack");
    let missing = missing.to_string_lossy();
    for arguments in [
        vec!["evaluate", &missing, "--flop", "Ks7d4c", "--hand", "AhAd"],
        vec!["range", &missing, "--flop", "Ks7d4c"],
        vec!["report", &missing],
        vec!["sample", &missing],
    ] {
        let shown = reisko_args(&arguments)?;
        assert_eq!(shown.status, Some(1), "{arguments:?}: {shown:?}");
        assert!(
            shown.stderr.contains("reisko-study-no-such.pack"),
            "{shown:?}"
        );
    }
    Ok(())
}

#[test]
fn lines_sizes_and_gaps_are_checked() -> TestResult {
    // The command line is invalid: exit status 2 and a pointer to the help.
    for (command, arguments) in [
        // A big blind is a finite number of at least one chip.
        ("evaluate", "--flop Ks7d4c --hand AhAd --big-blind 1e-320"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --big-blind 0.5"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --big-blind inf"),
        // A bet of no chips is no bet, also with --translate.
        (
            "evaluate",
            "--flop Ks7d4c --hand AhAd --line bet:0 --translate",
        ),
        ("evaluate", "--flop Ks7d4c --hand AhAd --select bet:0"),
        ("range", "--flop Ks7d4c --line check,bet:0"),
        ("report", "--line raise:0"),
        ("sample", "--line all_in:0"),
        // An empty action of a line.
        ("evaluate", "--flop Ks7d4c --hand AhAd --line check,"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --select ,"),
        ("range", "--flop Ks7d4c --line ,,"),
        ("report", "--line ,check"),
        ("sample", "--line check,,bet"),
        ("inspect", "--flop Ks7d4c --line check,"),
        // `inspect` checks a line as the other commands do.
        ("inspect", "--flop Ks7d4c --line bet:0"),
        ("inspect", "--flop Ks7d4c --line limp"),
        ("inspect", "--flop Ks7d4c --line check:5"),
        ("inspect", "--flop Ks7d4c --line bet:99999999999"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --select limp"),
        ("evaluate", "--flop Ks7d4c --hand AhAd --select check:5"),
        (
            "evaluate",
            "--flop Ks7d4c --hand AhAd --select bet:99999999999",
        ),
        ("range", "--flop Ks7d4c --line bet:99999999999"),
        // The smallest gap is above the largest.
        ("sample", "--min-gap 0.5 --max-gap 0.1"),
    ] {
        let shown = run(command, arguments)?;
        assert_eq!(shown.status, Some(2), "{command} {arguments}: {shown:?}");
        assert_eq!(shown.stdout, "", "{command} {arguments}");
        assert!(shown.stderr.contains("try '--help'"), "{shown:?}");
    }

    // The arguments do not fit the pack: exit status 1 and the reason.
    for (command, arguments, reason) in [
        // A line of `sample` that leads to no decision of the flop.
        (
            "sample",
            "--line bet:21",
            "the action 1 of the line, bet:21, is not of the actions of the decision: check, \
             bet:50",
        ),
        (
            "sample",
            "--line check --line check,bet:40",
            "the action 2 of the line, bet:40, is not of the actions of the decision: check, \
             bet:50",
        ),
        (
            "sample",
            "--line check,check",
            "the line check,check leads to no decision of the flop",
        ),
        (
            "sample",
            "--line bet,fold",
            "the line bet:50,fold leads to no decision of the flop",
        ),
        (
            "sample",
            "--line check,check,bet:50",
            "the action 3 of the line, bet:50, comes after the last action of the street",
        ),
        // With --turn, a size of the line of the flop is not translated.
        (
            "evaluate",
            "--flop Ks7d4c --hand AhAd --line bet:40,call --turn 2h --translate",
            "the action 1 of the line, bet:40, is not of the actions of the decision: check, \
             bet:50; --translate does not replace a size of the line of the flop when --turn is \
             given",
        ),
    ] {
        let shown = run(command, arguments)?;
        assert_eq!(shown.status, Some(1), "{command} {arguments}: {shown:?}");
        assert_eq!(shown.stdout, "", "{command} {arguments}");
        assert_eq!(shown.stderr.lines().count(), 1, "{shown:?}");
        assert!(shown.stderr.starts_with("error: "), "{shown:?}");
        assert!(shown.stderr.contains(reason), "{reason}: {shown:?}");
    }

    // The message of the gaps names both options.
    let shown = run("sample", "--min-gap 0.5 --max-gap 0.1")?;
    let reason = "the smallest gap of --min-gap, 0.5, is above the largest gap of --max-gap, 0.1";
    assert!(shown.stderr.contains(reason), "{shown:?}");
    assert!(shown.stderr.contains("Usage: reisko sample"), "{shown:?}");
    // The same gap for both is a filter, and a text without any action is
    // the empty line.
    let shown = run("sample", "--min-gap 0.1 --max-gap 0.1 --count 2")?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    let pack = pack()?;
    let pack = pack.to_string_lossy();
    let empty = ["sample", &pack, "--count", "2", "--line", "", "--json"];
    let found = reisko_args(&empty)?.json()?;
    assert_eq!(list(&found, "/spots")?.len(), 2);
    for spot in list(&found, "/spots")? {
        assert_eq!(spot["node"], 0);
    }
    Ok(())
}

/// A job whose tree has the all-in: the first decision is `check`,
/// `bet:20`, `bet:45` and `all_in:200`. It is solved roughly, which is
/// enough to compare commands with each other.
const ALL_IN_JOB: &str = r#"{
  "schema": 1,
  "name": "all-in",
  "ranges": { "out_of_position": "KK+, AKs", "in_position": "QQ-JJ, AQs" },
  "pot": 60,
  "stack": 200,
  "tree": {
    "max_raises": 0,
    "sizes": {
      "flop": {
        "out_of_position": { "bets": [0.33, 0.75], "raises": [] },
        "in_position": { "bets": [0.33, 0.75], "raises": [] }
      },
      "turn": {
        "out_of_position": { "bets": [], "raises": [] },
        "in_position": { "bets": [], "raises": [] }
      },
      "river": {
        "out_of_position": { "bets": [], "raises": [] },
        "in_position": { "bets": [], "raises": [] }
      }
    }
  },
  "flops": ["Ks 7d 4c"],
  "solve": { "target": 0.05, "max_iterations": 30 },
  "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}"#;

#[test]
fn a_bet_of_all_chips_is_the_all_in_in_every_command() -> TestResult {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reisko-study");
    fs::create_dir_all(&directory)?;
    let job = directory.join(format!("all-in-{}.json", std::process::id()));
    fs::write(&job, ALL_IN_JOB)?;
    let pack = directory.join(format!("all-in-{}.pack", std::process::id()));
    result(&generate(&job.to_string_lossy(), &pack, "--overwrite")?)?;
    let pack_text = pack.to_string_lossy();
    let json = |command: &str, arguments: &str| -> TestResult<Value> {
        let mut all = vec![command, &pack_text];
        all.extend(arguments.split_whitespace());
        all.push("--json");
        reisko_args(&all)?.json()
    };

    // The tree names a bet of all chips an all-in.
    let first = json("evaluate", "--flop Ks7d4c --hand AhAd")?;
    let actions: Vec<String> = list(&first, "/evaluation/actions")?
        .iter()
        .map(|action| format!("{} {}", action["action"], action["amount"]))
        .collect();
    assert_eq!(
        actions,
        [
            "\"check\" null",
            "\"bet\" 20",
            "\"bet\" 45",
            "\"all_in\" 200"
        ]
    );

    // Every command takes the all-in under the name of a bet with its
    // chips, and gives what it gives for the name of the tree.
    for (command, arguments, key) in [
        ("evaluate", "--flop Ks7d4c --hand QhQd", "evaluation"),
        ("range", "--flop Ks7d4c", "range"),
        ("report", "", "report"),
        ("sample", "--count 3 --seed 1", "spots"),
    ] {
        for (written, named) in [("bet:200", "all_in"), ("check,bet:200", "check,all_in:200")] {
            // After a check the other player acts, with another hand.
            let arguments = if named.starts_with("check") {
                arguments.replace("QhQd", "AhAd")
            } else {
                arguments.to_owned()
            };
            let found = json(command, &format!("{arguments} --line {written}"))?;
            let expected = json(command, &format!("{arguments} --line {named}"))?;
            assert_eq!(found, expected, "{command} {written}");
            assert_ne!(found[key], Value::Null, "{command} {written}");
            if command == "sample" {
                let spots = list(&found, "/spots")?;
                assert_eq!(spots.len(), 3, "{written}");
                for spot in spots {
                    let last = list(spot, "/line")?.last().ok_or("a line")?;
                    assert_eq!(last["action"], "all_in");
                    assert_eq!(last["amount"], 200);
                }
            } else {
                assert_eq!(found["covered"], true, "{command} {written}");
                let last = list(&found, "/line")?.last().ok_or("a line")?;
                assert_eq!(last["action"], "all_in", "{command} {written}");
                assert_eq!(last["amount"], 200, "{command} {written}");
            }
        }
    }

    // The selected action too.
    let found = json("evaluate", "--flop Ks7d4c --hand AhAd --select bet:200")?;
    assert_eq!(found["evaluation"]["selected"]["index"], 3);
    assert_eq!(list(&found, "/evaluation/translations")?.len(), 0);
    // `inspect` reads a line in the same way.
    let found = json("inspect", "--flop Ks7d4c --hand QhQd --line bet:200")?;
    assert_eq!(found["line"][0]["action"], "all_in");
    fs::remove_file(&job)?;
    fs::remove_file(&pack)?;
    fs::remove_file(with_suffix(&pack, ".report.json"))?;
    Ok(())
}

#[test]
fn a_turn_line_that_stops_before_the_river_is_named_whatever_follows() -> TestResult {
    // After a check on the turn the player in position acts: the line does
    // not lead to the river. The answer names the line of the turn, with
    // any line of the river and any selected action.
    let spot =
        "--flop Ks7d4c --hand QhQd --line check,check --turn 2h --turn-line check --river 3s";
    for (more, river_line) in [
        ("", vec![]),
        ("--river-line check", vec!["check"]),
        ("--river-line bet", vec!["bet"]),
        (
            "--river-line bet:50,call --select raise",
            vec!["bet", "call"],
        ),
    ] {
        let arguments = format!("{spot} {more}");
        let found = json("evaluate", &arguments)?;
        assert_eq!(found["covered"], false, "{more}");
        let reason = &found["not_covered"];
        assert_eq!(reason["reason"], "line", "{more}");
        assert_eq!(reason["street"], "turn", "{more}");
        assert_eq!(reason["place"], 1, "{more}");
        assert_eq!(
            reason["text"], "the line of the turn does not lead to the river",
            "{more}"
        );
        // The lines are written as they were given.
        assert_eq!(found["turn_line"][0]["action"], "check");
        let written: Vec<&str> = list(&found, "/river_line")?
            .iter()
            .filter_map(|action| action["action"].as_str())
            .collect();
        assert_eq!(written, river_line, "{more}");

        let shown = run("evaluate", &arguments)?;
        assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
        let last = "not covered: the line of the turn does not lead to the river";
        assert_eq!(shown.stdout.lines().last(), Some(last), "{more}");
    }

    // With --turn, --translate holds for the lines of the turn and the
    // river. A line of the flop that is of the tree is taken as before.
    let found = json(
        "evaluate",
        "--flop Ks7d4c --hand QhQd --line check,check --turn 2h --turn-line check --translate",
    )?;
    assert_eq!(found["covered"], true);
    Ok(())
}

#[test]
fn a_line_is_checked_in_the_same_way_by_every_command() -> TestResult {
    // The same text is refused in the same way by all five commands, and
    // a message of `--select` speaks of the selected action.
    for (text, reason) in [
        ("bet:0", "the chips of the action 1 are 0"),
        (
            "limp",
            "the action 1 is not fold, check, call, bet, raise or all_in",
        ),
        ("check:5", "the action 1 takes no chips"),
        (
            "bet:99999999999",
            "the chips of the action 1 are not a number",
        ),
        ("check,", "the action 2 of the line is empty"),
    ] {
        for (command, arguments) in [
            ("evaluate", "--flop Ks7d4c --hand AhAd --line"),
            ("range", "--flop Ks7d4c --line"),
            ("report", "--line"),
            ("sample", "--line"),
            ("inspect", "--flop Ks7d4c --line"),
        ] {
            let shown = run(command, &format!("{arguments} {text}"))?;
            assert_eq!(shown.status, Some(2), "{command} {text}: {shown:?}");
            assert!(shown.stderr.contains(reason), "{command} {text}: {shown:?}");
        }
    }
    for (text, reason) in [
        ("bet:0", "the chips of the selected action are 0"),
        ("limp", "the selected action is not fold, check"),
        ("check:5", "the selected action takes no chips"),
        ("bet,", "expected one action, such as call or bet:50"),
        ("check,bet", "expected one action, such as call or bet:50"),
    ] {
        let shown = run(
            "evaluate",
            &format!("--flop Ks7d4c --hand AhAd --select {text}"),
        )?;
        assert_eq!(shown.status, Some(2), "{text}: {shown:?}");
        assert!(shown.stderr.contains(reason), "{text}: {shown:?}");
        assert!(!shown.stderr.contains("of the line"), "{text}: {shown:?}");
    }
    Ok(())
}
