//! Solves a small job into a pack, then looks up a hand in the pack.
//!
//! A job describes one situation and the flops it is solved on. A pack
//! stores the decisions of the flop for every hand. The command
//! `reisko generate` does the first half of this example for a job file,
//! with progress, limits and a run that can be resumed.
//!
//! Run it with `cargo run -p reisko --example pack`.

#![expect(clippy::print_stdout, reason = "the example prints its result")]

use std::path::Path;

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

type Error = Box<dyn std::error::Error>;

/// Returns the precision for the number of bits that a job asks for.
const fn precision(bits: u8) -> Precision {
    if bits == 8 {
        Precision::Bits8
    } else {
        Precision::Bits16
    }
}

/// Solves one flop of the job and adds its decisions to the pack. Returns
/// the exploitability that was reached, as a share of the pot.
fn add_flop(job: &Job, flop: [Card; 3], writer: &mut PackWriter) -> Result<f64, Error> {
    // The job builds the subgame of a flop: its ranges and its betting tree.
    let subgame = job.subgame(flop)?;
    let mut solver = Solver::with_memory_limit(subgame, Discount::dcfr(), job.memory_limit())?;
    let report = solver.solve(&job.solve_options());

    let ids = flop.map(Card::id);
    let subgame = solver.subgame();
    for (id, node) in subgame.tree().nodes().iter().enumerate() {
        // A pack holds the decisions of the flop. Later streets are solved
        // again when they are needed.
        let NodeKind::Decision {
            player, children, ..
        } = node.kind()
        else {
            continue;
        };
        if node.street() != Street::Flop {
            continue;
        }
        let actions = children.len();
        let strategy = solver.strategy(id).ok_or("a decision has a strategy")?;
        let worth = solver.action_values(id).ok_or("a decision has values")?;

        // A block has a row for each of the 1,176 hands that the flop
        // leaves. A hand outside the range of the player plays every action
        // equally often and has the value 0.
        let uniform = 1.0 / f64::from(u32::try_from(actions)?);
        let mut frequencies = vec![uniform; HANDS_PER_FLOP * actions];
        let mut values = vec![0.0; HANDS_PER_FLOP * actions];
        for (hand, cards) in subgame.hands(*player).iter().enumerate() {
            let row = hand_index(ids, cards.map(Card::id)).ok_or("a hand off the flop")?;
            let of_hand = strategy.hand(hand).ok_or("the hand has a strategy")?;
            let of_actions = worth.hand(hand).ok_or("the hand has values")?;
            frequencies[row * actions..][..actions].copy_from_slice(&of_hand);
            values[row * actions..][..actions].copy_from_slice(&of_actions);
        }

        // The key of a block is the flop, the node and the kind.
        let node = u32::try_from(id)?;
        writer.add(
            Key::new(ids, node, BlockKind::FREQUENCIES)?,
            FrequencyBlock::encode(&frequencies, actions, precision(job.frequency_bits()))?,
        )?;
        writer.add(
            Key::new(ids, node, BlockKind::VALUES)?,
            ValueBlock::encode(&values, actions, precision(job.value_bits()))?,
        )?;
    }
    Ok(report.exploitability_share())
}

/// Solves the job and returns the bytes of its pack.
fn solve(job: &Job) -> Result<Vec<u8>, Error> {
    // The manifest of a pack holds the job, the version of the solver, the
    // date and the exploitability of every flop.
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new(env!("CARGO_PKG_VERSION"), "2026-12-23")
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), "example.json");
    for &flop in job.flops() {
        let share = add_flop(job, flop, &mut writer)?;
        println!("solved to {:.3} percent of the pot", 100.0 * share);
        info = info.with_exploitability(flop.map(Card::id), share);
    }
    let pack = writer.finish(&info)?;
    println!(
        "a pack of {} bytes with {} blocks",
        pack.len(),
        writer.len()
    );
    Ok(pack)
}

/// Looks up a hand with the reader and evaluates a decision.
fn look_up(path: &Path) -> Result<(), Error> {
    // The reader looks up one hand at one decision. Node 0 is the first
    // decision of the flop. The reader takes the actual cards and renames
    // their suits to those of the canonical flop, so diamonds work as well
    // as the spades of the job.
    let reader = PackReader::open(path)?;
    let flop = ["Kd".parse()?, "7d".parse()?, "4d".parse()?];
    let hand = ["Ah".parse()?, "Kh".parse()?];
    let Lookup::Found(frequencies) = reader.frequencies(flop, 0, hand)? else {
        return Err("the pack holds the first decision".into());
    };
    println!("AhKh at the first decision: {frequencies:.3?}");

    // The study functions find a decision by its line: the actions so far.
    // Here the player out of position checked, and the player in position
    // holds two queens and bets half the pot.
    let library = Library::new(reader)?;
    let spot = Spot::new(flop, ["Qs".parse()?, "Qc".parse()?])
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

    // The loss of an action is its distance to the best action.
    let selected = evaluation.selected().ok_or("an action was selected")?;
    println!("the bet loses {:.2} chips", selected.loss().chips());
    assert!(selected.loss().chips() >= 0.0);
    Ok(())
}

/// Writes the pack of the job to a temporary file, reads it and removes it.
pub(crate) fn main() -> Result<(), Error> {
    // The job is checked before anything runs.
    let job = Job::parse(JOB)?;
    job.check_memory()?;
    let pack = solve(&job)?;

    let path = std::env::temp_dir().join(format!("reisko-example-{}.pack", std::process::id()));
    std::fs::write(&path, &pack)?;
    let looked_up = look_up(&path);
    std::fs::remove_file(&path)?;
    looked_up
}
