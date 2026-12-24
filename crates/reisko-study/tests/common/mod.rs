//! Helpers shared by the tests: a small job that is solved and written to
//! a pack.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

use std::collections::BTreeMap;
use std::path::PathBuf;

use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_job::Job;
use reisko_postflop::Solver;
use reisko_store::{
    BlockKind, FrequencyBlock, HANDS_PER_FLOP, Key, PackInfo, PackWriter, Precision, ValueBlock,
    hand_index,
};
use reisko_tree::{NodeKind, Street};

pub(crate) type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The job of the tests.
pub(crate) const JOB: &str = include_str!("../data/job.json");

/// A job with a bet size on the turn, for the tests of live solves.
pub(crate) const JOB_WITH_TURN_BETS: &str = include_str!("../data/job-turn.json");

/// What the solver gave for one decision of a flop: the numbers by hand
/// and action, for the hands in the order of a block.
pub(crate) struct Table {
    pub(crate) actions: usize,
    pub(crate) frequencies: Vec<f64>,
    pub(crate) values: Vec<f64>,
}

/// The hands of a player with a value for each.
pub(crate) type Valued = Vec<([Card; 2], f64)>;

/// A pack that was written from a solve, with what the solver gave.
pub(crate) struct Written {
    pub(crate) path: PathBuf,
    pub(crate) job: Job,
    /// The exploitability that each flop reached, as a share of the pot.
    pub(crate) shares: BTreeMap<[Card; 3], f64>,
    /// The numbers of the solver by flop and node.
    pub(crate) tables: BTreeMap<([Card; 3], usize), Table>,
    /// The value of every hand of both players at the start of each flop,
    /// as the solver states it: first the player out of position.
    pub(crate) hand_values: BTreeMap<[Card; 3], [Valued; 2]>,
}

/// Returns cards with their suits renamed.
pub(crate) fn renamed<const N: usize>(
    permutation: reisko_cards::SuitPermutation,
    cards: [Card; N],
) -> [Card; N] {
    cards.map(|card| permutation.apply(card))
}

/// Returns locks with the suits of their cards renamed: the river card
/// and the listed hands.
pub(crate) fn renamed_locks(
    permutation: reisko_cards::SuitPermutation,
    locks: &[reisko_study::Lock],
) -> Vec<reisko_study::Lock> {
    locks
        .iter()
        .map(|lock| {
            let listed: Vec<([Card; 2], Vec<f64>)> = lock
                .hands()
                .iter()
                .map(|(hand, own)| (renamed(permutation, *hand), own.clone()))
                .collect();
            let turned = reisko_study::Lock::exact(lock.turn_line(), &listed, lock.others());
            match lock.river() {
                Some(river) => turned.on_river(permutation.apply(river), lock.river_line()),
                None => turned,
            }
        })
        .collect()
}

/// A job with a bet of half the pot on the flop, the turn and the river,
/// for the tests of live solves with decisions on the river.
pub(crate) fn job_with_river_bets() -> Result<String, String> {
    let no_bets = "\"river\": {\n        \"out_of_position\": { \"bets\": [], \"raises\": [] },\n        \"in_position\": { \"bets\": [], \"raises\": [] }";
    if !JOB_WITH_TURN_BETS.contains(no_bets) {
        return Err(String::from("the job has another form"));
    }
    Ok(JOB_WITH_TURN_BETS.replace(
        no_bets,
        &no_bets.replace("[], \"raises\"", "[0.5], \"raises\""),
    ))
}

/// Returns the precision for a number of bits of a job.
pub(crate) const fn precision(bits: u8) -> Precision {
    if bits == 8 {
        Precision::Bits8
    } else {
        Precision::Bits16
    }
}

/// Returns a path for a file of a test in the directory for temporary
/// files. Every test file uses its own name, and a later run writes the
/// file again.
pub(crate) fn path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("reisko-study-{name}.pack"))
}

/// Writes a file so that a reader never sees a part of it: the bytes go to
/// a file of this call first, which then takes the place of the file.
/// A test runner may run every test in a process of its own, or the tests
/// of a file as threads of one process, and several of them write the same
/// pack. So the name of the first file holds the number of the process and
/// a count of the calls in it.
pub(crate) fn write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let own = path.with_extension(format!("{}-{call}.tmp", std::process::id()));
    std::fs::write(&own, bytes)?;
    std::fs::rename(&own, path)
}

/// Solves the job once per test file and returns the pack, or the reason
/// why it could not be written.
pub(crate) fn shared(name: &str) -> Result<&'static Written, String> {
    static WRITTEN: std::sync::OnceLock<Result<Written, String>> = std::sync::OnceLock::new();
    WRITTEN
        .get_or_init(|| written(name).map_err(|error| error.to_string()))
        .as_ref()
        .map_err(Clone::clone)
}

/// Solves the job of the tests and writes its pack, as the command
/// `generate` does: for every decision of the flop, the frequencies and the
/// values of the actions for all hands.
pub(crate) fn written(name: &str) -> Result<Written, Box<dyn std::error::Error>> {
    written_from(name, JOB)
}

/// Solves a job as the command `generate` does and writes its pack: every
/// block of every flop, with the values at the start of the turn if the
/// job asks for them. Returns the path of the pack and the job.
pub(crate) fn generated(
    name: &str,
    job: &str,
) -> Result<(PathBuf, Job), Box<dyn std::error::Error>> {
    let job = Job::parse(job)?;
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new("0.1.0", "2026-12-24")
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), "job.json");
    for &flop in job.flops() {
        let solved = job.solve_flop(flop, 1)?;
        info = info.with_exploitability(flop.map(Card::id), solved.exploitability_share());
        for (key, block) in solved.blocks()? {
            writer.add(key, block)?;
        }
    }
    let path = path(name);
    write(&path, &writer.finish(&info)?)?;
    Ok((path, job))
}

/// Writes a pack from the blocks of another pack, with the same manifest.
/// `change` returns the block to store for a key, or `None` to leave the
/// block out. The checksums and the hashes of the new pack are valid, so
/// only a check of its content can tell that it was changed.
pub(crate) fn rewritten(
    source: &std::path::Path,
    name: &str,
    change: impl Fn(Key, &[u8]) -> Option<Vec<u8>>,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let bytes = std::fs::read(source)?;
    let pack = reisko_store::Pack::parse(&bytes)?;
    let stated = pack.manifest().info();
    let mut info = PackInfo::new(stated.solver_version(), stated.generated())
        .with_settings(stated.settings().clone())
        .with_license(stated.license())
        .with_origin(stated.generated_by(), stated.job());
    for (flop, share) in stated.exploitabilities() {
        info = info.with_exploitability(flop, share);
    }
    let mut writer = PackWriter::new();
    for (key, block) in pack.blocks() {
        if let Some(block) = change(key, block) {
            writer.add(key, block)?;
        }
    }
    let path = path(name);
    write(&path, &writer.finish(&info)?)?;
    Ok(path)
}

/// Returns the block of frequencies of a decision with the hands that
/// `picks` names moved to one action: they take the action at `index` and
/// no other. A hand is named by its two cards as the block lists them, in
/// ascending order of their identifiers.
pub(crate) fn with_one_action(
    flop: [u8; 3],
    block: &[u8],
    index: usize,
    picks: impl Fn([u8; 2]) -> bool,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let parsed = FrequencyBlock::parse(block)?;
    let actions = parsed.actions();
    let mut frequencies = parsed.decode()?;
    let hands = reisko_store::hands(flop).ok_or("the hands of the flop")?;
    for (hand, row) in hands.iter().zip(frequencies.chunks_exact_mut(actions)) {
        if picks(*hand) {
            row.fill(0.0);
            row[index] = 1.0;
        }
    }
    Ok(FrequencyBlock::encode(
        &frequencies,
        actions,
        parsed.precision(),
    )?)
}

/// The job with a bet size on the turn, with a second flop of two suits
/// and with the values for a safe re-solve of the turn.
pub(crate) fn job_with_turn_values() -> Result<String, String> {
    let (flops, bits) = ("\"flops\": [\"Ks 7d 4c\"]", "\"value_bits\": 16 }");
    if !JOB_WITH_TURN_BETS.contains(flops) || !JOB_WITH_TURN_BETS.contains(bits) {
        return Err(String::from("the job has another form"));
    }
    Ok(JOB_WITH_TURN_BETS
        .replace(flops, "\"flops\": [\"Ks 7d 4c\", \"Ks 7s 4c\"]")
        .replace(bits, "\"value_bits\": 16, \"turn_values\": true }"))
}

/// Solves a job and writes its pack. See [`written`].
pub(crate) fn written_from(name: &str, job: &str) -> Result<Written, Box<dyn std::error::Error>> {
    let job = Job::parse(job)?;
    let mut writer = PackWriter::new();
    let mut info = PackInfo::new("0.1.0", "2026-12-23")
        .with_settings(job.to_value())
        .with_license(job.license())
        .with_origin(job.generated_by(), "job.json");
    let mut shares = BTreeMap::new();
    let mut tables = BTreeMap::new();
    let mut hand_values = BTreeMap::new();
    for &flop in job.flops() {
        let ids = flop.map(Card::id);
        let solver =
            Solver::with_memory_limit(job.subgame(flop)?, Discount::dcfr(), job.memory_limit())?;
        let mut solver = solver.with_threads(1);
        let report = solver.solve(&job.solve_options());
        info = info.with_exploitability(ids, report.exploitability_share());
        shares.insert(flop, report.exploitability_share());
        let subgame = solver.subgame();
        let of = |position| -> Valued {
            let hands = subgame.hands(position).iter().copied();
            hands.zip(solver.hand_values(position)).collect()
        };
        hand_values.insert(
            flop,
            [
                of(reisko_tree::Position::OutOfPosition),
                of(reisko_tree::Position::InPosition),
            ],
        );
        for (id, node) in subgame.tree().nodes().iter().enumerate() {
            let NodeKind::Decision {
                player, children, ..
            } = node.kind()
            else {
                continue;
            };
            if node.street() != Street::Flop {
                continue;
            }
            let strategy = solver.strategy(id).ok_or("a strategy")?;
            let action_values = solver.action_values(id).ok_or("action values")?;
            let actions = children.len();
            let uniform = 1.0 / f64::from(u32::try_from(actions)?);
            let mut table = Table {
                actions,
                frequencies: vec![uniform; HANDS_PER_FLOP * actions],
                values: vec![0.0; HANDS_PER_FLOP * actions],
            };
            for (hand, cards) in subgame.hands(*player).iter().enumerate() {
                let place = hand_index(ids, cards.map(Card::id)).ok_or("a hand off the flop")?;
                let of_hand = strategy.hand(hand).ok_or("the hand")?;
                let worth = action_values.hand(hand).ok_or("the hand")?;
                table.frequencies[place * actions..][..actions].copy_from_slice(&of_hand);
                table.values[place * actions..][..actions].copy_from_slice(&worth);
            }
            let node = u32::try_from(id)?;
            writer.add(
                Key::new(ids, node, BlockKind::FREQUENCIES)?,
                FrequencyBlock::encode(
                    &table.frequencies,
                    actions,
                    precision(job.frequency_bits()),
                )?,
            )?;
            writer.add(
                Key::new(ids, node, BlockKind::VALUES)?,
                ValueBlock::encode(&table.values, actions, precision(job.value_bits()))?,
            )?;
            tables.insert((flop, id), table);
        }
    }
    let path = path(name);
    write(&path, &writer.finish(&info)?)?;
    Ok(Written {
        path,
        job,
        shares,
        tables,
        hand_values,
    })
}
