//! A logarithm and an exponential function that give the same bits on every
//! platform.
//!
//! The functions of the standard library with these names may differ in
//! their last bit from one platform to another. A solver that works with
//! the values of the model amplifies such a difference. The functions here
//! use additions, multiplications and divisions only, which every platform
//! rounds the same way. They are accurate to about 14 digits.

use std::f64::consts::{FRAC_1_SQRT_2, LN_2, SQRT_2};

/// Returns the natural logarithm of a number above 0. The result for 0, a
/// negative number or a number that is not finite is not a number.
pub(crate) fn ln(number: f64) -> f64 {
    if !(number > 0.0 && number.is_finite()) {
        return f64::NAN;
    }
    // The number is a power of two times a number near 1.
    let mut near_one = number;
    let mut twos = 0.0;
    while near_one >= SQRT_2 {
        near_one *= 0.5;
        twos += 1.0;
    }
    while near_one < FRAC_1_SQRT_2 {
        near_one *= 2.0;
        twos -= 1.0;
    }
    // The logarithm of a number near 1 is twice the inverse hyperbolic
    // tangent of `ratio`: the series ratio + ratio^3 / 3 + ratio^5 / 5 and
    // so on. The ratio is below 0.172, so 15 terms are below the last bit.
    let ratio = (near_one - 1.0) / (near_one + 1.0);
    let square = ratio * ratio;
    let mut sum = 0.0;
    let mut divisor = 29.0;
    while divisor >= 1.0 {
        sum = sum * square + 1.0 / divisor;
        divisor -= 2.0;
    }
    2.0 * ratio * sum + twos * LN_2
}

/// Returns the number e to the power of `exponent`.
pub(crate) fn exp(exponent: f64) -> f64 {
    if exponent.is_nan() {
        return f64::NAN;
    }
    if exponent > 709.0 {
        return f64::INFINITY;
    }
    if exponent < -745.0 {
        return 0.0;
    }
    // The result is a power of two times e to the power of a rest of at
    // most 0.35 in size.
    let twos = (exponent / LN_2).round();
    let rest = exponent - twos * LN_2;
    // The series 1 + rest + rest^2 / 2 + rest^3 / 6 and so on, from its
    // last term. Twenty terms are below the last bit.
    let mut sum = 1.0;
    let mut term = 20.0;
    while term >= 1.0 {
        sum = 1.0 + rest * sum / term;
        term -= 1.0;
    }
    let mut left = twos;
    while left > 0.0 {
        sum *= 2.0;
        left -= 1.0;
    }
    while left < 0.0 {
        sum *= 0.5;
        left += 1.0;
    }
    sum
}

/// Returns `base` to the power of `exponent`, for a base above 0.
pub(crate) fn power(base: f64, exponent: f64) -> f64 {
    exp(exponent * ln(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_functions_agree_with_those_of_the_platform() {
        // Shares from a millionth to 1, and exponents from 0 to 1.
        let mut worst: f64 = 0.0;
        for step in 1..=2_000_u32 {
            let share = f64::from(step) / 2_000.0;
            for scale in [1.0, 1e-3, 1e-6] {
                let number = share * scale;
                let found = ln(number);
                let expected = number.ln();
                worst = worst.max((found - expected).abs() / expected.abs().max(1.0));
                for tenth in 0..=10_u32 {
                    let exponent = f64::from(tenth) / 10.0;
                    let found = power(number, exponent);
                    let expected = number.powf(exponent);
                    worst = worst.max((found / expected - 1.0).abs());
                }
            }
        }
        assert!(worst < 1e-14, "{worst}");
        // Numbers far from 1, to the ends of the range.
        for number in [1e-300, 5e-324, 1e-30, 0.5, 2.0, 1e30, 1e300, f64::MAX] {
            assert!((ln(number) / number.ln() - 1.0).abs() < 1e-14, "{number}");
        }
        for exponent in [-700.0, -40.0, -1.0, -1e-9, 0.0, 1e-9, 1.0, 40.0, 700.0] {
            let expected = f64::exp(exponent);
            assert!((exp(exponent) / expected - 1.0).abs() < 1e-12, "{exponent}");
        }
    }

    #[test]
    fn the_ends_of_the_range_have_their_limits() {
        assert_eq!(ln(1.0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(exp(0.0).to_bits(), 1.0_f64.to_bits());
        assert_eq!(power(1.0, 0.7).to_bits(), 1.0_f64.to_bits());
        assert_eq!(power(0.3, 0.0).to_bits(), 1.0_f64.to_bits());
        assert!(ln(0.0).is_nan() && ln(-1.0).is_nan() && ln(f64::INFINITY).is_nan());
        assert!(exp(f64::NAN).is_nan());
        assert_eq!(exp(-800.0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(exp(800.0), f64::INFINITY);
        assert_eq!(exp(f64::NEG_INFINITY).to_bits(), 0.0_f64.to_bits());
    }

    #[test]
    fn the_bits_are_pinned() {
        // These bits follow from the operations alone. They are the same
        // on every platform, and a change of the functions shows here.
        let found = [
            ln(0.25).to_bits(),
            ln(0.731).to_bits(),
            exp(-0.4).to_bits(),
            power(0.731, 0.62).to_bits(),
            power(1e-6, 0.31).to_bits(),
        ];
        assert_eq!(found, PINNED, "{found:#x?}");
    }

    const PINNED: [u64; 5] = [
        0xbff6_2e42_fefa_39ef,
        0xbfd4_0dca_d884_9dae,
        0x3fe5_7343_0672_70ee,
        0x3fea_5992_2c9c_bc15,
        0x3f8c_4530_65ca_643b,
    ];
}
