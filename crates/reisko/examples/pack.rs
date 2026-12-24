//! Solves a small job into a pack, then looks up a hand in the pack and
//! compares what it reads with the solver that wrote it.
//!
//! A job describes one situation and the flops it is solved on. A pack
//! stores the decisions of the flop for every hand. The command
//! `reisko generate` does the first half of this example for a job file,
//! with progress, limits and a run that can be resumed.
//!
//! Run it with `cargo run -p reisko --example pack`.

#![expect(clippy::print_stdout, reason = "the example prints its result")]

use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use reisko::cards::Card;
use reisko::cfr::Discount;
use reisko::job::Job;
use reisko::postflop::Solver;
use reisko::reader::{Lookup, PackReader};
use reisko::store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, PackInfo, PackWriter, Precision, ValueBlock,
    hand_index,
};
use reisko::study::{Evaluated, Library, Spot};
use reisko::tree::{Action, NodeKind, Street};

/// A job with few hands, one flop and one bet size on the flop. Every field
/// that is left out has a default. Without bet sizes on the turn and the
/// river, the players can still check or move all-in there.
const JOB: &str = r#"{
    "schema": 1,
    "name": "example",
    "ranges": {
        "out_of_position": "KK+, AKs, 76s",
        "in_position": "QQ-JJ, AQs, 98s"
    },
    "pot": 100,
    "stack": 150,
    "tree": {
        "sizes": {
            "flop": {
                "out_of_position": { "bets": [0.5], "raises": [] },
                "in_position": { "bets": [0.5], "raises": [] }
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
    "flops": ["Ks 7s 4s"],
    "solve": { "target": 0.005 },
    "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}"#;

/// The room for the rounding of the comparisons of this example, far below
/// the error of a stored number.
const ROUNDING: f64 = 1e-9;

type Error = Box<dyn std::error::Error>;

/// What the solver has at one decision of the flop: the numbers that went
/// into the blocks of the pack, before they were rounded to its precision.
struct Decision {
    node: usize,
    actions: Vec<Action>,
    children: Vec<usize>,
    /// A row of numbers per hand of the flop, one number per action.
    frequencies: Vec<f64>,
    values: Vec<f64>,
}

impl Decision {
    /// Returns the frequencies and the values of a hand on a flop.
    fn hand(&self, flop: [Card; 3], hand: [Card; 2]) -> Result<(&[f64], &[f64]), Error> {
        let row =
            hand_index(flop.map(Card::id), hand.map(Card::id)).ok_or("a hand off the flop")?;
        let actions = self.actions.len();
        Ok((
            &self.frequencies[row * actions..][..actions],
            &self.values[row * actions..][..actions],
        ))
    }

    /// Returns the largest error of a value that is read from the block of
    /// this decision. The precision states it as a share of the range of
    /// the values of the block.
    fn value_error(&self, precision: Precision) -> f64 {
        let largest = self.values.iter().copied().fold(f64::MIN, f64::max);
        let smallest = self.values.iter().copied().fold(f64::MAX, f64::min);
        precision.value_error() * (largest - smallest)
    }
}

/// Returns the precision for the number of bits that a job asks for.
const fn precision(bits: u8) -> Precision {
    if bits == 8 {
        Precision::Bits8
    } else {
        Precision::Bits16
    }
}

/// Solves one flop of the job and adds its decisions to the pack. Returns
/// the exploitability that was reached, as a share of the pot, and the
/// decisions as the solver has them.
fn add_flop(
    job: &Job,
    flop: [Card; 3],
    writer: &mut PackWriter,
) -> Result<(f64, Vec<Decision>), Error> {
    // The job builds the subgame of a flop: its ranges and its betting tree.
    let subgame = job.subgame(flop)?;
    let mut solver = Solver::with_memory_limit(subgame, Discount::dcfr(), job.memory_limit())?;
    let report = solver.solve(&job.solve_options());

    let ids = flop.map(Card::id);
    let subgame = solver.subgame();
    let mut decisions = Vec::new();
    for (id, node) in subgame.tree().nodes().iter().enumerate() {
        // A pack holds the decisions of the flop. Later streets are solved
        // again when they are needed.
        let NodeKind::Decision {
            player,
            actions,
            children,
        } = node.kind()
        else {
            continue;
        };
        if node.street() != Street::Flop {
            continue;
        }
        let count = actions.len();
        let strategy = solver.strategy(id).ok_or("a decision has a strategy")?;
        let worth = solver.action_values(id).ok_or("a decision has values")?;

        // A block has a row for each of the 1,176 hands that the flop
        // leaves. A hand outside the range of the player plays every action
        // equally often and has the value 0.
        let uniform = 1.0 / f64::from(u32::try_from(count)?);
        let mut frequencies = vec![uniform; HANDS_PER_FLOP * count];
        let mut values = vec![0.0; HANDS_PER_FLOP * count];
        for (hand, cards) in subgame.hands(*player).iter().enumerate() {
            let row = hand_index(ids, cards.map(Card::id)).ok_or("a hand off the flop")?;
            let of_hand = strategy.hand(hand).ok_or("the hand has a strategy")?;
            let of_actions = worth.hand(hand).ok_or("the hand has values")?;
            frequencies[row * count..][..count].copy_from_slice(&of_hand);
            values[row * count..][..count].copy_from_slice(&of_actions);
        }

        // The key of a block is the flop, the node and the kind.
        let node = u32::try_from(id)?;
        writer.add(
            Key::new(ids, node, BlockKind::FREQUENCIES)?,
            FrequencyBlock::encode(&frequencies, count, precision(job.frequency_bits()))?,
        )?;
        writer.add(
            Key::new(ids, node, BlockKind::VALUES)?,
            ValueBlock::encode(&values, count, precision(job.value_bits()))?,
        )?;
        decisions.push(Decision {
            node: id,
            actions: actions.clone(),
            children: children.clone(),
            frequencies,
            values,
        });
    }
    Ok((report.exploitability_share(), decisions))
}

/// Solves the job and returns the bytes of its pack, and the decisions of
/// its flop as the solver has them.
fn solve(job: &Job) -> Result<(Vec<u8>, Vec<Decision>), Error> {
    // The manifest of a pack holds the job, the version of the solver, the
    // date and the exploitability of every flop.
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new(env!("CARGO_PKG_VERSION"), "2026-12-23")
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), "example.json");
    let mut solved = Vec::new();
    for &flop in job.flops() {
        let (share, decisions) = add_flop(job, flop, &mut writer)?;
        println!("solved to {:.3} percent of the pot", 100.0 * share);
        info = info.with_exploitability(flop.map(Card::id), share);
        solved = decisions;
    }
    let pack = writer.finish(&info)?;
    println!(
        "a pack of {} bytes with {} blocks",
        pack.len(),
        writer.len()
    );
    Ok((pack, solved))
}

/// Looks up a hand with the reader, evaluates a decision, and compares both
/// with the numbers of the solver.
fn look_up(path: &Path, job: &Job, solved: &[Decision]) -> Result<(), Error> {
    let decision = |node: usize| solved.iter().find(|decision| decision.node == node);
    let first = decision(0).ok_or("the solver has the first decision")?;

    // The reader looks up one hand at one decision. Node 0 is the first
    // decision of the flop. The reader takes the actual cards and renames
    // their suits to those of the canonical flop, so diamonds work as well
    // as the spades of the job file.
    let reader = PackReader::open(path)?;
    let flop = ["Kd".parse()?, "7d".parse()?, "4d".parse()?];
    let hand = ["Ah".parse()?, "Kh".parse()?];
    let Lookup::Found(frequencies) = reader.frequencies(flop, 0, hand)? else {
        return Err("the pack holds the first decision".into());
    };
    println!("AhKh at the first decision: {frequencies:.3?}");

    // The pack stores a frequency with the bits that the job asks for. What
    // is read is within the error of that precision of what the solver
    // has. The job holds its flop in canonical form, with clubs. Renaming
    // the diamonds of this flop to clubs leaves a hand of hearts as it is,
    // so the solver has the hand under the same cards.
    let job_flop = *job.flops().first().ok_or("the job has a flop")?;
    let (solved_frequencies, _) = first.hand(job_flop, hand)?;
    let error = precision(job.frequency_bits()).frequency_error(first.actions.len());
    assert_eq!(frequencies.len(), solved_frequencies.len());
    for (read, solved) in frequencies.iter().zip(solved_frequencies) {
        assert!((read - solved).abs() <= error + ROUNDING);
    }
    println!("each frequency is within {error:.6} of the frequency of the solver");

    // The study functions find a decision by its line: the actions so far.
    // Here the player out of position checked, and the player in position
    // holds two queens and bets half the pot. The queens have neither a
    // diamond nor a club, so they are the same cards on the flop of the
    // job too.
    let queens = ["Qh".parse()?, "Qs".parse()?];
    let library = Library::new(reader)?;
    let spot = Spot::new(flop, queens)
        .after(&[Action::Check])
        .selecting(Action::Bet(50));
    let Evaluated::Covered(evaluation) = library.evaluate(&spot)? else {
        return Err("the pack holds the decision".into());
    };
    for result in evaluation.actions() {
        println!(
            "{}: frequency {:.3}, value {:.2} chips",
            result.action(),
            result.frequency(),
            result.value()
        );
    }

    // The decision after the check is the node that the check leads to. A
    // value that is read is within the error of the precision of the
    // values, which is a share of the range of the values of the block.
    let check = first
        .actions
        .iter()
        .position(|action| *action == Action::Check);
    let after_check = check
        .and_then(|check| decision(first.children[check]))
        .ok_or("the solver has the decision after the check")?;
    let (solved_frequencies, solved_values) = after_check.hand(job_flop, queens)?;
    let frequency_error =
        precision(job.frequency_bits()).frequency_error(after_check.actions.len());
    let value_error = after_check.value_error(precision(job.value_bits()));
    assert_eq!(evaluation.actions().len(), after_check.actions.len());
    for (index, result) in evaluation.actions().iter().enumerate() {
        assert_eq!(result.action(), after_check.actions[index]);
        let frequency = (result.frequency() - solved_frequencies[index]).abs();
        assert!(frequency <= frequency_error + ROUNDING);
        let value = (result.value() - solved_values[index]).abs();
        assert!(value <= value_error + ROUNDING);
    }
    println!("each value is within {value_error:.4} chips of the value of the solver");

    // The loss of an action is its distance to the best action.
    let selected = evaluation.selected().ok_or("an action was selected")?;
    println!("the bet loses {:.2} chips", selected.loss().chips());
    Ok(())
}

/// The name of the pack in the directory of the example.
const PACK_FILE: &str = "example.pack";

/// A directory of this run in the temporary directory of the system. It is
/// removed with the pack in it when the value is dropped. That happens
/// also if the example ends early, with an error or a failed assertion.
pub(crate) struct Directory {
    path: PathBuf,
}

impl Directory {
    /// Creates the directory. Its name has the number of the process and a
    /// counter. The call fails for a name that exists, also for a link,
    /// and the next counter is tried, so nothing that was there before is
    /// used. On Unix only the user of the run can use the directory.
    pub(crate) fn create() -> Result<Directory, Error> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        for counter in 0..100 {
            let name = format!("reisko-example-{}-{counter}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match builder.create(&path) {
                Ok(()) => return Ok(Directory { path }),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err("no name is free for the directory of the example".into())
    }

    /// Returns the path of the pack in the directory.
    pub(crate) fn pack(&self) -> PathBuf {
        self.path.join(PACK_FILE)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        // Nothing can be done about a failure here. The directory is
        // removed only if it is empty without the pack.
        let _ = fs::remove_file(self.pack());
        let _ = fs::remove_dir(&self.path);
    }
}

/// Writes the pack of the job to a file in a new directory, reads it, and
/// removes the file and the directory.
pub(crate) fn main() -> Result<(), Error> {
    // The job is checked before anything runs.
    let job = Job::parse(JOB)?;
    job.check_memory()?;
    let (pack, solved) = solve(&job)?;

    // The directory is removed when this value goes, however the example
    // ends. The file is new: the call fails if a file of the name exists.
    let directory = Directory::create()?;
    let path = directory.pack();
    File::options()
        .write(true)
        .create_new(true)
        .open(&path)?
        .write_all(&pack)?;
    look_up(&path, &job, &solved)
}
