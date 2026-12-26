//! Iteration files: what `reisko iterate` solves.

use reisko_cards::{Card, canonical_flop, canonical_flops};
use reisko_job::{Job, JobError};
use reisko_preflop::{PreflopAction, PreflopConfig, PreflopNodeKind, PreflopTree, RaiseSizes};
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

/// The version of the iteration file format that this crate reads and
/// writes. It is the field `schema` of every iteration file.
pub const ITERATION_SCHEMA: u32 = 1;

/// The largest iteration file in bytes that [`Iteration::parse`] accepts.
pub const MAX_ITERATION_BYTES: usize = 1 << 20;

/// The longest name of an iteration in characters. The name of the job of
/// a line and a round is longer by up to 24 characters, and a job name has
/// at most 64.
const MAX_NAME_CHARS: usize = 40;

/// The longest free text of an iteration in characters.
const MAX_TEXT_CHARS: usize = 1_000;

/// The longest message that an error keeps, in characters.
const MAX_REASON_CHARS: usize = 200;

/// The largest number of sizes in a list of raise sizes, and the largest
/// number of lines that an iteration lists.
const MAX_LIST: usize = 16;

/// The largest size of a raise and the largest growth per caller, as
/// multiples of the bet that is raised.
const MAX_SIZE: f64 = 1_000.0;

/// The largest number of nodes of the preflop tree. A tree of two players
/// with 16 sizes at each of its three levels stays below it.
const MAX_NODES: u32 = 100_000;

/// The largest number of rounds.
const MAX_ROUNDS: u32 = 999;

/// The number of strategically distinct flops.
const DISTINCT_FLOPS: usize = 1_755;

/// The error returned when an iteration file is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IterationError {
    /// The text is longer than [`MAX_ITERATION_BYTES`].
    #[error("the iteration file is longer than {MAX_ITERATION_BYTES} bytes")]
    TooLong,
    /// The text is not JSON, or it does not have the shape of an iteration
    /// file: a field is missing, unknown or of the wrong type. The message
    /// of the JSON parser is cut after 200 characters.
    #[error("the iteration file cannot be read: {0}")]
    Syntax(String),
    /// A field has a value that is not valid, or that contradicts another
    /// field.
    #[error("{field}: {reason}")]
    Field {
        /// The path of the field, such as `preflop.stacks` or `lines[1]`.
        field: String,
        /// Why the value is rejected. It is cut after 200 characters.
        reason: String,
    },
}

/// Returns the error of a field, with a bounded reason.
fn invalid(field: impl Into<String>, reason: impl AsRef<str>) -> IterationError {
    IterationError::Field {
        field: field.into(),
        reason: bounded(reason.as_ref()),
    }
}

/// Returns at most [`MAX_REASON_CHARS`] characters of a text. A control
/// character is written as its escape sequence, so that a part of the
/// input that a message quotes cannot steer a terminal.
fn bounded(text: &str) -> String {
    let mut kept = String::new();
    for letter in text.chars().take(MAX_REASON_CHARS) {
        if letter.is_control() {
            kept.extend(letter.escape_default());
        } else {
            kept.push(letter);
        }
    }
    kept.chars().take(MAX_REASON_CHARS).collect()
}

/// The table and the tree of the round before the flop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PreflopSpec {
    stacks: [u32; 2],
    #[serde(default = "PreflopSpec::small_blind")]
    small_blind: u32,
    #[serde(default = "PreflopSpec::big_blind")]
    big_blind: u32,
    #[serde(default)]
    ante: u32,
    #[serde(default)]
    limp: bool,
    #[serde(default = "PreflopSpec::all_in")]
    all_in: bool,
    #[serde(default = "PreflopSpec::open_sizes")]
    open_sizes: Vec<f64>,
    #[serde(default = "PreflopSpec::three_bet_sizes")]
    three_bet_sizes: Vec<f64>,
    #[serde(default = "PreflopSpec::four_bet_sizes")]
    four_bet_sizes: Vec<f64>,
    #[serde(default = "PreflopSpec::per_caller")]
    per_caller: f64,
    #[serde(default = "PreflopSpec::max_nodes")]
    max_nodes: u32,
    #[serde(default = "PreflopSpec::target")]
    target: f64,
    #[serde(default = "PreflopSpec::max_iterations")]
    max_iterations: u64,
}

/// The defaults are those of `reisko solve preflop`, with a smaller limit
/// of the number of nodes.
impl PreflopSpec {
    const fn small_blind() -> u32 {
        50
    }

    const fn big_blind() -> u32 {
        100
    }

    const fn all_in() -> bool {
        true
    }

    fn open_sizes() -> Vec<f64> {
        vec![2.5]
    }

    fn three_bet_sizes() -> Vec<f64> {
        vec![3.0]
    }

    fn four_bet_sizes() -> Vec<f64> {
        vec![2.3]
    }

    const fn per_caller() -> f64 {
        1.0
    }

    const fn max_nodes() -> u32 {
        10_000
    }

    const fn target() -> f64 {
        0.001
    }

    const fn max_iterations() -> u64 {
        5_000
    }
}

/// The settings of the model that values what no pack values.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct ModelSpec {
    position_edge: f64,
    rake: f64,
    rake_cap: Option<f64>,
}

/// The template of the job of a line: the fields of a job file that do not
/// come from the line. Each is passed on as it is written and checked by
/// the reader of job files.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PostflopSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    rake: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tree: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    solve: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pack: Option<Value>,
}

/// A sample of the flops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleSpec {
    sample: u32,
    #[serde(default)]
    seed: u64,
}

/// The flops of an iteration: the text `all`, a sample or a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum FlopsSpec {
    Text(String),
    Sample(SampleSpec),
    List(Vec<String>),
}

/// The lines that are solved: the text `all` or a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum LinesSpec {
    Text(String),
    List(Vec<String>),
}

/// Reads a field that is a text, a list of texts or, if `sample` is set,
/// the object of a sample. The reader of each form names what is wrong
/// with it, such as an unknown field of a sample.
struct FormVisitor {
    sample: bool,
}

/// The forms of such a field.
enum Form {
    Text(String),
    Sample(SampleSpec),
    List(Vec<String>),
}

impl<'de> Visitor<'de> for FormVisitor {
    type Value = Form;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(if self.sample {
            "the text \"all\", a sample or a list of flops"
        } else {
            "the text \"all\" or a list of lines"
        })
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Form, E> {
        Ok(Form::Text(text.to_owned()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Form, A::Error> {
        let mut texts = Vec::new();
        while let Some(text) = list.next_element::<String>()? {
            texts.push(text);
        }
        Ok(Form::List(texts))
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Form, A::Error> {
        if !self.sample {
            return Err(de::Error::invalid_type(de::Unexpected::Map, &self));
        }
        SampleSpec::deserialize(de::value::MapAccessDeserializer::new(map)).map(Form::Sample)
    }
}

impl<'de> Deserialize<'de> for FlopsSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FlopsSpec, D::Error> {
        Ok(
            match deserializer.deserialize_any(FormVisitor { sample: true })? {
                Form::Text(text) => FlopsSpec::Text(text),
                Form::Sample(sample) => FlopsSpec::Sample(sample),
                Form::List(texts) => FlopsSpec::List(texts),
            },
        )
    }
}

impl<'de> Deserialize<'de> for LinesSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<LinesSpec, D::Error> {
        match deserializer.deserialize_any(FormVisitor { sample: false })? {
            Form::Text(text) => Ok(LinesSpec::Text(text)),
            Form::List(texts) => Ok(LinesSpec::List(texts)),
            Form::Sample(_) => Err(de::Error::custom("a list of lines is not a sample")),
        }
    }
}

/// The fields of an iteration file that hold an object. A struct can be
/// read from a list of its values in their order, which no iteration file
/// means: such a list is refused.
const OBJECTS: [&[&str]; 8] = [
    &[],
    &["preflop"],
    &["model"],
    &["postflop"],
    &["postflop", "rake"],
    &["postflop", "tree"],
    &["postflop", "solve"],
    &["postflop", "pack"],
];

/// Checks that the file and every field of [`OBJECTS`] that it holds, and
/// the field `data`, is an object.
fn check_objects(json: &str) -> Result<(), IterationError> {
    let whole: Value = serde_json::from_str(json)
        .map_err(|error| IterationError::Syntax(bounded(&error.to_string())))?;
    let data: &[&str] = &["data"];
    for path in OBJECTS.iter().chain([&data]) {
        let mut value = Some(&whole);
        for name in *path {
            value = value.and_then(|value| value.get(name));
        }
        if value.is_some_and(|value| !value.is_object()) {
            let field = if path.is_empty() {
                String::from("the file")
            } else {
                path.join(".")
            };
            return Err(invalid(field, "expected an object with named fields"));
        }
    }
    Ok(())
}

/// The license and the origin of the data of the packs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DataSpec {
    license: String,
    generated_by: String,
}

/// An iteration file as it is written, with every default filled in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    schema: u32,
    name: String,
    #[serde(default)]
    description: String,
    preflop: PreflopSpec,
    #[serde(default)]
    model: ModelSpec,
    #[serde(default)]
    postflop: PostflopSpec,
    flops: FlopsSpec,
    #[serde(default = "Spec::lines")]
    lines: LinesSpec,
    #[serde(default)]
    min_reach: f64,
    #[serde(default)]
    min_weight: f64,
    #[serde(default = "Spec::rounds")]
    rounds: u32,
    #[serde(default = "Spec::target")]
    target: f64,
    data: DataSpec,
}

impl Spec {
    fn lines() -> LinesSpec {
        LinesSpec::Text(String::from("all"))
    }

    const fn rounds() -> u32 {
        10
    }

    /// The default target is 0.01 big blinds per hand: ten times the default
    /// target of a preflop solve, and of the size of what a flop that is
    /// solved to the default 0.3 percent of a pot of 3 to 5 big blinds
    /// leaves open.
    const fn target() -> f64 {
        0.01
    }
}

/// A line of the preflop tree that reaches the flop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlopLine {
    node: usize,
    text: String,
    pot: u32,
    stack: u32,
    listed: bool,
    alone: bool,
}

impl FlopLine {
    /// Returns the number of the node of the preflop tree at which the
    /// line reaches the flop.
    #[must_use]
    pub const fn node(&self) -> usize {
        self.node
    }

    /// Returns the actions of the line as `reisko solve preflop --line`
    /// writes them, such as `raise:250,call`.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the pot at the start of the flop, in chips.
    #[must_use]
    pub const fn pot(&self) -> u32 {
        self.pot
    }

    /// Returns the smaller of the two stacks at the start of the flop, in
    /// chips.
    #[must_use]
    pub const fn stack(&self) -> u32 {
        self.stack
    }

    /// Returns `true` if the iteration asks for the line to be solved.
    #[must_use]
    pub const fn is_listed(&self) -> bool {
        self.listed
    }

    /// Returns `true` if no other line of the tree reaches the flop with
    /// the same pot and stack. Position values are asked for by pot and
    /// stack, so only such a line can get values of its own.
    #[must_use]
    pub const fn is_alone(&self) -> bool {
        self.alone
    }
}

/// A validated iteration: a preflop tree of two players, the template of
/// the jobs that solve its flops, the flops, and when the rounds stop.
///
/// # Iteration files
///
/// An iteration file is a JSON object. The file `docs/CLI.md` of the
/// repository describes every field with its default. The fields `schema`,
/// `name`, `preflop` with its `stacks`, `flops` and `data` are required.
/// An unknown field is an error.
///
/// [`Iteration::parse`] checks everything that can be checked without
/// solving: the preflop tree, the lines, the flops, the limits, and the
/// template of the jobs for every line that is to be solved.
///
/// [`Iteration::to_json`] writes the iteration with every default filled
/// in. The result is a valid iteration file that parses to the same
/// iteration.
///
/// # Examples
///
/// ```
/// use reisko_cli::Iteration;
///
/// let iteration = Iteration::parse(
///     r#"{
///         "schema": 1,
///         "name": "twenty-blinds",
///         "preflop": { "stacks": [2000, 2000] },
///         "flops": { "sample": 12, "seed": 7 },
///         "lines": ["raise:250,call"],
///         "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
///     }"#,
/// )?;
/// assert_eq!(iteration.flops().len(), 12);
/// assert_eq!(iteration.population(), 1_755);
/// // Three lines reach the flop, and one of them is to be solved.
/// let lines = iteration.lines();
/// assert_eq!(lines.len(), 3);
/// assert_eq!((lines[0].text(), lines[0].pot(), lines[0].stack()), ("raise:250,call", 500, 1_750));
/// assert!(lines[0].is_listed() && !lines[1].is_listed());
///
/// // The full iteration parses to the same iteration.
/// assert_eq!(Iteration::parse(&iteration.to_json())?, iteration);
/// # Ok::<(), reisko_cli::IterationError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Iteration {
    spec: Spec,
    tree: PreflopTree,
    lines: Vec<FlopLine>,
    flops: Vec<[Card; 3]>,
    population: usize,
}

impl Iteration {
    /// Reads and checks an iteration file.
    ///
    /// # Errors
    ///
    /// Returns [`IterationError::TooLong`] for a text above
    /// [`MAX_ITERATION_BYTES`], [`IterationError::Syntax`] if the text is
    /// not JSON in the shape of an iteration file, and
    /// [`IterationError::Field`] if a field is not valid.
    pub fn parse(json: &str) -> Result<Iteration, IterationError> {
        if json.len() > MAX_ITERATION_BYTES {
            return Err(IterationError::TooLong);
        }
        check_objects(json)?;
        let mut spec: Spec = serde_json::from_str(json)
            .map_err(|error| IterationError::Syntax(bounded(&error.to_string())))?;
        if spec.schema != ITERATION_SCHEMA {
            let reason = format!(
                "version {} is not supported; this version reads {ITERATION_SCHEMA}",
                spec.schema
            );
            return Err(invalid("schema", reason));
        }
        check_name(&spec.name)?;
        check_text("description", &spec.description, true)?;
        check_text("data.license", &spec.data.license, false)?;
        check_text("data.generated_by", &spec.data.generated_by, false)?;
        check_numbers(&spec)?;
        let tree = tree(&spec.preflop)?;
        let lines = lines(&tree, &mut spec.lines)?;
        let (flops, population) = flops(&mut spec.flops)?;
        let iteration = Iteration {
            spec,
            tree,
            lines,
            flops,
            population,
        };
        // The template is checked with the pot and the stack of every line
        // that can be solved, with full ranges.
        for line in &iteration.lines {
            if line.listed && line.alone {
                iteration
                    .job(1, line, ["any", "any"], &iteration.flops)
                    .map_err(|error| match error {
                        JobError::Field { field, reason } => invalid(
                            format!("postflop.{field}"),
                            format!("{reason} (for the line {})", line.text),
                        ),
                        other => invalid("postflop", other.to_string()),
                    })?;
            }
        }
        Ok(iteration)
    }

    /// Writes the iteration as an indented JSON object with every default
    /// filled in, the flops of a list in canonical form and the lines as
    /// the tree names them. [`Iteration::parse`] reads it back to the same
    /// iteration.
    #[must_use]
    pub fn to_json(&self) -> String {
        // An iteration holds only texts, numbers, lists and objects with
        // text keys, which always serialize.
        serde_json::to_string_pretty(&self.spec).unwrap_or_default()
    }

    /// Returns the iteration without the settings that do not change a
    /// result, as JSON: the limit of the nodes of the preflop tree and the
    /// memory limit of a flop are left out. Two iterations with the same
    /// text here give the same rounds, the same strategies and the same
    /// blocks of every pack.
    #[must_use]
    pub fn identity(&self) -> String {
        let mut value = serde_json::to_value(&self.spec).unwrap_or_default();
        if let Some(preflop) = value.get_mut("preflop").and_then(Value::as_object_mut) {
            preflop.remove("max_nodes");
        }
        // A template whose `solve` holds nothing else is one without it.
        if let Some(postflop) = value.get_mut("postflop").and_then(Value::as_object_mut) {
            let emptied = postflop
                .get_mut("solve")
                .and_then(Value::as_object_mut)
                .is_some_and(|solve| {
                    solve.remove("memory_limit");
                    solve.is_empty()
                });
            if emptied {
                postflop.remove("solve");
            }
        }
        value.to_string()
    }

    /// Returns `true` if another iteration gives the same results: it
    /// differs at most in the limit of the nodes of the preflop tree and
    /// in the memory limit of a flop. See [`Iteration::identity`].
    #[must_use]
    pub fn same_results(&self, other: &Iteration) -> bool {
        self.identity() == other.identity()
    }

    /// Returns the name of the iteration.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.spec.name
    }

    /// Returns the preflop tree.
    #[must_use]
    pub const fn tree(&self) -> &PreflopTree {
        &self.tree
    }

    /// Returns the lines of the tree that reach the flop, in the order of
    /// their nodes.
    #[must_use]
    pub fn lines(&self) -> &[FlopLine] {
        &self.lines
    }

    /// Returns the flops that every round solves, in canonical form: all
    /// 1,755, the sample that was drawn with the seed, or the list.
    #[must_use]
    pub fn flops(&self) -> &[[Card; 3]] {
        &self.flops
    }

    /// Returns the number of flops of the set that the flops come from:
    /// 1,755 for all flops and for a sample, and the number of flops for a
    /// list.
    #[must_use]
    pub const fn population(&self) -> usize {
        self.population
    }

    /// Returns `true` if the flops are a list. A list is not a sample, so
    /// no sampling error is stated for it.
    #[must_use]
    pub const fn flops_are_listed(&self) -> bool {
        matches!(self.spec.flops, FlopsSpec::List(_))
    }

    /// Returns the seed of the sample of flops, or 0 without a sample.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        match &self.spec.flops {
            FlopsSpec::Sample(sample) => sample.seed,
            _ => 0,
        }
    }

    /// Returns the target of a preflop solve in big blinds and its largest
    /// number of iterations.
    #[must_use]
    pub const fn preflop_limits(&self) -> (f64, u64) {
        (self.spec.preflop.target, self.spec.preflop.max_iterations)
    }

    /// Returns the settings of the model: the share of equity given up out
    /// of position, the rake and its cap in chips.
    #[must_use]
    pub const fn model(&self) -> (f64, f64, Option<f64>) {
        let model = &self.spec.model;
        (model.position_edge, model.rake, model.rake_cap)
    }

    /// Returns the smallest share of the deals with which a line is solved.
    #[must_use]
    pub const fn min_reach(&self) -> f64 {
        self.spec.min_reach
    }

    /// Returns the smallest weight of a hand class in the range of a job,
    /// as a share of the largest weight of the range.
    #[must_use]
    pub const fn min_weight(&self) -> f64 {
        self.spec.min_weight
    }

    /// Returns the largest number of rounds.
    #[must_use]
    pub const fn rounds(&self) -> u32 {
        self.spec.rounds
    }

    /// Returns the target of the rounds in big blinds: the rounds stop when
    /// the mean of the preflop strategies of all rounds is exploitable by at
    /// most this, within the values of the newest packs.
    #[must_use]
    pub const fn target(&self) -> f64 {
        self.spec.target
    }

    /// Returns the job that solves the flops of a line in a round, for the
    /// ranges of the player out of position and the player in position in
    /// range notation. The pot and the stack are those of the line, and the
    /// rest comes from the template. The name of the job is the name of the
    /// iteration with the round and the node of the line.
    ///
    /// # Errors
    ///
    /// Returns the [`JobError`] of the reader of job files, for example for
    /// a range that has no hands on a flop.
    pub fn job(
        &self,
        round: u32,
        line: &FlopLine,
        ranges: [&str; 2],
        flops: &[[Card; 3]],
    ) -> Result<Job, JobError> {
        let flops: Vec<String> = flops
            .iter()
            .map(|[first, second, third]| format!("{first}{second}{third}"))
            .collect();
        let mut job = json!({
            "schema": reisko_job::JOB_SCHEMA,
            "name": format!("{}.r{round:03}.n{}", self.spec.name, line.node),
            "description": format!(
                "Round {round} of the iteration {}: the flops of the line {}.",
                self.spec.name, line.text
            ),
            "ranges": { "out_of_position": ranges[0], "in_position": ranges[1] },
            "pot": line.pot,
            "stack": line.stack,
            "flops": flops,
            "data": self.spec.data,
        });
        let template = &self.spec.postflop;
        for (field, value) in [
            ("rake", &template.rake),
            ("tree", &template.tree),
            ("solve", &template.solve),
            ("pack", &template.pack),
        ] {
            if let Some(value) = value {
                job[field] = value.clone();
            }
        }
        Job::parse(&job.to_string())
    }
}

/// Checks the name of an iteration: 1 to 40 ASCII letters, digits, hyphens,
/// underscores and periods, not starting with a period.
fn check_name(name: &str) -> Result<(), IterationError> {
    let plain = name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if name.is_empty() || name.len() > MAX_NAME_CHARS || !plain || name.starts_with('.') {
        let reason = format!(
            "a name has 1 to {MAX_NAME_CHARS} letters, digits, hyphens, underscores and periods \
             and does not start with a period"
        );
        return Err(invalid("name", reason));
    }
    Ok(())
}

/// Checks a free text: at most 1,000 characters, no control characters,
/// and not empty unless that is allowed.
fn check_text(field: &str, text: &str, may_be_empty: bool) -> Result<(), IterationError> {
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

/// Checks the numbers that the preflop tree and the jobs do not check.
fn check_numbers(spec: &Spec) -> Result<(), IterationError> {
    let preflop = &spec.preflop;
    for (field, sizes) in [
        ("preflop.open_sizes", &preflop.open_sizes),
        ("preflop.three_bet_sizes", &preflop.three_bet_sizes),
        ("preflop.four_bet_sizes", &preflop.four_bet_sizes),
    ] {
        let valid = sizes.len() <= MAX_LIST
            && sizes
                .iter()
                .all(|size| size.is_finite() && *size > 1.0 && *size <= MAX_SIZE);
        if !valid {
            let reason = "a list holds at most 16 sizes, each above 1 and at most 1000";
            return Err(invalid(field, reason));
        }
    }
    let share = |number: f64| (0.0..=1.0).contains(&number);
    let checks = [
        (
            "preflop.per_caller",
            (0.0..=MAX_SIZE).contains(&preflop.per_caller),
            "the number is from 0 to 1000",
        ),
        (
            "preflop.max_nodes",
            (1..=MAX_NODES).contains(&preflop.max_nodes),
            "the limit is from 1 to 100000",
        ),
        (
            "preflop.target",
            (0.0..=1_000.0).contains(&preflop.target),
            "the target is from 0 to 1000 big blinds",
        ),
        (
            "preflop.max_iterations",
            (1..=10_000_000).contains(&preflop.max_iterations),
            "the limit is from 1 to 10000000",
        ),
        (
            "model.position_edge",
            share(spec.model.position_edge),
            "the share is from 0 to 1",
        ),
        (
            "model.rake",
            share(spec.model.rake),
            "the share is from 0 to 1",
        ),
        (
            "model.rake_cap",
            spec.model
                .rake_cap
                .is_none_or(|cap| cap.is_finite() && cap >= 0.0),
            "the cap is a number of at least 0",
        ),
        (
            "min_reach",
            share(spec.min_reach),
            "the share is from 0 to 1",
        ),
        (
            "min_weight",
            share(spec.min_weight),
            "the share is from 0 to 1",
        ),
        (
            "rounds",
            (1..=MAX_ROUNDS).contains(&spec.rounds),
            "the limit is from 1 to 999",
        ),
        (
            "target",
            (0.0..=1_000.0).contains(&spec.target),
            "the target is from 0 to 1000 big blinds",
        ),
    ];
    match checks.iter().find(|(_, valid, _)| !valid) {
        Some((field, _, reason)) => Err(invalid(*field, reason)),
        None => Ok(()),
    }
}

/// Builds the preflop tree of two players.
fn tree(spec: &PreflopSpec) -> Result<PreflopTree, IterationError> {
    let failed = |error: reisko_preflop::PreflopError| invalid("preflop", error.to_string());
    let sizes = RaiseSizes::new(
        &spec.open_sizes,
        &spec.three_bet_sizes,
        &spec.four_bet_sizes,
    )
    .with_per_caller(spec.per_caller);
    let largest = spec.stacks[0].max(spec.stacks[1]);
    let config = PreflopConfig::new(2, largest, spec.small_blind, spec.big_blind)
        .and_then(|config| config.with_stacks(&spec.stacks))
        .and_then(|config| config.with_ante(spec.ante))
        .and_then(|config| config.with_sizes(&sizes))
        .map_err(failed)?
        .with_limp(spec.limp)
        .with_all_in(spec.all_in)
        .with_max_nodes(usize::try_from(spec.max_nodes).unwrap_or(usize::MAX));
    PreflopTree::build(&config).map_err(failed)
}

/// Writes an action as a line writes it: `call` or `raise:250`.
fn action_text(action: PreflopAction) -> String {
    match action {
        PreflopAction::Fold => String::from("fold"),
        PreflopAction::Check => String::from("check"),
        PreflopAction::Call => String::from("call"),
        PreflopAction::Raise(chips) => format!("raise:{chips}"),
        PreflopAction::AllIn(chips) => format!("all_in:{chips}"),
    }
}

/// Returns the lines of a tree that reach the flop, and marks those that
/// the iteration lists. A listed line is replaced by its text as the tree
/// names it.
fn lines(tree: &PreflopTree, spec: &mut LinesSpec) -> Result<Vec<FlopLine>, IterationError> {
    // A child comes after its parent, so one pass from the root is enough.
    let mut texts: Vec<String> = vec![String::new(); tree.len()];
    let mut found = Vec::new();
    let config = tree.config();
    for (id, node) in tree.nodes().iter().enumerate() {
        match node.kind() {
            PreflopNodeKind::Decision {
                actions, children, ..
            } => {
                for (action, child) in actions.iter().zip(children) {
                    let mut text = texts[id].clone();
                    if !text.is_empty() {
                        text.push(',');
                    }
                    text.push_str(&action_text(*action));
                    if let Some(slot) = texts.get_mut(*child) {
                        *slot = text;
                    }
                }
            }
            PreflopNodeKind::Flop => {
                let behind = |seat: usize| {
                    config.stacks()[seat]
                        .saturating_sub(config.ante())
                        .saturating_sub(node.bets()[seat])
                };
                found.push(FlopLine {
                    node: id,
                    text: texts[id].clone(),
                    pot: node.pot(),
                    stack: behind(0).min(behind(1)),
                    listed: true,
                    alone: true,
                });
            }
            _ => {}
        }
    }
    for index in 0..found.len() {
        let same =
            |other: &FlopLine| other.pot == found[index].pot && other.stack == found[index].stack;
        found[index].alone = found.iter().filter(|other| same(other)).count() == 1;
    }
    match spec {
        LinesSpec::Text(text) if text == "all" => {}
        LinesSpec::Text(_) => {
            return Err(invalid(
                "lines",
                "expected the text \"all\" or a list of lines",
            ));
        }
        LinesSpec::List(listed) => {
            if listed.len() > MAX_LIST {
                return Err(invalid("lines", "a list holds at most 16 lines"));
            }
            let mut wanted = vec![false; found.len()];
            for (index, text) in listed.iter_mut().enumerate() {
                let plain: String = text
                    .chars()
                    .take(MAX_REASON_CHARS)
                    .filter(|letter| !letter.is_whitespace())
                    .collect::<String>()
                    .to_ascii_lowercase();
                let Some(place) = found.iter().position(|line| line.text == plain) else {
                    let known: Vec<&str> = found.iter().map(|line| line.text.as_str()).collect();
                    let reason = format!(
                        "the line does not reach the flop in this tree; the lines that do: {}",
                        known.join(" | ")
                    );
                    return Err(invalid(format!("lines[{index}]"), reason));
                };
                if wanted[place] {
                    return Err(invalid(
                        format!("lines[{index}]"),
                        "the line is listed twice",
                    ));
                }
                wanted[place] = true;
                *text = plain;
            }
            for (line, wanted) in found.iter_mut().zip(wanted) {
                line.listed = wanted;
            }
        }
    }
    Ok(found)
}

/// Reads the flops of an iteration: all of them, a seeded sample or a list.
/// A flop of a list is replaced by its canonical form. Returns the flops in
/// the order of their cards and the number of flops that they come from.
fn flops(spec: &mut FlopsSpec) -> Result<(Vec<[Card; 3]>, usize), IterationError> {
    let all = || -> Vec<[Card; 3]> { canonical_flops().iter().map(|flop| flop.cards()).collect() };
    match spec {
        FlopsSpec::Text(text) if text == "all" => Ok((all(), DISTINCT_FLOPS)),
        FlopsSpec::Text(_) => Err(invalid(
            "flops",
            "expected the text \"all\", a sample or a list of flops",
        )),
        FlopsSpec::Sample(sample) => {
            let count = usize::try_from(sample.sample).unwrap_or(usize::MAX);
            if !(1..=DISTINCT_FLOPS).contains(&count) {
                return Err(invalid("flops.sample", "a sample has 1 to 1755 flops"));
            }
            Ok((draw(&all(), count, sample.seed), DISTINCT_FLOPS))
        }
        FlopsSpec::List(texts) => {
            if texts.is_empty() || texts.len() > DISTINCT_FLOPS {
                return Err(invalid("flops", "a list holds 1 to 1755 flops"));
            }
            let mut flops: Vec<[Card; 3]> = Vec::with_capacity(texts.len());
            for (index, text) in texts.iter_mut().enumerate() {
                let field = format!("flops[{index}]");
                // A flop has at most three cards of two characters with a
                // separator each, so a longer text is not parsed.
                let cards = if text.len() <= 16 {
                    Card::parse_list(text)
                        .map_err(|error| invalid(field.clone(), error.to_string()))?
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
                if flops.contains(&canonical) {
                    let reason = "the flop is the same as an earlier one after the suits are \
                                  renamed";
                    return Err(invalid(field, reason));
                }
                let [first, second, third] = canonical;
                *text = format!("{first}{second}{third}");
                flops.push(canonical);
            }
            let population = flops.len();
            Ok((flops, population))
        }
    }
}

/// Draws `count` of the flops with a seed: each flop with the same chance
/// and no flop twice. The flops come back in their order.
///
/// The draw is the start of a shuffle with the generator `SplitMix64`. It is
/// a part of the format: the same seed gives the same flops in every
/// version that reads this schema.
fn draw(flops: &[[Card; 3]], count: usize, seed: u64) -> Vec<[Card; 3]> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    };
    let mut places: Vec<usize> = (0..flops.len()).collect();
    let count = count.min(places.len());
    for done in 0..count {
        let left = u64::try_from(places.len() - done).unwrap_or(1);
        // The bias of the remainder is below 2^-53 for 1,755 flops.
        let pick = done + usize::try_from(next() % left).unwrap_or(0);
        places.swap(done, pick);
    }
    places.truncate(count);
    places.sort_unstable();
    places.into_iter().map(|place| flops[place]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"{
        "schema": 1,
        "name": "small",
        "preflop": { "stacks": [2000, 2000] },
        "flops": ["Ks 7d 4c", "8h 8d 3c"],
        "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
    }"#;

    fn field(text: &str) -> String {
        match Iteration::parse(text) {
            Err(IterationError::Field { field, .. }) => field,
            other => panic!("expected the error of a field: {other:?}"),
        }
    }

    #[test]
    fn an_iteration_is_read_with_its_defaults() {
        let iteration = Iteration::parse(SMALL).unwrap();
        assert_eq!(iteration.name(), "small");
        assert_eq!((iteration.rounds(), iteration.target()), (10, 0.01));
        assert_eq!(iteration.preflop_limits(), (0.001, 5_000));
        assert_eq!(iteration.model(), (0.0, 0.0, None));
        assert_eq!((iteration.min_reach(), iteration.min_weight()), (0.0, 0.0));
        assert_eq!((iteration.flops().len(), iteration.population()), (2, 2));
        assert!(iteration.flops_are_listed());
        let lines: Vec<(&str, u32, u32)> = iteration
            .lines()
            .iter()
            .map(|line| (line.text(), line.pot(), line.stack()))
            .collect();
        assert_eq!(
            lines,
            [
                ("raise:250,call", 500, 1_750),
                ("raise:250,raise:750,call", 1_500, 1_250),
                ("raise:250,raise:750,raise:1725,call", 3_450, 275),
            ]
        );
        assert!(
            iteration
                .lines()
                .iter()
                .all(|line| line.is_listed() && line.is_alone())
        );
        // The full file reads back to the same iteration, and is written
        // the same way again.
        let full = iteration.to_json();
        let again = Iteration::parse(&full).unwrap();
        assert_eq!(again, iteration);
        assert_eq!(again.to_json(), full);
    }

    #[test]
    fn a_sample_is_drawn_with_its_seed() {
        let sampled = |seed: u64| {
            let text = SMALL.replace(
                "[\"Ks 7d 4c\", \"8h 8d 3c\"]",
                &format!("{{ \"sample\": 30, \"seed\": {seed} }}"),
            );
            Iteration::parse(&text).unwrap()
        };
        let first = sampled(1);
        assert_eq!((first.flops().len(), first.population()), (30, 1_755));
        assert_eq!(first.seed(), 1);
        assert!(!first.flops_are_listed());
        assert_eq!(first.flops(), sampled(1).flops());
        assert_ne!(first.flops(), sampled(2).flops());
        // No flop twice, in the order of the cards.
        let all: Vec<[Card; 3]> = canonical_flops().iter().map(|flop| flop.cards()).collect();
        let places: Vec<usize> = first
            .flops()
            .iter()
            .map(|flop| all.iter().position(|other| other == flop).unwrap())
            .collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]));
        // The draw is pinned: stored iterations depend on it.
        assert_eq!(places[..5], [0, 3, 57, 134, 150]);
        // Every flop comes up about as often as any other.
        let mut counts = vec![0_u32; all.len()];
        for seed in 0..400 {
            for flop in draw(&all, 351, seed) {
                counts[all.iter().position(|other| *other == flop).unwrap()] += 1;
            }
        }
        // 400 draws of a fifth of the flops: 80 on average, with a standard
        // deviation of 8.
        assert!(counts.iter().all(|count| (40..=120).contains(count)));
        assert_eq!(draw(&all, 5_000, 0).len(), 1_755);
    }

    #[test]
    fn lines_are_named_as_the_tree_names_them() {
        let listed = SMALL.replace(
            "\"flops\"",
            "\"lines\": [\" Raise:250, raise:750 ,call\"], \"flops\"",
        );
        let iteration = Iteration::parse(&listed).unwrap();
        let wanted: Vec<bool> = iteration.lines().iter().map(FlopLine::is_listed).collect();
        assert_eq!(wanted, [false, true, false]);
        assert!(iteration.to_json().contains("\"raise:250,raise:750,call\""));
        let unknown = SMALL.replace("\"flops\"", "\"lines\": [\"call\"], \"flops\"");
        assert_eq!(field(&unknown), "lines[0]");
        let twice = SMALL.replace(
            "\"flops\"",
            "\"lines\": [\"raise:250,call\", \"raise:250,call\"], \"flops\"",
        );
        assert_eq!(field(&twice), "lines[1]");
        assert_eq!(
            field(&SMALL.replace("\"flops\"", "\"lines\": \"some\", \"flops\"")),
            "lines"
        );
    }

    #[test]
    fn two_lines_with_one_pot_and_stack_are_not_alone() {
        // With limping and no growth per caller, a limp, a raise to 250 and
        // a call give the pot and the stacks of a raise to 250 and a call.
        let text = SMALL.replace(
            "{ \"stacks\": [2000, 2000] }",
            "{ \"stacks\": [2000, 2000], \"limp\": true, \"per_caller\": 0 }",
        );
        let iteration = Iteration::parse(&text).unwrap();
        let shared: Vec<&str> = iteration
            .lines()
            .iter()
            .filter(|line| !line.is_alone())
            .map(FlopLine::text)
            .collect();
        assert!(shared.contains(&"raise:250,call"), "{shared:?}");
        assert!(shared.contains(&"call,raise:250,call"), "{shared:?}");
        assert!(iteration.lines().iter().any(FlopLine::is_alone));
    }

    #[test]
    fn invalid_files_are_rejected_with_the_field() {
        assert!(matches!(
            Iteration::parse(&" ".repeat(MAX_ITERATION_BYTES + 1)),
            Err(IterationError::TooLong)
        ));
        assert!(matches!(
            Iteration::parse("{"),
            Err(IterationError::Syntax(_))
        ));
        let unknown = SMALL.replace("\"name\"", "\"extra\": 1, \"name\"");
        assert!(matches!(
            Iteration::parse(&unknown),
            Err(IterationError::Syntax(reason)) if reason.contains("extra")
        ));
        let nested = SMALL.replace("\"stacks\"", "\"threads\": 4, \"stacks\"");
        assert!(matches!(
            Iteration::parse(&nested),
            Err(IterationError::Syntax(_))
        ));
        for (from, to, expected) in [
            ("\"schema\": 1", "\"schema\": 2", "schema"),
            ("\"small\"", "\".small\"", "name"),
            ("\"small\"", &format!("\"{}\"", "x".repeat(41)), "name"),
            ("\"CC-BY-4.0\"", "\" \"", "data.license"),
            ("[2000, 2000]", "[2000, 50]", "preflop"),
            (
                "[2000, 2000] }",
                "[2000, 2000], \"open_sizes\": [1.0] }",
                "preflop.open_sizes",
            ),
            (
                "[2000, 2000] }",
                "[2000, 2000], \"per_caller\": -1 }",
                "preflop.per_caller",
            ),
            (
                "[2000, 2000] }",
                "[2000, 2000], \"max_nodes\": 0 }",
                "preflop.max_nodes",
            ),
            (
                "[2000, 2000] }",
                "[2000, 2000], \"target\": -1 }",
                "preflop.target",
            ),
            (
                "[2000, 2000] }",
                "[2000, 2000], \"max_iterations\": 0 }",
                "preflop.max_iterations",
            ),
            (
                "\"flops\"",
                "\"model\": { \"rake\": 2 }, \"flops\"",
                "model.rake",
            ),
            (
                "\"flops\"",
                "\"model\": { \"rake_cap\": -1 }, \"flops\"",
                "model.rake_cap",
            ),
            ("\"flops\"", "\"min_reach\": 1.5, \"flops\"", "min_reach"),
            ("\"flops\"", "\"min_weight\": -0.1, \"flops\"", "min_weight"),
            ("\"flops\"", "\"rounds\": 0, \"flops\"", "rounds"),
            ("\"flops\"", "\"rounds\": 1000, \"flops\"", "rounds"),
            ("\"flops\"", "\"target\": -1, \"flops\"", "target"),
            ("[\"Ks 7d 4c\", \"8h 8d 3c\"]", "\"some\"", "flops"),
            ("[\"Ks 7d 4c\", \"8h 8d 3c\"]", "[]", "flops"),
            (
                "[\"Ks 7d 4c\", \"8h 8d 3c\"]",
                "{ \"sample\": 0 }",
                "flops.sample",
            ),
            (
                "[\"Ks 7d 4c\", \"8h 8d 3c\"]",
                "{ \"sample\": 1756 }",
                "flops.sample",
            ),
            ("\"8h 8d 3c\"", "\"Kh 7c 4s\"", "flops[1]"),
            ("\"8h 8d 3c\"", "\"8h 8d\"", "flops[1]"),
            ("\"8h 8d 3c\"", "\"8h 8h 3c\"", "flops[1]"),
            // The template is checked by the reader of job files.
            (
                "\"flops\"",
                "\"postflop\": { \"solve\": { \"target\": -1 } }, \"flops\"",
                "postflop.solve.target",
            ),
            (
                "\"flops\"",
                "\"postflop\": { \"solve\": { \"check_interval\": 0 } }, \"flops\"",
                "postflop.solve.check_interval",
            ),
            (
                "\"flops\"",
                "\"postflop\": { \"pack\": { \"value_bits\": 12 } }, \"flops\"",
                "postflop.pack.value_bits",
            ),
        ] {
            let text = SMALL.replace(from, to);
            assert_ne!(text, SMALL, "{from}");
            assert_eq!(field(&text), expected, "{to}");
        }
    }

    #[test]
    fn the_template_and_the_length_of_a_reason_are_checked() {
        // An unknown field of the template is refused by the job reader.
        let template = SMALL.replace(
            "\"flops\"",
            "\"postflop\": { \"tree\": { \"x\": 1 } }, \"flops\"",
        );
        assert!(matches!(
            Iteration::parse(&template),
            Err(IterationError::Field { field, .. }) if field == "postflop"
        ));
        // A reason keeps a bounded part of the input.
        let long = SMALL.replace(
            "\"flops\"",
            &format!("\"lines\": [\"{}\"], \"flops\"", "x".repeat(5_000)),
        );
        match Iteration::parse(&long) {
            Err(IterationError::Field { reason, .. }) => assert!(reason.chars().count() <= 200),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_wrong_form_of_a_field_is_named() {
        let syntax = |text: &str| match Iteration::parse(text) {
            Err(IterationError::Syntax(reason)) => reason,
            other => panic!("expected a syntax error: {other:?}"),
        };
        let flops = |form: &str| SMALL.replace("[\"Ks 7d 4c\", \"8h 8d 3c\"]", form);
        // A wrong field of a sample and a seed that is not a whole number
        // from 0 are named.
        assert!(
            syntax(&flops("{ \"sample\": 3, \"seeed\": 1 }")).contains("unknown field `seeed`")
        );
        assert!(syntax(&flops("{ \"sample\": 3, \"seed\": -1 }")).contains("`-1`"));
        assert!(syntax(&flops("{ \"seed\": 1 }")).contains("missing field `sample`"));
        assert!(syntax(&flops("7")).contains("a sample or a list of flops"));
        assert!(syntax(&flops("[\"Ks 7d 4c\", 7]")).contains("expected a string"));
        let lines = SMALL.replace("\"flops\"", "\"lines\": { \"sample\": 1 }, \"flops\"");
        assert!(syntax(&lines).contains("a list of lines"));

        // A list in place of an object is refused, also for the file.
        for (from, to, expected) in [
            ("{ \"stacks\": [2000, 2000] }", "[[2000, 2000]]", "preflop"),
            (
                "{ \"license\": \"CC-BY-4.0\", \"generated_by\": \"Example Lab\" }",
                "[\"CC-BY-4.0\", \"Example Lab\"]",
                "data",
            ),
            (
                "\"flops\"",
                "\"model\": [0.1, 0.0, null], \"flops\"",
                "model",
            ),
            ("\"flops\"", "\"postflop\": [], \"flops\"", "postflop"),
            (
                "\"flops\"",
                "\"postflop\": { \"solve\": [0.01] }, \"flops\"",
                "postflop.solve",
            ),
            // Inside the template of the jobs, the reader of job files
            // refuses a list.
            (
                "\"flops\"",
                "\"postflop\": { \"tree\": { \"sizes\": [] } }, \"flops\"",
                "postflop.tree.sizes",
            ),
            (
                "\"flops\"",
                "\"postflop\": { \"tree\": { \"sizes\": { \"turn\": { \"in_position\": [[0.5], \
                 []] } } } }, \"flops\"",
                "postflop.tree.sizes.turn.in_position",
            ),
        ] {
            let text = SMALL.replace(from, to);
            assert_ne!(text, SMALL, "{from}");
            assert_eq!(field(&text), expected, "{to}");
        }
        assert_eq!(field("[1, \"small\"]"), "the file");

        // A control character of the input is written as an escape.
        let escape = SMALL.replace("\"name\"", "\"\\u001b[31mred\\u0007\": 1, \"name\"");
        let reason = syntax(&escape);
        assert!(reason.contains("\\u{1b}[31mred\\u{7}"), "{reason}");
        assert!(!reason.chars().any(char::is_control));
    }

    #[test]
    fn a_line_has_the_smaller_stack_and_the_antes_in_its_pot() {
        // Stacks of 1,500 and 1,000 with an ante of 10. After a raise to
        // 250, a raise to 750 and a call, both seats have put in 760: the
        // pot is 1,520, and the big blind has 240 left, the small blind
        // 740.
        let text = SMALL.replace(
            "{ \"stacks\": [2000, 2000] }",
            "{ \"stacks\": [1500, 1000], \"ante\": 10 }",
        );
        let iteration = Iteration::parse(&text).unwrap();
        let line = iteration
            .lines()
            .iter()
            .find(|line| line.text() == "raise:250,raise:750,call")
            .unwrap();
        assert_eq!((line.pot(), line.stack()), (1_520, 240));
        let job = iteration
            .job(1, line, ["any", "any"], iteration.flops())
            .unwrap();
        let config = job.tree().config();
        assert_eq!(
            (config.starting_pot(), config.effective_stack()),
            (1_520, 240)
        );
        // The other way round: the small blind has the smaller stack.
        let text = SMALL.replace(
            "{ \"stacks\": [2000, 2000] }",
            "{ \"stacks\": [1000, 1500], \"ante\": 10 }",
        );
        let iteration = Iteration::parse(&text).unwrap();
        let line = &iteration.lines()[0];
        assert_eq!(
            (line.text(), line.pot(), line.stack()),
            ("raise:250,call", 520, 740)
        );
    }

    #[test]
    fn two_limits_do_not_change_the_results_of_an_iteration() {
        let base = Iteration::parse(SMALL).unwrap();
        let same = |from: &str, to: &str| {
            let text = SMALL.replace(from, to);
            assert_ne!(text, SMALL, "{from}");
            let other = Iteration::parse(&text).unwrap();
            assert_ne!(other, base);
            base.same_results(&other) && other.same_results(&base)
        };
        // The memory limit of a flop and the limit of the nodes.
        assert!(same(
            "\"flops\"",
            "\"postflop\": { \"solve\": { \"memory_limit\": 5000000000 } }, \"flops\""
        ));
        assert!(same("[2000, 2000] }", "[2000, 2000], \"max_nodes\": 500 }"));
        // Anything else changes a result or what a pack states.
        for (from, to) in [
            (
                "\"flops\"",
                "\"postflop\": { \"solve\": { \"target\": 0.01 } }, \"flops\"",
            ),
            // The schedule of the checks can end a solve at another
            // iteration, also with the step of the predicted checks.
            (
                "\"flops\"",
                "\"postflop\": { \"solve\": { \"check_interval\": 10 } }, \"flops\"",
            ),
            ("\"flops\"", "\"rounds\": 3, \"flops\""),
            ("\"flops\"", "\"target\": 0.5, \"flops\""),
            ("\"flops\"", "\"description\": \"Another text.\", \"flops\""),
            ("[2000, 2000] }", "[2000, 2000], \"target\": 0.01 }"),
            ("\"8h 8d 3c\"", "\"8h 8d 2c\""),
        ] {
            assert!(!same(from, to), "{to}");
        }
        assert!(base.same_results(&base));
        assert!(!base.identity().contains("max_nodes"));
    }

    #[test]
    fn the_job_of_a_line_has_its_pot_and_stack() {
        let template = SMALL.replace(
            "\"flops\"",
            "\"postflop\": { \"tree\": { \"max_raises\": 0 }, \"solve\": { \"target\": 0.01 } }, \
             \"flops\"",
        );
        let iteration = Iteration::parse(&template).unwrap();
        let line = &iteration.lines()[1];
        let job = iteration
            .job(3, line, ["QQ+", "JJ-99"], &iteration.flops()[..1])
            .unwrap();
        assert_eq!(job.name(), format!("small.r003.n{}", line.node()));
        let config = job.tree().config();
        assert_eq!(
            (config.starting_pot(), config.effective_stack()),
            (1_500, 1_250)
        );
        assert_eq!(job.flops(), &iteration.flops()[..1]);
        assert_eq!(job.solve_options().target(), 0.01);
        assert_eq!(job.license(), "CC-BY-4.0");
        // The checks are predicted unless the template sets an interval,
        // which every job of the iteration then has.
        assert_eq!(job.check_interval(), None);
        let fixed = template.replace(
            "\"target\": 0.01 }",
            "\"target\": 0.01, \"check_interval\": 25 }",
        );
        assert_ne!(fixed, template);
        let iteration = Iteration::parse(&fixed).unwrap();
        let line = &iteration.lines()[1];
        let job = iteration
            .job(3, line, ["QQ+", "JJ-99"], &iteration.flops()[..1])
            .unwrap();
        assert_eq!(job.check_interval(), Some(25));
        assert!(!job.solve_options().predicts_checks());
        assert!(iteration.to_json().contains("\"check_interval\": 25"));
        assert!(iteration.identity().contains("\"check_interval\":25"));
        // The longest name of an iteration gives a valid name of a job.
        let long = SMALL.replace("\"small\"", &format!("\"{}\"", "x".repeat(40)));
        let iteration = Iteration::parse(&long).unwrap();
        let line = &iteration.lines()[0];
        assert!(
            iteration
                .job(999, line, ["any", "any"], iteration.flops())
                .is_ok()
        );
    }
}
