//! Flops: their types and samples of them.

use std::collections::BTreeMap;

use reisko_cards::Card;
use serde::Serialize;

/// A job with at most this many flops is measured in full.
pub(crate) const MEASURE_ALL: usize = 10;

/// The kind of a flop by its ranks and suits. Flops of one kind have the
/// same symmetries, so their solves are of a similar size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FlopType {
    /// Three ranks in three suits.
    Rainbow,
    /// Three ranks in two suits.
    TwoTone,
    /// Three ranks in one suit.
    Monotone,
    /// Two cards of one rank.
    Paired,
    /// Three cards of one rank.
    Trips,
}

impl FlopType {
    /// Returns the type of a flop.
    pub(crate) fn of(flop: [Card; 3]) -> FlopType {
        let [first, second, third] = flop;
        let different = |a: bool, b: bool, c: bool| 3 - usize::from(a) - usize::from(b || c);
        let ranks = different(
            first.rank() == second.rank(),
            first.rank() == third.rank(),
            second.rank() == third.rank(),
        );
        let suits = different(
            first.suit() == second.suit(),
            first.suit() == third.suit(),
            second.suit() == third.suit(),
        );
        match (ranks, suits) {
            (1, _) => FlopType::Trips,
            (2, _) => FlopType::Paired,
            (_, 3) => FlopType::Rainbow,
            (_, 2) => FlopType::TwoTone,
            _ => FlopType::Monotone,
        }
    }
}

/// The generator `SplitMix64` of Steele, Lea and Flood, "Fast splittable
/// pseudorandom number generators", OOPSLA 2014. It picks the sample of
/// flops, so that the same seed gives the same sample on every machine.
#[derive(Debug)]
pub(crate) struct SplitMix64(u64);

impl SplitMix64 {
    /// Starts the generator with a seed.
    pub(crate) const fn new(seed: u64) -> SplitMix64 {
        SplitMix64(seed)
    }

    /// Returns the next number.
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// Returns a number below `bound`, which is not 0.
    pub(crate) fn below(&mut self, bound: usize) -> usize {
        let bound = u64::try_from(bound).unwrap_or(u64::MAX).max(1);
        usize::try_from(self.next() % bound).unwrap_or(0)
    }
}

/// Returns the flops that are measured, in the order of the job: all of
/// them if there are few, and otherwise up to `per_type` flops of every
/// type, picked with the seed.
pub(crate) fn sample_by_type(flops: &[[Card; 3]], per_type: usize, seed: u64) -> Vec<[Card; 3]> {
    if flops.len() <= MEASURE_ALL {
        return flops.to_vec();
    }
    let mut by_type: BTreeMap<FlopType, Vec<usize>> = BTreeMap::new();
    for (index, flop) in flops.iter().enumerate() {
        by_type.entry(FlopType::of(*flop)).or_default().push(index);
    }
    let mut generator = SplitMix64::new(seed);
    let mut picked = Vec::new();
    for indices in by_type.values_mut() {
        // The first steps of a shuffle put a random choice at the front.
        let count = per_type.min(indices.len());
        for place in 0..count {
            let other = place + generator.below(indices.len() - place);
            indices.swap(place, other);
        }
        picked.extend_from_slice(&indices[..count]);
    }
    picked.sort_unstable();
    picked.iter().map(|&index| flops[index]).collect()
}

/// Returns `count` of the flops, picked with the seed, in the order in
/// which they were given. All flops are returned if there are not more.
pub(crate) fn sample(flops: &[[Card; 3]], count: usize, seed: u64) -> Vec<[Card; 3]> {
    let mut indices: Vec<usize> = (0..flops.len()).collect();
    let count = count.min(indices.len());
    let mut generator = SplitMix64::new(seed);
    // The first steps of a shuffle put a random choice at the front.
    for place in 0..count {
        let other = place + generator.below(indices.len() - place);
        indices.swap(place, other);
    }
    indices.truncate(count);
    indices.sort_unstable();
    indices.iter().map(|&index| flops[index]).collect()
}

#[cfg(test)]
mod tests {
    use reisko_cards::canonical_flops;

    use super::*;

    #[test]
    fn a_sample_has_the_asked_number_of_flops_in_their_order() {
        let flops: Vec<[Card; 3]> = canonical_flops().iter().map(|flop| flop.cards()).collect();
        let picked = sample(&flops, 5, 0);
        assert_eq!(picked.len(), 5);
        let places: Vec<usize> = picked
            .iter()
            .map(|flop| flops.iter().position(|other| other == flop).unwrap())
            .collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(sample(&flops, 5, 0), picked);
        assert_ne!(sample(&flops, 5, 1), picked);
        assert_eq!(sample(&flops, 0, 0), Vec::<[Card; 3]>::new());
        assert_eq!(sample(&flops[..3], 5, 0), &flops[..3]);
        assert_eq!(sample(&flops, 2_000, 9), flops);
    }
}
