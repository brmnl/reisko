//! Tests of `reisko split` and `reisko merge`. They run the built command
//! on the tiny job.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{
    DATE, Run, TINY, TINY_TEXT, TestResult, directory, generate, job_with_a_miss, list,
    reisko_args, result, solver_version, tiny_checked_every, with_suffix, with_unknown_encoding,
};
use reisko_cards::canonical_flops;
use reisko_cli::Job;
use reisko_store::{Pack, PackInfo, PackWriter};
use serde_json::{Value, json};

/// Runs a command on files with more arguments, which are separated by
/// whitespace. The paths can hold spaces.
fn reisko_on(
    command: &str,
    files: &[&Path],
    arguments: &[(&str, &Path)],
    more: &str,
) -> TestResult<Run> {
    let texts: Vec<String> = files
        .iter()
        .chain(arguments.iter().map(|(_, path)| path))
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let mut all = vec![command];
    all.extend(texts[..files.len()].iter().map(String::as_str));
    for ((flag, _), path) in arguments.iter().zip(&texts[files.len()..]) {
        all.extend([*flag, path.as_str()]);
    }
    all.extend(more.split_whitespace());
    reisko_args(&all)
}

/// Splits the tiny job into two parts in a directory and returns the job
/// files of the parts.
fn split_tiny(directory: &Path) -> TestResult<[PathBuf; 2]> {
    let jobs = directory.join("parts");
    let run = reisko_on(
        "split",
        &[Path::new(TINY)],
        &[("--out-dir", &jobs)],
        "--parts 2",
    )?;
    result(&run)?;
    Ok([
        jobs.join("tiny.part-1-of-2.json"),
        jobs.join("tiny.part-2-of-2.json"),
    ])
}

/// Generates the packs of the two parts of the tiny job and returns their
/// paths.
fn part_packs(directory: &Path) -> TestResult<[PathBuf; 2]> {
    let jobs = split_tiny(directory)?;
    let packs = [directory.join("part-1.pack"), directory.join("part-2.pack")];
    for (job, pack) in jobs.iter().zip(&packs) {
        result(&generate(&job.to_string_lossy(), pack, "")?)?;
    }
    Ok(packs)
}

/// Runs `reisko merge` of the tiny job with the given packs.
fn merge(packs: &[&Path], out: &Path, more: &str) -> TestResult<Run> {
    let mut files = vec![Path::new(TINY)];
    files.extend_from_slice(packs);
    reisko_on("merge", &files, &[("--out", out)], more)
}

/// Checks that a run failed with one line on standard error that holds the
/// given text, and wrote nothing to standard output.
fn refused(run: &Run, message: &str) {
    assert_eq!(run.status, Some(1), "{run:?}");
    assert_eq!(run.stdout, "", "{run:?}");
    assert!(run.stderr.starts_with("error: "), "{run:?}");
    assert!(run.stderr.contains(message), "{run:?}");
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
}

#[test]
fn split_divides_the_flops_of_a_job() -> TestResult {
    let directory = directory("split")?;
    let jobs = directory.join("parts");
    let run = reisko_on(
        "split",
        &[Path::new(TINY)],
        &[("--out-dir", &jobs)],
        "--parts 2",
    )?;
    let output = result(&run)?;
    assert_eq!(run.stderr, "");
    let files = [
        jobs.join("tiny.part-1-of-2.json"),
        jobs.join("tiny.part-2-of-2.json"),
    ];
    let expected = json!({
        "schema": 1,
        "kind": "split",
        "job": "tiny",
        "flops": 3,
        "parts": [
            { "file": files[0].to_string_lossy(), "flops": 2 },
            { "file": files[1].to_string_lossy(), "flops": 1 },
        ],
    });
    assert_eq!(output, expected);

    // A part is the job with some of its flops, dealt out in turn, and
    // nothing else changes. It is a job file with every default filled in.
    let job = Job::parse(TINY_TEXT)?;
    let flops = job.flops();
    let parts = [
        fs::read_to_string(&files[0])?,
        fs::read_to_string(&files[1])?,
    ];
    let first = Job::parse(&parts[0])?;
    let second = Job::parse(&parts[1])?;
    assert_eq!(first.flops(), [flops[0], flops[2]]);
    assert_eq!(second.flops(), [flops[1]]);
    assert_eq!(parts[0], format!("{}\n", first.to_json()));
    let mut whole = job.to_value();
    let mut part = second.to_value();
    assert_eq!(part["flops"], json!(["3c8d8h"]));
    whole["flops"] = Value::Null;
    part["flops"] = Value::Null;
    assert_eq!(part, whole);

    // Existing files are not replaced without the flag, and nothing is
    // written in that case.
    fs::write(&files[1], "an earlier file")?;
    let run = reisko_on(
        "split",
        &[Path::new(TINY)],
        &[("--out-dir", &jobs)],
        "--parts 2",
    )?;
    refused(
        &run,
        "tiny.part-1-of-2.json exists already; give --overwrite to replace it",
    );
    assert_eq!(fs::read_to_string(&files[1])?, "an earlier file");
    let run = reisko_on(
        "split",
        &[Path::new(TINY)],
        &[("--out-dir", &jobs)],
        "--parts 2 --overwrite",
    )?;
    result(&run)?;
    assert_eq!(fs::read_to_string(&files[1])?, parts[1]);

    // As many parts as flops, and no more.
    let run = reisko_on(
        "split",
        &[Path::new(TINY)],
        &[("--out-dir", &jobs)],
        "--parts 3",
    )?;
    let output = result(&run)?;
    let counts: Vec<&Value> = list(&output, "/parts")?
        .iter()
        .map(|part| &part["flops"])
        .collect();
    assert_eq!(counts, [&json!(1), &json!(1), &json!(1)]);
    assert!(jobs.join("tiny.part-3-of-3.json").exists());
    let run = reisko_on(
        "split",
        &[Path::new(TINY)],
        &[("--out-dir", &jobs)],
        "--parts 4",
    )?;
    refused(
        &run,
        "flops: the job has 3 flops, which cannot be divided into 4 parts",
    );
    for more in ["--parts 0", "--parts 1756", ""] {
        let run = reisko_on("split", &[Path::new(TINY)], &[("--out-dir", &jobs)], more)?;
        assert_eq!(run.status, Some(2), "{more}: {run:?}");
        assert!(run.stderr.contains("--parts <COUNT>"), "{more}: {run:?}");
    }
    Ok(())
}

#[test]
fn split_deals_all_flops_out_in_turn() -> TestResult {
    let directory = directory("split-all")?;
    let job = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/jobs/all-flops.json"
    );
    let jobs = directory.join("parts");
    let run = reisko_on(
        "split",
        &[Path::new(job)],
        &[("--out-dir", &jobs)],
        "--parts 12",
    )?;
    let output = result(&run)?;
    assert_eq!(output["flops"], json!(1_755));
    let parts = list(&output, "/parts")?;
    assert_eq!(parts.len(), 12);
    // The numbers of the parts have the same width, so the files sort.
    assert!(jobs.join("all-flops.part-01-of-12.json").exists());
    assert!(jobs.join("all-flops.part-12-of-12.json").exists());

    // Every flop is in exactly one part, and the parts differ by at most
    // one flop.
    let all: Vec<_> = canonical_flops().iter().map(|flop| flop.cards()).collect();
    let mut found = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let file = part["file"].as_str().ok_or("a file")?;
        let job = Job::parse(&fs::read_to_string(file)?)?;
        assert_eq!(part["flops"], json!(job.flops().len()));
        assert_eq!(job.flops().len(), if index < 3 { 147 } else { 146 });
        assert_eq!(job.flops()[0], all[index]);
        assert_eq!(job.flops()[1], all[index + 12]);
        found.extend_from_slice(job.flops());
    }
    found.sort_unstable();
    assert_eq!(found, all);
    Ok(())
}

#[test]
fn merged_parts_equal_a_single_run_byte_for_byte() -> TestResult {
    let directory = directory("merge")?;
    let whole = directory.join("whole.pack");
    result(&generate(TINY, &whole, "")?)?;
    let packs = part_packs(&directory)?;

    let merged = directory.join("merged.pack");
    let run = merge(&[&packs[0], &packs[1]], &merged, "")?;
    let output = result(&run)?;
    assert_eq!(run.stderr, "");
    let bytes = fs::read(&whole)?;
    assert_eq!(fs::read(&merged)?, bytes);
    assert_eq!(
        fs::read(with_suffix(&merged, ".report.json"))?,
        fs::read(with_suffix(&whole, ".report.json"))?
    );

    assert_eq!(output["schema"], json!(1));
    assert_eq!(output["kind"], json!("merge"));
    assert_eq!(output["job"], json!("tiny"));
    assert_eq!(output["pack"], json!(merged.to_string_lossy()));
    assert_eq!(
        output["report"],
        json!(with_suffix(&merged, ".report.json").to_string_lossy())
    );
    assert_eq!(output["pack_bytes"], json!(bytes.len()));
    assert_eq!(output["parts"], json!(2));
    assert_eq!(output["flops"], json!(3));
    assert_eq!(output["solver_version"], json!(solver_version()));
    assert_eq!(output["generated"], json!(DATE));
    assert_eq!(output["exploitability_share"]["target"], json!(0.005));
    assert_eq!(output["missed"], json!([]));

    // The order of the parts does not matter, and the whole job as one
    // part gives the same pack.
    let again = directory.join("again.pack");
    result(&merge(&[&packs[1], &packs[0]], &again, "")?)?;
    assert_eq!(fs::read(&again)?, bytes);
    let single = directory.join("single.pack");
    result(&merge(&[&whole], &single, "")?)?;
    assert_eq!(fs::read(&single)?, bytes);

    // Without the report of a part no report is written.
    fs::remove_file(with_suffix(&packs[1], ".report.json"))?;
    let bare = directory.join("bare.pack");
    let output = result(&merge(&[&packs[0], &packs[1]], &bare, "")?)?;
    assert_eq!(output["report"], Value::Null);
    assert_eq!(fs::read(&bare)?, bytes);
    assert!(!with_suffix(&bare, ".report.json").exists());

    // An existing pack is not replaced without the flag.
    refused(
        &merge(&[&packs[0], &packs[1]], &bare, "")?,
        "bare.pack exists already; give --overwrite to replace it",
    );
    result(&merge(&[&packs[0], &packs[1]], &bare, "--overwrite")?)?;
    Ok(())
}

#[test]
fn the_parts_of_a_job_keep_its_check_interval() -> TestResult {
    let directory = directory("merge-interval")?;
    let every = tiny_checked_every(&directory, 1)?;
    let whole = directory.join("whole.pack");
    result(&generate(&every, &whole, "")?)?;

    // The job files of the parts hold the interval of the job.
    let jobs = directory.join("every-parts");
    let run = reisko_on(
        "split",
        &[Path::new(&every)],
        &[("--out-dir", &jobs)],
        "--parts 2",
    )?;
    result(&run)?;
    let mut packs = Vec::new();
    for part in 1..=2 {
        let job = jobs.join(format!("tiny.part-{part}-of-2.json"));
        let text = fs::read_to_string(&job)?;
        assert_eq!(Job::parse(&text)?.check_interval(), Some(1), "{text}");
        let pack = directory.join(format!("every-{part}.pack"));
        result(&generate(&job.to_string_lossy(), &pack, "")?)?;
        packs.push(pack);
    }

    // The merged parts are the pack of one run of the job.
    let merged = directory.join("merged.pack");
    let files = [Path::new(&every), &packs[0], &packs[1]];
    result(&reisko_on("merge", &files, &[("--out", &merged)], "")?)?;
    assert_eq!(fs::read(&merged)?, fs::read(&whole)?);
    assert_eq!(
        fs::read(with_suffix(&merged, ".report.json"))?,
        fs::read(with_suffix(&whole, ".report.json"))?
    );

    // The parts of the job with a fixed interval are no parts of the job
    // with predicted checks, and the other way around. The field is named,
    // and nothing is written.
    let message = "the pack is of another job: the field solve.check_interval of its job differs";
    let out = directory.join("mixed.pack");
    refused(&merge(&[&packs[0], &packs[1]], &out, "")?, message);
    let predicted = part_packs(&directory)?;
    let files = [Path::new(&every), &predicted[0], &predicted[1]];
    refused(
        &reisko_on("merge", &files, &[("--out", &out)], "")?,
        message,
    );
    // One part of each schedule.
    refused(&merge(&[&predicted[0], &packs[1]], &out, "")?, message);
    let other = tiny_checked_every(&directory, 10)?;
    let files = [Path::new(&other), &packs[0], &packs[1]];
    refused(
        &reisko_on("merge", &files, &[("--out", &out)], "")?,
        message,
    );
    assert!(!out.exists());
    assert!(!with_suffix(&out, ".report.json").exists());
    Ok(())
}

#[test]
fn merge_refuses_missing_duplicate_and_foreign_parts() -> TestResult {
    let directory = directory("merge-refused")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    let name = |path: &Path| path.to_string_lossy().into_owned();

    // A missing part: the flops of the job that are in no part are named.
    let run = merge(&[&packs[0]], &out, "")?;
    let message =
        format!("error: {TINY}: flops: 1 of the 3 flops of the job are in no part: 3c8d8h\n");
    assert_eq!(run.stderr, message);
    refused(&run, "are in no part");

    // A part twice, and a part together with the pack of the whole job.
    let run = merge(&[&packs[0], &packs[1], &packs[0]], &out, "")?;
    let message = format!(
        "error: {}: the flop 2c9cTc is also in {}; a flop can be in one part only\n",
        name(&packs[0]),
        name(&packs[0])
    );
    assert_eq!(run.stderr, message);
    let whole = directory.join("whole.pack");
    result(&generate(TINY, &whole, "")?)?;
    refused(
        &merge(&[&whole, &packs[1]], &out, "")?,
        "the flop 3c8d8h is also in ",
    );

    // A pack of another job: the field that differs is named.
    let other_job = job_with_a_miss(&directory)?;
    let foreign = directory.join("foreign.pack");
    result(&generate(&other_job, &foreign, "")?)?;
    let run = merge(&[&packs[0], &foreign], &out, "")?;
    let message = format!(
        "error: {}: the pack is of another job: the field name of its job differs\n",
        name(&foreign)
    );
    assert_eq!(run.stderr, message);
    refused(&run, "another job");

    // A file that is no pack, a damaged pack and a pack that does not
    // exist.
    let text = directory.join("text.pack");
    fs::write(&text, "not a pack")?;
    refused(&merge(&[&packs[0], &text], &out, "")?, "text.pack: ");
    let mut bytes = fs::read(&packs[1])?;
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x01;
    let damaged = directory.join("damaged.pack");
    fs::write(&damaged, &bytes)?;
    refused(&merge(&[&packs[0], &damaged], &out, "")?, "damaged.pack: ");
    refused(
        &merge(&[&packs[0], &directory.join("none.pack")], &out, "")?,
        "none.pack: ",
    );

    // Nothing was written by a merge that was refused.
    assert!(!out.exists());
    assert!(!with_suffix(&out, ".report.json").exists());
    Ok(())
}

#[test]
fn merge_checks_the_parts_themselves() -> TestResult {
    let directory = directory("merge-parts")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    let bytes = fs::read(&packs[0])?;
    let pack = Pack::parse(&bytes)?;
    let info = pack.manifest().info().clone();
    let rebuilt = |info: &PackInfo, without: Option<[u8; 3]>| -> TestResult<Vec<u8>> {
        let mut writer = PackWriter::new();
        for (key, block) in pack.blocks() {
            if Some(key.flop()) != without {
                writer.add(key, block.to_vec())?;
            }
        }
        Ok(writer.finish(info)?)
    };
    let with_info = |version: &str, date: &str| {
        let changed = PackInfo::new(version, date)
            .with_settings(info.settings().clone())
            .with_license(info.license())
            .with_origin(info.generated_by(), info.job());
        info.exploitabilities()
            .fold(changed, |changed, (flop, share)| {
                changed.with_exploitability(flop, share)
            })
    };

    // A part that does not hold a flop of its job.
    let first_flop = pack.entries()[0].key().flop();
    let partial = directory.join("partial.pack");
    fs::write(&partial, rebuilt(&info, Some(first_flop))?)?;
    refused(
        &merge(&[&partial, &packs[1]], &out, "")?,
        "partial.pack: the pack is not complete: it does not hold the flop 2c9cTc of its job",
    );

    // Parts of another version of the solver.
    let old = directory.join("old.pack");
    fs::write(&old, rebuilt(&with_info("0.0.1", DATE), None)?)?;
    let run = merge(&[&packs[1], &old], &out, "")?;
    let message = format!(
        "old.pack: the pack states the solver version 0.0.1, and {} states {}",
        packs[1].to_string_lossy(),
        solver_version()
    );
    refused(&run, &message);

    // Parts with another date need the date of the pack.
    let later = directory.join("later.pack");
    fs::write(
        &later,
        rebuilt(&with_info(solver_version(), "2027-01-01"), None)?,
    )?;
    // Its report states the date of its manifest.
    let report = fs::read_to_string(with_suffix(&packs[0], ".report.json"))?;
    assert!(report.contains(DATE));
    fs::write(
        with_suffix(&later, ".report.json"),
        report.replace(DATE, "2027-01-01"),
    )?;
    let run = merge(&[&packs[1], &later], &out, "")?;
    refused(
        &run,
        "later.pack: the pack states the date 2027-01-01, and ",
    );
    refused(
        &run,
        "states 2026-12-23; give the date of the pack with --date",
    );
    assert!(!out.exists());

    // With the date the parts merge to the pack of a run on that day.
    let output = result(&merge(&[&packs[1], &later], &out, "--date 2027-02-03")?)?;
    assert_eq!(output["generated"], json!("2027-02-03"));
    let whole = directory.join("whole.pack");
    let run = reisko_args(&[
        "generate",
        TINY,
        "--out",
        &whole.to_string_lossy(),
        "--date",
        "2027-02-03",
        "--threads",
        "2",
    ])?;
    result(&run)?;
    assert_eq!(fs::read(&out)?, fs::read(&whole)?);
    assert_eq!(
        fs::read(with_suffix(&out, ".report.json"))?,
        fs::read(with_suffix(&whole, ".report.json"))?
    );
    Ok(())
}

/// Copies a pack with its report under another name.
fn copy_part(pack: &Path, name: &str) -> TestResult<PathBuf> {
    let copy = pack.with_file_name(name);
    fs::copy(pack, &copy)?;
    fs::copy(
        with_suffix(pack, ".report.json"),
        with_suffix(&copy, ".report.json"),
    )?;
    Ok(copy)
}

#[test]
fn merge_refuses_a_part_that_speaks_for_a_flop_of_another_part() -> TestResult {
    let directory = directory("merge-foreign-share")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");

    // The first part holds two flops. Its manifest gets an exploitability
    // of 0 for the flop 3c8d8h, which the second part holds.
    let bytes = fs::read(&packs[0])?;
    let pack = Pack::parse(&bytes)?;
    let other = Pack::parse(&fs::read(&packs[1])?)?.entries()[0]
        .key()
        .flop();
    assert!(
        pack.entries()
            .iter()
            .all(|entry| entry.key().flop() != other)
    );
    let info = pack
        .manifest()
        .info()
        .clone()
        .with_exploitability(other, 0.0);
    let mut writer = PackWriter::new();
    for (key, block) in pack.blocks() {
        writer.add(key, block.to_vec())?;
    }
    let lying = copy_part(&packs[0], "lying.pack")?;
    fs::write(&lying, writer.finish(&info)?)?;

    for order in [[&lying, &packs[1]], [&packs[1], &lying]] {
        let run = merge(&[order[0], order[1]], &out, "")?;
        refused(
            &run,
            "lying.pack: the manifest of the pack states the exploitability of the flop with \
             the cards ",
        );
        refused(&run, ", which the pack does not hold");
        assert!(!out.exists());
    }
    Ok(())
}

#[test]
fn merge_refuses_a_report_that_does_not_agree_with_its_part() -> TestResult {
    let directory = directory("merge-reports")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    let report = fs::read_to_string(with_suffix(&packs[1], ".report.json"))?;
    let value: Value = serde_json::from_str(&report)?;
    let version = solver_version();

    let cases: [(&str, Value, String); 5] = [
        (
            "/job",
            json!("other"),
            String::from("the report is of another job than the manifest"),
        ),
        (
            "/generated",
            json!("1999-01-01"),
            format!("the report states the date 1999-01-01, and the manifest states {DATE}"),
        ),
        (
            "/solver_version",
            json!("9.9.9"),
            format!(
                "the report states the solver version 9.9.9, and the manifest states {version}"
            ),
        ),
        (
            "/flops/0/exploitability_share",
            json!(0.25),
            String::from(
                "flop 3c8d8h: the report states an exploitability of 0.25 and the manifest states ",
            ),
        ),
        (
            "/flops/0/converged",
            json!(false),
            String::from(
                "flop 3c8d8h: the report does not say the same as the manifest about reaching the \
                 target",
            ),
        ),
    ];
    for (pointer, new, reason) in cases {
        let mut changed = value.clone();
        *changed.pointer_mut(pointer).ok_or("the field")? = new;
        let part = copy_part(&packs[1], "changed.pack")?;
        fs::write(
            with_suffix(&part, ".report.json"),
            serde_json::to_string_pretty(&changed)?,
        )?;
        let run = merge(&[&packs[0], &part], &out, "")?;
        refused(
            &run,
            &format!("changed.pack: the report of the pack does not agree with it: {reason}"),
        );
        // Nothing is written: no pack and no report.
        assert!(!out.exists(), "{pointer}");
        assert!(!with_suffix(&out, ".report.json").exists(), "{pointer}");
    }

    // A report that lists a flop less.
    let mut changed = value.clone();
    changed["flops"] = json!([]);
    let part = copy_part(&packs[1], "changed.pack")?;
    fs::write(
        with_suffix(&part, ".report.json"),
        serde_json::to_string_pretty(&changed)?,
    )?;
    refused(
        &merge(&[&packs[0], &part], &out, "")?,
        "the report lists 0 flops, and the pack holds 1",
    );
    assert!(!out.exists());

    // The untouched parts merge.
    result(&merge(&[&packs[0], &packs[1]], &out, "")?)?;
    Ok(())
}

#[test]
fn merge_refuses_a_block_that_no_reader_reads() -> TestResult {
    let directory = directory("merge-encoding")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    let part = copy_part(&packs[1], "encoded.pack")?;
    fs::write(&part, with_unknown_encoding(&fs::read(&packs[1])?, 3)?)?;
    Pack::parse(&fs::read(&part)?)?;
    let run = merge(&[&packs[0], &part], &out, "")?;
    refused(&run, "encoded.pack: the flop with the cards ");
    refused(
        &run,
        "the block is stored in an encoding that this version does not read",
    );
    assert!(!out.exists());
    Ok(())
}

#[test]
fn merge_checks_the_name_of_the_job_file() -> TestResult {
    let directory = directory("merge-job-name")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    // The manifest of the merged pack would record this name.
    let tabbed = directory.join("a\tjob.json");
    fs::copy(TINY, &tabbed)?;
    let run = reisko_on(
        "merge",
        &[&tabbed, &packs[0], &packs[1]],
        &[("--out", &out)],
        "",
    )?;
    refused(
        &run,
        "a\\tjob.json: the name of the job file must have 1 to 230 bytes and no control \
         character or path separator; rename the job file",
    );
    assert!(!out.exists());

    // A name with a space is the name of a file, and the manifest holds it.
    let spaced = directory.join("a job.json");
    fs::copy(TINY, &spaced)?;
    let run = reisko_on(
        "merge",
        &[&spaced, &packs[0], &packs[1]],
        &[("--out", &out)],
        "",
    )?;
    result(&run)?;
    let bytes = fs::read(&out)?;
    assert_eq!(Pack::parse(&bytes)?.manifest().info().job(), "a job.json");
    Ok(())
}

#[test]
fn a_part_that_split_writes_is_a_job_file_that_generate_takes() -> TestResult {
    let directory = directory("split-names")?;
    let jobs = directory.join("parts");

    // A long name of a job file, and a name with a space. The names of the
    // parts are longer by the number of the part.
    for name in [
        "button-vs-big-blind-100bb-single-raised-rake-5-cap-4.json",
        "a job.json",
    ] {
        let job = directory.join(name);
        fs::copy(TINY, &job)?;
        let run = reisko_on("split", &[&job], &[("--out-dir", &jobs)], "--parts 3")?;
        let output = result(&run)?;
        let stem = name.trim_end_matches(".json");
        let part = jobs.join(format!("{stem}.part-1-of-3.json"));
        assert_eq!(output["parts"][0]["file"], json!(part.to_string_lossy()));
        // The part is generated like every job.
        let pack = directory.join(format!("{stem}.pack"));
        result(&generate(&part.to_string_lossy(), &pack, "")?)?;
        let bytes = fs::read(&pack)?;
        assert_eq!(
            Pack::parse(&bytes)?.manifest().info().job(),
            format!("{stem}.part-1-of-3.json")
        );
    }
    let long = jobs.join("button-vs-big-blind-100bb-single-raised-rake-5-cap-4.part-1-of-3.json");
    assert_eq!(long.file_name().map_or(0, std::ffi::OsStr::len), 69);

    // A job file whose name, or whose parts, would have names that
    // `generate` refuses is refused by `split`, before it writes anything
    // or creates the directory of the parts. The limit counts bytes and
    // leaves room for the temporary name of a part. The name of a part
    // with a stem of 227 bytes fits into a file name, and its temporary
    // name does not. The letter of the other stems has two bytes.
    let other = directory.join("other-parts");
    let rule = "the name of the job file must have 1 to 230 bytes and no control character or \
                path separator";
    let of_part = "the job file of a part has the name of the job file with the number of the \
                   part, so give the job file a shorter name";
    for (stem, advice) in [
        ("x".repeat(227), "rename the job file"),
        ("\u{e9}".repeat(115), "rename the job file"),
        // The name of the job file passes, and that of a part does not.
        ("x".repeat(220), of_part),
        ("\u{e9}".repeat(110), of_part),
    ] {
        let long = directory.join(format!("{stem}.json"));
        fs::copy(TINY, &long)?;
        let run = reisko_on("split", &[&long], &[("--out-dir", &other)], "--parts 2")?;
        refused(&run, &format!(": {rule}; {advice}"));
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert!(!other.exists());
    }
    // The longest stem whose parts are written: 230 bytes less the 17 of
    // the number of the part.
    let stem = "y".repeat(213);
    let fitting = directory.join(format!("{stem}.json"));
    fs::copy(TINY, &fitting)?;
    let run = reisko_on("split", &[&fitting], &[("--out-dir", &other)], "--parts 2")?;
    let output = result(&run)?;
    let part = other.join(format!("{stem}.part-1-of-2.json"));
    assert_eq!(part.file_name().map_or(0, std::ffi::OsStr::len), 230);
    assert_eq!(output["parts"][0]["file"], json!(part.to_string_lossy()));
    assert!(part.is_file());
    fs::remove_dir_all(&other)?;
    let tabbed = directory.join("a\tjob.json");
    fs::copy(TINY, &tabbed)?;
    let run = reisko_on("split", &[&tabbed], &[("--out-dir", &other)], "--parts 2")?;
    refused(
        &run,
        "a\\tjob.json: the name of the job file must have 1 to 230 bytes",
    );
    assert!(!other.exists());
    Ok(())
}

#[test]
fn merge_quotes_a_bounded_part_of_a_manifest_and_a_report() -> TestResult {
    let directory = directory("merge-quotes")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");

    // A part whose manifest states a solver version of 1,000 characters.
    let bytes = fs::read(&packs[1])?;
    let pack = Pack::parse(&bytes)?;
    let info = common::restated(pack.manifest().info(), &"9".repeat(1_000), DATE);
    let mut writer = PackWriter::new();
    for (key, block) in pack.blocks() {
        writer.add(key, block.to_vec())?;
    }
    let part = copy_part(&packs[1], "version.pack")?;
    fs::write(&part, writer.finish(&info)?)?;
    let run = merge(&[&packs[0], &part], &out, "")?;
    refused(&run, "the pack states the solver version ");
    assert!(run.stderr.len() < 1_000, "{}", run.stderr.len());
    assert!(!out.exists());

    // A part whose report is not a report: a text of 300,000 characters.
    let part = copy_part(&packs[1], "long.pack")?;
    let long = format!("{{\"schema\": \"{}\"}}", "x".repeat(300_000));
    fs::write(with_suffix(&part, ".report.json"), long)?;
    let run = merge(&[&packs[0], &part], &out, "")?;
    refused(
        &run,
        "long.pack.report.json is not a report: invalid type: string \"xxx",
    );
    assert!(run.stderr.len() < 2_000, "{}", run.stderr.len());
    assert!(!out.exists());
    Ok(())
}

#[test]
fn merge_does_not_replace_a_report_without_a_flag() -> TestResult {
    let directory = directory("merge-neighbors")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    let report = with_suffix(&out, ".report.json");
    fs::write(&report, b"an earlier report")?;
    let run = merge(&[&packs[0], &packs[1]], &out, "")?;
    refused(
        &run,
        "merged.pack.report.json exists already; give --overwrite to replace it",
    );
    assert_eq!(fs::read(&report)?, b"an earlier report");
    assert!(!out.exists());

    // The path of the pack is a directory.
    let taken = directory.join("taken.pack");
    fs::create_dir_all(&taken)?;
    let run = merge(&[&packs[0], &packs[1]], &taken, "--overwrite")?;
    refused(&run, "taken.pack: the path of the pack is a directory");

    result(&merge(&[&packs[0], &packs[1]], &out, "--overwrite")?)?;
    assert_ne!(fs::read(&report)?, b"an earlier report");
    Ok(())
}

#[test]
fn merge_with_overwrite_leaves_no_report_of_the_replaced_pack() -> TestResult {
    let directory = directory("merge-stale-report")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    let report = with_suffix(&out, ".report.json");

    // A first merge writes a pack with its report.
    result(&merge(&[&packs[0], &packs[1]], &out, "")?)?;
    assert!(report.exists());

    // The parts lose their reports, and the job is merged again with
    // another date. No report can be written. The report of the replaced
    // pack states the earlier date, so it does not stay.
    for pack in &packs {
        fs::remove_file(with_suffix(pack, ".report.json"))?;
    }
    let output = result(&merge(
        &[&packs[0], &packs[1]],
        &out,
        "--overwrite --date 2027-01-01",
    )?)?;
    assert_eq!(output["report"], Value::Null);
    assert!(!report.exists());
    // The pack passes the checks that need no solve.
    let run = reisko_on("verify", &[&out], &[], "--sample 0")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn merge_keeps_the_report_of_a_pack_that_it_cannot_replace() -> TestResult {
    let directory = directory("merge-overwrite-order")?;
    let packs = part_packs(&directory)?;
    let out = directory.join("merged.pack");
    let report = with_suffix(&out, ".report.json");
    result(&merge(&[&packs[0], &packs[1]], &out, "")?)?;
    let (old_pack, old_report) = (fs::read(&out)?, fs::read(&report)?);

    // A directory is in the way of the temporary file of the pack. The
    // shell makes it under its number and then becomes the command.
    let texts: Vec<String> = [&packs[0], &packs[1], &out]
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let output = std::process::Command::new("sh")
        .args([
            "-c",
            "mkdir \"$OUT.$$.tmp\" && exec \"$REISKO\" \"$@\"",
            "sh",
            "merge",
            TINY,
            &texts[0],
            &texts[1],
            "--out",
            &texts[2],
            "--overwrite",
            "--date",
            "2027-01-01",
        ])
        .env("REISKO", common::REISKO)
        .env("OUT", &out)
        .output()?;
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(output.stdout, b"");
    // The error names the path that could not be written.
    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(stderr.contains("merged.pack."), "{stderr}");
    assert!(stderr.contains(".tmp: "), "{stderr}");
    // The pack that is there keeps its report.
    assert_eq!(fs::read(&out)?, old_pack);
    assert_eq!(fs::read(&report)?, old_report);
    Ok(())
}

#[cfg(unix)]
#[test]
fn split_does_not_replace_a_link_that_leads_nowhere_without_a_flag() -> TestResult {
    let directory = directory("split-dangling")?;
    let jobs = directory.join("parts");
    fs::create_dir_all(&jobs)?;
    let nowhere = directory.join("missing");
    let link = jobs.join("tiny.part-2-of-2.json");
    std::os::unix::fs::symlink(&nowhere, &link)?;
    let split = |more: &str| {
        reisko_on(
            "split",
            &[Path::new(TINY)],
            &[("--out-dir", &jobs)],
            &format!("--parts 2 {more}"),
        )
    };
    let run = split("")?;
    refused(&run, "tiny.part-2-of-2.json exists already");
    // Nothing was written, and the link is as it was.
    assert!(fs::symlink_metadata(&link)?.is_symlink());
    assert!(!jobs.join("tiny.part-1-of-2.json").exists());
    assert!(!nowhere.exists());
    // With the flag the link is replaced, and nothing is written through
    // it.
    result(&split("--overwrite")?)?;
    assert!(fs::symlink_metadata(&link)?.is_file());
    assert!(!nowhere.exists());
    Ok(())
}
