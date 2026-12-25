//! The number types of the working values of a walk over the tree.

use std::fmt::Debug;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Sub, SubAssign};

/// The number type of the working values of an iteration: the reach, the
/// values and the strategies of the hands.
///
/// An iteration computes with 32 bits. Its results are stored with 32 bits
/// or fewer anyway, and a processor works on twice as many numbers of 32
/// bits at a time. The walk for the best response and the exploitability
/// computes with 64 bits, so that what a solve reports of its accuracy does
/// not depend on the rounding of the iterations.
pub(crate) type Work = f32;

/// A floating-point type for the working values of a walk.
///
/// The walks use additions, subtractions, multiplications, divisions and
/// comparisons of this type, in a fixed order. Every processor rounds these
/// the same way for both types, so a result is the same on every machine.
pub(crate) trait Real:
    Copy
    + Send
    + Sync
    + PartialOrd
    + Debug
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + AddAssign
    + SubAssign
    + MulAssign
    + Sum<Self>
{
    /// The number 0.
    const ZERO: Self;
    /// The number 1.
    const ONE: Self;
    /// A number below every other one.
    const NEG_INFINITY: Self;
    /// The share of a total below which a difference of sums is not
    /// trusted, because most of the terms have canceled and what is left
    /// can be rounding. The hands are then counted one by one. See
    /// `Removal::compatible` in the module `hands`.
    ///
    /// The value is far above the rounding of the sums, so that a
    /// difference that is trusted is nearly exact.
    ///
    /// With 64 bits the sums of a thousand hands are rounded by less than
    /// a part in a trillion of the total, and the threshold is a
    /// billionth.
    ///
    /// With 32 bits the rounding is larger, and the threshold is a
    /// thousandth. Measured on ranges of 1,081 hands with reach of many
    /// shapes, the difference was off by up to 9 millionths of the total,
    /// where the sums come from the running sums of a showdown. So a
    /// difference above a thousandth of the total is right within a part in
    /// a hundred, and the test `a_reach_of_32_bits_is_nearly_exact` found
    /// none that was off by more than a part in a thousand. With a
    /// threshold of a hundred thousandth, which is just above the rounding,
    /// the same test finds a reach that is off by 22 percent. Without a
    /// threshold, a hand that can meet no hand of the other player gets a
    /// reach that is nothing but rounding.
    ///
    /// The larger threshold costs nothing that was measured. On the turn of
    /// the reference game 3 of 1,000 hands of a showdown are counted one by
    /// one, almost all because they can meet no reach at all, and this
    /// share is the same for every threshold from zero to a thousandth.
    const NEARLY_CANCELED: Self;
    /// Whether a strategy is computed for eight hands at a time. See
    /// `by_lanes` in the module `solver`.
    const IN_LANES: bool;

    /// Returns the number of this type that is nearest to a number of 64
    /// bits.
    fn of(value: f64) -> Self;

    /// Returns a stored number in this type, exactly.
    fn of_stored(value: f32) -> Self;

    /// Returns the number with 64 bits, exactly.
    fn wide(self) -> f64;
}

impl Real for f64 {
    const ZERO: f64 = 0.0;
    const ONE: f64 = 1.0;
    const NEG_INFINITY: f64 = f64::NEG_INFINITY;
    const NEARLY_CANCELED: f64 = 1e-9;
    const IN_LANES: bool = false;

    fn of(value: f64) -> f64 {
        value
    }

    fn of_stored(value: f32) -> f64 {
        f64::from(value)
    }

    fn wide(self) -> f64 {
        self
    }
}

impl Real for f32 {
    const ZERO: f32 = 0.0;
    const ONE: f32 = 1.0;
    const NEG_INFINITY: f32 = f32::NEG_INFINITY;
    const NEARLY_CANCELED: f32 = 1e-3;
    const IN_LANES: bool = true;

    #[expect(
        clippy::cast_possible_truncation,
        reason = "an iteration computes with 32 bits, and the conversion rounds to the nearest \
                  number"
    )]
    fn of(value: f64) -> f32 {
        value as f32
    }

    fn of_stored(value: f32) -> f32 {
        value
    }

    fn wide(self) -> f64 {
        f64::from(self)
    }
}
