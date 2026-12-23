//! Suit isomorphism: canonical forms of boards and hands.
//!
//! Suits have no strength in Hold'em, so two situations that differ only by a
//! renaming of suits are strategically the same. This module maps such
//! situations to one canonical representative. The canonical form is defined
//! in the documentation of [`canonicalize`].

use std::collections::BTreeMap;

use crate::{Card, Suit};

/// A permutation of the four suits.
///
/// # Examples
///
/// ```
/// use reisko_cards::{Card, Suit, SuitPermutation};
///
/// // Swap clubs and spades, keep diamonds and hearts.
/// let swap = SuitPermutation::new([Suit::Spades, Suit::Diamonds, Suit::Hearts, Suit::Clubs])
///     .expect("the four suits are distinct");
/// let card: Card = "As".parse()?;
/// assert_eq!(swap.apply(card).to_string(), "Ac");
/// assert_eq!(swap.inverse(), swap);
/// # Ok::<(), reisko_cards::ParseCardError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SuitPermutation([Suit; 4]);

impl SuitPermutation {
    /// The number of suit permutations.
    pub const COUNT: usize = 24;

    /// The permutation that maps every suit to itself.
    pub const IDENTITY: SuitPermutation = SuitPermutation(Suit::ALL);

    /// Builds a permutation from the images of clubs, diamonds, hearts and
    /// spades, in this order.
    ///
    /// Returns `None` if the images are not four distinct suits.
    #[must_use]
    pub fn new(images: [Suit; 4]) -> Option<SuitPermutation> {
        let mut seen = [false; Suit::COUNT];
        for suit in images {
            let slot = &mut seen[usize::from(suit.index())];
            if *slot {
                return None;
            }
            *slot = true;
        }
        Some(SuitPermutation(images))
    }

    /// All 24 permutations, ordered by their images of clubs, then diamonds,
    /// then hearts, then spades. The identity comes first.
    pub const ALL: [SuitPermutation; SuitPermutation::COUNT] = {
        let mut all = [SuitPermutation::IDENTITY; SuitPermutation::COUNT];
        let mut count = 0;
        let mut clubs = 0;
        while clubs < Suit::COUNT {
            let mut diamonds = 0;
            while diamonds < Suit::COUNT {
                let mut hearts = 0;
                while hearts < Suit::COUNT {
                    let mut spades = 0;
                    while spades < Suit::COUNT {
                        let distinct = clubs != diamonds
                            && clubs != hearts
                            && clubs != spades
                            && diamonds != hearts
                            && diamonds != spades
                            && hearts != spades;
                        if distinct {
                            all[count] = SuitPermutation([
                                Suit::ALL[clubs],
                                Suit::ALL[diamonds],
                                Suit::ALL[hearts],
                                Suit::ALL[spades],
                            ]);
                            count += 1;
                        }
                        spades += 1;
                    }
                    hearts += 1;
                }
                diamonds += 1;
            }
            clubs += 1;
        }
        all
    };

    /// Returns the images of clubs, diamonds, hearts and spades, in this
    /// order.
    #[must_use]
    pub const fn images(self) -> [Suit; 4] {
        self.0
    }

    /// Returns the suit that the given suit is mapped to.
    #[must_use]
    pub const fn apply_suit(self, suit: Suit) -> Suit {
        self.0[suit.index() as usize]
    }

    /// Returns the given card with its suit mapped. The rank is kept.
    #[must_use]
    pub const fn apply(self, card: Card) -> Card {
        Card::new(card.rank(), self.apply_suit(card.suit()))
    }

    /// Returns the permutation that undoes this one.
    #[must_use]
    pub fn inverse(self) -> SuitPermutation {
        let mut images = Suit::ALL;
        for suit in Suit::ALL {
            images[usize::from(self.apply_suit(suit).index())] = suit;
        }
        SuitPermutation(images)
    }
}

/// The default permutation is the identity.
impl Default for SuitPermutation {
    fn default() -> SuitPermutation {
        SuitPermutation::IDENTITY
    }
}

/// Maps groups of cards to their canonical form under suit permutation.
///
/// Suits have no strength in Hold'em, so two situations that differ only by a
/// renaming of suits are strategically the same. This function maps them to
/// one representative.
///
/// Returns the canonical groups, each sorted by card identifier, and the
/// permutation that was applied to the input. The cards are not checked for
/// duplicates.
///
/// # Canonical form
///
/// The input is a sequence of card groups, for example a flop, or a hand
/// followed by a board. The order of the groups matters. The order of the
/// cards inside a group does not.
///
/// For each of the 24 suit permutations, the permutation is applied to every
/// card and each group is sorted by card identifier in ascending order. The
/// canonical form is the result that is smallest when the groups are compared
/// in order, card by card, by identifier. If several permutations give the
/// canonical form, the first one in the order of [`SuitPermutation::ALL`] is
/// returned.
///
/// This definition is fixed. Stored data depends on it.
///
/// # Examples
///
/// ```
/// use reisko_cards::{Card, canonicalize};
///
/// // A hand followed by a flop.
/// let hand = Card::parse_list("As Ks")?;
/// let flop = Card::parse_list("Qs 7d 2c")?;
/// let (groups, permutation) = canonicalize(&[&hand, &flop]);
///
/// assert_eq!(groups[0], Card::parse_list("Kc Ac")?);
/// assert_eq!(groups[1], Card::parse_list("2d 7h Qc")?);
/// assert_eq!(permutation.apply(hand[0]), groups[0][1]);
/// # Ok::<(), reisko_cards::ParseCardError>(())
/// ```
#[must_use]
pub fn canonicalize(groups: &[&[Card]]) -> (Vec<Vec<Card>>, SuitPermutation) {
    let mut best = (
        permuted(groups, SuitPermutation::IDENTITY),
        SuitPermutation::IDENTITY,
    );
    for permutation in SuitPermutation::ALL {
        let candidate = permuted(groups, permutation);
        if candidate < best.0 {
            best = (candidate, permutation);
        }
    }
    best
}

fn permuted(groups: &[&[Card]], permutation: SuitPermutation) -> Vec<Vec<Card>> {
    groups
        .iter()
        .map(|group| {
            let mut cards: Vec<Card> = group.iter().map(|&card| permutation.apply(card)).collect();
            cards.sort_unstable();
            cards
        })
        .collect()
}

/// Maps a flop to its canonical form under suit permutation.
///
/// Returns the canonical flop, sorted by card identifier, and the permutation
/// that was applied. The result is the same as that of [`canonicalize`] for a
/// single group of three cards.
///
/// # Examples
///
/// ```
/// use reisko_cards::{Card, canonical_flop};
///
/// let flop = Card::parse_list("As Kd 2c")?;
/// let (canonical, _) = canonical_flop([flop[0], flop[1], flop[2]]);
/// assert_eq!(canonical.to_vec(), Card::parse_list("2c Kd Ah")?);
/// # Ok::<(), reisko_cards::ParseCardError>(())
/// ```
#[must_use]
pub fn canonical_flop(flop: [Card; 3]) -> ([Card; 3], SuitPermutation) {
    let mut best = (
        permuted_flop(flop, SuitPermutation::IDENTITY),
        SuitPermutation::IDENTITY,
    );
    for permutation in SuitPermutation::ALL {
        let candidate = permuted_flop(flop, permutation);
        if candidate < best.0 {
            best = (candidate, permutation);
        }
    }
    best
}

fn permuted_flop(flop: [Card; 3], permutation: SuitPermutation) -> [Card; 3] {
    let mut cards = flop.map(|card| permutation.apply(card));
    cards.sort_unstable();
    cards
}

/// A canonical flop together with the number of flops it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CanonicalFlop {
    cards: [Card; 3],
    multiplicity: u8,
}

impl CanonicalFlop {
    /// Returns the three cards of the canonical flop, sorted by card
    /// identifier.
    #[must_use]
    pub const fn cards(self) -> [Card; 3] {
        self.cards
    }

    /// Returns the number of the 22,100 possible flops that have this
    /// canonical form: 4, 12 or 24.
    #[must_use]
    pub const fn multiplicity(self) -> u8 {
        self.multiplicity
    }
}

/// Returns the 1,755 strategically distinct flops, sorted by their cards.
///
/// The multiplicities sum to 22,100, the number of three-card combinations of
/// a 52-card deck.
///
/// # Examples
///
/// ```
/// use reisko_cards::canonical_flops;
///
/// let flops = canonical_flops();
/// assert_eq!(flops.len(), 1_755);
/// let total: u32 = flops.iter().map(|flop| u32::from(flop.multiplicity())).sum();
/// assert_eq!(total, 22_100);
/// ```
#[must_use]
pub fn canonical_flops() -> Vec<CanonicalFlop> {
    let deck: Vec<Card> = Card::all().collect();
    let mut counts: BTreeMap<[Card; 3], u8> = BTreeMap::new();
    for (i, &a) in deck.iter().enumerate() {
        for (j, &b) in deck.iter().enumerate().skip(i + 1) {
            for &c in deck.iter().skip(j + 1) {
                let (canonical, _) = canonical_flop([a, b, c]);
                let count = counts.entry(canonical).or_insert(0);
                *count = count.saturating_add(1);
            }
        }
    }
    counts
        .into_iter()
        .map(|(cards, multiplicity)| CanonicalFlop {
            cards,
            multiplicity,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards(codes: &str) -> Vec<Card> {
        Card::parse_list(codes).unwrap()
    }

    fn flop(codes: &str) -> [Card; 3] {
        cards(codes).try_into().unwrap()
    }

    fn canonical(codes: &str) -> String {
        let (canonical, _) = canonical_flop(flop(codes));
        canonical.map(|card| card.to_string()).join(" ")
    }

    #[test]
    fn there_are_24_distinct_permutations_in_order() {
        let all = SuitPermutation::ALL;
        assert_eq!(all.len(), SuitPermutation::COUNT);
        assert_eq!(all[0], SuitPermutation::IDENTITY);
        assert_eq!(SuitPermutation::default(), SuitPermutation::IDENTITY);
        assert!(all.is_sorted());
        assert!(all.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn new_rejects_repeated_suits() {
        assert_eq!(
            SuitPermutation::new(Suit::ALL),
            Some(SuitPermutation::IDENTITY)
        );
        assert_eq!(
            SuitPermutation::new([Suit::Clubs, Suit::Clubs, Suit::Hearts, Suit::Spades]),
            None
        );
        assert_eq!(SuitPermutation::new([Suit::Spades; 4]), None);
    }

    #[test]
    fn inverse_undoes_the_permutation() {
        for permutation in SuitPermutation::ALL {
            let inverse = permutation.inverse();
            for card in Card::all() {
                assert_eq!(inverse.apply(permutation.apply(card)), card);
                assert_eq!(permutation.apply(card).rank(), card.rank());
            }
            assert_eq!(inverse.inverse(), permutation);
        }
    }

    #[test]
    fn canonical_flops_by_suit_pattern() {
        // Monotone.
        assert_eq!(canonical("As Ks Qs"), "Qc Kc Ac");
        assert_eq!(canonical("Qh Ah Kh"), "Qc Kc Ac");
        // Two-tone: the lowest card gets clubs.
        assert_eq!(canonical("As Ks Qd"), "Qc Kd Ad");
        assert_eq!(canonical("As Kd Qs"), "Qc Kd Ac");
        assert_eq!(canonical("Ad Ks Qs"), "Qc Kc Ad");
        // Rainbow.
        assert_eq!(canonical("As Kd 2c"), "2c Kd Ah");
        assert_eq!(canonical("2h Ac Ks"), "2c Kd Ah");
        // Paired.
        assert_eq!(canonical("Ks Kh 2d"), "2c Kd Kh");
        assert_eq!(canonical("Ks Kd 2d"), "2c Kc Kd");
        assert_eq!(canonical("2s 2h Kd"), "2c 2d Kh");
        assert_eq!(canonical("2s 2h Kh"), "2c 2d Kc");
        // Three of a kind.
        assert_eq!(canonical("7s 7h 7d"), "7c 7d 7h");
    }

    #[test]
    fn canonical_flop_reports_the_applied_permutation() {
        let input = flop("As Kd 2c");
        let (canonical, permutation) = canonical_flop(input);
        let mut mapped = input.map(|card| permutation.apply(card));
        mapped.sort_unstable();
        assert_eq!(mapped, canonical);
        // The first minimal permutation in enumeration order is reported.
        assert_eq!(
            permutation.images(),
            [Suit::Clubs, Suit::Diamonds, Suit::Spades, Suit::Hearts]
        );
    }

    #[test]
    fn a_canonical_flop_maps_to_itself_with_the_identity() {
        for canonical in canonical_flops() {
            assert_eq!(
                canonical_flop(canonical.cards()),
                (canonical.cards(), SuitPermutation::IDENTITY)
            );
        }
    }

    #[test]
    fn there_are_1755_canonical_flops() {
        let flops = canonical_flops();
        assert_eq!(flops.len(), 1_755);
        let total: u32 = flops
            .iter()
            .map(|flop| u32::from(flop.multiplicity()))
            .sum();
        assert_eq!(total, 22_100);

        let count = |multiplicity: u8| {
            flops
                .iter()
                .filter(|flop| flop.multiplicity() == multiplicity)
                .count()
        };
        // Monotone flops of three ranks (286) and three of a kind (13).
        assert_eq!(count(4), 299);
        // Two-tone flops of three ranks (3 * 286) and paired flops (2 * 156).
        assert_eq!(count(12), 1_170);
        // Rainbow flops of three ranks.
        assert_eq!(count(24), 286);
        assert_eq!(count(4) + count(12) + count(24), flops.len());
    }

    #[test]
    fn canonical_flops_are_sorted_and_pinned() {
        let flops = canonical_flops();
        assert!(
            flops
                .windows(2)
                .all(|pair| pair[0].cards() < pair[1].cards())
        );

        let code = |flop: &CanonicalFlop| flop.cards().map(|card| card.to_string()).join(" ");
        assert_eq!(code(&flops[0]), "2c 2d 2h");
        assert_eq!(code(&flops[1]), "2c 2d 3c");
        assert_eq!(code(&flops[2]), "2c 2d 3h");
        assert_eq!(code(&flops[1_754]), "Ac Ad Ah");

        // FNV-1a over the card identifiers and multiplicities of the whole
        // list. Stored data depends on the list, so it must not change.
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for flop in &flops {
            let ids = flop.cards().map(Card::id);
            for byte in [ids[0], ids[1], ids[2], flop.multiplicity()] {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        assert_eq!(hash, 12_558_351_812_931_807_368);
    }

    #[test]
    fn canonicalize_handles_a_hand_and_a_board() {
        let hand = cards("As Ks");
        let board = cards("Qs 7d 2c");
        let (groups, permutation) = canonicalize(&[&hand, &board]);
        assert_eq!(groups, vec![cards("Kc Ac"), cards("2d 7h Qc")]);
        assert_eq!(permutation.apply(hand[0]), groups[0][1]);

        // With the board first, the board takes the lowest suits.
        let (groups, _) = canonicalize(&[&board, &hand]);
        assert_eq!(groups, vec![cards("2c 7d Qh"), cards("Kh Ah")]);
    }

    #[test]
    fn canonicalize_matches_canonical_flop() {
        for canonical in canonical_flops() {
            let (groups, permutation) = canonicalize(&[&canonical.cards()]);
            assert_eq!(groups, vec![canonical.cards().to_vec()]);
            assert_eq!(permutation, SuitPermutation::IDENTITY);
        }
    }

    #[test]
    fn canonicalize_accepts_empty_input() {
        assert_eq!(canonicalize(&[]), (vec![], SuitPermutation::IDENTITY));
        assert_eq!(
            canonicalize(&[&[], &[]]),
            (vec![vec![], vec![]], SuitPermutation::IDENTITY)
        );
    }
}
