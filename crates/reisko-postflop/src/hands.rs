use std::cell::OnceCell;
use std::collections::BTreeMap;

use reisko_cards::{Card, SuitPermutation};
use reisko_eval::{HandValue, WeightedHand, evaluate_unchecked};
use reisko_tree::Position;

use crate::PostflopError;
use crate::real::{Real, Work};

/// The hands of one player in a subgame, with everything the solver needs
/// per hand. All lists are parallel.
#[derive(Debug, Clone)]
pub(crate) struct Hands {
    /// The hands in canonical order, highest first. Each hand has its card
    /// with the higher identifier first.
    pub(crate) cards: Vec<[Card; 2]>,
    /// The weight of each hand as the solver uses it: the weight in the
    /// range times `scale`, above 0. The largest one is above one half and
    /// at most 1.
    pub(crate) weights: Vec<f64>,
    /// The same weights with the 32 bits of the working values of an
    /// iteration.
    pub(crate) working: Vec<Work>,
    /// The weight of each hand in the range as it was given, above 0.
    pub(crate) given: Vec<f64>,
    /// The two powers of two that the given weights are multiplied with,
    /// one after the other. The second is 1 unless the weights are near
    /// the smallest numbers.
    ///
    /// Strategies and values do not depend on the scale of the weights of
    /// a range, and a power of two changes no bit of them. The numbers
    /// that a solve stores do depend on it, and compact storage has a
    /// fixed range. With weights near 1 the stored numbers stay in that
    /// range whatever the scale of the range that was given.
    pub(crate) scale: [f64; 2],
    /// The identifiers of the two cards of each hand.
    pub(crate) ids: Vec<[u8; 2]>,
    /// The bits of the two cards of each hand.
    pub(crate) masks: Vec<u64>,
    /// For each hand, the index of the same hand in the other player's
    /// list, or [`NO_TWIN`] if the other player does not hold it.
    pub(crate) twin: Vec<u16>,
    /// For each hand and each of its two cards, the partial sum of the card
    /// that the reach of the hand is added to. See [`Removal::new`].
    parts: Vec<[u16; 2]>,
}

/// The twin of a hand that the other player does not hold. A range has at
/// most 1,326 hands, so no hand has this index.
pub(crate) const NO_TWIN: u16 = u16::MAX;

/// The partial sums of the reach of the hands with one card: four that take
/// turns, and one for the hands that are left when the others have taken
/// the same number.
const PARTS: usize = 5;

impl Hands {
    /// Validates a range and removes the hands blocked by the board.
    pub(crate) fn new(
        range: &[WeightedHand],
        board: &[Card],
        position: Position,
    ) -> Result<Hands, PostflopError> {
        let blocked = board.iter().fold(0u64, |mask, card| mask | card.mask());
        let mut by_hand: BTreeMap<[Card; 2], f64> = BTreeMap::new();
        for &([a, b], weight) in range {
            if a == b {
                return Err(PostflopError::InvalidHand(position));
            }
            if !weight.is_finite() || weight < 0.0 {
                return Err(PostflopError::InvalidWeight(position));
            }
            let hand = if a > b { [a, b] } else { [b, a] };
            if by_hand.insert(hand, weight).is_some() {
                return Err(PostflopError::DuplicateHand(position));
            }
        }
        let kept: Vec<([Card; 2], f64)> = by_hand
            .into_iter()
            .rev()
            .filter(|&(hand, weight)| {
                weight > 0.0 && blocked & (hand[0].mask() | hand[1].mask()) == 0
            })
            .collect();
        if kept.is_empty() {
            return Err(PostflopError::EmptyRange(position));
        }

        let cards: Vec<[Card; 2]> = kept.iter().map(|&(hand, _)| hand).collect();
        // The hands with one card are numbered in their order. Groups of
        // four take the first four partial sums of the card in turn, and
        // the hands after the last full group take the fifth.
        let mut parts = vec![[0; 2]; cards.len()];
        for card in Card::all() {
            let holders = cards.iter().filter(|hand| hand.contains(&card)).count();
            let grouped = holders - holders % 4;
            let with_card = cards
                .iter()
                .zip(&mut parts)
                .filter(|(hand, _)| hand.contains(&card));
            for (place, (hand, parts)) in with_card.enumerate() {
                let part = if place < grouped { place % 4 } else { 4 };
                let slot = usize::from(hand[1] == card);
                parts[slot] = short(PARTS * usize::from(card.id()) + part);
            }
        }
        let given: Vec<f64> = kept.iter().map(|&(_, weight)| weight).collect();
        // The scale is found in two steps, each within the range of the
        // numbers: the smallest weights are further from 1 than one number
        // can express as a factor.
        let mut weights = given.clone();
        let mut scale = [1.0; 2];
        for step in &mut scale {
            let largest = weights.iter().copied().fold(0.0, f64::max);
            while largest * *step > 1.0 && *step > 1e-300 {
                *step *= 0.5;
            }
            while largest * *step <= 0.5 && *step < 1e300 {
                *step *= 2.0;
            }
            for weight in &mut weights {
                *weight *= *step;
            }
        }
        Ok(Hands {
            parts,
            working: weights.iter().map(|&weight| Work::of(weight)).collect(),
            weights,
            given,
            scale,
            ids: cards
                .iter()
                .map(|hand| [hand[0].id(), hand[1].id()])
                .collect(),
            masks: cards
                .iter()
                .map(|hand| hand[0].mask() | hand[1].mask())
                .collect(),
            twin: vec![NO_TWIN; cards.len()],
            cards,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.cards.len()
    }

    /// Returns, for each hand, the index of the hand after a renaming of
    /// suits. Returns `None` if the renaming changes the range: a renamed
    /// hand is missing or has a different weight.
    pub(crate) fn renamed(&self, permutation: SuitPermutation) -> Option<Vec<usize>> {
        let index: BTreeMap<[Card; 2], usize> = self
            .cards
            .iter()
            .enumerate()
            .map(|(index, &hand)| (hand, index))
            .collect();
        self.cards
            .iter()
            .zip(&self.weights)
            .map(|(hand, weight)| {
                let (a, b) = (permutation.apply(hand[0]), permutation.apply(hand[1]));
                let image = *index.get(&if a > b { [a, b] } else { [b, a] })?;
                // Weights are compared exactly: two hands are equivalent only
                // if the range treats them the same.
                (self.weights[image].to_bits() == weight.to_bits()).then_some(image)
            })
            .collect()
    }

    /// Records for each hand where the same hand is in the other player's
    /// list.
    pub(crate) fn link(&mut self, other: &Hands) {
        let index: BTreeMap<[Card; 2], usize> = other
            .cards
            .iter()
            .enumerate()
            .map(|(index, &hand)| (hand, index))
            .collect();
        self.twin = self
            .cards
            .iter()
            .map(|hand| index.get(hand).map_or(NO_TWIN, |&twin| short(twin)))
            .collect();
    }
}

/// The strength of the hands of one player on a board of five cards.
#[derive(Debug, Clone)]
pub(crate) struct Ranking {
    /// The strength of each hand. A hand that contains a board card has a
    /// meaningless strength and must have no reach.
    strength: Vec<HandValue>,
    /// The indices of the hands from the weakest to the strongest.
    by_strength: Vec<usize>,
}

impl Ranking {
    pub(crate) fn new(hands: &Hands, board: &[Card]) -> Ranking {
        let strength: Vec<HandValue> = hands
            .cards
            .iter()
            .map(|hand| {
                let mut seven = board.to_vec();
                seven.extend_from_slice(hand);
                evaluate_unchecked(&seven)
            })
            .collect();
        let mut by_strength: Vec<usize> = (0..strength.len()).collect();
        by_strength.sort_by_key(|&index| strength[index]);
        Ranking {
            strength,
            by_strength,
        }
    }
}

/// The largest number of hands of a range: the pairs of two cards of a
/// deck.
const MAX_HANDS: usize = Card::COUNT * (Card::COUNT - 1) / 2;

/// A list of hands or of steps of a sweep that is kept in place, so that
/// making it allocates nothing.
struct Listed {
    items: [u16; MAX_HANDS],
    len: usize,
}

impl Listed {
    /// Lists the indices that pass a test, in their order.
    fn of(count: usize, test: impl Fn(usize) -> bool) -> Listed {
        let mut listed = Listed {
            items: [0; MAX_HANDS],
            len: 0,
        };
        for index in (0..count.min(MAX_HANDS)).filter(|&index| test(index)) {
            listed.items[listed.len] = short(index);
            listed.len += 1;
        }
        listed
    }

    fn items(&self) -> &[u16] {
        &self.items[..self.len]
    }
}

/// Converts an index of a hand or of a place in a sweep to 16 bits. A range
/// has at most 1,326 hands, so every such index fits.
fn short(index: usize) -> u16 {
    u16::try_from(index).unwrap_or(u16::MAX)
}

/// Returns the sum of a list of numbers.
///
/// Four partial sums keep the additions independent of each other, which is
/// faster than one running sum. The order of the additions is fixed, so the
/// result is the same on every run.
fn sum<R: Real>(values: &[R]) -> R {
    let mut sums = [R::ZERO; 4];
    let (chunks, rest) = values.as_chunks::<4>();
    for chunk in chunks {
        sums[0] += chunk[0];
        sums[1] += chunk[1];
        sums[2] += chunk[2];
        sums[3] += chunk[3];
    }
    let rest: R = rest.iter().copied().sum();
    (sums[0] + sums[1]) + (sums[2] + sums[3]) + rest
}

/// Sums of the other player's reach that account for card removal.
pub(crate) struct Removal<'a, R> {
    /// The sum over all hands.
    total: R,
    /// The part of the total below which a difference is not trusted.
    floor: R,
    /// The sum over the hands that contain each card. The list is longer
    /// than the deck, so that a card reads its sum without a check.
    by_card: [R; CARD_SLOTS],
    /// The bits of the two cards of each hand of the other player.
    masks: &'a [u64],
    /// The hands of the other player with a reach above 0. The list is
    /// made when the first hand is counted one by one.
    reaching: OnceCell<Listed>,
}

/// The length of a list with a number for every card: the next power of
/// two above the number of cards.
const CARD_SLOTS: usize = 64;

impl<R: Real> Removal<'_, R> {
    /// Sums the reach of the other player's hands, in total and per card.
    ///
    /// The sum of a card is made of five partial sums, which are added up
    /// in a fixed order. One pass over the hands adds the reach of each
    /// hand to one partial sum of each of its two cards.
    pub(crate) fn new<'a>(other: &'a Hands, reach: &[R]) -> Removal<'a, R> {
        let mut parts = [R::ZERO; PARTS * Card::COUNT];
        for (&reach, places) in reach.iter().zip(&other.parts) {
            parts[usize::from(places[0])] += reach;
            parts[usize::from(places[1])] += reach;
        }
        let mut by_card = [R::ZERO; CARD_SLOTS];
        for (sum, parts) in by_card.iter_mut().zip(parts.as_chunks::<PARTS>().0) {
            *sum = (parts[0] + parts[1]) + (parts[2] + parts[3]) + parts[4];
        }
        let total = sum(reach);
        Removal {
            total,
            floor: total * R::NEARLY_CANCELED,
            by_card,
            masks: &other.masks,
            reaching: OnceCell::new(),
        }
    }

    /// Returns the reach of the other player's hands that share no card with
    /// the own hand at `index`.
    ///
    /// The hands that contain either card are subtracted. The one hand that
    /// contains both, the same hand in the other player's list, is
    /// subtracted twice and added back.
    ///
    /// When almost every hand of the other player shares a card with the
    /// own hand, the terms cancel, and rounding can leave a rest that is
    /// not exactly 0, or hide a small one. Where the rest is below a small
    /// share of the total reach, the hands that share no card are added up
    /// one by one instead: the result is then exactly 0 if there is none,
    /// and exact to the last bit of the sum if there are some. The share is
    /// a billionth with 64 bits and a thousandth with 32 bits. See
    /// [`Real::NEARLY_CANCELED`].
    /// Only the hands with a reach are looked at, so a node that the
    /// other player does not come to, or comes to with few hands, costs
    /// little.
    pub(crate) fn compatible(&self, own: &Hands, index: usize, reach: &[R]) -> R {
        self.rest(own.ids[index], own.twin[index], own.masks[index], reach)
    }

    /// Returns the reach of the other player's hands that share no card
    /// with a hand of two cards. `twin` is the index of the same hand in
    /// the other player's list and `held` the bits of the two cards. See
    /// [`Removal::compatible`].
    #[inline]
    fn rest(&self, cards: [u8; 2], twin: u16, held: u64, reach: &[R]) -> R {
        let [a, b] = cards.map(|card| usize::from(card) % CARD_SLOTS);
        let twin = *reach.get(usize::from(twin)).unwrap_or(&R::ZERO);
        let rest = self.total - self.by_card[a] - self.by_card[b] + twin;
        if rest > self.floor {
            return rest;
        }
        self.counted(held, reach)
    }

    /// Adds up the reach of the hands that share no card with a hand, one
    /// by one. This is the rare path of [`Removal::compatible`].
    #[cold]
    fn counted(&self, held: u64, reach: &[R]) -> R {
        if self.total <= R::ZERO {
            return R::ZERO;
        }
        let reaching = self
            .reaching
            .get_or_init(|| Listed::of(reach.len(), |hand| reach[hand] > R::ZERO));
        reaching
            .items()
            .iter()
            .map(|&hand| usize::from(hand))
            .filter(|&hand| self.masks[hand] & held == 0)
            .map(|hand| reach[hand])
            .sum()
    }
}

/// Computes, for every hand of a player, the reach of the other player's
/// hands that the hand faces: those that can be held at the same time.
/// This is the value of a fold with a payoff of one chip.
pub(crate) fn facing_reach<R: Real>(own: &Hands, other: &Hands, reach: &[R], facing: &mut [R]) {
    fold_values(1.0, own, other, reach, facing);
}

/// Computes the value of a fold for every hand of a player: the payoff times
/// the reach of the other player's hands that can be held at the same time.
pub(crate) fn fold_values<R: Real>(
    payoff: f64,
    own: &Hands,
    other: &Hands,
    reach: &[R],
    values: &mut [R],
) {
    let payoff = R::of(payoff);
    let removal = Removal::new(other, reach);
    let hands = own.ids.iter().zip(&own.twin).zip(&own.masks);
    for (value, ((&cards, &twin), &held)) in values.iter_mut().zip(hands) {
        *value = payoff * removal.rest(cards, twin, held, reach);
    }
}

/// One hand of the other player in a sweep.
#[derive(Debug, Clone, Copy)]
struct Swept {
    hand: u16,
    /// For each card of the hand, the place in the trail of the running sum
    /// of the card before this hand: where the hand before it with the card
    /// wrote, or place 0, which holds a zero.
    before: [u16; 2],
    cards: [u8; 2],
}

/// Where a hand of the player reads its showdown value in the trail of a
/// sweep. Every field but the last is a place in the trail.
#[derive(Debug, Clone, Copy)]
struct Reader {
    /// The reach of the other player's hands that are weaker.
    weaker: u16,
    /// The reach of the other player's hands that are weaker or equal.
    not_stronger: u16,
    /// For each card of the hand, the reach of the weaker hands with that
    /// card.
    below: [u16; 2],
    /// The same for the hands that are weaker or equal.
    up_to: [u16; 2],
    /// The same for all hands.
    all: [u16; 2],
    /// The index of the same hand in the other player's list, or
    /// [`NO_TWIN`] if the other player does not hold it.
    twin: u16,
}

/// Everything about a showdown on a board of five cards that does not
/// depend on the reach: the other player's hands from the weakest to the
/// strongest, and for each hand of the player where to read its value.
///
/// A sweep walks the other player's hands in this order once and writes a
/// trail of running sums. The trail starts with three zeros. Each hand then
/// adds three numbers: the reach of all hands so far, and for each of its
/// two cards the reach of the hands so far that contain the card. So the
/// hand at step `t` writes to the places `3 * (t + 1)` and the two after it.
#[derive(Debug, Clone)]
pub(crate) struct Sweep {
    order: Vec<Swept>,
    readers: Vec<Reader>,
    /// The two cards of each hand of the player.
    cards: Vec<[u8; 2]>,
}

impl Sweep {
    /// Prepares the showdowns of a player against the other player on a
    /// board.
    pub(crate) fn new(own: (&Hands, &Ranking), other: (&Hands, &Ranking)) -> Sweep {
        let (own, own_ranking) = own;
        let (other, other_ranking) = other;
        let strengths: Vec<HandValue> = other_ranking
            .by_strength
            .iter()
            .map(|&hand| other_ranking.strength[hand])
            .collect();
        // For each card, the steps of the sweep at which it occurs and the
        // places they write its running sum to.
        let mut occurrences: Vec<Vec<(usize, usize)>> = vec![Vec::new(); Card::COUNT];
        let mut order = Vec::with_capacity(other.len());
        for (step, &hand) in other_ranking.by_strength.iter().enumerate() {
            let cards = other.ids[hand];
            let mut before = [0; 2];
            for (slot, &card) in cards.iter().enumerate() {
                let places = &mut occurrences[usize::from(card)];
                before[slot] = short(places.last().map_or(0, |&(_, place)| place));
                places.push((step, 3 * (step + 1) + 1 + slot));
            }
            order.push(Swept {
                hand: short(hand),
                before,
                cards,
            });
        }
        // The place of the running sum of a card after the first `end`
        // steps. Place 0 holds a zero.
        let place = |card: u8, end: usize| {
            let list = &occurrences[usize::from(card)];
            let count = list.partition_point(|&(step, _)| step < end);
            short(count.checked_sub(1).map_or(0, |last| list[last].1))
        };
        let readers = (0..own.len())
            .map(|hand| {
                let strength = own_ranking.strength[hand];
                let weaker = strengths.partition_point(|&other| other < strength);
                let not_stronger = strengths.partition_point(|&other| other <= strength);
                let [a, b] = own.ids[hand];
                Reader {
                    weaker: short(3 * weaker),
                    not_stronger: short(3 * not_stronger),
                    below: [place(a, weaker), place(b, weaker)],
                    up_to: [place(a, not_stronger), place(b, not_stronger)],
                    all: [place(a, order.len()), place(b, order.len())],
                    twin: own.twin[hand],
                }
            })
            .collect();
        Sweep {
            order,
            readers,
            cards: own.ids.clone(),
        }
    }
}

/// The length of the working memory of a sweep. A trail has three numbers
/// for each hand of a range and three more, and a range has at most
/// [`MAX_HANDS`] hands, so every place of a trail is below this length. A
/// power of two lets a place be reduced to the length without a check.
pub(crate) const TRAIL: usize = 4096;
const _: () = assert!(3 * (MAX_HANDS + 1) <= TRAIL);

/// Computes the value of a showdown for every hand of a player.
///
/// `payoffs` holds the payoff for a win, a tie and a loss. `sweep` is the
/// prepared showdown of the player against the other player on the board,
/// and `reach` is the reach of the other player's hands. A hand of the other
/// player counts only if it shares no card with the player's hand.
///
/// The cost is linear in the number of hands: one sweep over the other
/// player's hands and one pass over the player's hands.
///
/// The pass reads differences of running sums. For a hand that almost
/// every hand of the other player blocks, the terms cancel and what is
/// left can be rounding. Such a hand is valued by adding up the hands that
/// it can meet one by one, as [`Removal::compatible`] does.
///
/// `trail` is working memory of at least [`TRAIL`] numbers. What it holds
/// before the call does not matter.
pub(crate) fn showdown_values<R: Real>(
    payoffs: [f64; 3],
    sweep: &Sweep,
    reach: &[R],
    values: &mut [R],
    trail: &mut [R],
) {
    let [win, tie, lose] = payoffs.map(R::of);
    // A slice of this length can be read at any place below the length
    // without a check.
    let trail = &mut trail[..TRAIL];
    trail[..3].fill(R::ZERO);
    let mut total = R::ZERO;
    for (step, swept) in sweep.order.iter().enumerate() {
        let value = reach[usize::from(swept.hand)];
        total += value;
        // The running sum of each card is read where the hand before with
        // the card wrote it.
        let first = trail[usize::from(swept.before[0]) % TRAIL] + value;
        let second = trail[usize::from(swept.before[1]) % TRAIL] + value;
        let at = 3 * (step + 1);
        trail[at % TRAIL] = total;
        trail[(at + 1) % TRAIL] = first;
        trail[(at + 2) % TRAIL] = second;
    }
    let trail = &*trail;

    // The steps of the sweep whose hand has a reach, listed when the first
    // hand is valued one by one.
    let mut reaching: Option<Listed> = None;
    // Without reach of the other player no hand is valued one by one.
    let floor = if total > R::ZERO {
        total * R::NEARLY_CANCELED
    } else {
        R::NEG_INFINITY
    };
    for (hand, (value, reader)) in values.iter_mut().zip(&sweep.readers).enumerate() {
        let at = |place: u16| trail[usize::from(place) % TRAIL];
        // The reach of the hands up to a point that share no card with the
        // player's hand.
        let read = |hands: u16, cards: [u16; 2]| at(hands) - at(cards[0]) - at(cards[1]);
        // The same hand in the other player's list ties. It contains both
        // cards, so it is subtracted twice and added back.
        let twin = *reach.get(usize::from(reader.twin)).unwrap_or(&R::ZERO);
        let weaker = read(reader.weaker, reader.below);
        let not_stronger = read(reader.not_stronger, reader.up_to) + twin;
        let all = total - at(reader.all[0]) - at(reader.all[1]) + twin;
        *value = win * weaker + tie * (not_stronger - weaker) + lose * (all - not_stronger);
        if all <= floor {
            *value = counted_showdown(payoffs, sweep, reach, hand, &mut reaching);
        }
    }
}

/// Computes the value of a showdown for every hand of a player like
/// [`showdown_values`], and with it the reach of the other player's hands
/// that every hand faces, like [`facing_reach`].
///
/// The sweep of a showdown has this reach already: it is the sum over the
/// weaker, the equal and the stronger hands that a hand can meet. So a
/// fold at the same place needs no pass over the hands of its own. The sum
/// is added up in the order of the sweep, so it can differ from that of
/// [`facing_reach`] in its last bits.
///
/// The body repeats that of [`showdown_values`] on purpose. One function
/// for both, with a switch that is known when it is compiled, made an
/// iteration of the turn of the reference game about 3 milliseconds slower.
pub(crate) fn showdown_and_facing<R: Real>(
    payoffs: [f64; 3],
    sweep: &Sweep,
    reach: &[R],
    out: (&mut [R], &mut [R]),
    trail: &mut [R],
) {
    let (values, facing) = out;
    let [win, tie, lose] = payoffs.map(R::of);
    // A slice of this length can be read at any place below the length
    // without a check.
    let trail = &mut trail[..TRAIL];
    trail[..3].fill(R::ZERO);
    let mut total = R::ZERO;
    for (step, swept) in sweep.order.iter().enumerate() {
        let value = reach[usize::from(swept.hand)];
        total += value;
        // The running sum of each card is read where the hand before with
        // the card wrote it.
        let first = trail[usize::from(swept.before[0]) % TRAIL] + value;
        let second = trail[usize::from(swept.before[1]) % TRAIL] + value;
        let at = 3 * (step + 1);
        trail[at % TRAIL] = total;
        trail[(at + 1) % TRAIL] = first;
        trail[(at + 2) % TRAIL] = second;
    }
    let trail = &*trail;

    // The steps of the sweep whose hand has a reach, listed when the first
    // hand is valued one by one.
    let mut reaching: Option<Listed> = None;
    // Without reach of the other player no hand is valued one by one.
    let floor = if total > R::ZERO {
        total * R::NEARLY_CANCELED
    } else {
        R::NEG_INFINITY
    };
    let rows = values.iter_mut().zip(facing.iter_mut()).zip(&sweep.readers);
    for (hand, ((value, faced), reader)) in rows.enumerate() {
        let at = |place: u16| trail[usize::from(place) % TRAIL];
        // The reach of the hands up to a point that share no card with the
        // player's hand.
        let read = |hands: u16, cards: [u16; 2]| at(hands) - at(cards[0]) - at(cards[1]);
        // The same hand in the other player's list ties. It contains both
        // cards, so it is subtracted twice and added back.
        let twin = *reach.get(usize::from(reader.twin)).unwrap_or(&R::ZERO);
        let weaker = read(reader.weaker, reader.below);
        let not_stronger = read(reader.not_stronger, reader.up_to) + twin;
        let all = total - at(reader.all[0]) - at(reader.all[1]) + twin;
        *value = win * weaker + tie * (not_stronger - weaker) + lose * (all - not_stronger);
        *faced = all;
        if all <= floor {
            *value = counted_showdown(payoffs, sweep, reach, hand, &mut reaching);
            // Counted one by one, the reach that the hand faces is a
            // showdown that pays one chip whatever the result.
            *faced = counted_showdown([1.0; 3], sweep, reach, hand, &mut reaching);
        }
    }
}

/// Values a showdown for one hand of the player by adding up the hands
/// that it can meet one by one. This is the rare path of
/// [`showdown_values`].
#[cold]
fn counted_showdown<R: Real>(
    payoffs: [f64; 3],
    sweep: &Sweep,
    reach: &[R],
    hand: usize,
    reaching: &mut Option<Listed>,
) -> R {
    let payoffs = payoffs.map(R::of);
    let steps = reaching.get_or_insert_with(|| {
        Listed::of(sweep.order.len(), |step| {
            reach[usize::from(sweep.order[step].hand)] > R::ZERO
        })
    });
    let reader = &sweep.readers[hand];
    let cards = sweep.cards[hand];
    // The steps below `weaker / 3` are weaker hands, those below
    // `not_stronger / 3` are equal, and the rest are stronger.
    let mut sums = [R::ZERO; 3];
    for &step in steps.items() {
        let swept = sweep.order[usize::from(step)];
        if swept.cards.iter().any(|card| cards.contains(card)) {
            continue;
        }
        let kind = if 3 * step < reader.weaker {
            0
        } else if 3 * step < reader.not_stronger {
            1
        } else {
            2
        };
        sums[kind] += reach[usize::from(swept.hand)];
    }
    payoffs[0] * sums[0] + payoffs[1] * sums[1] + payoffs[2] * sums[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    const OOP: Position = Position::OutOfPosition;
    const IP: Position = Position::InPosition;

    fn cards(codes: &str) -> Vec<Card> {
        Card::parse_list(codes).unwrap()
    }

    fn range(hands: &[(&str, f64)]) -> Vec<WeightedHand> {
        hands
            .iter()
            .map(|&(codes, weight)| {
                let cards = cards(codes);
                ([cards[0], cards[1]], weight)
            })
            .collect()
    }

    /// The hands of both players with their rankings on the board.
    struct Table {
        own: Hands,
        other: Hands,
        own_ranking: Ranking,
        other_ranking: Ranking,
    }

    impl Table {
        fn showdown(&self, payoffs: [f64; 3], reach: &[f64]) -> Vec<f64> {
            let sweep = Sweep::new(
                (&self.own, &self.own_ranking),
                (&self.other, &self.other_ranking),
            );
            let mut values = vec![0.0; self.own.len()];
            // The trail starts with numbers that must not matter.
            let mut trail = vec![f64::NAN; TRAIL];
            showdown_values(payoffs, &sweep, reach, &mut values, &mut trail);
            values
        }
    }

    fn table(board: &str, first: &[WeightedHand], second: &[WeightedHand]) -> Table {
        let board = cards(board);
        let mut own = Hands::new(first, &board, OOP).unwrap();
        let mut other = Hands::new(second, &board, IP).unwrap();
        own.link(&other);
        other.link(&own);
        Table {
            own_ranking: Ranking::new(&own, &board),
            other_ranking: Ranking::new(&other, &board),
            own,
            other,
        }
    }

    fn linked(board: &str, first: &[(&str, f64)], second: &[(&str, f64)]) -> Table {
        table(board, &range(first), &range(second))
    }

    /// The value of every hand by comparing it with every hand of the other
    /// player.
    fn brute_force(payoffs: [f64; 3], table: &Table, reach: &[f64]) -> Vec<f64> {
        let (own, other) = (&table.own, &table.other);
        (0..own.len())
            .map(|i| {
                let mut value = 0.0;
                for j in 0..other.len() {
                    let shared = own.cards[i]
                        .iter()
                        .any(|card| other.cards[j].contains(card));
                    if shared {
                        continue;
                    }
                    let payoff =
                        match table.own_ranking.strength[i].cmp(&table.other_ranking.strength[j]) {
                            std::cmp::Ordering::Greater => payoffs[0],
                            std::cmp::Ordering::Equal => payoffs[1],
                            std::cmp::Ordering::Less => payoffs[2],
                        };
                    value += payoff * reach[j];
                }
                value
            })
            .collect()
    }

    fn assert_close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-9, "{actual:?} is not {expected:?}");
        }
    }

    #[test]
    fn hands_are_validated_and_sorted() {
        let board = cards("Ks 7d 4c 3h 2s");
        let hands = Hands::new(
            &range(&[
                ("7h 7c", 0.5),
                ("Ah Kh", 1.0),
                ("Kc Kd", 1.0),
                ("Ks Qs", 1.0),
                ("9h 8h", 0.0),
            ]),
            &board,
            OOP,
        )
        .unwrap();
        // The hand with the king of spades is blocked, and the hand with
        // weight 0 is dropped. The rest is sorted from high to low, each hand
        // with its higher card first.
        assert_eq!(
            hands.cards,
            [
                [cards("Ah")[0], cards("Kh")[0]],
                [cards("Kd")[0], cards("Kc")[0]],
                [cards("7h")[0], cards("7c")[0]]
            ]
        );
        assert_eq!(hands.weights, [1.0, 1.0, 0.5]);
        assert_eq!(
            hands.masks[0],
            cards("Ah")[0].mask() | cards("Kh")[0].mask()
        );
        // Weakest first: top pair, three sevens, three kings.
        assert_eq!(Ranking::new(&hands, &board).by_strength, [0, 2, 1]);

        let error = |hands: &[(&str, f64)]| Hands::new(&range(hands), &board, IP).unwrap_err();
        assert_eq!(error(&[("Ah Ah", 1.0)]), PostflopError::InvalidHand(IP));
        assert_eq!(error(&[("Ah Kh", -1.0)]), PostflopError::InvalidWeight(IP));
        assert_eq!(
            error(&[("Ah Kh", f64::NAN)]),
            PostflopError::InvalidWeight(IP)
        );
        assert_eq!(
            error(&[("Ah Kh", 1.0), ("Kh Ah", 0.5)]),
            PostflopError::DuplicateHand(IP)
        );
        assert_eq!(error(&[("Ks Qs", 1.0)]), PostflopError::EmptyRange(IP));
        assert_eq!(error(&[]), PostflopError::EmptyRange(IP));
    }

    #[test]
    fn fold_values_remove_shared_cards() {
        // The own hand Ah Kh shares a card with Ah Qh and is the same hand as
        // the third one, so only the first hand of the other player counts.
        let table = linked(
            "Ks 7d 4c 3h 2s",
            &[("Ah Kh", 1.0), ("9c 8c", 1.0)],
            &[("Qc Qd", 0.5), ("Ah Qh", 0.25), ("Ah Kh", 2.0)],
        );
        // The other player's hands in canonical order: Ah Kh, Ah Qh, Qd Qc.
        let reach = [2.0, 0.25, 0.5];
        let mut values = vec![0.0; table.own.len()];
        fold_values(10.0, &table.own, &table.other, &reach, &mut values);
        assert_close(&values, &[10.0 * 0.5, 10.0 * 2.75]);
    }

    #[test]
    fn showdown_values_by_hand() {
        // On Ks 7d 4c 3h 2s: three kings beat three sevens beat top pair beat
        // queen high.
        let table = linked(
            "Ks 7d 4c 3h 2s",
            &[("7h 7c", 1.0)],
            &[
                ("Kc Kd", 1.0),
                ("Ah Kh", 1.0),
                ("Qh Jh", 1.0),
                ("7s 7c", 1.0),
                ("7h 6h", 1.0),
            ],
        );
        // The other player's hands in canonical order: Ah Kh, Kd Kc, Qh Jh,
        // 7s 7c, 7h 6h. The last two share a card with the own hand.
        assert_eq!(table.other.cards[1], [cards("Kd")[0], cards("Kc")[0]]);
        let reach = [0.5, 0.25, 2.0, 4.0, 8.0];
        // Wins against Ah Kh (0.5) and Qh Jh (2.0), loses against Kd Kc
        // (0.25): 3 * 2.5 - 2 * 0.25 = 7.
        assert_close(&table.showdown([3.0, 1.0, -2.0], &reach), &[7.0]);
    }

    #[test]
    fn showdown_values_count_ties() {
        // The board is a straight, and no hand improves it except the ten.
        let table = linked(
            "9s 8d 7c 6h 5s",
            &[("Ah Ad", 1.0), ("Tc 2c", 1.0)],
            &[("Kh Kd", 1.0), ("Th 3d", 1.0), ("Ac Ks", 1.0)],
        );
        // The other player's hands in canonical order: Ac Ks, Kh Kd, Th 3d.
        let reach = [1.0, 2.0, 4.0];
        // Ah Ad ties with Ac Ks and Kh Kd and loses to the ten:
        // 1 * 3 - 2 * 4 = -5.
        // Tc 2c beats Ac Ks and Kh Kd and ties with the other ten:
        // 3 * 3 + 1 * 4 = 13.
        assert_close(&table.showdown([3.0, 1.0, -2.0], &reach), &[-5.0, 13.0]);
    }

    #[test]
    fn showdown_values_match_brute_force_on_full_ranges() {
        let all: Vec<WeightedHand> = {
            let deck: Vec<Card> = Card::all().collect();
            let mut hands = Vec::new();
            for (i, &a) in deck.iter().enumerate() {
                for &b in &deck[i + 1..] {
                    hands.push(([a, b], 1.0));
                }
            }
            hands
        };
        let table = table("Ks 7d 4c 3h 2s", &all, &all);
        assert_eq!(table.own.len(), 47 * 46 / 2);

        // Reaches that differ per hand, so that an error cannot cancel out.
        let reach: Vec<f64> = (0..table.other.len())
            .map(|index| 0.25 + f64::from(u16::try_from(index % 17).unwrap()))
            .collect();
        let payoffs = [3.0, 1.0, -2.0];
        assert_close(
            &table.showdown(payoffs, &reach),
            &brute_force(payoffs, &table, &reach),
        );

        // A fold is a showdown with the same payoff in every case.
        let mut folded = vec![0.0; table.own.len()];
        fold_values(5.0, &table.own, &table.other, &reach, &mut folded);
        assert_close(&folded, &brute_force([5.0; 3], &table, &reach));
    }

    #[test]
    fn showdown_values_match_brute_force_with_ties_and_different_ranges() {
        let deck: Vec<Card> = Card::all().collect();
        let mut all = Vec::new();
        for (i, &a) in deck.iter().enumerate() {
            for &b in &deck[i + 1..] {
                all.push(([a, b], 1.0));
            }
        }
        // Two ranges that overlap in part: every third hand is in the first
        // range only, every fifth hand in the second range only.
        let first: Vec<WeightedHand> = all
            .iter()
            .enumerate()
            .filter(|(index, _)| index % 5 != 0)
            .map(|(_, &hand)| hand)
            .collect();
        let second: Vec<WeightedHand> = all
            .iter()
            .enumerate()
            .filter(|(index, _)| index % 3 != 0)
            .map(|(_, &hand)| hand)
            .collect();
        // A straight on the board, where most hands tie. A paired board. A
        // board with four cards of a suit.
        for board in ["9s 8d 7c 6h 5s", "Ks Kd 7c 7h 2s", "As Ts 8s 3s 2d"] {
            for (own, other) in [(&first, &second), (&second, &first)] {
                let table = table(board, own, other);
                let reach: Vec<f64> = (0..table.other.len())
                    .map(|index| {
                        // Some hands have no reach.
                        let step = u16::try_from(index % 13).unwrap();
                        if step == 0 {
                            0.0
                        } else {
                            0.125 * f64::from(step)
                        }
                    })
                    .collect();
                let payoffs = [3.0, 0.5, -2.0];
                assert_close(
                    &table.showdown(payoffs, &reach),
                    &brute_force(payoffs, &table, &reach),
                );
                let mut folded = vec![0.0; table.own.len()];
                fold_values(-7.0, &table.own, &table.other, &reach, &mut folded);
                assert_close(&folded, &brute_force([-7.0; 3], &table, &reach));
            }
        }
    }

    #[test]
    fn a_sweep_gives_the_reach_that_every_hand_faces() {
        let deck: Vec<Card> = Card::all().collect();
        let mut all = Vec::new();
        for (i, &a) in deck.iter().enumerate() {
            for &b in &deck[i + 1..] {
                all.push(([a, b], 1.0));
            }
        }
        let some: Vec<WeightedHand> = all
            .iter()
            .enumerate()
            .filter(|(index, _)| index % 3 != 0)
            .map(|(_, &hand)| hand)
            .collect();
        let bits = |numbers: &[f64]| -> Vec<u64> {
            numbers.iter().map(|number| number.to_bits()).collect()
        };
        for board in ["9s 8d 7c 6h 5s", "Ks Kd 7c 7h 2s", "As Ts 8s 3s 2d"] {
            let table = table(board, &all, &some);
            let sweep = Sweep::new(
                (&table.own, &table.own_ranking),
                (&table.other, &table.other_ranking),
            );
            // Reach of different sizes with gaps, no reach at all, and a
            // reach of one hand only.
            let mixed: Vec<f64> = (0..table.other.len())
                .map(|index| {
                    let step = u16::try_from(index * 7 % 13).unwrap();
                    f64::from(step) / 9.0
                })
                .collect();
            let none = vec![0.0; table.other.len()];
            let mut one = none.clone();
            one[table.other.len() / 2] = 0.3;
            for reach in [&mixed, &none, &one] {
                let payoffs = [3.0, 0.5, -2.0];
                let mut values = vec![f64::NAN; table.own.len()];
                let mut facing = vec![f64::NAN; table.own.len()];
                let mut trail = vec![f64::NAN; TRAIL];
                let out = (&mut values[..], &mut facing[..]);
                showdown_and_facing(payoffs, &sweep, reach, out, &mut trail);
                // The showdown is the same to the last bit.
                assert_eq!(bits(&values), bits(&table.showdown(payoffs, reach)));
                // The reach is the sum over the hands that share no card.
                assert_close(&facing, &brute_force([1.0; 3], &table, reach));
                let mut direct = vec![f64::NAN; table.own.len()];
                facing_reach(&table.own, &table.other, reach, &mut direct);
                assert_close(&facing, &direct);
                // A fold is the reach times its payoff, to the last bit.
                let mut folded = vec![f64::NAN; table.own.len()];
                fold_values(-7.5, &table.own, &table.other, reach, &mut folded);
                let scaled: Vec<f64> = direct.iter().map(|reach| -7.5 * reach).collect();
                assert_eq!(bits(&folded), bits(&scaled));
            }
        }
    }

    #[test]
    fn a_hand_that_blocks_nearly_all_reach_faces_what_is_counted() {
        // The own hand As Ks blocks every hand of the other player with a
        // large reach. What it faces is far below the rounding of the sums,
        // so it is counted hand by hand: exactly the small reach, and
        // exactly nothing when that hand has no reach either.
        let table = linked(
            "9s 8d 7c 6h 2s",
            &[("As Ks", 1.0), ("Qc Qd", 1.0)],
            &[
                ("As Qs", 1.0),
                ("As Jd", 1.0),
                ("Ks Qh", 1.0),
                ("Ks Jc", 1.0),
                ("Td Tc", 1.0),
            ],
        );
        let sweep = Sweep::new(
            (&table.own, &table.own_ranking),
            (&table.other, &table.other_ranking),
        );
        let tens = table
            .other
            .cards
            .iter()
            .position(|hand| hand.iter().all(|card| card.to_string().starts_with('T')))
            .unwrap();
        let ace_king = table
            .own
            .cards
            .iter()
            .position(|hand| hand.iter().all(|card| card.to_string().ends_with('s')))
            .unwrap();
        for small in [1e-13, 0.0] {
            let mut reach = vec![0.1 + 1.0 / 3.0; table.other.len()];
            reach[tens] = small;
            let mut values = vec![f64::NAN; table.own.len()];
            let mut facing = vec![f64::NAN; table.own.len()];
            let mut trail = vec![f64::NAN; TRAIL];
            let out = (&mut values[..], &mut facing[..]);
            showdown_and_facing([1.0, 0.0, -1.0], &sweep, &reach, out, &mut trail);
            assert_eq!(facing[ace_king].to_bits(), small.to_bits());
            // Ace high loses to the pair of tens.
            assert_eq!(values[ace_king].abs().to_bits(), small.to_bits());
            assert!(values[ace_king] <= 0.0);
        }
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the reach of the test is made with 64 bits and rounded to the 32 bits of an \
                  iteration"
    )]
    fn a_reach_of_32_bits_is_nearly_exact() {
        // Every hand against every hand on three boards. The hands of the
        // other player that share a card with one hand of the player have a
        // large reach, and the others a reach that is smaller by a factor
        // from 1 to a billionth. So the hand faces a small part of the
        // reach, and the sums of 32 bits nearly cancel.
        let deck: Vec<Card> = Card::all().collect();
        let mut all = Vec::new();
        for (i, &a) in deck.iter().enumerate() {
            for &b in &deck[i + 1..] {
                all.push(([a, b], 1.0));
            }
        }
        // Numbers from 0 to 1 that look random and are the same on every
        // run.
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            f64::from(u32::try_from(state >> 40).unwrap()) / f64::from(1_u32 << 24)
        };
        let mut largest: f64 = 0.0;
        let mut small = 0;
        for board in ["9s 8d 7c 6h 2s", "Ks Kd 7c 7h 2s", "As Ts 8s 3s 2d"] {
            let table = table(board, &all, &all);
            let sweep = Sweep::new(
                (&table.own, &table.own_ranking),
                (&table.other, &table.other_ranking),
            );
            let hands = table.other.len();
            for shape in 0..40_usize {
                let blocked = table.own.masks[(shape * 131) % table.own.len()];
                let mut factor = 1.0;
                for _ in 0..shape % 10 {
                    factor /= 10.0;
                }
                let reach: Vec<f32> = (0..hands)
                    .map(|hand| {
                        let size = 0.05 + next();
                        let size = if shape >= 20 {
                            size * size * size
                        } else {
                            size
                        };
                        let shares = table.other.masks[hand] & blocked != 0;
                        (if shares { size } else { size * factor }) as f32
                    })
                    .collect();
                let total: f64 = reach.iter().map(|&reach| f64::from(reach)).sum();
                let mut passed = vec![f32::NAN; table.own.len()];
                facing_reach(&table.own, &table.other, &reach, &mut passed);
                let mut values = vec![f32::NAN; table.own.len()];
                let mut swept = vec![f32::NAN; table.own.len()];
                let mut trail = vec![f32::NAN; TRAIL];
                let out = (&mut values[..], &mut swept[..]);
                showdown_and_facing([1.0, 0.0, -1.0], &sweep, &reach, out, &mut trail);
                for own in 0..table.own.len() {
                    let exact: f64 = (0..hands)
                        .filter(|&other| table.other.masks[other] & table.own.masks[own] == 0)
                        .map(|other| f64::from(reach[other]))
                        .sum();
                    small += usize::from(exact < 1e-3 * total);
                    for found in [passed[own], swept[own]] {
                        let error = (f64::from(found) - exact).abs() / exact;
                        largest = largest.max(error);
                        assert!(error < 2e-3, "{board}, shape {shape}: {found} for {exact}");
                    }
                }
            }
        }
        // The cases have what the threshold is for: reach far below a
        // thousandth of the total. And 32 bits are not exact: an error of
        // a part in a hundred thousand is there.
        assert!(small >= 50, "{small}");
        assert!(largest > 1e-5, "{largest}");
    }

    #[test]
    fn a_hand_that_meets_no_reach_of_32_bits_faces_exactly_nothing() {
        // Ace-king of spades shares a card with every hand of the other
        // player that has a reach. The sums of 32 bits over these hands do
        // not cancel: what is left of them is rounding, of either sign. The
        // hands are counted instead, and there is none.
        let deck: Vec<Card> = Card::all().collect();
        let mut all = Vec::new();
        for (i, &a) in deck.iter().enumerate() {
            for &b in &deck[i + 1..] {
                all.push(([a, b], 1.0));
            }
        }
        let table = table("9s 8d 7c 6h 2s", &all, &all);
        let sweep = Sweep::new(
            (&table.own, &table.own_ranking),
            (&table.other, &table.other_ranking),
        );
        let spades = |hand: &[Card; 2]| hand.iter().all(|card| card.to_string().ends_with('s'));
        let ace_king = table
            .own
            .cards
            .iter()
            .position(|hand| {
                spades(hand) && hand[0].to_string() == "As" && hand[1].to_string() == "Ks"
            })
            .unwrap();
        let held = table.own.masks[ace_king];
        let mut rounding = 0;
        for seed in 1..=20_u16 {
            let reach: Vec<f32> = (0..table.other.len())
                .map(|hand| {
                    if table.other.masks[hand] & held == 0 {
                        0.0
                    } else {
                        let step = u16::try_from(hand % 97).unwrap() + seed;
                        0.1 + f32::from(step) / 7.0
                    }
                })
                .collect();
            // The difference of the sums, as it is without a threshold.
            let removal = Removal::new(&table.other, &reach);
            let [a, b] = table.own.ids[ace_king].map(usize::from);
            let twin = reach[usize::from(table.own.twin[ace_king])];
            let plain = removal.total - removal.by_card[a] - removal.by_card[b] + twin;
            rounding += usize::from(plain.to_bits() != 0.0_f32.to_bits());
            assert!(plain.abs() < 1e-3 * removal.total);
            // What the pass of a fold and the sweep of a showdown give:
            // zero, of either sign.
            let counted = removal.compatible(&table.own, ace_king, &reach);
            assert_eq!(counted.abs().to_bits(), 0.0_f32.to_bits());
            let mut values = vec![f32::NAN; table.own.len()];
            let mut facing = vec![f32::NAN; table.own.len()];
            let mut trail = vec![f32::NAN; TRAIL];
            let out = (&mut values[..], &mut facing[..]);
            showdown_and_facing([3.0, 1.0, -2.0], &sweep, &reach, out, &mut trail);
            assert_eq!(facing[ace_king].abs().to_bits(), 0.0_f32.to_bits());
            assert_eq!(values[ace_king].abs().to_bits(), 0.0_f32.to_bits());
        }
        // In most of the cases the plain difference is not zero.
        assert!(rounding >= 10, "{rounding}");
    }

    #[test]
    fn sums_add_every_number_once() {
        let values: Vec<f64> = (1..=11).map(f64::from).collect();
        for length in 0..=values.len() {
            let expected: f64 = values[..length].iter().sum();
            assert!((sum(&values[..length]) - expected).abs() < 1e-12);
        }
    }

    /// The sum of the reach of the hands with a card as it is defined: the
    /// hands in their order, in groups of four with one partial sum for
    /// each place in a group, and the hands after the last full group one
    /// after the other.
    fn sum_with_card(hands: &Hands, card: Card, reach: &[f64]) -> f64 {
        let holders: Vec<usize> = (0..hands.len())
            .filter(|&hand| hands.cards[hand].contains(&card))
            .collect();
        let mut sums = [0.0; 4];
        let (chunks, rest) = holders.as_chunks::<4>();
        for chunk in chunks {
            sums[0] += reach[chunk[0]];
            sums[1] += reach[chunk[1]];
            sums[2] += reach[chunk[2]];
            sums[3] += reach[chunk[3]];
        }
        let rest: f64 = rest.iter().map(|&hand| reach[hand]).sum();
        (sums[0] + sums[1]) + (sums[2] + sums[3]) + rest
    }

    #[test]
    fn the_sums_per_card_are_exactly_those_of_their_definition() {
        let deck: Vec<Card> = Card::all().collect();
        let mut all = Vec::new();
        for (i, &a) in deck.iter().enumerate() {
            for &b in &deck[i + 1..] {
                all.push(([a, b], 1.0));
            }
        }
        // Ranges of different sizes, so that the cards have every number of
        // hands after the last group of four.
        for keep in [1, 2, 3, 5, 7] {
            let range: Vec<WeightedHand> = all.iter().copied().step_by(keep).collect();
            let table = table("Ks 7d 4c 3h 2s", &range, &range);
            // Numbers whose sum depends on the order of the additions, and
            // some hands without reach.
            let reach: Vec<f64> = (0..table.other.len())
                .map(|index| {
                    let step = u16::try_from(index % 11).unwrap();
                    if step == 0 {
                        0.0
                    } else {
                        1.0 / f64::from(step) + 1e-9 * f64::from(u16::try_from(index).unwrap())
                    }
                })
                .collect();
            let removal = Removal::new(&table.other, &reach);
            for card in Card::all() {
                let expected = sum_with_card(&table.other, card, &reach);
                let found = removal.by_card[usize::from(card.id())];
                assert_eq!(found.to_bits(), expected.to_bits(), "{card} of {keep}");
            }
        }
    }
}
