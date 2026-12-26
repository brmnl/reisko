//! Tests of the command as a whole: help, version, exit status and streams.

mod common;

use std::process::{Command, Stdio};

use common::{REISKO, TestResult, reisko};

/// The options of `estimate` as the help lists them.
const ESTIMATE: [&str; 7] = [
    "--no-calibration",
    "--calibration-iterations <COUNT>",
    "--sample <COUNT>",
    "--seed <NUMBER>",
    "--threads <COUNT>",
    "--iterations <LOW,HIGH>",
    "--pretty",
];

/// The options of `split` and of `merge` as the help lists them.
const SPLIT: [&str; 4] = [
    "--parts <COUNT>",
    "--out-dir <DIR>",
    "--overwrite",
    "--pretty",
];
const MERGE: [&str; 4] = ["--out <PACK>", "--date <DATE>", "--overwrite", "--pretty"];

/// The options of `bench` as the help lists them.
const BENCH: [&str; 7] = [
    "--quick",
    "--case <CASE>",
    "--threads <COUNT>",
    "--target <SHARE>",
    "--memory-limit <SIZE>",
    "--json",
    "--pretty",
];

/// The options of `verify` as the help lists them.
const VERIFY: [&str; 9] = [
    "--sample <COUNT>",
    "--all",
    "--seed <NUMBER>",
    "--threads <COUNT>",
    "--allow-missed",
    "--max-iterations <COUNT>",
    "--memory-limit <SIZE>",
    "--json",
    "--pretty",
];

/// The options of `inspect` as the help lists them.
const INSPECT: [&str; 6] = [
    "--flop <CARDS>",
    "--node <NUMBER>",
    "--line <ACTIONS>",
    "--hand <CARDS>",
    "--json",
    "--pretty",
];

/// The options of `coverage` and of `diff` as the help lists them.
const COVERAGE: [&str; 3] = ["--list", "--json", "--pretty"];
const DIFF: [&str; 3] = ["--top <COUNT>", "--json", "--pretty"];

/// The options of `evaluate` as the help lists them.
const EVALUATE: [&str; 16] = [
    "--flop <CARDS>",
    "--hand <CARDS>",
    "--line <ACTIONS>",
    "--select <ACTION>",
    "--translate",
    "--big-blind <CHIPS>",
    "--turn <CARD>",
    "--turn-line <ACTIONS>",
    "--river <CARD>",
    "--river-line <ACTIONS>",
    "--target <SHARE>",
    "--max-iterations <COUNT>",
    "--memory-limit <SIZE>",
    "--from-ranges",
    "--json",
    "--pretty",
];

/// The options of `range` and of `report` as the help lists them.
const RANGE: [&str; 5] = [
    "--flop <CARDS>",
    "--line <ACTIONS>",
    "--hands",
    "--json",
    "--pretty",
];
const REPORT: [&str; 4] = ["--line <ACTIONS>", "--flops", "--json", "--pretty"];

/// The options of `sample` as the help lists them.
const SAMPLE: [&str; 12] = [
    "--count <COUNT>",
    "--seed <NUMBER>",
    "--position <PLAYER>",
    "--line <ACTIONS>",
    "--paired <BOOL>",
    "--monotone <BOOL>",
    "--connected <BOOL>",
    "--high-card <RANKS>",
    "--min-gap <SHARE>",
    "--max-gap <SHARE>",
    "--json",
    "--pretty",
];

/// The options of `generate` as the help lists them.
const GENERATE: [&str; 9] = [
    "--out <PACK>",
    "--work <DIR>",
    "--date <DATE>",
    "--threads <COUNT>",
    "--max-flops <COUNT>",
    "--strict",
    "--overwrite",
    "--keep-work",
    "--pretty",
];

/// The options of `resume` as the help lists them.
const RESUME: [&str; 7] = [
    "--out <PACK>",
    "--threads <COUNT>",
    "--max-flops <COUNT>",
    "--strict",
    "--overwrite",
    "--keep-work",
    "--pretty",
];

/// The arguments of `solve pushfold` as the help lists them.
const PUSHFOLD: [&str; 11] = [
    "--stacks <LIST>",
    "--small-blind <CHIPS>",
    "--big-blind <CHIPS>",
    "--ante <CHIPS>",
    "--payouts <LIST>",
    "--other-stacks <LIST>",
    "--target <SHARE>",
    "--max-iterations <COUNT>",
    "--deals <COUNT>",
    "--seed <NUMBER>",
    "--pretty",
];

/// The arguments of `solve postflop` as the help lists them.
const POSTFLOP: [&str; 22] = [
    "--board <CARDS>",
    "--oop <RANGE>",
    "--ip <RANGE>",
    "--pot <CHIPS>",
    "--stack <CHIPS>",
    "--bet-sizes <LIST>",
    "--raise-sizes <LIST>",
    "--oop-bet-sizes <LIST>",
    "--oop-raise-sizes <LIST>",
    "--ip-bet-sizes <LIST>",
    "--ip-raise-sizes <LIST>",
    "--max-raises <COUNT>",
    "--no-all-in",
    "--rake <RATE>",
    "--rake-cap <CHIPS>",
    "--target <SHARE>",
    "--max-iterations <COUNT>",
    "--check-interval <COUNT>",
    "--memory-limit <SIZE>",
    "--threads <COUNT>",
    "--root-only",
    "--pretty",
];

/// The arguments of `solve preflop` as the help lists them.
const PREFLOP: [&str; 28] = [
    "--players <COUNT>",
    "--stack <CHIPS>",
    "--stacks <LIST>",
    "--small-blind <CHIPS>",
    "--big-blind <CHIPS>",
    "--ante <CHIPS>",
    "--straddle <CHIPS>",
    "--limp",
    "--open-sizes <LIST>",
    "--three-bet-sizes <LIST>",
    "--four-bet-sizes <LIST>",
    "--per-caller <NUMBER>",
    "--no-all-in",
    "--max-nodes <COUNT>",
    "--payouts <LIST>",
    "--other-stacks <LIST>",
    "--position-edge <SHARE>",
    "--rake <RATE>",
    "--rake-cap <CHIPS>",
    "--target <BLINDS>",
    "--max-iterations <COUNT>",
    "--deals <COUNT>",
    "--seed <NUMBER>",
    "--threads <COUNT>",
    "--memory-limit <SIZE>",
    "--line <ACTIONS>",
    "--json",
    "--pretty",
];

#[test]
fn help_goes_to_standard_output() -> TestResult {
    let run = reisko("--help")?;
    assert_eq!(run.status, Some(0));
    assert_eq!(run.stderr, "");
    assert!(run.stdout.contains("Usage: reisko <COMMAND>"), "{run:?}");
    assert!(
        run.stdout
            .contains("solve     Solve a single spot and print the result")
    );
    let estimate = "estimate  Predict the memory, the storage and the time of a job";
    assert!(run.stdout.contains(estimate), "{run:?}");
    let generate = "generate  Solve the flops of a job and write a pack";
    assert!(run.stdout.contains(generate), "{run:?}");
    let resume = "resume    Go on with a job that was stopped";
    assert!(run.stdout.contains(resume), "{run:?}");
    for command in [
        "split     Divide a job into parts that run on their own",
        "merge     Put the packs of the parts of a job together to one pack",
        "bench     Measure speed and memory on this machine",
        "verify    Check a pack and solve a sample of its flops again",
        "inspect   Show the manifest of a pack, or a decision on a flop",
        "coverage  List which flops of a situation are solved and which are missing",
        "diff      Compare two packs",
        "evaluate  Evaluate a decision for a hand against the strategy of a pack",
        "range     Show the range of the player who acts at a decision of a flop",
        "report    Report a decision across all flops of a pack",
        "sample    Draw spots from a pack with a seed",
    ] {
        assert!(run.stdout.contains(command), "{command}: {run:?}");
    }
    assert!(run.stdout.contains("The exit status is 0 on success"));

    let run = reisko("solve --help")?;
    assert_eq!(run.status, Some(0));
    assert_eq!(run.stderr, "");
    assert!(
        run.stdout
            .contains("pushfold  Solve an all-in or fold game"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("postflop  Solve a heads-up subgame"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .contains("preflop   Solve the round before the flop for 2 to 9 players"),
        "{run:?}"
    );
    Ok(())
}

#[test]
fn every_argument_of_solve_has_a_help_text() -> TestResult {
    let commands = [
        ("estimate", &ESTIMATE[..]),
        ("generate", &GENERATE[..]),
        ("resume", &RESUME[..]),
        ("split", &SPLIT[..]),
        ("merge", &MERGE[..]),
        ("bench", &BENCH[..]),
        ("verify", &VERIFY[..]),
        ("inspect", &INSPECT[..]),
        ("coverage", &COVERAGE[..]),
        ("diff", &DIFF[..]),
        ("evaluate", &EVALUATE[..]),
        ("range", &RANGE[..]),
        ("report", &REPORT[..]),
        ("sample", &SAMPLE[..]),
        ("solve pushfold", &PUSHFOLD[..]),
        ("solve postflop", &POSTFLOP[..]),
        ("solve preflop", &PREFLOP[..]),
    ];
    for (spot, names) in commands {
        // The short help has one line per argument: its name and its text.
        let short = reisko(&format!("{spot} -h"))?;
        assert_eq!(short.status, Some(0), "{short:?}");
        assert_eq!(short.stderr, "");
        for name in names {
            let line = short
                .stdout
                .lines()
                .find(|line| line.trim_start().starts_with(name))
                .ok_or_else(|| format!("{spot} does not list {name}"))?;
            let text = line.trim_start().trim_start_matches(name).trim();
            assert!(text.len() > 10, "{spot} {name}: {line}");
        }
        // The help lists no argument that this test does not know.
        let listed = short
            .stdout
            .lines()
            .filter(|line| line.trim_start().starts_with("--"))
            .count();
        assert_eq!(listed, names.len(), "{spot}");

        // No line of the help is wider than 100 columns, apart from the
        // usage line.
        let long = reisko(&format!("{spot} --help"))?;
        assert_eq!(long.status, Some(0));
        assert_eq!(long.stderr, "");
        for line in short.stdout.lines().chain(long.stdout.lines()) {
            assert!(line.len() <= 100 || line.starts_with("Usage: "), "{line}");
        }
    }
    Ok(())
}

#[test]
fn the_version_is_that_of_the_crate() -> TestResult {
    let run = reisko("--version")?;
    assert_eq!(run.status, Some(0));
    assert_eq!(run.stderr, "");
    assert_eq!(
        run.stdout,
        format!("reisko {}\n", env!("CARGO_PKG_VERSION"))
    );
    Ok(())
}

#[test]
fn a_command_line_without_a_known_command_is_rejected() -> TestResult {
    for line in ["", "solve", "solve preflop", "frobnicate", "--pretty"] {
        let run = reisko(line)?;
        assert_eq!(run.status, Some(2), "{line}: {run:?}");
        assert_eq!(run.stdout, "", "{line}");
        assert!(run.stderr.contains("Usage: reisko"), "{line}: {run:?}");
    }
    Ok(())
}

#[test]
fn a_closed_output_ends_the_command_quietly() -> TestResult {
    // The reader closes its end of the pipe before the result is written.
    for line in [
        "solve pushfold --stacks 10,10,10 --deals 2000",
        "solve postflop --help",
    ] {
        let mut child = Command::new(REISKO)
            .args(line.split_whitespace())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        drop(child.stdout.take());
        let output = child.wait_with_output()?;
        assert_eq!(output.status.code(), Some(0), "{line}");
        assert_eq!(String::from_utf8(output.stderr)?, "", "{line}");
    }
    Ok(())
}
