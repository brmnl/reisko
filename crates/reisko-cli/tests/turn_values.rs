//! Tests of the values for a safe re-solve of the turn in a pack: a job
//! that asks for them, and what `generate`, `resume`, `split`, `merge`,
//! `verify`, `inspect`, `coverage`, `diff` and `estimate` do with them.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{
    Run, TINY, TINY_TEXT, TestResult, directory, generate, list, number, reisko_args, result,
    with_suffix,
};
use reisko_cards::Card;
use reisko_cli::Job;
use reisko_reader::{Lookup, PackReader};
use reisko_store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, Pack, PackInfo, PackWriter, Precision,
    TURN_CARDS, TURN_VALUE_COLUMNS, ValueBlock, hand_index, turn_index,
};
use reisko_study::{Library, LiveOptions, ReferenceKind};
use reisko_tree::Action;
use serde_json::{Value, json};

/// Writes the tiny job with the setting for the values into a directory
/// and returns its path. The file has the name of the tiny job, so the
/// packs of both differ only in what the setting changes.
fn job_with_values(directory: &Path) -> TestResult<String> {
    let text = TINY_TEXT.replace(
        "\"value_bits\": 16 }",
        "\"value_bits\": 16, \"turn_values\": true }",
    );
    assert_ne!(text, TINY_TEXT);
    assert!(Job::parse(&text)?.turn_values());
    let jobs = directory.join("with-values");
    fs::create_dir_all(&jobs)?;
    let path = jobs.join("tiny.json");
    fs::write(&path, text)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Runs a command on files with more arguments, which are separated by
/// whitespace.
fn reisko_on(command: &str, files: &[&Path], arguments: &str) -> TestResult<Run> {
    let files: Vec<String> = files
        .iter()
        .map(|file| file.to_string_lossy().into_owned())
        .collect();
    let mut all = vec![command];
    all.extend(files.iter().map(String::as_str));
    all.extend(arguments.split_whitespace());
    reisko_args(&all)
}

/// Returns the number of blocks of a kind in a pack.
fn blocks_of(bytes: &[u8], kind: BlockKind) -> TestResult<usize> {
    let pack = Pack::parse(bytes)?;
    Ok(pack
        .entries()
        .iter()
        .filter(|entry| entry.key().kind() == kind)
        .count())
}

/// Returns the statement of a pack, to write it again with other blocks.
fn statement(info: &PackInfo) -> PackInfo {
    let copy = PackInfo::new(info.solver_version(), info.generated())
        .with_settings(info.settings().clone())
        .with_license(info.license())
        .with_origin(info.generated_by(), info.job());
    info.exploitabilities().fold(copy, |copy, (flop, share)| {
        copy.with_exploitability(flop, share)
    })
}

/// Writes a pack from the blocks of another pack. `change` returns the
/// block to store for a key, or `None` to leave the block out.
fn rebuilt(
    bytes: &[u8],
    info: &PackInfo,
    change: impl Fn(Key, &[u8]) -> Option<Vec<u8>>,
) -> TestResult<Vec<u8>> {
    let pack = Pack::parse(bytes)?;
    let mut writer = PackWriter::new();
    for (key, block) in pack.blocks() {
        if let Some(block) = change(key, block) {
            writer.add(key, block)?;
        }
    }
    Ok(writer.finish(info)?)
}

/// Returns the problems of a result of `verify` as texts: the check and
/// the reason.
fn problems(result: &Value) -> TestResult<Vec<(String, String)>> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    Ok(list(result, "/problems")?
        .iter()
        .map(|problem| (text(&problem["check"]), text(&problem["reason"])))
        .collect())
}

/// Runs `verify` on a pack and returns the run with its result.
fn verify(pack: &Path, arguments: &str) -> TestResult<(Run, Value)> {
    let run = reisko_on(
        "verify",
        &[pack],
        &format!("--json --threads 2 {arguments}"),
    )?;
    let value = serde_json::from_str(&run.stdout)?;
    Ok((run, value))
}

#[test]
fn a_job_that_asks_for_the_values_gets_them_into_its_pack() -> TestResult {
    let directory = directory("turn-values")?;
    let job_file = job_with_values(&directory)?;
    let job = Job::parse(&fs::read_to_string(&job_file)?)?;
    // The tiny job has four decisions on the flop and three lines that
    // lead to the turn.
    assert_eq!(job.turn_nodes().len(), 3);

    // The setting is off by default: the pack of the tiny job has the
    // blocks of its decisions and nothing else.
    let plain = directory.join("plain.pack");
    result(&generate(TINY, &plain, "")?)?;
    let plain_bytes = fs::read(&plain)?;
    assert_eq!(Pack::parse(&plain_bytes)?.entries().len(), 3 * 8);
    assert_eq!(blocks_of(&plain_bytes, BlockKind::TURN_VALUES)?, 0);

    // With the setting, every flop has one more block for every line to
    // the turn. The blocks of the decisions are the same bytes.
    let pack = directory.join("valued.pack");
    result(&generate(&job_file, &pack, "")?)?;
    let bytes = fs::read(&pack)?;
    let parsed = Pack::parse(&bytes)?;
    assert_eq!(parsed.entries().len(), 3 * (8 + 3));
    assert_eq!(blocks_of(&bytes, BlockKind::TURN_VALUES)?, 3 * 3);
    let unvalued = Pack::parse(&plain_bytes)?;
    for (key, block) in unvalued.blocks() {
        assert_eq!(parsed.block(&key), Some(block), "{key:?}");
    }
    // The manifest states the setting with the job.
    let info = parsed.manifest().info();
    assert_eq!(info.settings()["pack"]["turn_values"], json!(true));
    let plain_info = unvalued.manifest().info().settings().clone();
    assert_eq!(plain_info["pack"]["turn_values"], json!(false));
    // The largest block is far below the largest block of the format.
    let largest = parsed.blocks().map(|(_, block)| block.len()).max();
    assert_eq!(
        largest,
        Some(8 + 16 + HANDS_PER_FLOP * TURN_VALUE_COLUMNS * 2)
    );
    assert!(largest < Some(1 << 20));

    // The values are those of a solve of the flop, within the error of
    // their precision, under the node at which the turn card is dealt.
    let flop = job.flops()[0];
    let solved = job.solve_flop(flop, 2)?;
    let reader = PackReader::open(&pack)?;
    let ids = flop.map(Card::id);
    for table in solved.turn_values() {
        let values = table.values();
        let low = values.iter().copied().fold(f64::INFINITY, f64::min);
        let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(high > low);
        let bound = Precision::Bits16.value_error() * (high - low) + 1e-9;
        let mut seen = 0;
        for (hand, _) in job.range(reisko_tree::Position::OutOfPosition).iter() {
            for turn in ["2h", "As", "9d"] {
                let turn: Card = turn.parse()?;
                if flop.contains(&turn) || hand.contains(&turn) || flop.contains(&hand[0]) {
                    continue;
                }
                let Some(row) = hand_index(ids, hand.map(Card::id)) else {
                    continue;
                };
                let column = turn_index(ids, turn.id()).ok_or("a turn card")?;
                let written = table.hand_values(row).ok_or("a hand")?;
                let Lookup::Found(read) = reader.turn_values(flop, table.node(), turn, hand)?
                else {
                    return Err("the pack holds the values".into());
                };
                assert!((read[0] - written[column]).abs() <= bound);
                assert!((read[1] - written[TURN_CARDS + column]).abs() <= bound);
                seen += 1;
            }
        }
        assert!(seen > 10, "{seen}");
    }
    // A pack without the values does not answer.
    let plain_reader = PackReader::open(&plain)?;
    let (turn, hand) = ("2h".parse()?, ["Ah".parse()?, "Ad".parse()?]);
    let node = solved.turn_values()[0].node();
    assert_eq!(
        plain_reader.turn_values(flop, node, turn, hand)?,
        Lookup::NotCovered
    );

    // `verify` solves flops again and compares these values too.
    let (run, value) = verify(&pack, "--sample 3")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    assert_eq!(list(&value, "/problems")?.len(), 0);
    assert_eq!(value["structure"]["blocks"], json!(33));
    Ok(())
}

#[test]
fn the_commands_state_whether_a_pack_holds_the_values() -> TestResult {
    let directory = directory("turn-values-stated")?;
    let job_file = job_with_values(&directory)?;
    let plain = directory.join("plain.pack");
    result(&generate(TINY, &plain, "")?)?;
    let plain_bytes = fs::read(&plain)?;
    let pack = directory.join("valued.pack");
    result(&generate(&job_file, &pack, "")?)?;
    let bytes = fs::read(&pack)?;

    // `inspect`, `coverage` and `estimate` state the values.
    let shown = reisko_on("inspect", &[&pack], "--json")?.json()?;
    assert_eq!(shown["turn_values"], json!(true));
    assert_eq!(shown["blocks"], json!(33));
    let shown = reisko_on("inspect", &[&plain], "--json")?.json()?;
    assert_eq!(shown["turn_values"], json!(false));
    let text = reisko_on("inspect", &[&pack], "")?.stdout;
    assert!(text.contains("values for a safe re-solve of the turn: stored\n"));
    let text = reisko_on("inspect", &[&plain], "")?.stdout;
    assert!(text.contains("values for a safe re-solve of the turn: not stored\n"));
    // The two packs are of one situation.
    let covered = reisko_on("coverage", &[&pack, &plain], "--json")?.json()?;
    assert_eq!(covered["with_turn_values"], json!(3));
    let covered = reisko_on("coverage", &[&plain], "--json")?.json()?;
    assert_eq!(covered["with_turn_values"], json!(0));
    let text = reisko_on("coverage", &[&pack], "")?.stdout;
    assert!(
        text.contains("values for a safe re-solve of the turn: 3 of 3 solved flops\n"),
        "{text}"
    );

    for (file, stored, size) in [
        (job_file.as_str(), true, bytes.len()),
        (TINY, false, plain_bytes.len()),
    ] {
        let estimated = reisko_args(&["estimate", file, "--no-calibration"])?.json()?;
        let storage = &estimated["storage"];
        assert_eq!(storage["turn_values"], json!(stored));
        assert_eq!(storage["turn_value_blocks_per_flop"], json!(3));
        let with = number(storage, "/pack_bytes_with_turn_values")?;
        let without = number(storage, "/pack_bytes_without_turn_values")?;
        let stated = number(storage, "/pack_bytes")?;
        assert!(with > 20.0 * without);
        assert_eq!(
            stated.to_bits(),
            if stored { with } else { without }.to_bits()
        );
        // The estimate of the manifest is close and not exact.
        let actual = f64::from(u32::try_from(size)?);
        assert!((stated - actual).abs() < 64.0, "{stated} {actual}");
        assert_eq!(
            storage["blocks_per_flop"],
            json!(if stored { 11 } else { 8 })
        );
    }

    // `diff` compares the values like the values of the actions.
    let same = reisko_on("diff", &[&pack, &pack], "--json")?.json()?;
    assert_eq!(same["blocks"]["compared"], json!(33));
    assert_eq!(same["blocks"]["different"], json!(0));
    let other = reisko_on("diff", &[&pack, &plain], "--json")?.json()?;
    assert_eq!(other["blocks"]["only_a"], json!(9));
    assert_eq!(other["blocks"]["compared"], json!(24));
    Ok(())
}

#[test]
fn a_job_with_the_values_gives_the_same_pack_in_one_run_or_in_parts() -> TestResult {
    let directory = directory("turn-values-parts")?;
    let job_file = job_with_values(&directory)?;
    let whole = directory.join("whole.pack");
    result(&generate(&job_file, &whole, "")?)?;
    let whole_bytes = fs::read(&whole)?;

    // Stopped after one flop and resumed.
    let pack = directory.join("resumed.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(&job_file, &pack, "--max-flops 1")?)?;
    let run = reisko_on("resume", &[&work], "--threads 2")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    assert_eq!(fs::read(&pack)?, whole_bytes);

    // Split into two parts and merged.
    let parts = directory.join("parts");
    let run = reisko_on(
        "split",
        &[Path::new(&job_file), Path::new("--out-dir"), &parts],
        "--parts 2",
    )?;
    assert_eq!(run.status, Some(0), "{run:?}");
    let mut packs: Vec<PathBuf> = Vec::new();
    for part in 1..=2 {
        let job = parts.join(format!("tiny.part-{part}-of-2.json"));
        let pack = directory.join(format!("part-{part}.pack"));
        result(&generate(&job.to_string_lossy(), &pack, "")?)?;
        packs.push(pack);
    }
    let merged = directory.join("merged.pack");
    let run = reisko_on(
        "merge",
        &[
            Path::new(&job_file),
            &packs[0],
            &packs[1],
            Path::new("--out"),
            &merged,
        ],
        "",
    )?;
    assert_eq!(run.status, Some(0), "{run:?}");
    assert_eq!(fs::read(&merged)?, whole_bytes);

    // A part without the values is not a part of this job.
    let plain = directory.join("plain.pack");
    result(&generate(TINY, &plain, "")?)?;
    let run = reisko_on(
        "merge",
        &[
            Path::new(&job_file),
            &plain,
            Path::new("--out"),
            &directory.join("no.pack"),
        ],
        "",
    )?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert!(!directory.join("no.pack").exists());
    Ok(())
}

#[test]
fn verify_finds_values_that_are_missing_wrong_or_not_asked_for() -> TestResult {
    let directory = directory("turn-values-verify")?;
    let job_file = job_with_values(&directory)?;
    let pack = directory.join("valued.pack");
    result(&generate(&job_file, &pack, "")?)?;
    let bytes = fs::read(&pack)?;
    let report = fs::read(with_suffix(&pack, ".report.json"))?;
    let info = statement(Pack::parse(&bytes)?.manifest().info());
    let write = |name: &str, bytes: &[u8]| -> TestResult<PathBuf> {
        let path = directory.join(format!("{name}.pack"));
        fs::write(&path, bytes)?;
        fs::write(with_suffix(&path, ".report.json"), &report)?;
        Ok(path)
    };
    let turn_keys: Vec<Key> = Pack::parse(&bytes)?
        .entries()
        .iter()
        .map(reisko_store::IndexEntry::key)
        .filter(|key| key.kind() == BlockKind::TURN_VALUES)
        .collect();
    let first = turn_keys[0];

    // A block of the values is missing.
    let missing = rebuilt(&bytes, &info, |key, block| {
        (key != first).then(|| block.to_vec())
    })?;
    let (run, value) = verify(&write("missing", &missing)?, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    // The first two problems are about the blocks. The flop without all
    // of its blocks does not count for the report either.
    assert_eq!(found[0].0, "blocks");
    assert_eq!(found[1].0, "blocks");
    assert!(
        found[0].1.starts_with(
            "the flop has 10 blocks, and the betting tree of the job has 4 decisions on the \
             flop with two blocks each, and 3 lines to the turn with one block of values each"
        ),
        "{found:?}"
    );
    assert_eq!(
        found[1].1,
        "values at the start of the turn: the block is missing"
    );

    // A block with another number of values for a hand.
    let narrow = rebuilt(&bytes, &info, |key, block| {
        if key != first {
            return Some(block.to_vec());
        }
        ValueBlock::encode(&vec![0.0; HANDS_PER_FLOP * 3], 3, Precision::Bits16).ok()
    })?;
    let (run, value) = verify(&write("narrow", &narrow)?, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    assert_eq!(
        problems(&value)?[0].1,
        "values at the start of the turn: the block does not have the shape of the job"
    );

    // Values that are not those of the solve: every value of one block is
    // moved by 5 chips. The structure is sound, and a new solve of the flop
    // finds the difference.
    let moved = rebuilt(&bytes, &info, |key, block| {
        if key != first {
            return Some(block.to_vec());
        }
        let values = ValueBlock::parse(block).ok()?.decode().ok()?;
        let values: Vec<f64> = values.iter().map(|value| value + 5.0).collect();
        ValueBlock::encode(&values, TURN_VALUE_COLUMNS, Precision::Bits16).ok()
    })?;
    let path = write("moved", &moved)?;
    assert_eq!(verify(&path, "--sample 0")?.0.status, Some(0));
    let (run, value) = verify(&path, "--sample 3")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "accuracy");
    assert!(
        found[0]
            .1
            .starts_with("the stored value at the start of the turn of the hand "),
        "{found:?}"
    );
    assert!(found[0].1.contains("is above the error of"), "{found:?}");
    // `diff` finds the same block, and the difference of 5 chips.
    let other = reisko_on("diff", &[&pack, &path], "--json")?.json()?;
    assert_eq!(other["identical"], json!(false));
    assert_eq!(other["blocks"]["compared"], json!(33));
    assert_eq!(other["blocks"]["different"], json!(1));
    assert_eq!(other["frequencies"]["different"], json!(0));
    let largest = number(&other, "/values/largest")?;
    assert!((largest - 5.0).abs() < 0.01, "{largest}");
    assert_eq!(
        other["values"]["differences"][0]["node"],
        json!(first.node())
    );

    // A pack with the values whose job does not ask for them.
    let plain = directory.join("plain.pack");
    result(&generate(TINY, &plain, "")?)?;
    let plain_info = statement(Pack::parse(&fs::read(&plain)?)?.manifest().info());
    let extra = rebuilt(&bytes, &plain_info, |_, block| Some(block.to_vec()))?;
    let (run, value) = verify(&write("extra", &extra)?, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    assert!(
        problems(&value)?[0]
            .1
            .ends_with("two blocks each; the job asks for no values at the start of the turn"),
        "{value}"
    );
    Ok(())
}

#[test]
fn a_kind_that_a_version_does_not_know_is_skipped_and_reported() -> TestResult {
    // A version of the tool from before these values knows the kinds 1 and
    // 2. It meets the kind 3 as this version meets a kind that it does not
    // know: the reader skips the block, and `verify` counts it as a block
    // that the job does not ask for.
    let directory = directory("turn-values-later-kind")?;
    let plain = directory.join("plain.pack");
    result(&generate(TINY, &plain, "")?)?;
    let bytes = fs::read(&plain)?;
    let parsed = Pack::parse(&bytes)?;
    let info = statement(parsed.manifest().info());
    let later = BlockKind::new(4).ok_or("a kind")?;
    assert!(!later.is_known());
    let mut writer = PackWriter::new();
    for (key, block) in parsed.blocks() {
        writer.add(key, block.to_vec())?;
    }
    let flop = parsed.entries()[0].key().flop();
    writer.add(Key::new(flop, 2, later)?, vec![1, 2, 3])?;
    let path = directory.join("later.pack");
    fs::write(&path, writer.finish(&info)?)?;

    let reader = PackReader::open(&path)?;
    let cards = [
        Card::from_id(flop[0]).ok_or("a card")?,
        Card::from_id(flop[1]).ok_or("a card")?,
        Card::from_id(flop[2]).ok_or("a card")?,
    ];
    let hand = ["Ah".parse()?, "Ad".parse()?];
    assert!(reader.frequencies(cards, 0, hand)?.is_found());
    assert_eq!(
        reader.block(&Key::new(flop, 2, later)?)?,
        Lookup::Found(vec![1, 2, 3])
    );
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.starts_with("the flop has 9 blocks"), "{found:?}");
    Ok(())
}

#[test]
fn evaluate_states_a_safe_re_solve_or_a_solve_from_the_ranges() -> TestResult {
    let directory = directory("turn-values-evaluate")?;
    let job_file = job_with_values(&directory)?;
    let pack = directory.join("valued.pack");
    result(&generate(&job_file, &pack, "")?)?;
    let library = Library::new(PackReader::open(&pack)?)?;
    let flop = ["Ks".parse()?, "7d".parse()?, "4c".parse()?];
    let turn: Card = "2h".parse()?;
    let line = [Action::Check, Action::Check];
    let spot = "--flop Ks7d4c --hand QhQd --line check,check --turn 2h --turn-line check \
                --select check";

    // The pack holds the values, so the turn is re-solved with them. With
    // `--from-ranges` it is solved from the ranges alone.
    let safe = "reference: a safe re-solve with the values of the pack, ";
    let ranges = "reference: a live solve from ranges, not a safe re-solve, ";
    for (flag, name, kind, source) in [
        ("", "safe_resolve", ReferenceKind::SafeResolve, safe),
        (
            "--from-ranges",
            "live_solve",
            ReferenceKind::LiveSolve,
            ranges,
        ),
    ] {
        let options = LiveOptions::new().with_ranges_only(!flag.is_empty());
        let solve = library
            .solve_turn(flop, &line, turn, &options, |_| false)?
            .covered()
            .ok_or("the line leads to the turn")?;
        assert_eq!(solve.kind(), kind);
        let found = reisko_on("evaluate", &[&pack], &format!("{spot} {flag} --json"))?.json()?;
        assert_eq!(found["covered"], json!(true), "{found}");
        let reference = &found["evaluation"]["reference"];
        assert_eq!(reference["kind"], json!(name));
        assert_eq!(reference["iterations"], json!(solve.report().iterations()));
        assert_eq!(reference["converged"], json!(solve.report().converged()));
        // The exploitability is that of the game from the ranges, for both
        // kinds. The accuracy of a safe re-solve has a field of its own.
        assert_eq!(
            number(reference, "/exploitability_share")?.to_bits(),
            solve.exploitability_share().to_bits()
        );
        let shown = reisko_on("evaluate", &[&pack], &format!("{spot} {flag}"))?;
        assert_eq!(shown.status, Some(0), "{shown:?}");
        assert!(shown.stdout.contains(source), "{shown:?}");
        let accuracy = "accuracy of the re-solve in its own game ";
        let played = "exploitability of the two strategies against each other from the ranges ";
        let values = "\nvalues: those of the actions against the re-solved strategy of the other \
                      player; a safe strategy need not be a best response to it, so actions that \
                      it mixes can differ in value\n";
        if let Some(share) = solve.re_solve_accuracy_share() {
            assert_eq!(
                number(reference, "/re_solve_accuracy_share")?.to_bits(),
                share.to_bits()
            );
            for part in [accuracy, played, values] {
                assert!(shown.stdout.contains(part), "{part}: {shown:?}");
            }
        } else {
            assert_eq!(reference["re_solve_accuracy_share"], Value::Null);
            for part in [accuracy, played, values] {
                assert!(!shown.stdout.contains(part), "{part}: {shown:?}");
            }
            assert!(shown.stdout.contains(", exploitability "), "{shown:?}");
        }
    }
    // The stored solution of the flop has no such number.
    let stored = reisko_on(
        "evaluate",
        &[&pack],
        "--flop Ks7d4c --hand QhQd --line check --json",
    )?
    .json()?;
    let reference = &stored["evaluation"]["reference"];
    assert_eq!(reference["kind"], json!("stored"));
    assert_eq!(reference["re_solve_accuracy_share"], Value::Null);

    // The flag belongs to a solve of the turn.
    let alone = reisko_on(
        "evaluate",
        &[&pack],
        "--flop Ks7d4c --hand QhQd --from-ranges",
    )?;
    assert_eq!(alone.status, Some(2), "{alone:?}");
    assert!(alone.stderr.contains("--turn"), "{alone:?}");
    Ok(())
}

#[test]
fn a_part_with_the_values_of_many_lines_is_read_back() -> TestResult {
    // Two bet sizes on the flop give five lines to the turn and 14 actions
    // at the decisions of the flop. The values of a flop then take more
    // room than the largest part of this job without them could have:
    // 14 actions for 1,176 hands at 8 bytes, and one mebibyte.
    let directory = directory("turn-values-large-part")?;
    let text = TINY_TEXT
        .replace(
            "\"value_bits\": 16 }",
            "\"value_bits\": 16, \"turn_values\": true }",
        )
        .replace(
            "\"bets\": [0.5], \"raises\": []",
            "\"bets\": [0.33, 0.5], \"raises\": []",
        );
    let job = Job::parse(&text)?;
    assert!(job.turn_values());
    assert_eq!(job.turn_nodes().len(), 5);
    let without_values: usize = 14 * HANDS_PER_FLOP * 8 + (1 << 20);
    let jobs = directory.join("jobs");
    fs::create_dir_all(&jobs)?;
    let job_file = jobs.join("tiny.json");
    fs::write(&job_file, text)?;
    let job_file = job_file.to_string_lossy().into_owned();

    // One flop is solved, and the run stops.
    let pack = directory.join("large.pack");
    let first = result(&generate(&job_file, &pack, "--max-flops 1")?)?;
    assert_eq!(first["complete"], json!(false));
    assert_eq!(first["flops"]["solved"], json!(1));
    // The next run reads the part of that flop and solves the other two.
    let run = reisko_on("resume", &[&with_suffix(&pack, ".work")], "--threads 2")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    let second: Value = serde_json::from_str(&run.stdout)?;
    assert_eq!(second["complete"], json!(true));
    assert_eq!(second["flops"]["solved_in_this_run"], json!(2));
    let bytes = fs::read(&pack)?;
    assert!(bytes.len() > 3 * without_values, "{}", bytes.len());
    assert_eq!(blocks_of(&bytes, BlockKind::TURN_VALUES)?, 3 * 5);
    let (run, value) = verify(&pack, "--sample 0")?;
    assert_eq!(run.status, Some(0), "{value}");
    Ok(())
}

/// Runs `evaluate` on a decision of the turn after a line of the flop
/// `Ks7d4c`, with more arguments.
fn evaluate_turn(pack: &Path, line: &str, arguments: &str) -> TestResult<Run> {
    let spot = format!("--flop Ks7d4c --hand QhQd --line {line} --turn 2h {arguments}");
    reisko_on("evaluate", &[pack], &spot)
}

/// Writes the pack of the job with the values, and the same pack in which
/// the player in position checks every hand behind and never bets. The
/// line with that bet then has the range of one player and the stored
/// values of the other. Returns the paths of both packs.
fn packs_with_a_line_of_one_player(name: &str) -> TestResult<(PathBuf, PathBuf)> {
    let directory = directory(name)?;
    let job_file = job_with_values(&directory)?;
    let pack = directory.join("valued.pack");
    result(&generate(&job_file, &pack, "")?)?;
    let bytes = fs::read(&pack)?;
    let info = statement(Pack::parse(&bytes)?.manifest().info());
    let library = Library::new(PackReader::open(&pack)?)?;
    let behind = library.decision(&[Action::Check]).ok_or("a decision")?;
    let node = u32::try_from(behind.node())?;
    let check = behind
        .actions()
        .iter()
        .position(|action| *action == Action::Check);
    let check = check.ok_or("a check")?;
    let one = rebuilt(&bytes, &info, |key, block| {
        if (key.node(), key.kind()) != (node, BlockKind::FREQUENCIES) {
            return Some(block.to_vec());
        }
        let parsed = FrequencyBlock::parse(block).ok()?;
        let mut frequencies = parsed.decode().ok()?;
        for row in frequencies.chunks_exact_mut(parsed.actions()) {
            row.fill(0.0);
            row[check] = 1.0;
        }
        FrequencyBlock::encode(&frequencies, parsed.actions(), parsed.precision()).ok()
    })?;
    let path = directory.join("one.pack");
    fs::write(&path, one)?;
    Ok((pack, path))
}

#[test]
fn a_line_that_one_player_never_takes_is_re_solved_for_the_other_by_evaluate() -> TestResult {
    let (pack, path) = packs_with_a_line_of_one_player("turn-values-one-player")?;

    // The player out of position checks and calls, and acts first on the
    // turn. The answer is a safe re-solve of that player alone.
    let line = [Action::Check, Action::Bet(50), Action::Call];
    let flop = ["Ks".parse()?, "7d".parse()?, "4c".parse()?];
    let turn: Card = "2h".parse()?;
    let solve = Library::new(PackReader::open(&path)?)?
        .solve_turn(flop, &line, turn, &LiveOptions::new(), |_| false)?
        .covered()
        .ok_or("the line is solved for one player")?;
    assert_eq!(solve.kind(), ReferenceKind::SafeResolveOfOnePlayer);
    let spot = "--flop Ks7d4c --hand AhAd --line check,bet:50,call --turn 2h";
    let found = reisko_on("evaluate", &[&path], &format!("{spot} --json"))?.json()?;
    assert_eq!(found["covered"], json!(true), "{found}");
    assert_eq!(found["evaluation"]["player"], json!("out_of_position"));
    let reference = &found["evaluation"]["reference"];
    assert_eq!(reference["kind"], json!("safe_resolve_of_one_player"));
    assert_eq!(reference["iterations"], json!(solve.report().iterations()));
    assert_eq!(reference["converged"], json!(solve.report().converged()));
    // It states its accuracy, and the share of the range of the other
    // player that its values are values against. It states no
    // exploitability, because the other player has no range.
    assert_eq!(reference["exploitability_share"], Value::Null);
    let accuracy = solve.re_solve_accuracy_share().ok_or("an accuracy")?;
    assert_eq!(
        number(reference, "/re_solve_accuracy_share")?.to_bits(),
        accuracy.to_bits()
    );
    let share = solve.plays_on_share().ok_or("a share")?;
    assert_eq!(
        number(reference, "/plays_on_share")?.to_bits(),
        share.to_bits()
    );
    let shown = reisko_on("evaluate", &[&path], spot)?;
    assert_eq!(shown.status, Some(0), "{shown:?}");
    for part in [
        "reference: a safe re-solve of one player, out_of_position, with the values of the pack, ",
        "accuracy of the re-solve in its own game ",
        ", no exploitability from the ranges, because the other player has no range on this \
         line\n",
        "\ncovers: out_of_position only; the stored strategy never takes this line of the flop \
         with the other player, so a decision of the other player is not covered\n",
        "\nvalues: those of the actions against the hands with which the other player plays on \
         in the game of the re-solve, ",
        " of the range of that player; the fewer these hands are, the less the values say, and \
         actions that a hand mixes can differ in value\n",
    ] {
        assert!(shown.stdout.contains(part), "{part}: {shown:?}");
    }
    for part in [
        "exploitability of the two strategies",
        "against the re-solved strategy of the other player",
    ] {
        assert!(!shown.stdout.contains(part), "{part}: {shown:?}");
    }

    // A decision of the other player stays not covered.
    let other = "--turn-line check";
    let found = evaluate_turn(&path, "check,bet:50,call", &format!("{other} --json"))?.json()?;
    assert_eq!(found["covered"], json!(false));
    assert_eq!(
        found["not_covered"]["reason"],
        json!("unreached_by_one_player")
    );
    let shown = evaluate_turn(&path, "check,bet:50,call", other)?;
    assert_eq!(shown.status, Some(0), "{shown:?}");
    let reason = "not covered: the stored strategy never takes the line of the flop with the \
                  player who acts at this decision, so the pack holds no range of that player; \
                  the safe re-solve covers the other player only\n";
    assert!(shown.stdout.contains(reason), "{shown:?}");
    // The same decision is covered in the pack of the job, by a safe
    // re-solve of both players.
    let found = evaluate_turn(&pack, "check,bet:50,call", &format!("{other} --json"))?.json()?;
    let reference = &found["evaluation"]["reference"];
    assert_eq!(reference["kind"], json!("safe_resolve"));
    assert_eq!(reference["plays_on_share"], Value::Null);

    // A solve from the ranges has nothing to start from.
    let found = evaluate_turn(&path, "check,bet:50,call", "--from-ranges --json")?.json()?;
    assert_eq!(found["not_covered"]["reason"], json!("unreached"));
    // The line that both players take is re-solved safely for both.
    let found = evaluate_turn(&path, "check,check", "--turn-line check --json")?.json()?;
    assert_eq!(
        found["evaluation"]["reference"]["kind"],
        json!("safe_resolve")
    );
    Ok(())
}

#[test]
fn a_pack_that_does_not_hold_what_it_states_is_named_as_damaged() -> TestResult {
    let directory = directory("turn-values-damaged")?;
    let job_file = job_with_values(&directory)?;
    let pack = directory.join("valued.pack");
    result(&generate(&job_file, &pack, "")?)?;
    let bytes = fs::read(&pack)?;
    let report = fs::read(with_suffix(&pack, ".report.json"))?;
    let info = statement(Pack::parse(&bytes)?.manifest().info());
    let write = |name: &str, bytes: &[u8]| -> TestResult<PathBuf> {
        let path = directory.join(format!("{name}.pack"));
        fs::write(&path, bytes)?;
        fs::write(with_suffix(&path, ".report.json"), &report)?;
        Ok(path)
    };

    // The blocks of the values are gone, and the job still states them.
    // `evaluate` does not fall back to a solve from the ranges.
    let without = rebuilt(&bytes, &info, |key, block| {
        (key.kind() != BlockKind::TURN_VALUES).then(|| block.to_vec())
    })?;
    let path = write("without", &without)?;
    let run = evaluate_turn(&path, "check,check", "")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    let damaged = "the pack is damaged: its job states the values at the start of the turn, and \
                   the block of the node ";
    assert!(run.stderr.contains(damaged), "{run:?}");
    assert_eq!(run.stdout, "");
    // The caller can still ask for a solve from the ranges.
    let found = evaluate_turn(
        &path,
        "check,check",
        "--turn-line check --from-ranges --json",
    )?
    .json()?;
    assert_eq!(
        found["evaluation"]["reference"]["kind"],
        json!("live_solve")
    );

    // Values that no hand can have, with valid checksums: every value is
    // a million chips too high. The job has a pot of 100 and stacks of
    // 150, so a hand is worth 0 to 400 chips.
    let high = rebuilt(&bytes, &info, |key, block| {
        if key.kind() != BlockKind::TURN_VALUES {
            return Some(block.to_vec());
        }
        let values = ValueBlock::parse(block).ok()?.decode().ok()?;
        let values: Vec<f64> = values.iter().map(|value| value + 1e6).collect();
        ValueBlock::encode(&values, TURN_VALUE_COLUMNS, Precision::Bits16).ok()
    })?;
    let path = write("high", &high)?;
    let run = evaluate_turn(&path, "check,check", "")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert!(
        run.stderr.contains("the pack is damaged: the value "),
        "{run:?}"
    );
    assert!(
        run.stderr.contains(" is not from 0 to 400 chips"),
        "{run:?}"
    );
    // `verify` finds them without a new solve.
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    // One problem for each of the three lines to the turn of each of the
    // three flops. A flop with a problem does not count for the report.
    let blocks: Vec<&(String, String)> = found
        .iter()
        .filter(|(check, _)| check == "blocks")
        .collect();
    assert_eq!(blocks.len(), 9, "{found:?}");
    for (_, reason) in blocks {
        assert!(
            reason.starts_with("values at the start of the turn: the block holds the value "),
            "{reason}"
        );
        assert!(
            reason.ends_with(", and a value is from 0 to 400 chips"),
            "{reason}"
        );
    }
    // The pack as it was generated passes.
    let (run, _) = verify(&pack, "--sample 0")?;
    assert_eq!(run.status, Some(0));
    Ok(())
}
