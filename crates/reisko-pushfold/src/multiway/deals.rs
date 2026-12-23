//! A seeded sample of deals: hole cards for every seat and a board.

use rand::rngs::ChaCha8Rng;
use rand::{RngExt, SeedableRng};
use reisko_cards::Card;
use reisko_eval::evaluate_unchecked;
use reisko_ranges::HandClass;

use crate::equity_table::class_index;

/// The number of bits that hold the rank of one seat in a packed list of
/// ranks.
pub(crate) const RANK_BITS: usize = 4;

/// A seeded sample of deals: the deals that [`MultiwayGame`] is solved on.
///
/// Each deal gives every seat a hand and adds a board. The sample keeps the
/// hand class of every seat and the order of the hands at a showdown on the
/// board. Every deal is drawn from a full deck, independently of the others.
/// The same arguments give the same deals on every machine.
///
/// [`MultiwayGame`]: crate::MultiwayGame
///
/// # Examples
///
/// ```
/// use reisko_pushfold::Deals;
///
/// let deals = Deals::new(3, 1_000, 7).ok_or("2 to 9 seats")?;
/// assert_eq!((deals.seats(), deals.len()), (3, 1_000));
/// // A class is an index into `HandClass::all()`.
/// assert!(deals.class(0, 2) < Some(169));
/// // The best hand of a deal has rank 0.
/// assert!((0..3).any(|seat| deals.rank(0, seat) == Some(0)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deals {
    /// The number of seats.
    pub(crate) seats: usize,
    /// The index of the hand class of each seat, deal by deal.
    pub(crate) classes: Vec<usize>,
    /// The showdown ranks of each deal, with four bits per seat. Rank 0 is
    /// the best hand. Equal hands have equal ranks, and the ranks of a deal
    /// have no gaps.
    pub(crate) ranks: Vec<u64>,
}

impl Deals {
    /// Deals hole cards to every seat and a board, `count` times, with a
    /// generator seeded by `seed`.
    ///
    /// Returns `None` if the number of seats is not from 2 to 9.
    #[must_use]
    pub fn new(seats: usize, count: usize, seed: u64) -> Option<Deals> {
        (2..=crate::MAX_PLAYERS)
            .contains(&seats)
            .then(|| Deals::sample(seats, count, seed))
    }

    /// Returns the number of seats.
    #[must_use]
    pub const fn seats(&self) -> usize {
        self.seats
    }

    /// Returns the number of deals.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.ranks.len()
    }

    /// Returns `true` if the sample has no deals.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.ranks.is_empty()
    }

    /// Returns the hand class of a seat in a deal, as its position in
    /// [`HandClass::all`], or `None` if there is no such deal or seat.
    #[must_use]
    pub fn class(&self, deal: usize, seat: usize) -> Option<usize> {
        (deal < self.len() && seat < self.seats).then(|| self.classes[deal * self.seats + seat])
    }

    /// Returns the showdown rank of a seat in a deal, or `None` if there is
    /// no such deal or seat. Rank 0 is the best hand. Equal hands have
    /// equal ranks, and the ranks of a deal have no gaps.
    #[must_use]
    pub fn rank(&self, deal: usize, seat: usize) -> Option<u8> {
        (deal < self.len() && seat < self.seats).then(|| rank_of(self.ranks[deal], seat))
    }

    /// Returns the class index of a seat in a deal that exists.
    pub(crate) fn class_at(&self, deal: usize, seat: usize) -> usize {
        self.classes[deal * self.seats + seat]
    }

    /// Deals hole cards to every seat and a board, `count` times, with a
    /// generator seeded by `seed`. The number of seats must be valid.
    ///
    /// Every deal is drawn from a full deck, independently of the others.
    /// The same arguments give the same deals.
    pub(crate) fn sample(seats: usize, count: usize, seed: u64) -> Deals {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut deck: Vec<Card> = Card::all().collect();
        let dealt = 2 * seats + 5;
        let mut classes = Vec::with_capacity(count * seats);
        let mut ranks = Vec::with_capacity(count);
        let mut values = Vec::with_capacity(seats);
        for _ in 0..count {
            // A partial shuffle: the first cards of the deck are a uniform
            // draw without replacement, whatever the order of the deck was.
            for position in 0..dealt {
                let other = rng.random_range(position..deck.len());
                deck.swap(position, other);
            }
            let (hole, rest) = deck.split_at(2 * seats);
            let board = &rest[..5];
            values.clear();
            let (hands, _) = hole.as_chunks::<2>();
            for hand in hands {
                classes.push(class_index(HandClass::of(*hand)));
                let mut cards = [hand[0]; 7];
                cards[1] = hand[1];
                cards[2..].copy_from_slice(board);
                values.push(evaluate_unchecked(&cards));
            }
            ranks.push(pack_ranks(&values));
        }
        Deals {
            seats,
            classes,
            ranks,
        }
    }
}

/// Packs the showdown ranks of hands with the given strengths. A larger
/// strength is a better hand. The rank of a hand is the number of different
/// strengths above it.
pub(crate) fn pack_ranks<T: Ord>(strengths: &[T]) -> u64 {
    let mut packed = 0;
    for (seat, strength) in strengths.iter().enumerate() {
        let mut rank = 0u64;
        for (other, above) in strengths.iter().enumerate() {
            // Count each strength above this one once: at its first seat.
            if above > strength && !strengths[..other].contains(above) {
                rank += 1;
            }
        }
        packed |= rank << (seat * RANK_BITS);
    }
    packed
}

/// Returns the rank of a seat from a packed list of ranks.
pub(crate) fn rank_of(packed: u64, seat: usize) -> u8 {
    // The mask keeps four bits, so the value fits.
    u8::try_from((packed >> (seat * RANK_BITS)) & 0xF).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_count_the_different_strengths_above() {
        // Strengths 5, 9, 5, 7: the 9 is best, then the 7, then both 5s.
        let packed = pack_ranks(&[5, 9, 5, 7]);
        let ranks: Vec<u8> = (0..4).map(|seat| rank_of(packed, seat)).collect();
        assert_eq!(ranks, [2, 0, 2, 1]);

        let packed = pack_ranks(&[3, 3, 3]);
        assert_eq!(packed, 0);
        // Nine different strengths use the ranks 0 to 8.
        let packed = pack_ranks(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let ranks: Vec<u8> = (0..9).map(|seat| rank_of(packed, seat)).collect();
        assert_eq!(ranks, [8, 7, 6, 5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn the_same_seed_gives_the_same_deals() {
        let first = Deals::sample(4, 500, 7);
        let second = Deals::sample(4, 500, 7);
        assert_eq!(first.len(), 500);
        assert_eq!(first.classes.len(), 2_000);
        assert_eq!(first.classes, second.classes);
        assert_eq!(first.ranks, second.ranks);

        let other = Deals::sample(4, 500, 8);
        assert_ne!(first.classes, other.classes);
        // A longer sample starts with the shorter one.
        let longer = Deals::sample(4, 600, 7);
        assert_eq!(longer.classes[..2_000], first.classes[..]);
    }

    #[test]
    fn classes_occur_in_proportion_to_their_hands() {
        // With 60,000 deals of 3 seats there are 180,000 hands. A pair class
        // has 6 of the 1,326 hands, so about 814 are expected. The standard
        // deviation of the count is about 28, and the bounds are five of
        // them wide.
        let deals = Deals::sample(3, 60_000, 1);
        let mut counts = vec![0u32; HandClass::COUNT];
        for &class in &deals.classes {
            counts[class] += 1;
        }
        for (class, &count) in HandClass::all().iter().zip(&counts) {
            let hands = f64::from(u8::try_from(class.combo_count()).unwrap());
            let expected = 180_000.0 * hands / 1_326.0;
            let deviation = (expected * (1.0 - hands / 1_326.0)).sqrt();
            let count = f64::from(count);
            assert!(
                (count - expected).abs() < 5.0 * deviation,
                "{class}: {count} instead of {expected}"
            );
        }
    }

    #[test]
    fn at_most_two_seats_hold_aces_and_ranks_have_no_gaps() {
        // Two seats can both hold aces, but three cannot: only four aces
        // exist. The ranks of every deal have no gaps.
        let deals = Deals::sample(5, 20_000, 3);
        let aces = class_index("AA".parse().unwrap());
        for deal in 0..deals.len() {
            let holders = (0..5).filter(|&seat| deals.class_at(deal, seat) == aces);
            assert!(holders.count() <= 2);

            let ranks: Vec<u8> = (0..5)
                .map(|seat| rank_of(deals.ranks[deal], seat))
                .collect();
            let worst = ranks.iter().copied().max().unwrap();
            for rank in 0..=worst {
                assert!(ranks.contains(&rank), "{ranks:?}");
            }
        }
    }

    #[test]
    fn aces_win_most_showdowns_against_one_hand() {
        // Aces have at least 77 percent equity against every other class.
        // Over the deals in which exactly the first of two seats holds aces,
        // they win far more than half of the showdowns.
        let deals = Deals::sample(2, 100_000, 5);
        let aces = class_index("AA".parse().unwrap());
        let (mut held, mut won) = (0.0, 0.0);
        for deal in 0..deals.len() {
            if deals.class_at(deal, 0) == aces && deals.class_at(deal, 1) != aces {
                held += 1.0;
                if rank_of(deals.ranks[deal], 0) < rank_of(deals.ranks[deal], 1) {
                    won += 1.0;
                }
            }
        }
        // About 450 deals. The share of wins is between 0.77 and 0.95, and
        // 0.7 is more than three standard deviations below 0.77.
        assert!(held > 300.0, "{held}");
        assert!(won / held > 0.7, "{won} of {held}");
    }
}
