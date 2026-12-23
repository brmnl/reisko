//! Storage of strategy data for the Reisko GTO Solver.
//!
//! The crate starts with the quantization of the numbers that packs hold:
//! the action frequencies and the action values of the hands of a decision.
//! Each number takes 8 or 16 bits, chosen with a [`Precision`].
//!
//! - [`encode_frequencies`] stores the frequencies of each hand as whole
//!   steps of 1/256 or 1/65,536 that sum to one. The decoded frequencies are
//!   never negative and sum to one exactly.
//! - [`encode_values`] stores values as steps between the smallest and the
//!   largest value of a block, with one offset and one scale per block.
//!
//! Each encoding has a largest error, stated as a formula:
//! [`Precision::frequency_error`] and [`Precision::value_error`].
//!
//! This crate is pure: it does no I/O, uses no randomness and has no global
//! state. The same input always gives the same bytes.
//!
//! # Examples
//!
//! ```
//! use reisko_store::{Precision, decode_frequencies, encode_frequencies};
//!
//! // Two hands with three actions each: fold, call, raise.
//! let frequencies = [0.7, 0.2, 0.1, 0.0, 0.0, 1.0];
//! let bytes = encode_frequencies(&frequencies, 3, Precision::Bits8)?;
//! assert_eq!(bytes.len(), 6);
//!
//! let decoded = decode_frequencies(&bytes, 3, Precision::Bits8)?;
//! for hand in decoded.chunks(3) {
//!     assert_eq!(hand.iter().sum::<f64>(), 1.0);
//! }
//! // No frequency is off by more than two thirds of a step of 1/256.
//! let bound = Precision::Bits8.frequency_error(3);
//! for (decoded, exact) in decoded.iter().zip(&frequencies) {
//!     assert!((decoded - exact).abs() <= bound);
//! }
//! # Ok::<(), reisko_store::QuantizeError>(())
//! ```

mod quantize;

pub use quantize::{
    Precision, QuantizeError, decode_frequencies, decode_values, encode_frequencies, encode_values,
};
