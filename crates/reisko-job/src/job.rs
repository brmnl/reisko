//! Job files: what a library job solves.

use std::fmt;

use reisko_cards::{Card, canonical_flop, canonical_flops};
use reisko_postflop::{PostflopError, SolveOptions, Storage, Subgame};
use reisko_ranges::{HandClass, HandRange};
use reisko_tree::{
    BetSizes, BetTree, NodeId, NodeKind, Position, Rake, Street, TreeConfig, TreeError,
};
use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// The version of the job file format that this crate reads and writes. It
/// is the field `schema` of every job file.
pub const JOB_SCHEMA: u32 = 1;

/// The largest job file in bytes that [`Job::parse`] accepts.
///
/// A job that lists all 1,755 flops has about 20,000 bytes.
pub const MAX_JOB_BYTES: usize = 1 << 20;

/// The estimated memory of one node of a betting tree in bytes: the node
/// with its lists of actions and children.
///
/// It is used to refuse a tree that alone is larger than a memory limit
/// before the tree is built.
pub const NODE_BYTES: u64 = 128;

/// The longest name of a job in characters.
const MAX_NAME_CHARS: usize = 64;

/// The longest free text of a job in characters: the description, the
/// license and the origin.
const MAX_TEXT_CHARS: usize = 1_000;

/// The longest message of the JSON parser that an error keeps, and the
/// longest piece of rejected input that a reason quotes.
const MAX_REASON_CHARS: usize = 200;

/// The number of boards on which a decision is solved without suit
/// isomorphism, by the number of cards dealt after the flop: the flop
/// itself, 49 turn cards, and 49 times 48 turn and river cards.
const BOARDS: [u64; 3] = [1, 49, 49 * 48];

/// The error returned when a job file is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum JobError {
    /// The text is longer than [`MAX_JOB_BYTES`].
    #[error("the job file is longer than {MAX_JOB_BYTES} bytes")]
    TooLong,
    /// The text is not JSON, or it does not have the shape of a job file:
    /// a field is missing, unknown or of the wrong type. The message of the
    /// JSON parser names the field, the line and the column. It is cut
    /// after 200 characters, and a control character of the input that it
    /// quotes is written as its escape sequence.
    #[error("the job file cannot be read: {0}")]
    Syntax(String),
    /// A field has a value that is not valid, or that contradicts another
    /// field. The file itself and every field that holds an object must be
    /// an object with named fields: a list in its place is such an error.
    #[error("{field}: {reason}")]
    Field {
        /// The path of the field, such as `ranges.in_position` or
        /// `flops[3]`, or `the file` for the file as a whole.
        field: String,
        /// Why the value is rejected. A control character of the input
        /// that it quotes is written as its escape sequence.
        reason: String,
    },
}

/// Returns the error of a field. The reason is written without control
/// characters: see [`escaped`].
fn invalid(field: impl Into<String>, reason: impl AsRef<str>) -> JobError {
    JobError::Field {
        field: field.into(),
        reason: escaped(reason.as_ref()),
    }
}

/// Returns a text with every control character written as its escape
/// sequence, such as `\u{1b}` or `\n`, so that a part of the input that a
/// message quotes cannot steer a terminal.
fn escaped(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    for letter in text.chars() {
        if letter.is_control() {
            kept.extend(letter.escape_default());
        } else {
            kept.push(letter);
        }
    }
    kept
}

/// Returns at most [`MAX_REASON_CHARS`] characters of a text, with every
/// control character written as its escape sequence.
fn bounded(text: &str) -> String {
    let cut: String = text.chars().take(MAX_REASON_CHARS).collect();
    escaped(&cut).chars().take(MAX_REASON_CHARS).collect()
}

/// The reason for a value that is not an object where a job file has one.
const NOT_AN_OBJECT: &str = "expected an object with named fields";

/// The fields of a job file that hold an object, each after the field that
/// holds it. The sizes of a street and of a player are added by
/// [`check_objects`].
const OBJECTS: [&[&str]; 7] = [
    &["ranges"],
    &["rake"],
    &["tree"],
    &["tree", "sizes"],
    &["solve"],
    &["pack"],
    &["data"],
];

/// The streets and the players that the sizes of a tree are named by.
const STREETS: [&str; 3] = ["flop", "turn", "river"];
const PLAYERS: [&str; 2] = ["out_of_position", "in_position"];

/// Checks that the file is an object, and that every field of it that
/// holds an object is one.
///
/// A struct can be read from a list of its values in their order, which no
/// job file means: such a list is refused with the path of its field. A
/// field that is left out is not checked here.
fn check_objects(json: &str) -> Result<(), JobError> {
    let whole: Value = serde_json::from_str(json)
        .map_err(|error| JobError::Syntax(bounded(&error.to_string())))?;
    if !whole.is_object() {
        return Err(invalid("the file", NOT_AN_OBJECT));
    }
    let check = |path: &[&str]| {
        let mut value = Some(&whole);
        for name in path {
            value = value.and_then(|value| value.get(name));
        }
        if value.is_some_and(|value| !value.is_object()) {
            return Err(invalid(path.join("."), NOT_AN_OBJECT));
        }
        Ok(())
    };
    for path in OBJECTS {
        check(path)?;
    }
    for street in STREETS {
        check(&["tree", "sizes", street])?;
        for player in PLAYERS {
            check(&["tree", "sizes", street, player])?;
        }
    }
    Ok(())
}

/// One entry for each player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PerPlayer<T> {
    out_of_position: T,
    in_position: T,
}

impl<T> PerPlayer<T> {
    fn get(&self, position: Position) -> &T {
        match position {
            Position::OutOfPosition => &self.out_of_position,
            Position::InPosition => &self.in_position,
        }
    }
}

/// A player as a job file names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Player {
    OutOfPosition,
    InPosition,
}

/// Returns the name of a player as a job file writes it.
const fn player_name(position: Position) -> &'static str {
    match position {
        Position::OutOfPosition => "out_of_position",
        Position::InPosition => "in_position",
    }
}

/// The rake of a job.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RakeSpec {
    rate: f64,
    cap: Option<u32>,
}

/// The bet and raise sizes of one player on one street.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SizesSpec {
    bets: Vec<f64>,
    raises: Vec<f64>,
}

/// The default sizes are those of `reisko-tree`.
impl Default for SizesSpec {
    fn default() -> SizesSpec {
        let config = TreeConfig::new(Street::Flop, 1, 1);
        let sizes = config.sizes(Street::Flop, Position::OutOfPosition);
        SizesSpec {
            bets: sizes.bets().to_vec(),
            raises: sizes.raises().to_vec(),
        }
    }
}

/// The sizes of both players on every street.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct StreetsSpec {
    flop: PlayersSpec,
    turn: PlayersSpec,
    river: PlayersSpec,
}

impl StreetsSpec {
    fn get(&self, street: Street) -> &PlayersSpec {
        match street {
            Street::Flop => &self.flop,
            Street::Turn => &self.turn,
            Street::River => &self.river,
        }
    }
}

/// The sizes of both players on one street.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PlayersSpec {
    out_of_position: SizesSpec,
    in_position: SizesSpec,
}

impl PlayersSpec {
    fn get(&self, position: Position) -> &SizesSpec {
        match position {
            Position::OutOfPosition => &self.out_of_position,
            Position::InPosition => &self.in_position,
        }
    }
}

/// The betting tree of a job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct TreeSpec {
    max_raises: u8,
    all_in: bool,
    all_in_threshold: f64,
    min_bet: u32,
    donk_bets: bool,
    previous_aggressor: Option<Player>,
    sizes: StreetsSpec,
}

/// The default tree settings are those of `reisko-tree`.
impl Default for TreeSpec {
    fn default() -> TreeSpec {
        let config = TreeConfig::new(Street::Flop, 1, 1);
        TreeSpec {
            max_raises: config.max_raises(),
            all_in: config.all_in(),
            all_in_threshold: config.all_in_threshold(),
            min_bet: config.min_bet(),
            donk_bets: config.donk_bets(),
            previous_aggressor: None,
            sizes: StreetsSpec::default(),
        }
    }
}

/// The flops of a job: all 1,755 strategically distinct flops, or a list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum FlopsSpec {
    #[default]
    All,
    List(Vec<String>),
}

impl Serialize for FlopsSpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            FlopsSpec::All => serializer.serialize_str("all"),
            FlopsSpec::List(flops) => flops.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for FlopsSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FlopsSpec, D::Error> {
        struct FlopsVisitor;

        impl<'de> Visitor<'de> for FlopsVisitor {
            type Value = FlopsSpec;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("the text \"all\" or a list of flops")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<FlopsSpec, E> {
                if text == "all" {
                    Ok(FlopsSpec::All)
                } else {
                    Err(E::invalid_value(de::Unexpected::Str(text), &self))
                }
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<FlopsSpec, A::Error> {
                let mut flops = Vec::new();
                while let Some(flop) = list.next_element::<String>()? {
                    flops.push(flop);
                }
                Ok(FlopsSpec::List(flops))
            }
        }

        deserializer.deserialize_any(FlopsVisitor)
    }
}

/// How a solver stores its numbers, as a job file names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StorageSpec {
    #[default]
    Full,
    Compact,
}

/// When a solve of a flop stops and what it may use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SolveSpec {
    target: f64,
    max_iterations: u64,
    /// The fixed interval of the checks of the exploitability, or `None`
    /// for predicted checks. It is written only if it is set, so the full
    /// form of a job without it is the text that it was before the field
    /// existed, and with it the manifest of its pack.
    #[serde(skip_serializing_if = "Option::is_none")]
    check_interval: Option<u64>,
    storage: StorageSpec,
    memory_limit: u64,
}

/// The default target, iteration limit and schedule of the checks are those
/// of `reisko-postflop`: the checks of the exploitability are predicted.
/// The defaults are the full storage and a memory limit of 1 GiB. A job
/// has no number of threads: that is a matter of the machine that solves
/// it, and [`Job::solve_flop`](crate::Job::solve_flop) takes it.
impl Default for SolveSpec {
    fn default() -> SolveSpec {
        let options = SolveOptions::new();
        SolveSpec {
            target: options.target(),
            max_iterations: options.max_iterations(),
            check_interval: None,
            storage: StorageSpec::Full,
            memory_limit: 1 << 30,
        }
    }
}

/// How the numbers of a pack are stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PackSpec {
    frequency_bits: u8,
    value_bits: u8,
    turn_values: bool,
}

/// The defaults are 16 bits for both kinds of numbers, and a pack without
/// the values for a safe re-solve of the turn.
impl Default for PackSpec {
    fn default() -> PackSpec {
        PackSpec {
            frequency_bits: 16,
            value_bits: 16,
            turn_values: false,
        }
    }
}

/// The license and the origin of the data of a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DataSpec {
    license: String,
    generated_by: String,
}

/// A job file as it is written. Every field that can be left out has a
/// default, so a value of this type is also the job with all defaults
/// filled in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    schema: u32,
    name: String,
    #[serde(default)]
    description: String,
    ranges: PerPlayer<String>,
    pot: u32,
    stack: u32,
    #[serde(default)]
    rake: RakeSpec,
    #[serde(default)]
    tree: TreeSpec,
    #[serde(default)]
    flops: FlopsSpec,
    #[serde(default)]
    solve: SolveSpec,
    #[serde(default)]
    pack: PackSpec,
    data: DataSpec,
}

/// A validated job: one situation that is solved on a set of flops and
/// stored as one pack.
///
/// # Job files
///
/// A job file is a JSON object. The file `docs/CLI.md` of the repository
/// describes every field with its default. The fields `schema`, `name`,
/// `ranges`, `pot`, `stack` and `data` are required. An unknown field is an
/// error, and so is a list in place of an object, such as the two ranges
/// without their names.
///
/// [`Job::parse`] checks everything that can be checked without solving:
/// the ranges, the flops, the betting tree and the limits. A flop can be
/// written with any suits and in any order. The job holds its canonical
/// form, because a pack stores one solution for all flops that differ only
/// by a renaming of suits. The ranges must therefore treat all suits alike:
/// `AKs` is accepted, and a single hand such as `AsKs` is not.
/// [`Job::check_memory`] checks the memory limit against the largest flop,
/// which can take longer.
///
/// [`Job::to_json`] writes the job with every default filled in. The result
/// is a valid job file that parses to the same job. One field is written
/// only if the job sets it: `solve.check_interval`, see
/// [`Job::check_interval`].
///
/// # Examples
///
/// ```
/// use reisko_job::Job;
///
/// let job = Job::parse(
///     r#"{
///         "schema": 1,
///         "name": "button-vs-big-blind",
///         "ranges": { "out_of_position": "22+, A2s+, KTs+", "in_position": "TT+, AK" },
///         "pot": 550,
///         "stack": 9750,
///         "flops": ["As Kd 2c", "7h 7d 2s"],
///         "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
///     }"#,
/// )?;
/// assert_eq!(job.name(), "button-vs-big-blind");
/// assert_eq!(job.flops().len(), 2);
/// // The default target is 0.3 percent of the pot.
/// assert_eq!(job.solve_options().target(), 0.003);
///
/// // The full job parses to the same job.
/// assert_eq!(Job::parse(&job.to_json())?, job);
/// # Ok::<(), reisko_job::JobError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// The job with all defaults filled in and the flops in canonical form.
    spec: Spec,
    /// The ranges of the player out of position and the player in position.
    ranges: [HandRange; 2],
    /// The canonical flops in the order of the job.
    flops: Vec<[Card; 3]>,
    /// The betting tree, which is the same for every flop.
    tree: BetTree,
}

impl Job {
    /// Reads and checks a job file.
    ///
    /// # Errors
    ///
    /// Returns [`JobError::TooLong`] for a text above [`MAX_JOB_BYTES`],
    /// [`JobError::Syntax`] if the text is not JSON in the shape of a job
    /// file, and [`JobError::Field`] if a field is not valid: a list or
    /// another value in place of an object, an unsupported `schema`, a
    /// name that is not a plain file name, a range that is not range
    /// notation, that does not treat all suits alike or that has no hands
    /// on a flop, an invalid or repeated flop, an invalid betting tree or
    /// a tree above the node limit, an invalid limit, interval or
    /// precision, or an empty license or origin.
    pub fn parse(json: &str) -> Result<Job, JobError> {
        if json.len() > MAX_JOB_BYTES {
            return Err(JobError::TooLong);
        }
        check_objects(json)?;
        let spec: Spec = serde_json::from_str(json)
            .map_err(|error| JobError::Syntax(bounded(&error.to_string())))?;
        Job::new(spec)
    }

    /// Checks a job file that was read and fills in what follows from it.
    fn new(mut spec: Spec) -> Result<Job, JobError> {
        if spec.schema != JOB_SCHEMA {
            let reason = format!(
                "version {} is not supported; this version reads {JOB_SCHEMA}",
                spec.schema
            );
            return Err(invalid("schema", reason));
        }
        check_name(&spec.name)?;
        check_text("description", &spec.description, true)?;
        check_text("data.license", &spec.data.license, false)?;
        check_text("data.generated_by", &spec.data.generated_by, false)?;

        let ranges = Position::ALL.map(|position| {
            spec.ranges
                .get(position)
                .parse::<HandRange>()
                .map_err(|error| {
                    invalid(
                        format!("ranges.{}", player_name(position)),
                        error.to_string(),
                    )
                })
        });
        let [first, second] = ranges;
        let ranges = [first?, second?];
        for position in Position::ALL {
            if !treats_suits_alike(&ranges[position.index()]) {
                let reason = "hands that differ only in their suits have different weights; a \
                              job stores one solution for all flops that differ only by a \
                              renaming of suits, so its ranges must treat all suits alike";
                return Err(invalid(format!("ranges.{}", player_name(position)), reason));
            }
        }

        check_limits(&spec)?;
        let tree = tree(&spec)?;
        let flops = flops(&mut spec.flops)?;
        for (index, flop) in flops.iter().enumerate() {
            check_ranges(&ranges, *flop).map_err(|(field, reason)| {
                let place = match spec.flops {
                    FlopsSpec::All => String::new(),
                    FlopsSpec::List(_) => format!(" (flops[{index}])"),
                };
                invalid(
                    field,
                    format!("{reason} on the flop {}{place}", flop_text(*flop)),
                )
            })?;
        }
        Ok(Job {
            spec,
            ranges,
            flops,
            tree,
        })
    }

    /// Writes the job as an indented JSON object with every default filled
    /// in and the flops in canonical form. The field `solve.check_interval`
    /// is written only if the job sets it: see [`Job::check_interval`].
    ///
    /// The text is a valid job file, and [`Job::parse`] reads it back to
    /// the same job. The fields are in the order in which `docs/CLI.md`
    /// lists them.
    #[must_use]
    pub fn to_json(&self) -> String {
        // A job holds only texts, numbers, lists and objects with text
        // keys, which always serialize.
        serde_json::to_string_pretty(&self.spec).unwrap_or_default()
    }

    /// Returns the job with every default filled in as a JSON value, for a
    /// place that records the settings of a run, such as the manifest of a
    /// pack.
    #[must_use]
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::to_value(&self.spec).unwrap_or_default()
    }

    /// Returns the name of the job.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.spec.name
    }

    /// Returns the free text that describes the situation. It is empty if
    /// the job has none.
    #[must_use]
    pub fn description(&self) -> &str {
        &self.spec.description
    }

    /// Returns the range of a player before the cards of a flop are
    /// removed.
    #[must_use]
    pub fn range(&self, position: Position) -> &HandRange {
        &self.ranges[position.index()]
    }

    /// Returns the flops of the job in canonical form, in the order of the
    /// job file, or all 1,755 strategically distinct flops in the order of
    /// their cards.
    #[must_use]
    pub fn flops(&self) -> &[[Card; 3]] {
        &self.flops
    }

    /// Returns the betting tree. It starts on the flop and is the same for
    /// every flop of the job.
    #[must_use]
    pub const fn tree(&self) -> &BetTree {
        &self.tree
    }

    /// Returns the target, the iteration limit and the schedule of the
    /// checks of the solve of a flop. The checks are predicted unless the
    /// job sets a fixed interval: see [`Job::check_interval`].
    #[must_use]
    pub const fn solve_options(&self) -> SolveOptions {
        let options = SolveOptions::new()
            .with_target(self.spec.solve.target)
            .with_max_iterations(self.spec.solve.max_iterations);
        match self.spec.solve.check_interval {
            Some(interval) => options.with_check_interval(interval),
            None => options,
        }
    }

    /// Returns the fixed interval of the checks of the exploitability: the
    /// solve of a flop computes its exploitability at every multiple of
    /// this number of iterations. `None` is the default, the predicted
    /// checks of `reisko_postflop::SolveOptions`.
    ///
    /// The two schedules can end a solve at different iterations, and the
    /// numbers of a pack differ then. The interval is a field of the job,
    /// `solve.check_interval`, so the manifest of a pack states it.
    /// [`Job::to_json`] writes the field only if it is set.
    ///
    /// # Examples
    ///
    /// ```
    /// use reisko_job::Job;
    ///
    /// let text = r#"{
    ///     "schema": 1,
    ///     "name": "example",
    ///     "ranges": { "out_of_position": "KK+", "in_position": "QQ-JJ" },
    ///     "pot": 100,
    ///     "stack": 100,
    ///     "flops": ["Ks 7d 4c"],
    ///     "solve": { "check_interval": 25 },
    ///     "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
    /// }"#;
    /// let job = Job::parse(text)?;
    /// assert_eq!(job.check_interval(), Some(25));
    /// assert!(!job.solve_options().predicts_checks());
    /// assert_eq!(job.solve_options().check_interval(), 25);
    ///
    /// // Without the field the checks are predicted.
    /// let job = Job::parse(&text.replace(r#""check_interval": 25"#, ""))?;
    /// assert_eq!(job.check_interval(), None);
    /// assert!(job.solve_options().predicts_checks());
    /// assert!(!job.to_json().contains("check_interval"));
    /// # Ok::<(), reisko_job::JobError>(())
    /// ```
    #[must_use]
    pub const fn check_interval(&self) -> Option<u64> {
        self.spec.solve.check_interval
    }

    /// Returns how the solver of a flop stores its numbers: in full, or in
    /// the compact form that needs about half the memory and more time.
    #[must_use]
    pub const fn storage(&self) -> Storage {
        match self.spec.solve.storage {
            StorageSpec::Full => Storage::Full,
            StorageSpec::Compact => Storage::Compact,
        }
    }

    /// Returns the largest memory in bytes that the solve of a flop may
    /// allocate for its stored values. The limit does not count the
    /// working memory of a solve: see `Subgame::memory_bytes` of
    /// `reisko-postflop` for what comes on top.
    #[must_use]
    pub const fn memory_limit(&self) -> u64 {
        self.spec.solve.memory_limit
    }

    /// Returns the bits of a stored frequency of the pack: 8 or 16.
    #[must_use]
    pub const fn frequency_bits(&self) -> u8 {
        self.spec.pack.frequency_bits
    }

    /// Returns the bits of a stored value of the pack: 8 or 16.
    #[must_use]
    pub const fn value_bits(&self) -> u8 {
        self.spec.pack.value_bits
    }

    /// Returns `true` if the pack of the job carries the values that a safe
    /// re-solve of the turn needs: for every line of the flop that leads to
    /// the turn, the best response value of every hand of both players for
    /// every turn card. They are stored with the bits of [`Job::value_bits`]
    /// and make a pack several times larger. The default is `false`.
    #[must_use]
    pub const fn turn_values(&self) -> bool {
        self.spec.pack.turn_values
    }

    /// Returns the nodes of the betting tree at which the turn card is
    /// dealt: the ends of the lines of the flop that lead to the turn, in
    /// the order of their numbers. A pack with the values for a safe
    /// re-solve holds one block for each of them.
    #[must_use]
    pub fn turn_nodes(&self) -> Vec<NodeId> {
        let nodes = self.tree().nodes();
        (0..nodes.len())
            .filter(|&id| match nodes[id].kind() {
                NodeKind::Chance { child } => nodes
                    .get(*child)
                    .is_some_and(|next| next.street() == Street::Turn),
                _ => false,
            })
            .collect()
    }

    /// Returns the license of the data.
    #[must_use]
    pub fn license(&self) -> &str {
        &self.spec.data.license
    }

    /// Returns who generates the data.
    #[must_use]
    pub fn generated_by(&self) -> &str {
        &self.spec.data.generated_by
    }

    /// Sets up the subgame of a flop: the flop, the two ranges, the betting
    /// tree and the storage of the job.
    ///
    /// # Errors
    ///
    /// Returns [`JobError::Field`] if the subgame cannot be set up, for
    /// example for a flop that is not a flop of the job and on which a
    /// range has no hands.
    pub fn subgame(&self, flop: [Card; 3]) -> Result<Subgame, JobError> {
        let [first, second] = &self.ranges;
        let first: Vec<_> = first.iter().collect();
        let second: Vec<_> = second.iter().collect();
        let subgame = Subgame::new(&flop, &first, &second, self.tree.clone());
        let subgame = subgame.map(|subgame| subgame.with_storage(self.storage()));
        subgame.map_err(|error| {
            let field = match error {
                PostflopError::EmptyRange(position)
                | PostflopError::InvalidHand(position)
                | PostflopError::InvalidWeight(position)
                | PostflopError::DuplicateHand(position) => {
                    format!("ranges.{}", player_name(position))
                }
                PostflopError::NoCompatibleHands => String::from("ranges"),
                _ => String::from("flops"),
            };
            invalid(field, format!("{error} on the flop {}", flop_text(flop)))
        })
    }

    /// Returns an upper bound of the memory in bytes that the solve of a
    /// flop stores. With the full storage that is 8 bytes for every action
    /// of every decision, for every hand of the acting player that holds no
    /// card of the flop, and for every turn and river card. With the compact
    /// storage it is 4 bytes, plus 2 bytes for every such hand and card of
    /// every decision.
    ///
    /// The bound is the memory of a solve without suit isomorphism. It is
    /// exact for a flop without a symmetry, such as a flop of three ranks
    /// in three suits. `Subgame::memory_bytes` gives the exact number for
    /// any flop, after the subgame is set up.
    #[must_use]
    pub fn memory_bound(&self, flop: [Card; 3]) -> u64 {
        let hands = [Position::OutOfPosition, Position::InPosition].map(|position| {
            let left = self.range(position).without(&flop).len();
            u64::try_from(left).unwrap_or(u64::MAX)
        });
        // The bytes of one action, and the bytes of one hand of a decision.
        let (per_action, per_hand) = match self.storage() {
            Storage::Full => (8, 0),
            Storage::Compact => (4, 2),
        };
        let mut bytes = 0_u64;
        for node in self.tree.nodes() {
            if let NodeKind::Decision {
                player, children, ..
            } = node.kind()
            {
                let actions = u64::try_from(children.len()).unwrap_or(u64::MAX);
                let boards = BOARDS[node.street().index().min(BOARDS.len() - 1)];
                bytes = bytes.saturating_add(
                    actions
                        .saturating_mul(per_action)
                        .saturating_add(per_hand)
                        .saturating_mul(hands[player.index()])
                        .saturating_mul(boards),
                );
            }
        }
        bytes
    }

    /// Checks that the stored values of the solve of every flop stay within
    /// the memory limit of the job.
    ///
    /// A flop whose [`Job::memory_bound`] is within the limit is accepted
    /// without setting up its subgame. Only for a flop with a bound above
    /// the limit is the subgame set up to get the exact number, which can
    /// take up to a second for a flop with wide ranges.
    ///
    /// # Errors
    ///
    /// Returns [`JobError::Field`] for the field `solve.memory_limit` if a
    /// flop needs more than the limit. The reason names the flop and the
    /// bytes it needs.
    pub fn check_memory(&self) -> Result<(), JobError> {
        let limit = self.memory_limit();
        let mut bounds: Vec<(u64, [Card; 3])> = self
            .flops
            .iter()
            .map(|&flop| (self.memory_bound(flop), flop))
            .collect();
        // The largest bound first. Flops with the same bound keep the order
        // of the job.
        bounds.sort_by_key(|(bound, _)| std::cmp::Reverse(*bound));
        for (bound, flop) in bounds {
            if bound <= limit {
                // Every flop from here on is within the limit.
                break;
            }
            let needed = self.subgame(flop)?.memory_bytes();
            if needed > limit {
                let reason = format!(
                    "the flop {} needs {needed} bytes, above the limit of {limit} bytes",
                    flop_text(flop)
                );
                return Err(invalid("solve.memory_limit", reason));
            }
        }
        Ok(())
    }
}

/// A job is written as [`Job::to_json`] writes it: the job file with every
/// default filled in, the fields in the order of `docs/CLI.md`.
impl Serialize for Job {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.spec.serialize(serializer)
    }
}

/// Writes a flop as a job file does, such as `2cKdAh`.
fn flop_text(flop: [Card; 3]) -> String {
    let [first, second, third] = flop;
    format!("{first}{second}{third}")
}

/// Checks the name of a job: 1 to 64 ASCII letters, digits, hyphens,
/// underscores and periods, not starting with a period. Such a name is safe
/// as a part of a file name.
fn check_name(name: &str) -> Result<(), JobError> {
    let plain = name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if name.is_empty() || name.len() > MAX_NAME_CHARS || !plain || name.starts_with('.') {
        let reason = format!(
            "a name has 1 to {MAX_NAME_CHARS} letters, digits, hyphens, underscores and \
             periods and does not start with a period"
        );
        return Err(invalid("name", reason));
    }
    Ok(())
}

/// Checks a free text: at most 1,000 characters, no control characters,
/// and not empty unless that is allowed.
fn check_text(field: &str, text: &str, may_be_empty: bool) -> Result<(), JobError> {
    if text.trim().is_empty() && !(may_be_empty && text.is_empty()) {
        return Err(invalid(field, "the text is empty"));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        let reason = format!("the text has more than {MAX_TEXT_CHARS} characters");
        return Err(invalid(field, reason));
    }
    if text.chars().any(char::is_control) {
        return Err(invalid(field, "the text has a control character"));
    }
    Ok(())
}

/// Returns `true` if all hands of every hand class have the same weight in
/// a range. Such a range is the same after any renaming of suits.
fn treats_suits_alike(range: &HandRange) -> bool {
    HandClass::all().iter().all(|class| {
        let combos = class.combos();
        let first = combos.first().map_or(0.0, |combo| range.weight(*combo));
        combos
            .iter()
            .all(|combo| range.weight(*combo).to_bits() == first.to_bits())
    })
}

/// Checks the numbers of a job that the betting tree does not check.
fn check_limits(spec: &Spec) -> Result<(), JobError> {
    if spec.rake.cap.is_some() && spec.rake.rate <= 0.0 {
        return Err(invalid("rake.cap", "a cap needs a rate above 0"));
    }
    let solve = &spec.solve;
    if !(solve.target.is_finite() && solve.target >= 0.0) {
        return Err(invalid(
            "solve.target",
            "the target is a number of at least 0",
        ));
    }
    if solve.max_iterations == 0 {
        return Err(invalid("solve.max_iterations", "the limit is at least 1"));
    }
    if solve.check_interval == Some(0) {
        return Err(invalid(
            "solve.check_interval",
            "the interval is at least 1 iteration",
        ));
    }
    if solve.memory_limit == 0 {
        return Err(invalid(
            "solve.memory_limit",
            "the limit is at least 1 byte",
        ));
    }
    for (field, bits) in [
        ("pack.frequency_bits", spec.pack.frequency_bits),
        ("pack.value_bits", spec.pack.value_bits),
    ] {
        if !matches!(bits, 8 | 16) {
            return Err(invalid(field, "the precision is 8 or 16 bits"));
        }
    }
    Ok(())
}

/// The largest number of sizes in one list of bet or raise sizes.
const MAX_SIZES: usize = 16;

/// Builds the betting tree of a job, which starts on the flop.
fn tree(spec: &Spec) -> Result<BetTree, JobError> {
    let tree = &spec.tree;
    // The sizes are checked here, so that the message names the list.
    for street in Street::ALL {
        for position in Position::ALL {
            let sizes = tree.sizes.get(street).get(position);
            for (kind, list) in [("bets", &sizes.bets), ("raises", &sizes.raises)] {
                // The tree looks at every size at every decision.
                if list.len() > MAX_SIZES {
                    let field = format!("tree.sizes.{street}.{}.{kind}", player_name(position));
                    return Err(invalid(field, "a list holds at most 16 sizes"));
                }
                if !list
                    .iter()
                    .all(|size| size.is_finite() && *size > 0.0 && *size <= 100.0)
                {
                    let field = format!("tree.sizes.{street}.{}.{kind}", player_name(position));
                    return Err(invalid(field, "a size is above 0 and at most 100 pots"));
                }
            }
        }
    }

    // A flop was dealt in every job, so the rule "no flop, no drop" has no
    // effect.
    let rake = Rake::new(spec.rake.rate, spec.rake.cap.unwrap_or(u32::MAX), false)
        .map_err(|error| invalid("rake.rate", error.to_string()))?;
    let aggressor = tree.previous_aggressor.map(|player| match player {
        Player::OutOfPosition => Position::OutOfPosition,
        Player::InPosition => Position::InPosition,
    });
    let mut config = TreeConfig::new(Street::Flop, spec.pot, spec.stack)
        .with_max_raises(tree.max_raises)
        .with_all_in(tree.all_in)
        .with_all_in_threshold(tree.all_in_threshold)
        .with_min_bet(tree.min_bet)
        .with_donk_bets(tree.donk_bets)
        .with_previous_aggressor(aggressor)
        .with_rake(rake);
    for street in Street::ALL {
        for position in Position::ALL {
            let sizes = tree.sizes.get(street).get(position);
            let sizes = BetSizes::new(&sizes.bets, &sizes.raises);
            config = config.with_sizes_for(street, position, sizes);
        }
    }

    // The size of the tree is counted without building it.
    let limit = spec.solve.memory_limit;
    let stats = config.stats().map_err(|error| tree_error(&error))?;
    let nodes = stats.nodes();
    let needed = u64::try_from(nodes)
        .unwrap_or(u64::MAX)
        .saturating_mul(NODE_BYTES);
    if needed > limit {
        let reason = format!(
            "the betting tree has {nodes} nodes and needs about {needed} bytes, above the limit \
             of {limit} bytes"
        );
        return Err(invalid("solve.memory_limit", reason));
    }

    // The least that a solve of any flop stores: one hand for each player,
    // and the fewest boards that suit symmetry can leave, one for every 24
    // renamings of the suits. A tree that fails this cannot be solved
    // within the limit with any ranges, so it is not built.
    let per_action: u64 = match spec.solve.storage {
        StorageSpec::Full => 8,
        StorageSpec::Compact => 4,
    };
    let least = Street::ALL
        .iter()
        .zip(BOARDS)
        .map(|(street, boards)| {
            u64::try_from(stats.actions(*street))
                .unwrap_or(u64::MAX)
                .saturating_mul(boards)
        })
        .fold(0_u64, u64::saturating_add)
        .saturating_mul(per_action)
        / 24;
    if least > limit {
        let reason = format!(
            "the solve of a flop with this betting tree needs at least {least} bytes, above \
             the limit of {limit} bytes"
        );
        return Err(invalid("solve.memory_limit", reason));
    }
    BetTree::build(&config).map_err(|error| tree_error(&error))
}

/// Returns the error of a betting tree that cannot be built, with the field
/// that causes it.
fn tree_error(error: &TreeError) -> JobError {
    let field = match error {
        TreeError::EmptyPot => "pot",
        TreeError::ChipOverflow => "stack",
        TreeError::InvalidSize => "tree.sizes",
        TreeError::InvalidThreshold => "tree.all_in_threshold",
        TreeError::InvalidMinimumBet => "tree.min_bet",
        TreeError::InvalidRake => "rake.rate",
        _ => "tree",
    };
    invalid(field, error.to_string())
}

/// Reads the flops of a job and replaces each by its canonical form.
fn flops(spec: &mut FlopsSpec) -> Result<Vec<[Card; 3]>, JobError> {
    let FlopsSpec::List(texts) = spec else {
        return Ok(canonical_flops().iter().map(|flop| flop.cards()).collect());
    };
    if texts.is_empty() {
        return Err(invalid("flops", "the list is empty"));
    }
    let mut flops: Vec<[Card; 3]> = Vec::with_capacity(texts.len());
    for (index, text) in texts.iter_mut().enumerate() {
        let field = format!("flops[{index}]");
        // A flop has at most three cards of two characters with a
        // separator each, so a longer text is not parsed.
        let cards = if text.len() <= 16 {
            Card::parse_list(text).map_err(|error| invalid(field.clone(), error.to_string()))?
        } else {
            Vec::new()
        };
        let &[first, second, third] = cards.as_slice() else {
            return Err(invalid(field, "a flop has three cards, such as \"Ks7d4c\""));
        };
        if first == second || first == third || second == third {
            return Err(invalid(field, "a flop has three different cards"));
        }
        let (canonical, _) = canonical_flop([first, second, third]);
        if let Some(earlier) = flops.iter().position(|flop| *flop == canonical) {
            let reason = format!(
                "the flop is the same as flops[{earlier}] after the suits are renamed: {}",
                flop_text(canonical)
            );
            return Err(invalid(field, reason));
        }
        *text = flop_text(canonical);
        flops.push(canonical);
    }
    Ok(flops)
}

/// Checks that both ranges have a hand on a flop, and that a hand of one
/// player can be dealt together with a hand of the other. Returns the field
/// and the reason otherwise.
fn check_ranges(ranges: &[HandRange; 2], flop: [Card; 3]) -> Result<(), (String, String)> {
    let board = flop.iter().fold(0_u64, |mask, card| mask | card.mask());
    let free = |range: &HandRange| -> Vec<u64> {
        range
            .combos()
            .iter()
            .map(|[first, second]| first.mask() | second.mask())
            .filter(|hand| hand & board == 0)
            .collect()
    };
    let [first, second] = ranges;
    let (first, second) = (free(first), free(second));
    for (position, hands) in [
        (Position::OutOfPosition, &first),
        (Position::InPosition, &second),
    ] {
        if hands.is_empty() {
            let field = format!("ranges.{}", player_name(position));
            return Err((field, String::from("the range has no hands left")));
        }
    }
    let compatible = first
        .iter()
        .any(|hand| second.iter().any(|other| hand & other == 0));
    if compatible {
        Ok(())
    } else {
        let reason = "no hand of one range can be dealt with a hand of the other";
        Err((String::from("ranges"), String::from(reason)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_character_is_written_as_its_escape() {
        assert_eq!(escaped("plain text, 100%"), "plain text, 100%");
        assert_eq!(escaped("a\u{1b}[31mb"), "a\\u{1b}[31mb");
        assert_eq!(escaped("\n\t\r\u{0}\u{7f}"), "\\n\\t\\r\\u{0}\\u{7f}");
        // The second block of control characters, and letters that are
        // none.
        assert_eq!(escaped("\u{9b}\u{e9}\u{4e2d}"), "\\u{9b}\u{e9}\u{4e2d}");
        // The reason of every field goes through it.
        let error = invalid("flops[0]", "the flop \u{1b}[2J is not one");
        assert_eq!(
            error.to_string(),
            "flops[0]: the flop \\u{1b}[2J is not one"
        );
        // A bounded text is cut before and after its escapes.
        assert_eq!(bounded(&"x".repeat(500)).len(), MAX_REASON_CHARS);
        let bells = bounded(&"\u{7}".repeat(500));
        assert_eq!(bells.len(), MAX_REASON_CHARS);
        assert!(bells.starts_with("\\u{7}\\u{7}") && !bells.contains('\u{7}'));
    }

    #[test]
    fn the_objects_of_a_job_file_are_checked_from_the_outside_in() {
        let reason = |text: &str| match check_objects(text) {
            Err(JobError::Field { field, reason }) => format!("{field}: {reason}"),
            other => format!("{other:?}"),
        };
        assert_eq!(reason("[]"), format!("the file: {NOT_AN_OBJECT}"));
        assert_eq!(reason("7"), format!("the file: {NOT_AN_OBJECT}"));
        assert_eq!(reason("{\"tree\": []}"), format!("tree: {NOT_AN_OBJECT}"));
        assert_eq!(
            reason("{\"tree\": {\"sizes\": {\"turn\": {\"in_position\": [[], []]}}}}"),
            format!("tree.sizes.turn.in_position: {NOT_AN_OBJECT}")
        );
        // A field that is left out, a field of another kind and a list of
        // flops are not the matter of this check.
        assert_eq!(check_objects("{}"), Ok(()));
        assert_eq!(check_objects("{\"flops\": [], \"pot\": []}"), Ok(()));
        assert_eq!(check_objects("{\"tree\": {\"sizes\": {}}}"), Ok(()));
        assert!(matches!(check_objects("{"), Err(JobError::Syntax(_))));
    }
}
