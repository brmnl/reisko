//! Property tests for the quantization of frequencies and values.

use proptest::collection::vec;
use proptest::prelude::*;
use reisko_store::{
    Precision, QuantizeError, decode_frequencies, decode_values, encode_frequencies, encode_values,
};

/// The slack for rounding in the arithmetic of the tests themselves.
const ROUNDING: f64 = 1e-12;

fn precision() -> impl Strategy<Value = Precision> {
    prop_oneof![Just(Precision::Bits8), Just(Precision::Bits16)]
}

/// The frequencies of one hand: weights of which some are 0, divided by
/// their sum.
fn hand(actions: usize) -> impl Strategy<Value = Vec<f64>> {
    let weight = prop_oneof![3 => 0.0..1.0, 1 => Just(0.0), 1 => 0.0..1e-6];
    vec(weight, actions)
        .prop_filter("no action is taken", |weights| {
            weights.iter().sum::<f64>() > 0.0
        })
        .prop_map(|weights| {
            let sum: f64 = weights.iter().sum();
            weights.iter().map(|weight| weight / sum).collect()
        })
}

/// A number of actions and the frequencies of some hands, hand by hand.
fn hands() -> impl Strategy<Value = (usize, Vec<f64>)> {
    (1usize..=8).prop_flat_map(|actions| {
        vec(hand(actions), 0..40).prop_map(move |hands| (actions, hands.concat()))
    })
}

/// A block of values of one of several sizes, from tiny to huge.
fn values() -> impl Strategy<Value = Vec<f64>> {
    let scale = prop_oneof![Just(1.0), Just(1e-9), Just(250.0), Just(1e12), Just(1e300)];
    (scale, vec(-1.0..1.0, 0..200), -1.0..1.0).prop_map(|(scale, values, shift)| {
        values
            .iter()
            .map(|value: &f64| (value + shift) * scale)
            .collect()
    })
}

/// A number that is not valid as a frequency or a value.
fn not_finite() -> impl Strategy<Value = f64> {
    prop_oneof![Just(f64::NAN), Just(f64::INFINITY), Just(f64::NEG_INFINITY)]
}

proptest! {
    #[test]
    fn decoded_frequencies_are_on_the_simplex_and_within_the_bound(
        (actions, frequencies) in hands(),
        precision in precision(),
    ) {
        let bytes = encode_frequencies(&frequencies, actions, precision).unwrap();
        prop_assert_eq!(bytes.len(), frequencies.len() * precision.bytes());
        let decoded = decode_frequencies(&bytes, actions, precision).unwrap();
        prop_assert_eq!(decoded.len(), frequencies.len());

        let bound = precision.frequency_error(actions);
        for (decoded, exact) in decoded.chunks(actions).zip(frequencies.chunks(actions)) {
            // Not negative, and exactly one in total, in any order.
            prop_assert!(decoded.iter().all(|frequency| *frequency >= 0.0));
            prop_assert_eq!(decoded.iter().sum::<f64>().to_bits(), 1.0_f64.to_bits());
            prop_assert_eq!(decoded.iter().rev().sum::<f64>().to_bits(), 1.0_f64.to_bits());

            for (decoded, exact) in decoded.iter().zip(exact) {
                prop_assert!(
                    (decoded - exact).abs() <= bound + ROUNDING,
                    "{decoded} for {exact}, bound {bound}"
                );
                // An action that is never taken stays that way.
                if exact.to_bits() == 0.0_f64.to_bits() {
                    prop_assert_eq!(decoded.to_bits(), 0.0_f64.to_bits());
                }
            }
        }
    }

    #[test]
    fn frequencies_encode_the_same_way_every_time(
        (actions, frequencies) in hands(),
        precision in precision(),
    ) {
        let bytes = encode_frequencies(&frequencies, actions, precision).unwrap();
        prop_assert_eq!(&encode_frequencies(&frequencies, actions, precision).unwrap(), &bytes);

        // Decoded frequencies are on the grid, so they encode to the same
        // bytes again.
        let decoded = decode_frequencies(&bytes, actions, precision).unwrap();
        prop_assert_eq!(&encode_frequencies(&decoded, actions, precision).unwrap(), &bytes);

        // Each hand is encoded on its own.
        for (hand, exact) in frequencies.chunks(actions).enumerate() {
            let alone = encode_frequencies(exact, actions, precision).unwrap();
            let width = actions * precision.bytes();
            prop_assert_eq!(&alone[..], &bytes[hand * width..][..width]);
        }
    }

    #[test]
    fn frequencies_that_are_not_finite_are_rejected(
        (actions, frequencies) in hands(),
        precision in precision(),
        position in any::<prop::sample::Index>(),
        bad in prop_oneof![not_finite(), -1.0..-1e-9],
    ) {
        prop_assume!(!frequencies.is_empty());
        let position = position.index(frequencies.len());
        let mut frequencies = frequencies;
        frequencies[position] = bad;
        prop_assert_eq!(
            encode_frequencies(&frequencies, actions, precision),
            Err(QuantizeError::InvalidFrequency(position / actions))
        );
    }

    #[test]
    fn any_bytes_decode_to_frequencies_or_an_error(
        bytes in vec(any::<u8>(), 0..64),
        actions in 0usize..6,
        precision in precision(),
    ) {
        if let Ok(decoded) = decode_frequencies(&bytes, actions, precision) {
            for hand in decoded.chunks(actions) {
                prop_assert_eq!(hand.iter().sum::<f64>().to_bits(), 1.0_f64.to_bits());
            }
            // Valid bytes are the only encoding of their frequencies.
            prop_assert_eq!(encode_frequencies(&decoded, actions, precision), Ok(bytes));
        }
    }

    #[test]
    fn decoded_values_are_within_the_bound(values in values(), precision in precision()) {
        let bytes = encode_values(&values, precision).unwrap();
        prop_assert_eq!(bytes.len(), 16 + values.len() * precision.bytes());
        prop_assert_eq!(&encode_values(&values, precision).unwrap(), &bytes);
        let decoded = decode_values(&bytes, precision).unwrap();
        prop_assert_eq!(decoded.len(), values.len());

        let smallest = values.iter().copied().fold(f64::INFINITY, f64::min);
        let largest = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let range = if values.is_empty() { 0.0 } else { largest - smallest };
        let bound = range * precision.value_error();
        // The arithmetic rounds at the size of the values.
        let rounding = ROUNDING * (range + smallest.abs().max(largest.abs()).min(f64::MAX));
        for (decoded, exact) in decoded.iter().zip(&values) {
            prop_assert!(
                (decoded - exact).abs() <= bound + rounding,
                "{decoded} for {exact}, bound {bound}"
            );
            // The smallest value is stored exactly.
            if exact.to_bits() == smallest.to_bits() {
                prop_assert!((decoded - exact).abs() <= 0.0, "{decoded} for {exact}");
            }
        }
    }

    #[test]
    fn decoded_values_keep_their_order(values in values(), precision in precision()) {
        let bytes = encode_values(&values, precision).unwrap();
        let decoded = decode_values(&bytes, precision).unwrap();
        for (first, first_decoded) in values.iter().zip(&decoded) {
            for (second, second_decoded) in values.iter().zip(&decoded) {
                if first <= second {
                    prop_assert!(first_decoded <= second_decoded);
                }
            }
        }
    }

    #[test]
    fn equal_values_are_stored_exactly(
        value in -1e9..1e9,
        count in 1usize..50,
        precision in precision(),
    ) {
        let values = vec![value; count];
        let bytes = encode_values(&values, precision).unwrap();
        prop_assert_eq!(decode_values(&bytes, precision), Ok(values));
    }

    #[test]
    fn values_that_are_not_finite_are_rejected(
        values in values(),
        precision in precision(),
        position in any::<prop::sample::Index>(),
        bad in not_finite(),
    ) {
        prop_assume!(!values.is_empty());
        let position = position.index(values.len());
        let mut values = values;
        values[position] = bad;
        prop_assert_eq!(
            encode_values(&values, precision),
            Err(QuantizeError::InvalidValue(position))
        );
    }

    #[test]
    fn any_bytes_decode_to_finite_values_or_an_error(
        bytes in vec(any::<u8>(), 0..64),
        precision in precision(),
    ) {
        if let Ok(decoded) = decode_values(&bytes, precision) {
            prop_assert!(decoded.iter().all(|value| value.is_finite()));
            prop_assert_eq!(decoded.len(), (bytes.len() - 16) / precision.bytes());
        }
    }

    #[test]
    fn written_blocks_of_values_decode_to_finite_values(
        offset in -1e300..1e300_f64,
        scale in 0.0..1e290_f64,
        numbers in vec(any::<u8>(), 0..40),
        precision in precision(),
    ) {
        // A block with a valid offset and scale decodes whatever numbers
        // follow.
        let mut bytes = offset.to_le_bytes().to_vec();
        bytes.extend_from_slice(&scale.to_le_bytes());
        bytes.extend(numbers.iter().take(numbers.len() / 2 * 2));
        let decoded = decode_values(&bytes, precision).unwrap();
        prop_assert!(decoded.iter().all(|value| value.is_finite() && *value >= offset));
    }
}
