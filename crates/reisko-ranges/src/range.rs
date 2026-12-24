use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use reisko_cards::{Card, Rank, Suit};

use crate::{HandClass, HandKind};

/// A two-card hand.
///
/// Hands returned by this crate are in canonical order: the card with the
/// higher identifier comes first. Hands passed to this crate may be in either
/// order.
pub type Combo = [Card; 2];

/// The longest piece of rejected input that a [`RangeError`] keeps.
const MAX_ERROR_INPUT_CHARS: usize = 24;

/// The largest number of bytes of range notation that is read.
///
/// A range that lists each of the 1,326 hands with a weight of 17 digits,
/// which is what a 64-bit float prints at most, has about 33,000 bytes.
/// The limit is twice that.
const MAX_NOTATION_BYTES: usize = 65_536;

/// The longest token that can be valid, in bytes. `A5s-A2s` has 7.
const MAX_TOKEN_BYTES: usize = 8;

/// Weights are written in notation with this many units per 1.
const WEIGHT_SCALE: u32 = 10_000;

/// A set of two-card hands, each with a weight greater than 0 and at most 1.
///
/// # Notation
///
/// A range is written as tokens separated by commas or whitespace. Letters
/// are accepted in either case.
///
/// | Token     | Meaning                                         |
/// |-----------|-------------------------------------------------|
/// | `AA`      | a pair                                          |
/// | `TT+`     | pairs from tens up                              |
/// | `99-66`   | pairs between two ranks                         |
/// | `AKs`     | suited hands; `AKo` offsuit; `AK` both          |
/// | `A2s+`    | kickers from the given one up to below the ace  |
/// | `A5s-A2s` | kickers between two ranks with the same top card |
/// | `AsKs`    | one exact hand                                  |
/// | `random`  | all 1,326 hands; `any` is an alias              |
///
/// Any token may carry a weight from 0 to 1 after a colon: `KK:0.5` plays
/// each `KK` hand half the time. Later tokens override earlier ones for the
/// same hands, so `QQ+, KK:0.5` gives `KK` the weight 0.5 and `AKs, AsKs:0`
/// removes one hand. A weight of 0 removes hands.
///
/// A weight is written with a period. A comma always separates two tokens:
/// `AA:0,55` removes the aces and adds the fives, it does not give the aces
/// the weight 0.55. Notation of more than 65,536 bytes is not read.
///
/// [`Display`](fmt::Display) writes a canonical, compact notation that parses
/// back to the same range. It writes weights with up to four decimals, so a
/// range with finer weights does not round trip exactly. The empty range is
/// written as an empty string, which does not parse.
///
/// # Examples
///
/// ```
/// use reisko_ranges::HandRange;
///
/// let range: HandRange = "99-66, A5s-A2s, AKo:0.25".parse()?;
/// assert_eq!(range.len(), 24 + 16 + 12);
/// assert_eq!(range.total_weight(), 24.0 + 16.0 + 3.0);
/// assert_eq!(range.to_string(), "99-66, A5s-A2s, AKo:0.25");
/// # Ok::<(), reisko_ranges::RangeError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HandRange {
    /// Hands with a positive weight, canonical, highest first.
    combos: Vec<Combo>,
    /// The weight of each entry of `combos`, greater than 0 and at most 1.
    weights: Vec<f64>,
}

/// The error returned when range notation is invalid or a range cannot be
/// built from the given hands and weights.
///
/// Variants that carry text keep at most 24 characters of the rejected input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RangeError {
    /// The notation contains no tokens.
    #[error("range is empty")]
    Empty,
    /// A token is not valid range notation.
    #[error("cannot parse range token {0:?}")]
    InvalidToken(String),
    /// A weight is not a number from 0 to 1.
    #[error("weight {0:?} must be a number from 0 to 1")]
    InvalidWeight(String),
    /// A hand contains the same card twice.
    #[error("duplicate card in hand: {0}")]
    DuplicateCard(Card),
    /// A pair carries a suited or offsuit suffix.
    #[error("{0:?}: pairs take no s or o suffix")]
    PairSuffix(String),
    /// The two ends of a span do not fit together.
    #[error("{0:?}: both ends need the same top card and the same suffix")]
    MismatchedSpan(String),
    /// The notation is longer than 65,536 bytes.
    #[error("range notation is longer than 65,536 bytes")]
    TooLong,
}

fn clip(input: &str) -> String {
    input.chars().take(MAX_ERROR_INPUT_CHARS).collect()
}

fn canonical(combo: Combo) -> Combo {
    if combo[0] > combo[1] {
        combo
    } else {
        [combo[1], combo[0]]
    }
}

fn valid_weight(weight: f64) -> bool {
    (0.0..=1.0).contains(&weight)
}

impl HandRange {
    /// Returns the range without any hands.
    #[must_use]
    pub fn empty() -> HandRange {
        HandRange::default()
    }

    /// Returns the range of all 1,326 hands, each with weight 1.
    #[must_use]
    pub fn full() -> HandRange {
        HandRange::from_entries(all_combos().into_iter().map(|combo| (combo, 1.0)))
    }

    /// Returns the range that holds one hand with weight 1.
    ///
    /// # Errors
    ///
    /// Returns [`RangeError::DuplicateCard`] if the two cards are the same.
    pub fn from_cards(cards: Combo) -> Result<HandRange, RangeError> {
        HandRange::from_weights([(cards, 1.0)])
    }

    /// Builds a range from hands and their weights. Later entries override
    /// earlier ones for the same hand. A weight of 0 removes the hand.
    ///
    /// # Errors
    ///
    /// Returns [`RangeError::DuplicateCard`] if a hand has the same card
    /// twice, and [`RangeError::InvalidWeight`] if a weight is not a number
    /// from 0 to 1.
    pub fn from_weights(
        entries: impl IntoIterator<Item = (Combo, f64)>,
    ) -> Result<HandRange, RangeError> {
        let mut by_combo = BTreeMap::new();
        for (combo, weight) in entries {
            if combo[0] == combo[1] {
                return Err(RangeError::DuplicateCard(combo[0]));
            }
            if !valid_weight(weight) {
                return Err(RangeError::InvalidWeight(clip(&weight.to_string())));
            }
            by_combo.insert(canonical(combo), weight);
        }
        Ok(HandRange::from_map(by_combo))
    }

    fn from_entries(entries: impl IntoIterator<Item = (Combo, f64)>) -> HandRange {
        HandRange::from_map(
            entries
                .into_iter()
                .map(|(combo, weight)| (canonical(combo), weight))
                .collect(),
        )
    }

    fn from_map(by_combo: BTreeMap<Combo, f64>) -> HandRange {
        let (combos, weights) = by_combo
            .into_iter()
            .rev()
            .filter(|&(_, weight)| weight > 0.0)
            .unzip();
        HandRange { combos, weights }
    }

    /// Returns the hands with a positive weight, highest first.
    #[must_use]
    pub fn combos(&self) -> &[Combo] {
        &self.combos
    }

    /// Returns the weights of the hands, in the order of
    /// [`HandRange::combos`].
    #[must_use]
    pub fn weights(&self) -> &[f64] {
        &self.weights
    }

    /// Returns the hands together with their weights, highest hand first.
    pub fn iter(&self) -> impl Iterator<Item = (Combo, f64)> + '_ {
        self.combos
            .iter()
            .copied()
            .zip(self.weights.iter().copied())
    }

    /// Returns the weight of a hand, or 0 if the hand is not in the range.
    #[must_use]
    pub fn weight(&self, cards: Combo) -> f64 {
        let combo = canonical(cards);
        // The hands are sorted from high to low.
        self.combos
            .binary_search_by(|probe| combo.cmp(probe))
            .ok()
            .and_then(|index| self.weights.get(index).copied())
            .unwrap_or(0.0)
    }

    /// Returns the mean weight of the hands of a class, counting hands that
    /// are not in the range as 0.
    #[must_use]
    pub fn class_weight(&self, class: HandClass) -> f64 {
        let combos = class.combos();
        let total: f64 = combos.iter().map(|&combo| self.weight(combo)).sum();
        match class.kind() {
            HandKind::Pair => total / 6.0,
            HandKind::Suited => total / 4.0,
            HandKind::Offsuit => total / 12.0,
        }
    }

    /// Returns the number of hands with a positive weight.
    #[must_use]
    pub fn len(&self) -> usize {
        self.combos.len()
    }

    /// Returns `true` if the range holds no hands.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.combos.is_empty()
    }

    /// Returns the sum of the weights, the effective number of hands.
    #[must_use]
    pub fn total_weight(&self) -> f64 {
        self.weights.iter().sum()
    }

    /// Returns `true` if any hand has a weight below 1.
    #[must_use]
    pub fn is_weighted(&self) -> bool {
        self.weights.iter().any(|&weight| weight < 1.0)
    }

    /// Returns `true` if the hand is in the range.
    #[must_use]
    pub fn contains(&self, cards: Combo) -> bool {
        self.weight(cards) > 0.0
    }

    /// Returns the range without the hands that use any of the given cards.
    /// The weights of the remaining hands are kept.
    ///
    /// This is card removal: known cards, such as the board or another
    /// player's hand, block the hands that contain them.
    #[must_use]
    pub fn without(&self, cards: &[Card]) -> HandRange {
        let blocked = cards.iter().fold(0u64, |mask, card| mask | card.mask());
        let (combos, weights) = self
            .iter()
            .filter(|([a, b], _)| blocked & (a.mask() | b.mask()) == 0)
            .unzip();
        HandRange { combos, weights }
    }

    /// Returns the classes that have at least one hand in the range, in the
    /// order of their highest hand.
    #[must_use]
    pub fn hand_classes(&self) -> Vec<HandClass> {
        let mut classes: Vec<HandClass> = Vec::new();
        for &combo in &self.combos {
            let class = HandClass::of(combo);
            if !classes.contains(&class) {
                classes.push(class);
            }
        }
        classes
    }
}

impl FromStr for HandRange {
    type Err = RangeError;

    /// Parses range notation. See [`HandRange`] for the notation.
    fn from_str(notation: &str) -> Result<HandRange, RangeError> {
        if notation.len() > MAX_NOTATION_BYTES {
            return Err(RangeError::TooLong);
        }
        let mut by_combo = BTreeMap::new();
        // The weight of the last token for all hands. Such a token
        // overrides everything before it, so the hands are filled in once
        // at the end and not once per token.
        let mut all_hands = None;
        let mut tokens = 0usize;
        for token in notation
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|token| !token.is_empty())
        {
            tokens += 1;
            let (body, weight) = split_weight(token)?;
            if is_all_hands(body) {
                by_combo.clear();
                all_hands = Some(weight);
                continue;
            }
            for combo in expand(body)? {
                by_combo.insert(canonical(combo), weight);
            }
        }
        if tokens == 0 {
            return Err(RangeError::Empty);
        }
        if let Some(weight) = all_hands {
            for combo in all_combos() {
                by_combo.entry(canonical(combo)).or_insert(weight);
            }
        }
        Ok(HandRange::from_map(by_combo))
    }
}

/// Splits `AKs:0.5` into `("AKs", 0.5)`. A token without a weight has
/// weight 1.
fn split_weight(token: &str) -> Result<(&str, f64), RangeError> {
    let Some((body, weight)) = token.split_once(':') else {
        return Ok((token, 1.0));
    };
    match weight.parse::<f64>() {
        Ok(value) if valid_weight(value) => Ok((body, value)),
        _ => Err(RangeError::InvalidWeight(clip(weight))),
    }
}

/// The suffix of a class token.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Suffix {
    Suited,
    Offsuit,
}

/// Two ranks and an optional suffix, such as `AK` or `AKs`.
type Spec = (Rank, Rank, Option<Suffix>);

fn parse_spec(chars: &[char]) -> Option<(Spec, &[char])> {
    let (&first, rest) = chars.split_first()?;
    let (&second, rest) = rest.split_first()?;
    let first = Rank::from_char(first)?;
    let second = Rank::from_char(second)?;
    match rest.split_first() {
        Some((&('s' | 'S'), rest)) => Some(((first, second, Some(Suffix::Suited)), rest)),
        Some((&('o' | 'O'), rest)) => Some(((first, second, Some(Suffix::Offsuit)), rest)),
        _ => Some(((first, second, None), rest)),
    }
}

fn parse_card(rank: char, suit: char) -> Option<Card> {
    Some(Card::new(Rank::from_char(rank)?, Suit::from_char(suit)?))
}

/// Returns the ranks from `from` to `to`, both included.
fn ranks_between(from: Rank, to: Rank) -> impl Iterator<Item = Rank> {
    Rank::ALL
        .into_iter()
        .filter(move |&rank| from <= rank && rank <= to)
}

fn all_combos() -> Vec<Combo> {
    HandClass::all()
        .into_iter()
        .flat_map(HandClass::combos)
        .collect()
}

fn pair_combos(rank: Rank) -> Vec<Combo> {
    HandClass::new(rank, rank, HandKind::Pair).map_or_else(Vec::new, HandClass::combos)
}

fn class_combos(high: Rank, low: Rank, suffix: Option<Suffix>) -> Vec<Combo> {
    let kinds: &[HandKind] = match suffix {
        Some(Suffix::Suited) => &[HandKind::Suited],
        Some(Suffix::Offsuit) => &[HandKind::Offsuit],
        None => &[HandKind::Suited, HandKind::Offsuit],
    };
    kinds
        .iter()
        .filter_map(|&kind| HandClass::new(high, low, kind))
        .flat_map(HandClass::combos)
        .collect()
}

/// Expands one token without its weight into the hands it stands for.
/// Returns `true` for the tokens that stand for all 1,326 hands.
fn is_all_hands(token: &str) -> bool {
    token.eq_ignore_ascii_case("random") || token.eq_ignore_ascii_case("any")
}

fn expand(token: &str) -> Result<Vec<Combo>, RangeError> {
    let invalid = || RangeError::InvalidToken(clip(token));
    if token.len() > MAX_TOKEN_BYTES {
        return Err(invalid());
    }
    if is_all_hands(token) {
        return Ok(all_combos());
    }
    let chars: Vec<char> = token.chars().collect();

    // One exact hand, such as AsKs.
    if let [rank_a, suit_a, rank_b, suit_b] = chars[..]
        && let (Some(a), Some(b)) = (parse_card(rank_a, suit_a), parse_card(rank_b, suit_b))
    {
        if a == b {
            return Err(RangeError::DuplicateCard(a));
        }
        return Ok(vec![[a, b]]);
    }

    let ((first, second, suffix), rest) = parse_spec(&chars).ok_or_else(invalid)?;
    let (plus, tail): (bool, Option<Spec>) = match rest {
        [] => (false, None),
        ['+'] => (true, None),
        ['-', more @ ..] => match parse_spec(more) {
            Some((spec, [])) => (false, Some(spec)),
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };

    if first == second {
        if suffix.is_some() {
            return Err(RangeError::PairSuffix(clip(token)));
        }
        return match (plus, tail) {
            (true, _) => Ok(ranks_between(first, Rank::Ace)
                .flat_map(pair_combos)
                .collect()),
            (false, Some((tail_first, tail_second, None))) if tail_first == tail_second => {
                Ok(ranks_between(first.min(tail_first), first.max(tail_first))
                    .flat_map(pair_combos)
                    .collect())
            }
            (false, Some(_)) => Err(invalid()),
            (false, None) => Ok(pair_combos(first)),
        };
    }

    let (high, low) = (first.max(second), first.min(second));
    match (plus, tail) {
        (true, _) => Ok(ranks_between(low, high)
            .filter(|&kicker| kicker < high)
            .flat_map(|kicker| class_combos(high, kicker, suffix))
            .collect()),
        (false, Some((tail_first, tail_second, tail_suffix))) => {
            let (tail_high, tail_low) = (tail_first.max(tail_second), tail_first.min(tail_second));
            if tail_first == tail_second || tail_high != high || tail_suffix != suffix {
                return Err(RangeError::MismatchedSpan(clip(token)));
            }
            Ok(ranks_between(low.min(tail_low), low.max(tail_low))
                .flat_map(|kicker| class_combos(high, kicker, suffix))
                .collect())
        }
        (false, None) => Ok(class_combos(high, low, suffix)),
    }
}

/// Returns a weight in units of 1 / [`WEIGHT_SCALE`], rounded.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to the range from 0 to WEIGHT_SCALE first"
)]
fn weight_key(weight: f64) -> u32 {
    let scaled = (weight * f64::from(WEIGHT_SCALE)).round();
    scaled.clamp(0.0, f64::from(WEIGHT_SCALE)) as u32
}

/// Returns the notation suffix of a weight key, such as `:0.5`. A weight of 1
/// has no suffix.
fn weight_suffix(key: u32) -> String {
    if key >= WEIGHT_SCALE {
        return String::new();
    }
    let text = format!("{:.4}", f64::from(key) / f64::from(WEIGHT_SCALE));
    format!(":{}", text.trim_end_matches('0').trim_end_matches('.'))
}

/// Splits values that are sorted from high to low into runs of consecutive
/// ranks.
fn runs(sorted_desc: &[Rank]) -> Vec<&[Rank]> {
    sorted_desc
        .chunk_by(|higher, lower| higher.index() == lower.index() + 1)
        .collect()
}

/// Merges whole classes into the shortest standard tokens.
fn compress(classes: &[HandClass]) -> Vec<String> {
    let mut tokens = Vec::new();

    let mut pairs: Vec<Rank> = classes
        .iter()
        .filter(|class| class.kind() == HandKind::Pair)
        .map(|class| class.high())
        .collect();
    pairs.sort_unstable_by(|a, b| b.cmp(a));
    for run in runs(&pairs) {
        if let (Some(&top), Some(&bottom)) = (run.first(), run.last()) {
            tokens.push(if run.len() == 1 {
                format!("{top}{top}")
            } else if top == Rank::Ace {
                format!("{bottom}{bottom}+")
            } else {
                format!("{top}{top}-{bottom}{bottom}")
            });
        }
    }

    for (kind, suffix) in [(HandKind::Suited, 's'), (HandKind::Offsuit, 'o')] {
        for high in Rank::ALL.into_iter().rev() {
            let mut kickers: Vec<Rank> = classes
                .iter()
                .filter(|class| class.kind() == kind && class.high() == high)
                .map(|class| class.low())
                .collect();
            kickers.sort_unstable_by(|a, b| b.cmp(a));
            for run in runs(&kickers) {
                if let (Some(&top), Some(&bottom)) = (run.first(), run.last()) {
                    tokens.push(if run.len() == 1 {
                        format!("{high}{top}{suffix}")
                    } else if top.index() + 1 == high.index() {
                        format!("{high}{bottom}{suffix}+")
                    } else {
                        format!("{high}{top}{suffix}-{high}{bottom}{suffix}")
                    });
                }
            }
        }
    }
    tokens
}

/// Writes the canonical notation.
///
/// Whole classes with one weight are merged into tokens such as `TT+`,
/// `99-66`, `ATs+` and `A5s-A2s`, grouped by weight with the heaviest group
/// first. Classes with mixed weights are listed hand by hand. Weights are
/// written with up to four decimals, and hands whose weight rounds to 0 are
/// left out.
impl fmt::Display for HandRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut uniform: BTreeMap<u32, Vec<HandClass>> = BTreeMap::new();
        let mut partial: Vec<String> = Vec::new();
        for class in HandClass::all() {
            let mut listed: Vec<(Combo, u32)> = class
                .combos()
                .into_iter()
                .map(|combo| (combo, weight_key(self.weight(combo))))
                .collect();
            let Some(&(_, first_key)) = listed.first() else {
                continue;
            };
            if listed.iter().all(|&(_, key)| key == first_key) {
                if first_key > 0 {
                    uniform.entry(first_key).or_default().push(class);
                }
            } else {
                // Highest hand first, like `combos`.
                listed.sort_by_key(|&(combo, _)| std::cmp::Reverse(combo));
                for ([a, b], key) in listed {
                    if key > 0 {
                        partial.push(format!("{a}{b}{}", weight_suffix(key)));
                    }
                }
            }
        }

        let mut tokens: Vec<String> = Vec::new();
        for (&key, classes) in uniform.iter().rev() {
            let suffix = weight_suffix(key);
            tokens.extend(
                compress(classes)
                    .into_iter()
                    .map(|token| format!("{token}{suffix}")),
            );
        }
        tokens.extend(partial);
        f.write_str(&tokens.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(notation: &str) -> HandRange {
        notation.parse().unwrap()
    }

    fn size(notation: &str) -> usize {
        range(notation).len()
    }

    fn hand(codes: &str) -> Combo {
        Card::parse_list(codes).unwrap().try_into().unwrap()
    }

    #[test]
    fn combo_counts_for_standard_notation() {
        let cases = [
            ("AA", 6),
            ("AKs", 4),
            ("AKo", 12),
            ("AK", 16),
            ("KA", 16),
            ("TT+", 30),
            ("22+", 78),
            ("AA+", 6),
            ("99-66", 24),
            ("66-99", 24),
            ("A2s+", 48),
            ("AKs+", 4),
            ("KTo+", 36),
            ("K9+", 64),
            ("A5s-A2s", 16),
            ("A2s-A5s", 16),
            ("AsKs", 1),
            ("KsAs", 1),
            ("random", 1326),
            ("any", 1326),
        ];
        for (notation, expected) in cases {
            assert_eq!(size(notation), expected, "{notation}");
        }
    }

    #[test]
    fn combines_tokens_and_removes_duplicates() {
        assert_eq!(size("AA, AKs AKo"), 22);
        assert_eq!(size("AKs, AKs, AsKs"), 4);
        assert_eq!(size(" AA ,,\tAKs\n"), 10);
        assert_eq!(range("AA,  AKs").to_string(), "AA, AKs");
    }

    #[test]
    fn case_insensitive() {
        assert_eq!(size("aks"), 4);
        assert_eq!(size("tt+"), 30);
        assert_eq!(size("AKS-AQS"), 8);
        assert_eq!(size("RANDOM"), 1326);
        assert_eq!(range("askS"), range("AsKs"));
    }

    #[test]
    fn rejects_invalid_notation() {
        for notation in [
            "AAs",
            "AX",
            "AK+-",
            "AsAs",
            "12",
            "AK-",
            "AA:",
            "AA:1.5",
            "AA:-1",
            "AA:x",
            "AA:NaN",
            "AA:inf",
            "AA:0.5:0.5",
            "AKs-AQo",
            "AKs-KQs",
            "AKs-AA",
            "AA-AKs",
            "TT++",
            "A",
            "AKss",
            "randomly",
            ":0.5",
        ] {
            assert!(notation.parse::<HandRange>().is_err(), "{notation}");
        }
    }

    #[test]
    fn reports_the_kind_of_error() {
        let error = |notation: &str| notation.parse::<HandRange>().unwrap_err();
        assert_eq!(error(""), RangeError::Empty);
        assert_eq!(error(" , "), RangeError::Empty);
        assert_eq!(error("AA, AX"), RangeError::InvalidToken("AX".into()));
        assert_eq!(error("AA:1.5"), RangeError::InvalidWeight("1.5".into()));
        assert_eq!(error("AsAs"), RangeError::DuplicateCard(hand("AsKs")[0]));
        assert_eq!(error("AAs"), RangeError::PairSuffix("AAs".into()));
        assert_eq!(
            error("AKs-QJs"),
            RangeError::MismatchedSpan("AKs-QJs".into())
        );
        assert_eq!(
            error("AA, AX").to_string(),
            "cannot parse range token \"AX\""
        );
    }

    #[test]
    fn errors_keep_a_bounded_part_of_the_input() {
        let long = "x".repeat(10_000);
        assert_eq!(
            long.parse::<HandRange>(),
            Err(RangeError::InvalidToken("x".repeat(MAX_ERROR_INPUT_CHARS)))
        );
        let weight = format!("AA:{}", "9".repeat(10_000));
        assert_eq!(
            weight.parse::<HandRange>(),
            Err(RangeError::InvalidWeight("9".repeat(MAX_ERROR_INPUT_CHARS)))
        );
        // Notation up to the largest length is read, and one byte more is
        // not.
        let longest = "any,".repeat(MAX_NOTATION_BYTES / 4);
        assert_eq!(longest.len(), MAX_NOTATION_BYTES);
        assert_eq!(
            longest.parse::<HandRange>().map(|range| range.len()),
            Ok(1_326)
        );
        assert_eq!(
            format!("{longest} ").parse::<HandRange>(),
            Err(RangeError::TooLong)
        );
        // Every hand with the longest weight that a float prints fits.
        let listed: Vec<String> = HandRange::full()
            .iter()
            .map(|(hand, _)| format!("{}{}:0.33333333333333331", hand[0], hand[1]))
            .collect();
        let listed = listed.join(", ");
        assert!(listed.len() > 33_000 && listed.len() < MAX_NOTATION_BYTES);
        assert_eq!(
            listed.parse::<HandRange>().map(|range| range.len()),
            Ok(1_326)
        );
        // A token for all hands overrides what came before it and is
        // overridden by what comes after it, wherever it stands.
        for (notation, expected) in [
            ("AA:0.5, any", "random"),
            ("any, AA:0.5", "any, AA:0.5"),
            ("any:0.5, KK, random:0.25, AA", "random:0.25, AA"),
            ("any, any:0", "AA:0"),
        ] {
            let found = notation.parse::<HandRange>();
            if expected == "AA:0" {
                assert_eq!(found.map(|range| range.len()), Ok(0), "{notation}");
            } else {
                assert_eq!(found, expected.parse::<HandRange>(), "{notation}");
            }
        }
        // A comma separates tokens, also after a weight.
        assert_eq!(
            "AA:0,55"
                .parse::<HandRange>()
                .map(|range| range.to_string()),
            Ok("55".to_owned())
        );
    }

    #[test]
    fn a_long_input_stays_within_1326_hands() {
        let notation = "random, ".repeat(2_000);
        assert_eq!(size(&notation), 1326);
    }

    #[test]
    fn without_removes_blocked_combos() {
        let blocked = range("KK").without(&Card::parse_list("Kd").unwrap());
        assert_eq!(blocked.len(), 3);
        assert!(!blocked.contains(hand("KdKh")));
        assert!(blocked.contains(hand("KsKh")));
        assert_eq!(range("KK").without(&[]), range("KK"));
    }

    #[test]
    fn from_cards_is_a_single_canonical_combo() {
        let cards = hand("KhAh");
        let single = HandRange::from_cards(cards).unwrap();
        assert_eq!(single.len(), 1);
        assert_eq!(single.to_string(), "AhKh");
        assert_eq!(single.combos(), [hand("AhKh")]);
        assert!(single.contains(cards));
        assert!(single.contains(hand("AhKh")));
        assert_eq!(single, range("AhKh"));
        let ace = cards[1];
        assert_eq!(
            HandRange::from_cards([ace, ace]),
            Err(RangeError::DuplicateCard(ace))
        );
    }

    #[test]
    fn hand_classes() {
        let mut labels: Vec<String> = range("ATs+")
            .hand_classes()
            .iter()
            .map(ToString::to_string)
            .collect();
        labels.sort();
        assert_eq!(labels, ["AJs", "AKs", "AQs", "ATs"]);
    }

    #[test]
    fn weights_override_and_zero_removes() {
        let weighted = range("QQ+, KK:0.5");
        assert_eq!(weighted.len(), 18);
        assert!((weighted.total_weight() - 15.0).abs() < 1e-12);
        assert!(weighted.is_weighted());
        assert!((weighted.weight(hand("KhKd")) - 0.5).abs() < 1e-12);
        assert!((weighted.weight(hand("KdKh")) - 0.5).abs() < 1e-12);
        assert!((weighted.weight(hand("AsAh")) - 1.0).abs() < 1e-12);
        assert!(weighted.weight(hand("JsJh")).abs() < 1e-12);

        let removed = range("AKs, AsKs:0");
        assert_eq!(removed.len(), 3);
        assert!(!removed.contains(hand("AsKs")));
        assert!(!range("AA").is_weighted());
        assert!(range("AA:0").is_empty());
    }

    #[test]
    fn class_weight_is_the_mean_over_the_class() {
        let weighted = range("AA, KK:0.5, AKs, AsKs:0");
        let class = |label: &str| label.parse::<HandClass>().unwrap();
        assert!((weighted.class_weight(class("AA")) - 1.0).abs() < 1e-12);
        assert!((weighted.class_weight(class("KK")) - 0.5).abs() < 1e-12);
        assert!((weighted.class_weight(class("AKs")) - 0.75).abs() < 1e-12);
        assert!(weighted.class_weight(class("AKo")).abs() < 1e-12);
    }

    #[test]
    fn without_keeps_weights() {
        let blocked = range("KK:0.25").without(&Card::parse_list("Kd").unwrap());
        assert_eq!(blocked.len(), 3);
        assert!((blocked.total_weight() - 0.75).abs() < 1e-12);
    }

    #[test]
    fn combos_are_sorted_from_high_to_low() {
        let full = HandRange::full();
        assert_eq!(full.len(), 1326);
        assert!(full.combos().windows(2).all(|pair| pair[0] > pair[1]));
        assert!(full.combos().iter().all(|combo| combo[0] > combo[1]));
        assert_eq!(full.combos()[0], hand("AsAh"));
        assert_eq!(full, range("random"));
        assert!((full.total_weight() - 1326.0).abs() < 1e-9);
        assert!(HandRange::empty().is_empty());
        assert_eq!(HandRange::default(), HandRange::empty());
    }

    #[test]
    fn canonical_notation_is_compact() {
        let cases = [
            ("AA,KK,QQ,JJ,TT", "TT+"),
            ("99,88,77,66", "99-66"),
            ("AA, 55", "AA, 55"),
            ("AKs,AQs,AJs,ATs", "ATs+"),
            ("A5s,A4s,A3s,A2s", "A5s-A2s"),
            ("KQo, KJo, K9o", "KJo+, K9o"),
            ("AK", "AKs, AKo"),
            (
                "QQ+, AKs, KK:0.5, AKo:0.25",
                "AA, QQ, AKs, KK:0.5, AKo:0.25",
            ),
            ("AKs, AsKs:0.5", "AsKs:0.5, AhKh, AdKd, AcKc"),
            ("22:0.3333", "22:0.3333"),
            (
                "random",
                "22+, A2s+, K2s+, Q2s+, J2s+, T2s+, 92s+, 82s+, 72s+, 62s+, 52s+, 42s+, 32s, \
                 A2o+, K2o+, Q2o+, J2o+, T2o+, 92o+, 82o+, 72o+, 62o+, 52o+, 42o+, 32o",
            ),
        ];
        for (input, expected) in cases {
            let parsed = range(input);
            assert_eq!(parsed.to_string(), expected, "{input}");
            assert_eq!(range(expected), parsed, "{expected} round-trips");
        }
        assert_eq!(HandRange::empty().to_string(), "");
    }

    #[test]
    fn weights_below_the_notation_precision_are_left_out() {
        let tiny =
            HandRange::from_weights([(hand("AsAh"), 0.000_01), (hand("KsKh"), 0.5)]).unwrap();
        assert_eq!(tiny.len(), 2);
        assert_eq!(tiny.to_string(), "KsKh:0.5");
    }

    #[test]
    fn from_weights_validates_its_input() {
        let combos = "AA".parse::<HandClass>().unwrap().combos();
        let half = HandRange::from_weights(combos.iter().map(|&combo| (combo, 0.5))).unwrap();
        assert_eq!(half.to_string(), "AA:0.5");
        assert_eq!(
            HandRange::from_weights([(combos[0], 1.5)]),
            Err(RangeError::InvalidWeight("1.5".into()))
        );
        assert!(HandRange::from_weights([(combos[0], f64::NAN)]).is_err());
        assert!(HandRange::from_weights([(combos[0], -0.1)]).is_err());
        let ace = combos[0][0];
        assert_eq!(
            HandRange::from_weights([([ace, ace], 1.0)]),
            Err(RangeError::DuplicateCard(ace))
        );
        // Later entries override earlier ones, in either card order.
        let [a, b] = combos[0];
        let overridden = HandRange::from_weights([([a, b], 1.0), ([b, a], 0.25)]).unwrap();
        assert_eq!(overridden.len(), 1);
        assert!((overridden.weight([a, b]) - 0.25).abs() < 1e-12);
    }
}
