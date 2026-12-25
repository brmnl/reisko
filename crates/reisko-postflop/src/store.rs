use std::borrow::Cow;
use std::ops::Range;

use crate::real::Real;

/// How a solver stores its numbers: the accumulated regrets and the sums of
/// the average strategy.
///
/// The stored numbers are most of the memory of a solve. See
/// `Subgame::memory_bytes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Storage {
    /// A 32-bit float per number.
    #[default]
    Full,
    /// 16 bits per number. It needs a little more than half the memory.
    ///
    /// A regret is stored as a 16-bit float: a sign, 6 bits for the exponent
    /// and 9 bits for the mantissa. It is within 0.2 percent of the number
    /// that was computed. Numbers below about one billionth become 0, and
    /// numbers above about 8 billion are capped.
    ///
    /// These limits are fixed, and the stored numbers grow with the pot: a
    /// regret is a number of chips times the weights of the hands of the
    /// other player. The solver scales the weights of each range by a
    /// power of two, so that the largest one is near 1, whatever the scale
    /// of the range that was given. Compact storage is then made for pots
    /// up to a few million chips. With a pot of a hundred million chips,
    /// numbers fall outside the limits, and the solve ends far from the
    /// equilibrium without an error. Full storage has no such limit in
    /// practice.
    ///
    /// The average strategy of a hand is stored as the share of each action
    /// in steps of 1/65,535, with one 16-bit float per hand for the weight
    /// of the hand. A sum of 16-bit floats would not do here: an average
    /// over many iterations changes by less in every iteration, and a
    /// rounding error that is a fixed share of the sum would soon be larger
    /// than the change.
    ///
    /// After every update the numbers of a decision are rounded up or down
    /// to a neighbor that can be stored, with a probability that makes the
    /// rounding right on average. Without this, small changes to a large
    /// number would always be rounded away. The choice comes from a fixed
    /// function of the iteration and the place of the number, so a solve is
    /// as reproducible as with full storage.
    ///
    /// The rounding adds noise, so a solve can need more iterations for the
    /// same accuracy. The exploitability that a solve reports is exact for
    /// the strategy it holds, in both modes.
    Compact,
}

/// The bits of the mantissa of a compact number.
const MANTISSA_BITS: u32 = 9;
/// The exponent of the smallest compact numbers: 2 to the power of -30.
const LOWEST_EXPONENT: i32 = -30;
/// The largest code of an exponent. The code 0 stands for the number 0.
const HIGHEST_CODE: i32 = 63;

/// The bits of a mantissa that a compact number drops.
const DROPPED_BITS: u32 = 23 - MANTISSA_BITS;

/// Returns a number from 0 to one less than 2 to the power of the dropped
/// bits, which decides the rounding of one stored number. It is a fixed
/// function of its input and spreads evenly.
fn dither(salt: u64, index: usize) -> u32 {
    let index = u64::try_from(index).unwrap_or(u64::MAX);
    // The salt is mixed once and the place once more, each with an odd
    // constant. The highest bits of a product depend on all bits below.
    let mixed =
        (salt.wrapping_mul(0xD6E8_FEB8_6659_FD93) ^ index).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    u32::try_from(mixed >> (64 - DROPPED_BITS)).unwrap_or(0)
}

/// The dither that rounds to the nearest compact number.
#[cfg(test)]
const NEAREST: u32 = 1 << (DROPPED_BITS - 1);

/// Rounds a number to a compact number. The number is rounded up if the
/// bits it drops plus `dither` reach the next step.
fn pack(number: f32, dither: u32) -> u16 {
    let bits = number.to_bits();
    let sign = if number.is_sign_negative() {
        1 << 15
    } else {
        0
    };
    let raw_exponent = (bits >> 23) & 0xFF;
    if number.is_nan() || raw_exponent == 0 {
        // Zero, and numbers too small to matter.
        return 0;
    }
    // The mantissa has 23 bits. Round it to 9 bits.
    let mut mantissa = ((bits & 0x7F_FFFF) + dither) >> DROPPED_BITS;
    let mut exponent = i32::try_from(raw_exponent).unwrap_or(0) - 127;
    if mantissa == 1 << MANTISSA_BITS {
        mantissa = 0;
        exponent += 1;
    }
    let code = exponent - LOWEST_EXPONENT + 1;
    if code < 1 {
        return 0;
    }
    let (code, mantissa) = if code > HIGHEST_CODE {
        (HIGHEST_CODE, (1 << MANTISSA_BITS) - 1)
    } else {
        (code, mantissa)
    };
    let code = u16::try_from(code).unwrap_or(0);
    let mantissa = u16::try_from(mantissa).unwrap_or(0);
    sign | (code << MANTISSA_BITS) | mantissa
}

/// Returns the number that a compact number stands for.
fn unpack(packed: u16) -> f32 {
    let code = i32::from((packed >> MANTISSA_BITS) & 0x3F);
    if code == 0 {
        return 0.0;
    }
    let exponent = u32::try_from(code + LOWEST_EXPONENT - 1 + 127).unwrap_or(0);
    let mantissa = u32::from(packed & ((1 << MANTISSA_BITS) - 1));
    let sign = u32::from(packed >> 15);
    f32::from_bits((sign << 31) | (exponent << 23) | (mantissa << (23 - MANTISSA_BITS)))
}

/// A list of numbers in blocks, one block for a decision on a board.
#[derive(Debug, Clone)]
pub(crate) enum Numbers {
    Full(Vec<f32>),
    /// The packed numbers, and working memory for the numbers of the block
    /// that is being changed.
    Compact {
        packed: Vec<u16>,
        work: Vec<f32>,
    },
}

impl Numbers {
    pub(crate) fn zeroed(storage: Storage, len: usize) -> Numbers {
        match storage {
            Storage::Full => Numbers::Full(vec![0.0; len]),
            Storage::Compact => Numbers::Compact {
                packed: vec![0; len],
                work: Vec::new(),
            },
        }
    }

    /// Returns an empty list. A block of it must not be read.
    pub(crate) fn none(&self) -> Numbers {
        match self {
            Numbers::Full(_) => Numbers::Full(Vec::new()),
            Numbers::Compact { .. } => Numbers::Compact {
                packed: Vec::new(),
                work: Vec::new(),
            },
        }
    }

    /// Returns the numbers of a block.
    pub(crate) fn read(&self, block: Range<usize>) -> Cow<'_, [f32]> {
        match self {
            Numbers::Full(numbers) => Cow::Borrowed(&numbers[block]),
            Numbers::Compact { packed, .. } => {
                Cow::Owned(packed[block].iter().map(|&packed| unpack(packed)).collect())
            }
        }
    }

    /// Returns the numbers of a block as they are stored. Compact numbers
    /// are written into `wide` instead, which has a place for every number
    /// of the block, and nothing is returned. Nothing is allocated.
    pub(crate) fn read_into<R: Real>(&self, block: Range<usize>, wide: &mut [R]) -> Option<&[f32]> {
        match self {
            Numbers::Full(numbers) => Some(&numbers[block]),
            Numbers::Compact { packed, .. } => {
                for (wide, &packed) in wide.iter_mut().zip(&packed[block]) {
                    *wide = R::of_stored(unpack(packed));
                }
                None
            }
        }
    }

    /// Changes the numbers of a block of rows, one row per action.
    #[expect(
        clippy::inline_always,
        reason = "the change is a loop over the hands that the compiler turns into \
                  vector code only when it sees the loop together with its caller"
    )]
    #[inline(always)]
    pub(crate) fn modify(
        &mut self,
        block: Range<usize>,
        rounding: Rounding<'_>,
        change: impl FnOnce(&mut [f32]),
    ) {
        match self {
            Numbers::Full(numbers) => change(&mut numbers[block]),
            Numbers::Compact {
                packed,
                work: numbers,
            } => {
                let start = block.start;
                let packed = &mut packed[block];
                numbers.clear();
                numbers.extend(packed.iter().map(|&packed| unpack(packed)));
                change(numbers);
                let hands = rounding.hands.max(1);
                let rows = packed.chunks_mut(hands).zip(numbers.chunks(hands));
                for (action, (packed, numbers)) in rows.enumerate() {
                    for (hand, (packed, &number)) in packed.iter_mut().zip(numbers).enumerate() {
                        let place = rounding.alike.map_or(hand, |alike| alike[hand]);
                        let noise = dither(rounding.salt, start + action * hands + place);
                        *packed = pack(number, noise);
                    }
                }
            }
        }
    }
}

/// How the compact numbers of a block are rounded after a change.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rounding<'a> {
    /// Decides the rounding together with the place of a number. It differs
    /// from one change of a block to the next.
    pub(crate) salt: u64,
    /// The number of hands, which is the length of a row of the block.
    pub(crate) hands: usize,
    /// For each hand, the hand whose place decides the rounding. Hands that
    /// are in the same situation name the same hand here, so that equal
    /// numbers stay equal when they are stored.
    pub(crate) alike: Option<&'a [usize]>,
}

/// Where the numbers of a decision on a board are in a store.
#[derive(Debug, Clone)]
pub(crate) struct Block {
    /// The place of one number per action and hand, action by action.
    pub(crate) numbers: Range<usize>,
    /// The place of one weight per hand, for compact strategy sums.
    pub(crate) weights: Range<usize>,
}

/// The largest stored share of an action.
const SHARES: f32 = 65_535.0;

/// The sums of the average strategy, in blocks like [`Numbers`].
#[derive(Debug, Clone)]
pub(crate) enum Sums {
    Full(Vec<f32>),
    /// For each action and hand the share of the action in the sum of the
    /// hand, in steps of 1/65,535, and for each hand its sum as a compact
    /// number. `work` is working memory for the block that is being
    /// changed.
    Compact {
        shares: Vec<u16>,
        weights: Vec<u16>,
        work: Vec<f32>,
    },
}

impl Sums {
    fn zeroed(storage: Storage, len: usize, weights: usize) -> Sums {
        match storage {
            Storage::Full => Sums::Full(vec![0.0; len]),
            Storage::Compact => Sums::Compact {
                shares: vec![0; len],
                weights: vec![0; weights],
                work: Vec::new(),
            },
        }
    }

    /// Returns the sums of a block, action by action.
    pub(crate) fn read(&self, block: &Block) -> Cow<'_, [f32]> {
        match self {
            Sums::Full(sums) => Cow::Borrowed(&sums[block.numbers.clone()]),
            Sums::Compact {
                shares, weights, ..
            } => {
                let shares = &shares[block.numbers.clone()];
                Cow::Owned(sums_of(shares, &weights[block.weights.clone()]).collect())
            }
        }
    }

    /// Returns the sums of a block as they are stored. Compact sums are
    /// written into `wide` instead, which has a place for every sum of the
    /// block, and nothing is returned. Nothing is allocated.
    pub(crate) fn read_into<R: Real>(&self, block: &Block, wide: &mut [R]) -> Option<&[f32]> {
        match self {
            Sums::Full(sums) => Some(&sums[block.numbers.clone()]),
            Sums::Compact {
                shares, weights, ..
            } => {
                let shares = &shares[block.numbers.clone()];
                let sums = sums_of(shares, &weights[block.weights.clone()]);
                for (wide, sum) in wide.iter_mut().zip(sums) {
                    *wide = R::of_stored(sum);
                }
                None
            }
        }
    }

    /// Changes the sums of a block.
    pub(crate) fn modify(
        &mut self,
        block: &Block,
        rounding: Rounding<'_>,
        change: impl FnOnce(&mut [f32]),
    ) {
        let (shares, weights, work) = match self {
            Sums::Full(sums) => return change(&mut sums[block.numbers.clone()]),
            Sums::Compact {
                shares,
                weights,
                work,
            } => (shares, weights, work),
        };
        let start = block.numbers.start;
        let weights = &mut weights[block.weights.clone()];
        let shares = &mut shares[block.numbers.clone()];
        let hands = weights.len().max(1);
        // The working memory holds the sums of the block, and behind them
        // two numbers for every hand.
        work.clear();
        work.extend(sums_of(shares, weights));
        change(work);
        let block_len = work.len();
        work.resize(block_len + 2 * hands, 0.0);
        let (sums, rest) = work.split_at_mut(block_len);
        let (totals, per_total) = rest.split_at_mut(hands);
        // The sum of every hand over its actions.
        for row in sums.chunks(hands) {
            for (total, sum) in totals.iter_mut().zip(row) {
                *total += sum;
            }
        }
        // One division per hand: the steps of a share per unit of a sum.
        for (per_total, &total) in per_total.iter_mut().zip(totals.iter()) {
            *per_total = if total > 0.0 { SHARES / total } else { 0.0 };
        }
        let place = |hand: usize| rounding.alike.map_or(hand, |alike| alike[hand]);
        for (action, (shares, sums)) in shares.chunks_mut(hands).zip(sums.chunks(hands)).enumerate()
        {
            for (hand, (share, &sum)) in shares.iter_mut().zip(sums).enumerate() {
                let noise = dither(rounding.salt, start + action * hands + place(hand));
                *share = to_share(sum * per_total[hand], noise);
            }
        }
        for (hand, (weight, &total)) in weights.iter_mut().zip(totals.iter()).enumerate() {
            let noise = dither(
                rounding.salt ^ WEIGHT_SALT,
                block.weights.start + place(hand),
            );
            *weight = pack(total, noise);
        }
    }
}

/// Returns the sums that shares and weights stand for, action by action.
fn sums_of<'a>(shares: &'a [u16], weights: &'a [u16]) -> impl Iterator<Item = f32> + 'a {
    shares.chunks(weights.len().max(1)).flat_map(move |row| {
        row.iter()
            .zip(weights)
            .map(|(&share, &weight)| f32::from(share) * unpack(weight) * (1.0 / SHARES))
    })
}

/// Mixed into the salt for the rounding of the weights, so that a weight is
/// not rounded like the share at the same place.
const WEIGHT_SALT: u64 = 0x5555_5555_5555_5555;

/// Rounds a share in steps of 1/65,535 down or up, as the dither decides.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to the range of the integer before the cast"
)]
fn to_share(steps: f32, dither: u32) -> u16 {
    let below = steps.floor();
    let rest = steps - below;
    // The dither has 14 bits. Scale it to a number from 0 to just below 1.
    let threshold =
        f32::from(u16::try_from(dither).unwrap_or(u16::MAX)) / f32::from(1_u16 << DROPPED_BITS);
    let rounded = if rest > threshold { below + 1.0 } else { below };
    rounded.clamp(0.0, SHARES) as u16
}

/// The stored values of the starting street or of one branch: accumulated
/// regrets and sums of the average strategy, by node, board, action and hand.
#[derive(Debug, Clone)]
pub(crate) struct Store {
    pub(crate) regrets: Numbers,
    pub(crate) sums: Sums,
}

impl Store {
    /// Creates a store for `len` numbers per kind and `weights` hands.
    pub(crate) fn zeroed(storage: Storage, len: usize, weights: usize) -> Store {
        Store {
            regrets: Numbers::zeroed(storage, len),
            sums: Sums::zeroed(storage, len, weights),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn plain(salt: u64) -> Rounding<'static> {
        Rounding {
            salt,
            hands: 3,
            alike: None,
        }
    }

    #[test]
    fn hands_that_are_alike_are_rounded_alike() {
        // Two rows of four hands. The first and the last hand are in the
        // same situation and hold the same numbers, which lie between two
        // steps.
        let between = 1.0 + 1.0 / 1024.0;
        let alike = [0, 1, 2, 0];
        let rounding = |salt| Rounding {
            salt,
            hands: 4,
            alike: Some(&alike),
        };
        let mut rounded_both_ways = [false; 2];
        for salt in 0..64 {
            let mut numbers = Numbers::zeroed(Storage::Compact, 8);
            numbers.modify(0..8, rounding(salt), |block| block.fill(between));
            let read = numbers.read(0..8).into_owned();
            assert!((read[0] - read[3]).abs() < f32::EPSILON);
            assert!((read[4] - read[7]).abs() < f32::EPSILON);
            rounded_both_ways[usize::from(read[0] > between)] = true;
        }
        // Over the salts the number goes up and down.
        assert_eq!(rounded_both_ways, [true, true]);
    }

    #[test]
    fn full_numbers_are_kept_exactly() {
        let mut numbers = Numbers::zeroed(Storage::Full, 6);
        numbers.modify(2..5, plain(0), |block| {
            block.copy_from_slice(&[1.5, -2.25, 1e-20]);
        });
        assert_eq!(numbers.read(2..5).as_ref(), [1.5, -2.25, 1e-20]);
        assert_eq!(numbers.read(0..2).as_ref(), [0.0, 0.0]);
        assert!(matches!(numbers.none(), Numbers::Full(list) if list.is_empty()));
        assert_eq!(Storage::default(), Storage::Full);
    }

    #[test]
    fn compact_numbers_by_hand() {
        // Numbers with at most 10 significant bits are kept exactly.
        for number in [
            0.0_f32, 1.0, -1.0, 0.5, 1.5, -2.25, 1023.0, 1024.0, 3.0e-9, 100.0,
        ] {
            let exact = f32::from_bits(number.to_bits() & 0xFFFF_C000);
            assert!((unpack(pack(exact, NEAREST)) - exact).abs() <= f32::EPSILON * exact.abs());
        }
        assert!((unpack(pack(-2.25, NEAREST)) + 2.25).abs() < f32::EPSILON);
        // One is the exponent 0, which has the code 31, with a mantissa of 0.
        assert_eq!(pack(1.0, NEAREST), 31 << 9);
        assert_eq!(pack(-1.0, NEAREST), (1 << 15) | (31 << 9));
        assert_eq!(pack(1.5, NEAREST), (31 << 9) | (1 << 8));
        // Between 1 and 2 a step is 1/512. A quarter of a step above 1
        // rounds down to 1, and three quarters round up to the next step.
        let step = 1.0 / 512.0;
        assert!((unpack(pack(1.0 + step / 4.0, NEAREST)) - 1.0).abs() < f32::EPSILON);
        assert!(
            (unpack(pack(1.0 + 3.0 * step / 4.0, NEAREST)) - (1.0 + step)).abs() < f32::EPSILON
        );
        // The dither decides: with the smallest one a number is rounded
        // down, with the largest one it is rounded up unless it is a step.
        let largest = (1 << DROPPED_BITS) - 1;
        assert!((unpack(pack(1.0 + 3.0 * step / 4.0, 0)) - 1.0).abs() < f32::EPSILON);
        assert!((unpack(pack(1.0 + step / 4.0, largest)) - (1.0 + step)).abs() < f32::EPSILON);
        assert!((unpack(pack(1.0, largest)) - 1.0).abs() < f32::EPSILON);
        // Rounding up can carry into the exponent.
        assert!((unpack(pack(1.9999, NEAREST)) - 2.0).abs() < f32::EPSILON);
        // Too small becomes 0, too large is capped, and neither panics.
        assert_eq!(pack(1.0e-10, NEAREST), 0);
        assert_eq!(pack(f32::MIN_POSITIVE / 2.0, NEAREST), 0);
        assert_eq!(pack(f32::NAN, NEAREST), 0);
        let cap = unpack(pack(f32::MAX, NEAREST));
        assert!(cap > 8.0e9 && cap < 9.0e9);
        assert!((unpack(pack(f32::INFINITY, largest)) - cap).abs() < 1.0);
        assert!((unpack(pack(f32::NEG_INFINITY, 0)) + cap).abs() < 1.0);
    }

    #[test]
    fn compact_blocks_are_read_and_changed() {
        let mut numbers = Numbers::zeroed(Storage::Compact, 6);
        assert_eq!(numbers.read(0..3).as_ref(), [0.0; 3]);
        numbers.modify(3..6, plain(7), |block| {
            block.copy_from_slice(&[100.0, -50.0, 0.001]);
        });
        let read = numbers.read(3..6).into_owned();
        for (read, written) in read.iter().zip([100.0_f32, -50.0, 0.001]) {
            assert!((read - written).abs() <= written.abs() / 500.0);
        }
        numbers.modify(3..6, plain(7), |block| {
            for number in block {
                *number *= 0.5;
            }
        });
        assert!((numbers.read(3..6).as_ref()[0] - 50.0).abs() < 0.05);
        // The other block is untouched.
        assert_eq!(numbers.read(0..3).as_ref(), [0.0; 3]);
        assert!(matches!(numbers.none(), Numbers::Compact { packed, .. } if packed.is_empty()));
    }

    /// A block of two actions and three hands at the start of a store.
    fn block() -> Block {
        Block {
            numbers: 0..6,
            weights: 0..3,
        }
    }

    #[test]
    fn full_sums_are_kept_exactly() {
        let mut sums = Sums::zeroed(Storage::Full, 6, 3);
        sums.modify(&block(), plain(1), |sums| {
            sums.copy_from_slice(&[1.0, 2.0, 0.0, 3.0, 2.0, 0.0]);
        });
        assert_eq!(sums.read(&block()).as_ref(), [1.0, 2.0, 0.0, 3.0, 2.0, 0.0]);
    }

    #[test]
    fn compact_sums_keep_the_shares_and_the_weight_of_a_hand() {
        let mut sums = Sums::zeroed(Storage::Compact, 6, 3);
        assert_eq!(sums.read(&block()).as_ref(), [0.0; 6]);
        // By action, then by hand. The first hand has the sums 1 and 3, the
        // second 2 and 2, and the third never came to the decision.
        sums.modify(&block(), plain(1), |sums| {
            sums.copy_from_slice(&[1.0, 2.0, 0.0, 3.0, 2.0, 0.0]);
        });
        let read = sums.read(&block()).into_owned();
        // The shares are a quarter and three quarters, and a half each.
        assert!((read[0] / (read[0] + read[3]) - 0.25).abs() < 2.0 / SHARES);
        assert!((read[1] / (read[1] + read[4]) - 0.5).abs() < 2.0 / SHARES);
        // The weights of the hands are 4 and 4, which are stored exactly.
        assert!((read[0] + read[3] - 4.0).abs() < 1e-3);
        assert!((read[1] + read[4] - 4.0).abs() < 1e-3);
        assert!(read[2].abs() < f32::EPSILON && read[5].abs() < f32::EPSILON);
        let Sums::Compact {
            shares, weights, ..
        } = &sums
        else {
            panic!("the sums are compact");
        };
        // A half is 32,767.5 steps, which is rounded down or up.
        assert!(shares[1] == 32_767 || shares[1] == 32_768);
        assert_eq!(weights[2], 0);

        // A small addition to a large sum is not lost on average: adding
        // one thousandth of the weight to the first action 1,000 times
        // moves its share from a quarter to about five eighths.
        for salt in 0..1_000 {
            sums.modify(&block(), plain(salt), |sums| sums[0] += 0.004);
        }
        let read = sums.read(&block()).into_owned();
        let share = read[0] / (read[0] + read[3]);
        assert!((share - 0.625).abs() < 0.01, "{share}");
    }

    proptest! {
        #[test]
        fn a_compact_number_is_within_a_fifth_of_a_percent(
            mantissa in 1.0_f32..2.0,
            exponent in -29_i32..=31,
            negative in any::<bool>(),
            salt in any::<u64>(),
            index in 0_usize..1_000_000,
        ) {
            let number = mantissa * 2.0_f32.powi(exponent) * if negative { -1.0 } else { 1.0 };
            // To the nearest: half a step of 1/512 of the power of two below.
            let stored = unpack(pack(number, NEAREST));
            prop_assert!((stored - number).abs() <= number.abs() / 1024.0 * 1.0001);
            prop_assert_eq!(stored.is_sign_negative(), negative);
            // With any dither: one of the two neighbors, a full step at most.
            let noise = dither(salt, index);
            prop_assert!(noise < 1 << DROPPED_BITS);
            let dithered = unpack(pack(number, noise));
            prop_assert!((dithered - number).abs() <= number.abs() / 512.0 * 1.0001);
            // A stored number is stored again as it is, whatever the dither.
            prop_assert_eq!(pack(stored, noise), pack(number, NEAREST));
        }

        #[test]
        fn compact_numbers_keep_their_order(a in -1.0e9_f32..1.0e9, b in -1.0e9_f32..1.0e9) {
            let (low, high) = if a <= b { (a, b) } else { (b, a) };
            prop_assert!(unpack(pack(low, NEAREST)) <= unpack(pack(high, NEAREST)));
        }

        #[test]
        fn dithered_rounding_is_right_on_average(mantissa in 1.0_f32..2.0, salt in any::<u64>()) {
            // The mean over many places is close to the number itself.
            let count = 4_000_u16;
            let total: f64 = (0..count)
                .map(|index| f64::from(unpack(pack(mantissa, dither(salt, usize::from(index))))))
                .sum();
            let mean = total / f64::from(count);
            // A step is 1/512, and the mean of 4,000 draws is far closer.
            prop_assert!((mean - f64::from(mantissa)).abs() < 1.0 / 512.0 / 10.0);
        }
    }
}
