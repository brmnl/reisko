//! Quantization of frequencies and values to 8 or 16 bits.

/// How far the frequencies of a hand may be from summing to one before they
/// are rejected.
const SUM_TOLERANCE: f64 = 1e-6;

/// The bytes of the offset and the scale at the start of a block of values.
const VALUE_HEADER: usize = 2 * size_of::<f64>();

/// The number of bits that one stored number takes.
///
/// # Examples
///
/// ```
/// use reisko_store::Precision;
///
/// assert_eq!(Precision::Bits8.bytes(), 1);
/// assert_eq!(Precision::Bits16.bytes(), 2);
///
/// // Frequencies of three actions are within 2/3 of a step of 1/256.
/// let error = Precision::Bits8.frequency_error(3);
/// assert!((error - 2.0 / 3.0 / 256.0).abs() < 1e-15);
///
/// // Values are within half a step of the 255 steps of their range.
/// assert_eq!(Precision::Bits8.value_error(), 0.5 / 255.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Precision {
    /// One byte per number.
    Bits8,
    /// Two bytes per number, in little-endian byte order.
    Bits16,
}

impl Precision {
    /// Returns the number of bytes of one stored number: 1 or 2.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Precision::Bits8 => 1,
            Precision::Bits16 => 2,
        }
    }

    /// Returns the largest stored number: 255 or 65,535.
    #[must_use]
    pub const fn max(self) -> u32 {
        match self {
            Precision::Bits8 => 0xFF,
            Precision::Bits16 => 0xFFFF,
        }
    }

    /// Returns the largest error of a decoded frequency, as an absolute
    /// difference to the frequency that was encoded.
    ///
    /// A frequency is stored as a whole number of steps of `1 / N`, where
    /// `N` is 256 for 8 bits and 65,536 for 16 bits. With `k` actions the
    /// error of each frequency is at most
    ///
    /// ```text
    /// (1 - 1 / k) / N
    /// ```
    ///
    /// which is less than one step. For three actions that is about 0.0026
    /// with 8 bits and 0.00001 with 16 bits. See [`encode_frequencies`] for
    /// the rounding rule behind the bound.
    ///
    /// The bound is for frequencies that sum to one, in exact arithmetic.
    /// Two things add a little to it. The computation rounds: three equal
    /// frequencies at 8 bits come out a few parts in a thousand trillion
    /// above the bound. And frequencies whose sum is off by up to the
    /// accepted millionth are divided by their sum first, so against such
    /// an input the error can be larger by up to a millionth of the
    /// frequency. Compare with a tolerance for both.
    ///
    /// [`encode_frequencies`]: crate::encode_frequencies
    #[must_use]
    pub fn frequency_error(self, actions: usize) -> f64 {
        if actions == 0 {
            return 0.0;
        }
        let actions = f64::from(u32::try_from(actions).unwrap_or(u32::MAX));
        (1.0 - 1.0 / actions) / self.frequency_steps()
    }

    /// Returns the largest error of a decoded value, as a share of the
    /// range of its block: the largest value of the block less the smallest.
    ///
    /// A value is stored as one of `M + 1` evenly spaced levels from the
    /// smallest to the largest value of the block, where `M` is 255 for 8
    /// bits and 65,535 for 16 bits. The error of each value is at most half
    /// of the distance between two levels:
    ///
    /// ```text
    /// (largest - smallest) / (2 * M)
    /// ```
    ///
    /// This function returns `1 / (2 * M)`: about 0.002 with 8 bits and
    /// 0.0000076 with 16 bits.
    #[must_use]
    pub fn value_error(self) -> f64 {
        0.5 / f64::from(self.max())
    }

    /// Returns the number of steps that the frequencies of a hand sum to:
    /// 256 or 65,536.
    fn frequency_steps(self) -> f64 {
        f64::from(self.max()) + 1.0
    }

    /// Reads the stored numbers of a slice of bytes, low byte first.
    fn read(self, bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
        bytes.chunks_exact(self.bytes()).map(|number| {
            number
                .iter()
                .rev()
                .fold(0, |number, &byte| (number << 8) | u32::from(byte))
        })
    }

    /// Appends a number to a list of bytes. The number is at most
    /// [`Precision::max`].
    fn write(self, number: u32, bytes: &mut Vec<u8>) {
        let [low, high, ..] = number.to_le_bytes();
        bytes.push(low);
        if self == Precision::Bits16 {
            bytes.push(high);
        }
    }
}

/// The error returned when numbers cannot be encoded or bytes cannot be
/// decoded.
///
/// Hands and values are identified by their position in the input, starting
/// at 0.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum QuantizeError {
    /// The number of actions is 0.
    #[error("a decision needs at least one action")]
    NoActions,
    /// The input is not a whole number of hands: its length is not a
    /// multiple of the number of actions, or of the bytes that the actions
    /// of one hand take.
    #[error("the length {length} is not a multiple of {unit}")]
    PartialHand {
        /// The length of the input.
        length: usize,
        /// The length of one hand.
        unit: usize,
    },
    /// A frequency of a hand is negative or not a finite number.
    #[error("hand {0} has a frequency that is negative or not finite")]
    InvalidFrequency(usize),
    /// The frequencies of a hand do not sum to one.
    #[error("the frequencies of hand {0} do not sum to one")]
    NotNormalized(usize),
    /// A value is not a finite number.
    #[error("value {0} is not a finite number")]
    InvalidValue(usize),
    /// The largest value of a block less the smallest is not a finite
    /// number.
    #[error("the range of the values is too large")]
    RangeTooLarge,
    /// The stored numbers of a hand are not a valid encoding of
    /// frequencies.
    #[error("the stored frequencies of hand {0} do not sum to one")]
    InvalidSteps(usize),
    /// A block of values is shorter than its offset and scale, or is not a
    /// whole number of values after them.
    #[error("a block of values cannot have {0} bytes")]
    InvalidLength(usize),
    /// The offset or the scale of a block of values is not a finite number,
    /// the scale is negative, or the largest level is not finite.
    #[error("the offset or the scale of the values is invalid")]
    InvalidScale,
}

/// Encodes the action frequencies of the hands of a decision.
///
/// `frequencies` holds the frequencies hand by hand: `actions` numbers for
/// the first hand, then `actions` numbers for the second, and so on. The
/// frequencies of a hand must not be negative and must sum to one within
/// 0.000001. They are divided by their sum before they are stored.
///
/// The result holds one stored number per frequency, in the same order, of
/// one or two bytes as the precision says.
///
/// # Encoding
///
/// The frequencies of a hand are stored as whole numbers of steps of
/// `1 / N` that sum to `N`, where `N` is 256 for 8 bits and 65,536 for 16
/// bits. Because `N` is a power of two, every decoded frequency is an exact
/// binary fraction, and the decoded frequencies of a hand sum to one
/// exactly, in any order of addition.
///
/// The steps are assigned by the largest remainder method. Each frequency
/// times `N` is rounded down. The steps that are then missing to `N` go to
/// the frequencies with the largest remainders, one each. Equal remainders
/// are served in the order of the actions. A frequency of 0 always stays 0.
/// The error of every frequency is at most
/// [`Precision::frequency_error`].
///
/// A stored number can be at most `N - 1`. A hand that always takes one
/// action would need `N` steps for it. Such a hand is stored as `N - 1`
/// steps for that action and 0 for the others, and this is the only case in
/// which the stored numbers of a hand sum to `N - 1`.
///
/// # Errors
///
/// Returns a [`QuantizeError`] if `actions` is 0, if the input is not a
/// whole number of hands, if a frequency is negative, infinite or not a
/// number, or if the frequencies of a hand do not sum to one.
///
/// # Examples
///
/// ```
/// use reisko_store::{Precision, encode_frequencies};
///
/// // 0.7, 0.2 and 0.1 times 256 are 179.2, 51.2 and 25.6. Rounded down
/// // they sum to 255, and the last step goes to the remainder of 0.6.
/// let bytes = encode_frequencies(&[0.7, 0.2, 0.1], 3, Precision::Bits8)?;
/// assert_eq!(bytes, [179, 51, 26]);
///
/// // A hand that always takes the second action.
/// let bytes = encode_frequencies(&[0.0, 1.0], 2, Precision::Bits8)?;
/// assert_eq!(bytes, [0, 255]);
/// # Ok::<(), reisko_store::QuantizeError>(())
/// ```
pub fn encode_frequencies(
    frequencies: &[f64],
    actions: usize,
    precision: Precision,
) -> Result<Vec<u8>, QuantizeError> {
    whole_hands(frequencies.len(), actions)?;
    let steps = precision.frequency_steps();
    let mut bytes = Vec::with_capacity(frequencies.len() * precision.bytes());
    let mut assigned = vec![0u32; actions];
    let mut remainders = vec![0.0; actions];
    for (hand, frequencies) in frequencies.chunks_exact(actions).enumerate() {
        if !frequencies.iter().all(|f| f.is_finite() && *f >= 0.0) {
            return Err(QuantizeError::InvalidFrequency(hand));
        }
        let sum: f64 = frequencies.iter().sum();
        if (sum - 1.0).abs() > SUM_TOLERANCE {
            return Err(QuantizeError::NotNormalized(hand));
        }

        let mut total = 0;
        for ((frequency, assigned), remainder) in
            frequencies.iter().zip(&mut assigned).zip(&mut remainders)
        {
            let exact = (frequency / sum * steps).min(steps);
            *assigned = whole(exact);
            *remainder = exact - f64::from(*assigned);
            total += *assigned;
        }
        level(&mut assigned, &mut remainders, total, precision.max() + 1);

        for &number in &assigned {
            // Only a hand with a single action taken reaches `N` steps.
            precision.write(number.min(precision.max()), &mut bytes);
        }
    }
    Ok(bytes)
}

/// Decodes the action frequencies of the hands of a decision.
///
/// `bytes` holds whole hands as written by [`encode_frequencies`] with the
/// same number of actions and the same precision. It can be the bytes of
/// all hands or of some of them, for example of one hand.
///
/// The decoded frequencies of each hand are not negative and sum to one
/// exactly.
///
/// # Errors
///
/// Returns a [`QuantizeError`] if `actions` is 0, if the bytes are not a
/// whole number of hands, or if the stored numbers of a hand are not a
/// valid encoding.
///
/// # Examples
///
/// ```
/// use reisko_store::{Precision, decode_frequencies};
///
/// let frequencies = decode_frequencies(&[179, 51, 26, 0, 255, 0], 3, Precision::Bits8)?;
/// assert_eq!(frequencies[..3], [179.0 / 256.0, 51.0 / 256.0, 26.0 / 256.0]);
/// assert_eq!(frequencies[3..], [0.0, 1.0, 0.0]);
/// # Ok::<(), reisko_store::QuantizeError>(())
/// ```
pub fn decode_frequencies(
    bytes: &[u8],
    actions: usize,
    precision: Precision,
) -> Result<Vec<f64>, QuantizeError> {
    if actions == 0 {
        return Err(QuantizeError::NoActions);
    }
    whole_hands(bytes.len(), actions.saturating_mul(precision.bytes()))?;
    let steps = precision.frequency_steps();
    let numbers: Vec<u32> = precision.read(bytes).collect();
    let mut frequencies = Vec::with_capacity(numbers.len());
    for (hand, numbers) in numbers.chunks_exact(actions).enumerate() {
        let total: u64 = numbers.iter().map(|&number| u64::from(number)).sum();
        // One step short is valid only for a hand that always takes one
        // action. The other numbers of such a hand are 0.
        let one_action = total == u64::from(precision.max()) && numbers.contains(&precision.max());
        if !one_action && total != u64::from(precision.max()) + 1 {
            return Err(QuantizeError::InvalidSteps(hand));
        }
        frequencies.extend(numbers.iter().map(|&number| {
            if one_action && number > 0 {
                1.0
            } else {
                f64::from(number) / steps
            }
        }));
    }
    Ok(frequencies)
}

/// Encodes a block of values, for example the action values of the hands of
/// a decision.
///
/// The result starts with the offset and the scale of the block, each an
/// `f64` in little-endian byte order. One stored number per value follows,
/// in the order of the input, of one or two bytes as the precision says. A
/// block without values has only the offset and the scale, both 0.
///
/// # Encoding
///
/// The offset is the smallest value of the block. The scale is the largest
/// value less the smallest, divided by `M`, where `M` is 255 for 8 bits and
/// 65,535 for 16 bits. A value is stored as the whole number of scales
/// above the offset that is nearest to it, from 0 to `M`. A value halfway
/// between two numbers goes to the larger one. A value decodes to the
/// offset plus its stored number times the scale.
///
/// The error of every value is at most half a scale, which is
/// [`Precision::value_error`] times the range of the block, plus the
/// rounding of an `f64` at the size of the values. That rounding matters
/// only for a block of large values that are very close together: with
/// values near 5 million and a range of 0.0001, one scale at 16 bits is as
/// small as the distance between two neighboring `f64`. The smallest
/// value is stored exactly. If all values are equal, the scale is 0 and
/// every value is stored exactly. Stored values keep their order: a larger
/// value never decodes below a smaller one.
///
/// # Errors
///
/// Returns [`QuantizeError::InvalidValue`] if a value is infinite or not a
/// number, and [`QuantizeError::RangeTooLarge`] if the difference between
/// the largest and the smallest value is not finite.
///
/// # Examples
///
/// ```
/// use reisko_store::{Precision, decode_values, encode_values};
///
/// // The range from -1 to 1 has 255 steps of 2 / 255.
/// let bytes = encode_values(&[-1.0, 0.5, 1.0], Precision::Bits8)?;
/// assert_eq!(bytes.len(), 16 + 3);
/// assert_eq!(bytes[16..], [0, 191, 255]);
///
/// let decoded = decode_values(&bytes, Precision::Bits8)?;
/// assert_eq!(decoded[0], -1.0);
/// assert!((decoded[1] - 0.5).abs() <= 2.0 * Precision::Bits8.value_error());
/// # Ok::<(), reisko_store::QuantizeError>(())
/// ```
pub fn encode_values(values: &[f64], precision: Precision) -> Result<Vec<u8>, QuantizeError> {
    if let Some(index) = values.iter().position(|value| !value.is_finite()) {
        return Err(QuantizeError::InvalidValue(index));
    }
    let smallest = values.iter().copied().fold(f64::INFINITY, f64::min);
    let largest = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (offset, range) = if values.is_empty() {
        (0.0, 0.0)
    } else {
        (smallest, largest - smallest)
    };
    if !range.is_finite() {
        return Err(QuantizeError::RangeTooLarge);
    }
    let levels = f64::from(precision.max());
    let scale = range / levels;

    let mut bytes = Vec::with_capacity(VALUE_HEADER + values.len() * precision.bytes());
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.extend_from_slice(&scale.to_le_bytes());
    for value in values {
        let number = if range > 0.0 {
            // The share of the range is divided first, so that the largest
            // value lands on the last level exactly.
            whole(((value - offset) / range * levels).round().min(levels))
        } else {
            0
        };
        precision.write(number, &mut bytes);
    }
    Ok(bytes)
}

/// Decodes a block of values written by [`encode_values`] with the same
/// precision.
///
/// # Errors
///
/// Returns [`QuantizeError::InvalidLength`] if the bytes are shorter than
/// the offset and the scale or do not hold a whole number of values, and
/// [`QuantizeError::InvalidScale`] if the offset or the scale is not finite,
/// the scale is negative, or the largest level of the block is not finite.
///
/// # Examples
///
/// ```
/// use reisko_store::{Precision, decode_values, encode_values};
///
/// let values = [12.5, -3.0, 7.25, 0.0];
/// let bytes = encode_values(&values, Precision::Bits16)?;
/// let decoded = decode_values(&bytes, Precision::Bits16)?;
///
/// // The range is 15.5, and no value is off by more than half a step.
/// let bound = 15.5 * Precision::Bits16.value_error();
/// for (decoded, exact) in decoded.iter().zip(&values) {
///     assert!((decoded - exact).abs() <= bound * 1.000001);
/// }
/// # Ok::<(), reisko_store::QuantizeError>(())
/// ```
pub fn decode_values(bytes: &[u8], precision: Precision) -> Result<Vec<f64>, QuantizeError> {
    let invalid_length = QuantizeError::InvalidLength(bytes.len());
    let Some((header, numbers)) = bytes.split_at_checked(VALUE_HEADER) else {
        return Err(invalid_length);
    };
    if !numbers.len().is_multiple_of(precision.bytes()) {
        return Err(invalid_length);
    }
    let (fields, _) = header.as_chunks::<{ size_of::<f64>() }>();
    let [offset, scale] = fields else {
        return Err(invalid_length);
    };
    let offset = f64::from_le_bytes(*offset);
    let scale = f64::from_le_bytes(*scale);
    let top = offset + f64::from(precision.max()) * scale;
    if !(offset.is_finite() && scale.is_finite() && scale >= 0.0 && top.is_finite()) {
        return Err(QuantizeError::InvalidScale);
    }
    Ok(precision
        .read(numbers)
        .map(|number| offset + f64::from(number) * scale)
        .collect())
}

/// Checks that an input of the given length is a whole number of hands,
/// where one hand takes `unit` entries.
fn whole_hands(length: usize, unit: usize) -> Result<(), QuantizeError> {
    if unit == 0 {
        return Err(QuantizeError::NoActions);
    }
    if length.is_multiple_of(unit) {
        Ok(())
    } else {
        Err(QuantizeError::PartialHand { length, unit })
    }
}

/// Returns a number that is whole, not negative and at most 65,536 as an
/// integer.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the callers pass a whole number from 0 to 65,536"
)]
fn whole(number: f64) -> u32 {
    number.floor().clamp(0.0, 65_536.0) as u32
}

/// Brings the steps of one hand to the given total by the largest remainder
/// method.
///
/// `assigned` holds the steps after rounding down and `remainders` what the
/// rounding cut off. Missing steps go to the largest remainders, one each,
/// and equal remainders are served in order. Rounding in the arithmetic can
/// also leave a step too many. It is then taken from the smallest remainder
/// that has a step.
fn level(assigned: &mut [u32], remainders: &mut [f64], mut total: u32, target: u32) {
    while total < target {
        let mut best = 0;
        for (action, remainder) in remainders.iter().enumerate() {
            if *remainder > remainders[best] {
                best = action;
            }
        }
        assigned[best] += 1;
        // A served action goes to the end of the queue.
        remainders[best] = -1.0;
        total += 1;
    }
    while total > target {
        let mut best = None;
        for (action, remainder) in remainders.iter().enumerate() {
            let smaller = best.is_none_or(|best: usize| *remainder < remainders[best]);
            if assigned[action] > 0 && smaller {
                best = Some(action);
            }
        }
        let Some(best) = best else {
            return;
        };
        assigned[best] -= 1;
        remainders[best] = 2.0;
        total -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frequencies(input: &[f64], actions: usize, precision: Precision) -> Vec<u8> {
        encode_frequencies(input, actions, precision).unwrap()
    }

    #[test]
    fn precisions_have_their_sizes_and_bounds() {
        assert_eq!(Precision::Bits8.bytes(), 1);
        assert_eq!(Precision::Bits16.bytes(), 2);
        assert_eq!(Precision::Bits8.max(), 255);
        assert_eq!(Precision::Bits16.max(), 65_535);

        // One action is always taken: no error. Two actions: half a step.
        assert_eq!(
            Precision::Bits8.frequency_error(0).to_bits(),
            0.0_f64.to_bits()
        );
        assert_eq!(
            Precision::Bits8.frequency_error(1).to_bits(),
            0.0_f64.to_bits()
        );
        assert_eq!(
            Precision::Bits8.frequency_error(2).to_bits(),
            (0.5_f64 / 256.0).to_bits()
        );
        assert_eq!(
            Precision::Bits16.frequency_error(4).to_bits(),
            (0.75_f64 / 65_536.0).to_bits()
        );
        assert_eq!(
            Precision::Bits16.value_error().to_bits(),
            (0.5_f64 / 65_535.0).to_bits()
        );
    }

    #[test]
    fn frequencies_on_the_grid_are_stored_exactly() {
        // Halves and quarters are whole numbers of steps.
        assert_eq!(frequencies(&[0.5, 0.5], 2, Precision::Bits8), [128, 128]);
        assert_eq!(
            frequencies(&[0.25, 0.5, 0.125, 0.125], 4, Precision::Bits8),
            [64, 128, 32, 32]
        );
        // 0.25 and 0.75 of 65,536 are 16,384 and 49,152: 0x4000 and 0xC000,
        // low byte first.
        assert_eq!(
            frequencies(&[0.25, 0.75], 2, Precision::Bits16),
            [0x00, 0x40, 0x00, 0xC0]
        );
        let decoded = decode_frequencies(&[0x00, 0x40, 0x00, 0xC0], 2, Precision::Bits16);
        assert_eq!(decoded, Ok(vec![0.25, 0.75]));
    }

    #[test]
    fn the_missing_steps_go_to_the_largest_remainders() {
        // 256 / 3 = 85.33: three times 85 is 255, and the missing step goes
        // to the first of the three equal remainders.
        let third = 1.0 / 3.0;
        assert_eq!(
            frequencies(&[third, third, third], 3, Precision::Bits8),
            [86, 85, 85]
        );
        // 179.2, 51.2 and 25.6: the step goes to the remainder of 0.6.
        assert_eq!(
            frequencies(&[0.7, 0.2, 0.1], 3, Precision::Bits8),
            [179, 51, 26]
        );
        // 0.3, 0.3 and 0.4 times 256 are 76.8, 76.8 and 102.4: 76 + 76 + 102
        // is 254, and the two missing steps go to the two remainders of 0.8.
        assert_eq!(
            frequencies(&[0.3, 0.3, 0.4], 3, Precision::Bits8),
            [77, 77, 102]
        );
        // 0.1 times 65,536 is 6,553.6 and 0.9 times is 58,982.4: the step
        // goes to the first. 6,554 is 0x199A and 58,982 is 0xE666.
        assert_eq!(
            frequencies(&[0.1, 0.9], 2, Precision::Bits16),
            [0x9A, 0x19, 0x66, 0xE6]
        );
    }

    #[test]
    fn a_hand_with_one_action_is_stored_one_step_short() {
        assert_eq!(
            frequencies(&[1.0, 0.0, 0.0], 3, Precision::Bits8),
            [255, 0, 0]
        );
        assert_eq!(frequencies(&[1.0], 1, Precision::Bits8), [255]);
        assert_eq!(
            frequencies(&[0.0, 1.0], 2, Precision::Bits16),
            [0, 0, 0xFF, 0xFF]
        );
        assert_eq!(
            decode_frequencies(&[255, 0, 0], 3, Precision::Bits8),
            Ok(vec![1.0, 0.0, 0.0])
        );
        assert_eq!(
            decode_frequencies(&[0, 0, 0xFF, 0xFF], 2, Precision::Bits16),
            Ok(vec![0.0, 1.0])
        );
        // 255 steps and one more for another action are a regular hand.
        assert_eq!(
            decode_frequencies(&[255, 1], 2, Precision::Bits8),
            Ok(vec![255.0 / 256.0, 1.0 / 256.0])
        );
    }

    #[test]
    fn frequencies_close_to_one_are_scaled_to_one() {
        // The sum is 0.9999995. After the division by the sum, both are one
        // half.
        let bytes = frequencies(&[0.499_999_75, 0.499_999_75], 2, Precision::Bits16);
        assert_eq!(
            decode_frequencies(&bytes, 2, Precision::Bits16),
            Ok(vec![0.5, 0.5])
        );
    }

    #[test]
    fn several_hands_are_stored_one_after_the_other() {
        let input = [0.5, 0.5, 1.0, 0.0, 0.0, 1.0];
        let bytes = frequencies(&input, 2, Precision::Bits8);
        assert_eq!(bytes, [128, 128, 255, 0, 0, 255]);
        assert_eq!(
            decode_frequencies(&bytes, 2, Precision::Bits8),
            Ok(input.to_vec())
        );
        // The bytes of one hand decode on their own.
        assert_eq!(
            decode_frequencies(&bytes[2..4], 2, Precision::Bits8),
            Ok(vec![1.0, 0.0])
        );
        // No hands are no bytes.
        assert_eq!(encode_frequencies(&[], 3, Precision::Bits8), Ok(vec![]));
        assert_eq!(decode_frequencies(&[], 3, Precision::Bits16), Ok(vec![]));
    }

    #[test]
    fn invalid_frequencies_are_rejected() {
        let encode = |input: &[f64], actions| encode_frequencies(input, actions, Precision::Bits8);
        assert_eq!(encode(&[1.0], 0), Err(QuantizeError::NoActions));
        assert_eq!(
            encode(&[0.5, 0.5, 1.0], 2),
            Err(QuantizeError::PartialHand { length: 3, unit: 2 })
        );
        for bad in [-0.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                encode(&[0.5, 0.5, bad, 0.5], 2),
                Err(QuantizeError::InvalidFrequency(1)),
                "{bad}"
            );
        }
        for (first, second) in [(0.5, 0.4), (0.6, 0.5), (0.0, 0.0), (0.5, 0.500_01)] {
            assert_eq!(
                encode(&[1.0, 0.0, first, second], 2),
                Err(QuantizeError::NotNormalized(1))
            );
        }
    }

    #[test]
    fn invalid_stored_frequencies_are_rejected() {
        let decode = |bytes: &[u8], actions| decode_frequencies(bytes, actions, Precision::Bits8);
        assert_eq!(decode(&[255], 0), Err(QuantizeError::NoActions));
        assert_eq!(
            decode(&[128, 128, 3], 2),
            Err(QuantizeError::PartialHand { length: 3, unit: 2 })
        );
        assert_eq!(
            decode_frequencies(&[1, 2, 3], 1, Precision::Bits16),
            Err(QuantizeError::PartialHand { length: 3, unit: 2 })
        );
        // Too few steps, too many steps, and 255 steps that are not one
        // action.
        for bytes in [[100, 100], [200, 100], [128, 127], [0, 0], [255, 255]] {
            assert_eq!(
                decode(&[128, 128, bytes[0], bytes[1]], 2),
                Err(QuantizeError::InvalidSteps(1)),
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn values_are_stored_as_levels_of_their_range() {
        // The range from -1 to 1 has 255 steps. 0 is at 127.5 steps and
        // goes up to 128. 0.5 is at 191.25 steps.
        let bytes = encode_values(&[-1.0, 0.0, 1.0, 0.5], Precision::Bits8).unwrap();
        assert_eq!(bytes[..8], (-1.0_f64).to_le_bytes());
        assert_eq!(bytes[8..16], (2.0_f64 / 255.0).to_le_bytes());
        assert_eq!(bytes[16..], [0, 128, 255, 191]);

        let decoded = decode_values(&bytes, Precision::Bits8).unwrap();
        let step = 2.0 / 255.0;
        assert_eq!(decoded[0].to_bits(), (-1.0_f64).to_bits());
        assert!((decoded[1] - (128.0 * step - 1.0)).abs() < 1e-15);
        assert!((decoded[2] - 1.0).abs() < 1e-15);
        // The value 0 is exactly half a step off: the largest error.
        assert!((decoded[1] - step / 2.0).abs() < 1e-15);

        // With 16 bits, 0.5 is at 49,151.25 of the 65,535 steps: 0xBFFF.
        let bytes = encode_values(&[-1.0, 1.0, 0.5], Precision::Bits16).unwrap();
        assert_eq!(bytes[16..], [0, 0, 0xFF, 0xFF, 0xFF, 0xBF]);
    }

    #[test]
    fn equal_values_and_empty_blocks_have_no_scale() {
        let bytes = encode_values(&[4.25, 4.25, 4.25], Precision::Bits8).unwrap();
        assert_eq!(bytes[..8], 4.25_f64.to_le_bytes());
        assert_eq!(bytes[8..16], 0.0_f64.to_le_bytes());
        assert_eq!(bytes[16..], [0, 0, 0]);
        assert_eq!(decode_values(&bytes, Precision::Bits8), Ok(vec![4.25; 3]));

        let bytes = encode_values(&[], Precision::Bits16).unwrap();
        assert_eq!(bytes, [0; 16]);
        assert_eq!(decode_values(&bytes, Precision::Bits16), Ok(vec![]));
    }

    #[test]
    fn invalid_values_are_rejected() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                encode_values(&[1.0, 2.0, bad], Precision::Bits8),
                Err(QuantizeError::InvalidValue(2))
            );
        }
        // The largest less the smallest is twice the largest float.
        assert_eq!(
            encode_values(&[f64::MAX, -f64::MAX], Precision::Bits8),
            Err(QuantizeError::RangeTooLarge)
        );
        assert!(encode_values(&[f64::MAX, 0.0], Precision::Bits16).is_ok());
    }

    #[test]
    fn invalid_stored_values_are_rejected() {
        assert_eq!(
            decode_values(&[0; 15], Precision::Bits8),
            Err(QuantizeError::InvalidLength(15))
        );
        assert_eq!(
            decode_values(&[0; 19], Precision::Bits16),
            Err(QuantizeError::InvalidLength(19))
        );
        let block = |offset: f64, scale: f64| {
            let mut bytes = offset.to_le_bytes().to_vec();
            bytes.extend_from_slice(&scale.to_le_bytes());
            bytes.push(7);
            bytes
        };
        for (offset, scale) in [
            (f64::NAN, 1.0),
            (0.0, f64::NAN),
            (f64::INFINITY, 1.0),
            (0.0, f64::INFINITY),
            (0.0, -1.0),
            (f64::MAX, f64::MAX / 100.0),
        ] {
            assert_eq!(
                decode_values(&block(offset, scale), Precision::Bits8),
                Err(QuantizeError::InvalidScale),
                "{offset} {scale}"
            );
        }
        assert_eq!(
            decode_values(&block(1.0, 0.5), Precision::Bits8),
            Ok(vec![4.5])
        );
    }

    #[test]
    fn errors_have_messages() {
        assert_eq!(
            QuantizeError::PartialHand { length: 7, unit: 3 }.to_string(),
            "the length 7 is not a multiple of 3"
        );
        assert_eq!(
            QuantizeError::NotNormalized(4).to_string(),
            "the frequencies of hand 4 do not sum to one"
        );
        assert_eq!(
            QuantizeError::InvalidValue(9).to_string(),
            "value 9 is not a finite number"
        );
        for error in [
            QuantizeError::NoActions,
            QuantizeError::InvalidFrequency(0),
            QuantizeError::RangeTooLarge,
            QuantizeError::InvalidSteps(0),
            QuantizeError::InvalidLength(3),
            QuantizeError::InvalidScale,
        ] {
            assert_ne!(error.to_string(), "");
        }
    }

    #[test]
    fn a_step_too_many_is_taken_from_the_smallest_remainder() {
        // Three steps for a total of two: the action with the smallest
        // remainder that has a step gives one back.
        let mut assigned = [1, 0, 2];
        let mut remainders = [0.5, 0.0, 0.25];
        level(&mut assigned, &mut remainders, 3, 2);
        assert_eq!(assigned, [1, 0, 1]);

        // Two steps short: the two largest remainders get one each.
        let mut assigned = [1, 1, 1];
        let mut remainders = [0.5, 0.75, 0.75];
        level(&mut assigned, &mut remainders, 3, 5);
        assert_eq!(assigned, [1, 2, 2]);
    }
}
