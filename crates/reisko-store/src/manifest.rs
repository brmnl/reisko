//! The manifest of a pack.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{FORMAT_VERSION, PackError};

/// The largest number of characters of a text of the manifest: the solver
/// version, the license and the two texts of the origin. It is the limit
/// of a text in a job file.
const MAX_TEXT_CHARS: usize = 1_000;

/// The longest reason that a [`PackError::InvalidManifest`] keeps.
const MAX_REASON_CHARS: usize = 120;

/// The number of characters of a SHA-256 hash in hexadecimal.
const HASH_CHARS: usize = 64;

/// What the producer of a pack states about it: the part of the manifest
/// that does not follow from the bytes of the pack.
///
/// The writer adds the format version and the content hashes.
///
/// The generation date and the solver version are passed in. This crate
/// does not read the clock or the environment.
///
/// The solver version, the license and the two texts of the origin have at
/// most 1,000 characters each and no control characters. A statement that
/// breaks this is refused when a manifest is made or read.
///
/// # Examples
///
/// ```
/// use reisko_store::PackInfo;
/// use serde_json::json;
///
/// let info = PackInfo::new("0.1.0", "2026-12-23")
///     .with_settings(json!({"stack": 100, "rake": 0.05}))
///     .with_exploitability([0, 21, 46], 0.0031)
///     .with_license("CC-BY-4.0")
///     .with_origin("Example Lab", "jobs/button-vs-big-blind.json");
///
/// assert_eq!(info.generated(), "2026-12-23");
/// assert_eq!(info.exploitability([0, 21, 46]), Some(0.0031));
/// assert_eq!(info.exploitability([0, 1, 2]), None);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct PackInfo {
    solver_version: String,
    generated: String,
    settings: Value,
    exploitability: BTreeMap<[u8; 3], f64>,
    license: String,
    generated_by: String,
    job: String,
}

impl PackInfo {
    /// Starts the statement about a pack with the version of the solver
    /// that produced the data and the date of the generation, written as
    /// `YYYY-MM-DD`.
    ///
    /// The settings start as an empty object, and the other fields are
    /// empty. A pack can be written once the license and the origin are
    /// set.
    #[must_use]
    pub fn new(solver_version: &str, generated: &str) -> PackInfo {
        PackInfo {
            solver_version: solver_version.to_owned(),
            generated: generated.to_owned(),
            settings: Value::Object(serde_json::Map::new()),
            exploitability: BTreeMap::new(),
            license: String::new(),
            generated_by: String::new(),
            job: String::new(),
        }
    }

    /// Sets all settings of the solve as a JSON object: the betting tree,
    /// the rake, the stacks, the target accuracy and whatever else decided
    /// the result. The container does not interpret them.
    #[must_use]
    pub fn with_settings(mut self, settings: Value) -> PackInfo {
        self.settings = settings;
        self
    }

    /// Records the exploitability that the solve of one flop reached, as a
    /// fraction of the pot at the start of the flop. The flop is given by
    /// the card identifiers of the canonical flop, as in a
    /// [`Key`](crate::Key). A second call for the same flop replaces the
    /// first.
    #[must_use]
    pub fn with_exploitability(mut self, flop: [u8; 3], exploitability: f64) -> PackInfo {
        self.exploitability.insert(flop, exploitability);
        self
    }

    /// Sets the license of the data, for example an SPDX identifier.
    #[must_use]
    pub fn with_license(mut self, license: &str) -> PackInfo {
        license.clone_into(&mut self.license);
        self
    }

    /// Sets the origin of the data: who generated it, and the name of the
    /// job file that described the run.
    #[must_use]
    pub fn with_origin(mut self, generated_by: &str, job: &str) -> PackInfo {
        generated_by.clone_into(&mut self.generated_by);
        job.clone_into(&mut self.job);
        self
    }

    /// Returns the version of the solver that produced the data.
    #[must_use]
    pub fn solver_version(&self) -> &str {
        &self.solver_version
    }

    /// Returns the date of the generation as `YYYY-MM-DD`.
    #[must_use]
    pub fn generated(&self) -> &str {
        &self.generated
    }

    /// Returns the settings of the solve.
    #[must_use]
    pub fn settings(&self) -> &Value {
        &self.settings
    }

    /// Returns the exploitability that the solve of a flop reached, or
    /// `None` if the manifest does not list the flop.
    #[must_use]
    pub fn exploitability(&self, flop: [u8; 3]) -> Option<f64> {
        self.exploitability.get(&flop).copied()
    }

    /// Returns the flops with their reached exploitability, in ascending
    /// order of the flops.
    pub fn exploitabilities(&self) -> impl Iterator<Item = ([u8; 3], f64)> + '_ {
        self.exploitability
            .iter()
            .map(|(&flop, &value)| (flop, value))
    }

    /// Returns the license of the data.
    #[must_use]
    pub fn license(&self) -> &str {
        &self.license
    }

    /// Returns who generated the data.
    #[must_use]
    pub fn generated_by(&self) -> &str {
        &self.generated_by
    }

    /// Returns the name of the job file that described the run.
    #[must_use]
    pub fn job(&self) -> &str {
        &self.job
    }

    /// Checks that the statement is complete and valid.
    fn validate(&self) -> Result<(), PackError> {
        if self.solver_version.is_empty() {
            return Err(invalid("the solver version is empty"));
        }
        if !is_date(&self.generated) {
            return Err(invalid(
                "the generation date is not a date written as YYYY-MM-DD",
            ));
        }
        if !self.settings.is_object() {
            return Err(invalid("the settings are not an object"));
        }
        for (flop, exploitability) in &self.exploitability {
            let [first, second, third] = *flop;
            if !(first < second && second < third && third < 52) {
                return Err(invalid("a flop is not three ascending cards below 52"));
            }
            if !(exploitability.is_finite() && *exploitability >= 0.0) {
                return Err(invalid("an exploitability is negative or not finite"));
            }
        }
        if self.license.is_empty() {
            return Err(invalid("the license is empty"));
        }
        if self.generated_by.is_empty() {
            return Err(invalid("the origin does not say who generated the data"));
        }
        // Tools print these texts. They are bounded here, so that a pack
        // cannot make a tool print without end or send control characters
        // to a terminal.
        for (text, name) in [
            (&self.solver_version, "the solver version"),
            (&self.license, "the license"),
            (&self.generated_by, "the origin"),
            (&self.job, "the job of the origin"),
        ] {
            if text.chars().count() > MAX_TEXT_CHARS {
                return Err(invalid(&format!("{name} has more than 1,000 characters")));
            }
            if text.chars().any(char::is_control) {
                return Err(invalid(&format!("{name} has a control character")));
            }
        }
        Ok(())
    }
}

/// The manifest of a pack: what the pack is, how it was made, and the
/// hashes of its content.
///
/// The manifest is stored as JSON at the end of a pack:
///
/// ```json
/// {
///   "format_version": 1,
///   "solver_version": "0.1.0",
///   "generated": "2026-12-23",
///   "settings": {"stack": 100},
///   "exploitability": [{"flop": [0, 21, 46], "value": 0.0031}],
///   "license": "CC-BY-4.0",
///   "origin": {"generated_by": "Example Lab", "job": "job.json"},
///   "content": {"index_sha256": "...", "blocks_sha256": "..."}
/// }
/// ```
///
/// The content hashes are SHA-256 hashes in lowercase hexadecimal: one of
/// the bytes of the index and one of the bytes of the blocks with their
/// padding. They name the content of a pack, so that two packs can be
/// compared and a result can be traced to the data it came from. They are
/// not a signature: whoever changes a pack can also change its manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    info: PackInfo,
    index_sha256: String,
    blocks_sha256: String,
}

impl Manifest {
    /// Builds the manifest of a pack from the statement of its producer and
    /// the two content hashes in lowercase hexadecimal.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::InvalidManifest`] if a field of the statement is
    /// missing or invalid, or if a hash is not 64 lowercase hexadecimal
    /// digits.
    pub fn new(
        info: PackInfo,
        index_sha256: &str,
        blocks_sha256: &str,
    ) -> Result<Manifest, PackError> {
        info.validate()?;
        if !(is_hash(index_sha256) && is_hash(blocks_sha256)) {
            return Err(invalid("a content hash is not 64 hexadecimal digits"));
        }
        Ok(Manifest {
            info,
            index_sha256: index_sha256.to_owned(),
            blocks_sha256: blocks_sha256.to_owned(),
        })
    }

    /// Reads and checks a manifest from its JSON text.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::InvalidManifest`] if the text is not JSON, if a
    /// field is missing, unknown or invalid, and
    /// [`PackError::UnsupportedVersion`] if the manifest states a format
    /// version that this crate does not know.
    pub fn from_json(json: &[u8]) -> Result<Manifest, PackError> {
        let wire: Wire = serde_json::from_slice(json).map_err(|error| reason(&error))?;
        if wire.format_version != FORMAT_VERSION {
            return Err(PackError::UnsupportedVersion(wire.format_version));
        }
        Manifest::try_from(wire)
    }

    /// Returns the JSON text of the manifest, without line breaks. The same
    /// manifest always gives the same text.
    ///
    /// # Errors
    ///
    /// Returns [`PackError::InvalidManifest`] if the manifest cannot be
    /// written as JSON.
    pub fn to_json(&self) -> Result<Vec<u8>, PackError> {
        serde_json::to_vec(&Wire::from(self.clone())).map_err(|error| reason(&error))
    }

    /// Returns the format version of the pack.
    #[must_use]
    pub const fn format_version(&self) -> u32 {
        FORMAT_VERSION
    }

    /// Returns what the producer of the pack stated about it.
    #[must_use]
    pub const fn info(&self) -> &PackInfo {
        &self.info
    }

    /// Returns the SHA-256 hash of the index, in lowercase hexadecimal.
    #[must_use]
    pub fn index_sha256(&self) -> &str {
        &self.index_sha256
    }

    /// Returns the SHA-256 hash of the blocks with their padding, in
    /// lowercase hexadecimal.
    #[must_use]
    pub fn blocks_sha256(&self) -> &str {
        &self.blocks_sha256
    }
}

/// The manifest as it is written in JSON.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    format_version: u32,
    solver_version: String,
    generated: String,
    #[serde(deserialize_with = "unique_keys")]
    settings: Value,
    exploitability: Vec<WireExploitability>,
    license: String,
    origin: WireOrigin,
    content: WireContent,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireExploitability {
    flop: [u8; 3],
    value: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireOrigin {
    generated_by: String,
    job: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireContent {
    index_sha256: String,
    blocks_sha256: String,
}

impl From<Manifest> for Wire {
    fn from(manifest: Manifest) -> Wire {
        let Manifest {
            info,
            index_sha256,
            blocks_sha256,
        } = manifest;
        Wire {
            format_version: FORMAT_VERSION,
            solver_version: info.solver_version,
            generated: info.generated,
            settings: info.settings,
            exploitability: info
                .exploitability
                .into_iter()
                .map(|(flop, value)| WireExploitability { flop, value })
                .collect(),
            license: info.license,
            origin: WireOrigin {
                generated_by: info.generated_by,
                job: info.job,
            },
            content: WireContent {
                index_sha256,
                blocks_sha256,
            },
        }
    }
}

impl TryFrom<Wire> for Manifest {
    type Error = PackError;

    fn try_from(wire: Wire) -> Result<Manifest, PackError> {
        let mut exploitability = BTreeMap::new();
        for entry in wire.exploitability {
            if exploitability.insert(entry.flop, entry.value).is_some() {
                return Err(invalid("a flop has two exploitabilities"));
            }
        }
        let info = PackInfo {
            solver_version: wire.solver_version,
            generated: wire.generated,
            settings: wire.settings,
            exploitability,
            license: wire.license,
            generated_by: wire.origin.generated_by,
            job: wire.origin.job,
        };
        Manifest::new(
            info,
            &wire.content.index_sha256,
            &wire.content.blocks_sha256,
        )
    }
}

/// Returns the error for an invalid manifest with a fixed reason.
fn invalid(reason: &str) -> PackError {
    PackError::InvalidManifest(reason.to_owned())
}

/// Returns the error for a manifest that is not valid JSON, with a bounded
/// part of the message of the JSON parser.
fn reason(error: &serde_json::Error) -> PackError {
    PackError::InvalidManifest(error.to_string().chars().take(MAX_REASON_CHARS).collect())
}

/// Returns `true` if the text is a date of the calendar written as
/// `YYYY-MM-DD`: a month from 01 to 12 and a day that the month has in
/// that year.
fn is_date(text: &str) -> bool {
    let &[y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] = text.as_bytes() else {
        return false;
    };
    let digits = [y1, y2, y3, y4, m1, m2, d1, d2];
    if !digits.iter().all(u8::is_ascii_digit) {
        return false;
    }
    let year = [y1, y2, y3, y4]
        .iter()
        .fold(0, |year, digit| year * 10 + u32::from(digit - b'0'));
    let month = (m1 - b'0') * 10 + (m2 - b'0');
    let day = (d1 - b'0') * 10 + (d2 - b'0');
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// Reads a JSON value and refuses an object that has a key twice, at any
/// depth.
///
/// The JSON parser alone keeps the last of two equal keys. Another reader
/// may keep the first, and the two would then see different settings in
/// the same pack.
fn unique_keys<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Value, D::Error> {
    deserializer.deserialize_any(UniqueKeys)
}

/// The visitor and the seed of [`unique_keys`].
struct UniqueKeys;

impl<'de> DeserializeSeed<'de> for UniqueKeys {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(UniqueKeys)
    }
}

impl<'de> Visitor<'de> for UniqueKeys {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = access.next_element_seed(UniqueKeys)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let mut fields = serde_json::Map::new();
        while let Some(key) = access.next_key::<String>()? {
            if fields.contains_key(&key) {
                // The key is not echoed: it can have any length.
                return Err(de::Error::custom("the settings have a key twice"));
            }
            let value = access.next_value_seed(UniqueKeys)?;
            fields.insert(key, value);
        }
        Ok(Value::Object(fields))
    }
}

/// Returns `true` if the text is 64 lowercase hexadecimal digits.
fn is_hash(text: &str) -> bool {
    text.len() == HASH_CHARS
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const INDEX_HASH: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const BLOCKS_HASH: &str = "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";

    fn info() -> PackInfo {
        PackInfo::new("0.1.0", "2026-12-23")
            .with_settings(json!({"stack": 100, "rake": 0.05}))
            .with_exploitability([4, 9, 50], 0.002)
            .with_exploitability([0, 21, 46], 0.0031)
            .with_license("CC-BY-4.0")
            .with_origin("Example Lab", "job.json")
    }

    fn reason_of(result: Result<Manifest, PackError>) -> String {
        match result {
            Err(PackError::InvalidManifest(reason)) => reason,
            other => panic!("not an invalid manifest: {other:?}"),
        }
    }

    #[test]
    fn a_statement_keeps_its_fields() {
        let info = info();
        assert_eq!(info.solver_version(), "0.1.0");
        assert_eq!(info.generated(), "2026-12-23");
        assert_eq!(info.settings(), &json!({"rake": 0.05, "stack": 100}));
        assert_eq!(info.exploitability([4, 9, 50]), Some(0.002));
        assert_eq!(info.exploitability([4, 9, 51]), None);
        assert_eq!(info.license(), "CC-BY-4.0");
        assert_eq!(info.generated_by(), "Example Lab");
        assert_eq!(info.job(), "job.json");
        // The flops are listed in ascending order.
        let flops: Vec<[u8; 3]> = info.exploitabilities().map(|(flop, _)| flop).collect();
        assert_eq!(flops, [[0, 21, 46], [4, 9, 50]]);
        // A second value for a flop replaces the first.
        let info = info.with_exploitability([4, 9, 50], 0.5);
        assert_eq!(info.exploitability([4, 9, 50]), Some(0.5));
    }

    #[test]
    fn the_json_text_is_fixed() {
        let manifest = Manifest::new(info(), INDEX_HASH, BLOCKS_HASH).unwrap();
        let json = String::from_utf8(manifest.to_json().unwrap()).unwrap();
        let expected = [
            r#"{"format_version":1,"solver_version":"0.1.0","generated":"2026-12-23","#,
            r#""settings":{"rake":0.05,"stack":100},"#,
            r#""exploitability":[{"flop":[0,21,46],"value":0.0031},"#,
            r#"{"flop":[4,9,50],"value":0.002}],"#,
            r#""license":"CC-BY-4.0","#,
            r#""origin":{"generated_by":"Example Lab","job":"job.json"},"#,
            r#""content":{"index_sha256":"00112233445566778899aabbccddeeff"#,
            r#"00112233445566778899aabbccddeeff","#,
            r#""blocks_sha256":"ffeeddccbbaa99887766554433221100"#,
            r#"ffeeddccbbaa99887766554433221100"}}"#,
        ]
        .concat();
        assert_eq!(json, expected);

        let parsed = Manifest::from_json(json.as_bytes()).unwrap();
        assert_eq!(parsed, manifest);
        assert_eq!(parsed.format_version(), 1);
        assert_eq!(parsed.info(), &info());
        assert_eq!(parsed.index_sha256(), INDEX_HASH);
        assert_eq!(parsed.blocks_sha256(), BLOCKS_HASH);
    }

    #[test]
    fn numbers_read_back_exactly() {
        // Numbers that need all 17 digits. A JSON parser that rounds
        // differently would return a neighbor of the first one.
        let numbers = [218_188.944_769_579_74, 0.1 + 0.2, 1.0 / 3.0, 5e-324, 1e300];
        let info = info()
            .with_settings(json!({"numbers": numbers}))
            .with_exploitability([1, 2, 3], numbers[2]);
        let manifest = Manifest::new(info, INDEX_HASH, BLOCKS_HASH).unwrap();
        let json = manifest.to_json().unwrap();
        assert_eq!(Manifest::from_json(&json), Ok(manifest));
    }

    #[test]
    fn json_with_spaces_and_another_order_is_read() {
        let json = format!(
            r#"{{
                "content": {{"blocks_sha256": "{BLOCKS_HASH}", "index_sha256": "{INDEX_HASH}"}},
                "origin": {{"job": "", "generated_by": "A"}},
                "license": "MIT",
                "exploitability": [],
                "settings": {{}},
                "generated": "2027-01-31",
                "solver_version": "1.2.3",
                "format_version": 1
            }}"#
        );
        let manifest = Manifest::from_json(json.as_bytes()).unwrap();
        assert_eq!(manifest.info().generated(), "2027-01-31");
        assert_eq!(manifest.info().job(), "");
        assert_eq!(manifest.info().exploitabilities().count(), 0);
    }

    #[test]
    fn an_incomplete_statement_is_rejected() {
        let check = |info: PackInfo| reason_of(Manifest::new(info, INDEX_HASH, BLOCKS_HASH));
        assert!(check(PackInfo::new("", "2026-12-23")).contains("solver version"));
        assert!(check(info().with_license("")).contains("license"));
        assert!(check(info().with_origin("", "job.json")).contains("origin"));
        assert!(check(info().with_settings(json!([1, 2]))).contains("settings"));
        assert!(check(info().with_exploitability([3, 3, 9], 0.1)).contains("flop"));
        assert!(check(info().with_exploitability([3, 4, 52], 0.1)).contains("flop"));
        for bad in [-0.1, f64::NAN, f64::INFINITY] {
            assert!(check(info().with_exploitability([3, 4, 9], bad)).contains("exploitability"));
        }
        for date in [
            "",
            "2026-13-01",
            "2026-00-10",
            "2026-12-32",
            "26-12-23",
            "2026/12/23",
            "2026-12-2x",
            // Days that the month does not have.
            "2026-02-31",
            "2026-02-29",
            "2026-04-31",
            "2100-02-29",
            "2026-06-00",
        ] {
            let reason = check(
                PackInfo::new("0.1.0", date)
                    .with_license("MIT")
                    .with_origin("A", ""),
            );
            assert!(reason.contains("date"), "{date}");
        }
        // The last days of months, with a leap day.
        for date in [
            "2026-02-28",
            "2028-02-29",
            "2000-02-29",
            "2026-04-30",
            "2026-12-31",
        ] {
            let info = PackInfo::new("0.1.0", date)
                .with_license("MIT")
                .with_origin("A", "");
            assert!(
                Manifest::new(info, INDEX_HASH, BLOCKS_HASH).is_ok(),
                "{date}"
            );
        }
        // The job may be empty.
        assert!(Manifest::new(info().with_origin("A", ""), INDEX_HASH, BLOCKS_HASH).is_ok());
        // Texts are bounded and have no control characters.
        let long = "x".repeat(1_001);
        let fits = "x".repeat(1_000);
        assert!(
            check(
                PackInfo::new(&long, "2026-12-23")
                    .with_license("MIT")
                    .with_origin("A", "")
            )
            .contains("solver version")
        );
        assert!(check(info().with_license(&long)).contains("license"));
        assert!(check(info().with_origin(&long, "")).contains("origin"));
        assert!(check(info().with_origin("A", &long)).contains("job"));
        assert!(check(info().with_license("MIT\u{1b}[2J")).contains("control"));
        assert!(check(info().with_origin("A\nB", "")).contains("control"));
        let info = info().with_license(&fits).with_origin(&fits, &fits);
        assert!(Manifest::new(info, INDEX_HASH, BLOCKS_HASH).is_ok());
    }

    #[test]
    fn invalid_hashes_are_rejected() {
        let upper = INDEX_HASH.to_uppercase();
        for hash in [
            "",
            "abc",
            &INDEX_HASH[1..],
            &upper,
            &format!("{}g", &INDEX_HASH[1..]),
        ] {
            assert!(reason_of(Manifest::new(info(), hash, BLOCKS_HASH)).contains("hash"));
            assert!(reason_of(Manifest::new(info(), INDEX_HASH, hash)).contains("hash"));
        }
    }

    #[test]
    fn invalid_json_is_rejected() {
        let manifest = Manifest::new(info(), INDEX_HASH, BLOCKS_HASH).unwrap();
        let json = String::from_utf8(manifest.to_json().unwrap()).unwrap();

        // Not JSON, a missing field, an unknown field and a wrong type.
        assert_ne!(reason_of(Manifest::from_json(b"not json")), "");
        assert_ne!(reason_of(Manifest::from_json(b"")), "");
        let missing = json.replace(r#""license":"CC-BY-4.0","#, "");
        assert!(reason_of(Manifest::from_json(missing.as_bytes())).contains("license"));
        let unknown = json.replace(r#""license""#, r#""extra":1,"license""#);
        assert!(reason_of(Manifest::from_json(unknown.as_bytes())).contains("extra"));
        let wrong = json.replace(r#""generated":"2026-12-23""#, r#""generated":20261223"#);
        assert_ne!(reason_of(Manifest::from_json(wrong.as_bytes())), "");

        // Valid JSON with invalid content.
        let twice = json.replace("[4,9,50]", "[0,21,46]");
        assert!(reason_of(Manifest::from_json(twice.as_bytes())).contains("two"));
        let date = json.replace("2026-12-23", "2026-12-40");
        assert!(reason_of(Manifest::from_json(date.as_bytes())).contains("date"));

        // A key twice in the settings, at any depth. The parser alone
        // would keep the last one.
        let settings = r#""settings":{"rake":0.05,"stack":100}"#;
        assert!(json.contains(settings));
        for twice in [
            r#""settings":{"rake":0.05,"stack":100,"rake":0.5}"#,
            r#""settings":{"rake":0.05,"stack":{"a":[1,{"b":1,"c":2,"b":1}]}}"#,
        ] {
            let json = json.replace(settings, twice);
            assert!(reason_of(Manifest::from_json(json.as_bytes())).contains("twice"));
        }
        // Settings of every JSON type are read as before.
        let mixed = r#""settings":{"a":[1,-2,0.5,1e300,"x",true,null,{"b":{}}],"rake":0.05}"#;
        let read = Manifest::from_json(json.replace(settings, mixed).as_bytes()).unwrap();
        assert_eq!(
            read.info().settings(),
            &json!({"a": [1, -2, 0.5, 1e300, "x", true, null, {"b": {}}], "rake": 0.05})
        );

        // Another format version.
        let later = json.replace(r#""format_version":1"#, r#""format_version":2"#);
        assert_eq!(
            Manifest::from_json(later.as_bytes()),
            Err(PackError::UnsupportedVersion(2))
        );
    }

    #[test]
    fn the_reason_of_an_error_is_bounded() {
        // A long unknown field name would be repeated in the message.
        let json = format!(r#"{{"{}":1}}"#, "x".repeat(500));
        let reason = reason_of(Manifest::from_json(json.as_bytes()));
        assert_eq!(reason.chars().count(), MAX_REASON_CHARS);
    }
}
