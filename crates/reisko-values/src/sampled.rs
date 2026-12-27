//! Sampled showdown shares for edges of three or more players.
//!
//! For each player, the sampler deals a hand to every other player from the
//! range of that player and a board, many times. In every such deal each
//! hand class of the player gets one of its hands, and the share of the pot
//! that this hand wins at the showdown is counted.
//!
//! All arithmetic is on integers, or on additions, multiplications,
//! divisions and comparisons of floating-point numbers, which every
//! platform rounds the same way. The same ranges, number of deals and seed
//! give the same bits on every machine.

use std::sync::LazyLock;

use reisko_cards::Card;
use reisko_eval::evaluate_unchecked;
use reisko_ranges::HandClass;

const CLASSES: usize = HandClass::COUNT;

/// The number of boards that are dealt once and used by every edge. It is
/// a power of two, so that a board is drawn with a mask.
pub(crate) const BOARDS: usize = 4_096;

/// The same number for the draw of a board.
const BOARD_COUNT: u64 = 4_096;

/// The seed of the boards.
const BOARD_SEED: u64 = 165;

/// The number of ways to give every hand class one of its hands. It is the
/// smallest number that the 4, 6 and 12 hands of a class all divide, so a
/// uniform choice among these ways is a uniform choice among the hands of
/// each class.
const CHOICES: usize = 12;

/// The same number for the draw of a way.
const CHOICE_COUNT: u64 = 12;

/// How often a deal is tried again when two of its hands share a card, and
/// how often a board is drawn again when it holds a card of a hand.
const ATTEMPTS: usize = 128;

/// The generator `SplitMix64`. It is the whole source of randomness of the
/// sampler, and it is fixed: the values of a model depend on its sequence.
#[derive(Debug, Clone)]
struct SplitMix(u64);

impl SplitMix {
    const STEP: u64 = 0x9E37_79B9_7F4A_7C15;

    /// Mixes the bits of a number.
    const fn mixed(mut number: u64) -> u64 {
        number = (number ^ (number >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        number = (number ^ (number >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        number ^ (number >> 31)
    }

    /// Returns the generator of one deal of a sample. Every deal has its
    /// own sequence, so a change of the ranges that changes one deal leaves
    /// the others as they are. The seed is mixed first, so that seeds that
    /// are close to each other give sequences that are not.
    const fn for_deal(seed: u64, deal: u64) -> SplitMix {
        let base = SplitMix::mixed(seed.wrapping_add(SplitMix::STEP));
        let place = base.wrapping_add(SplitMix::STEP.wrapping_mul(deal.wrapping_add(1)));
        SplitMix(SplitMix::mixed(place))
    }

    const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SplitMix::STEP);
        SplitMix::mixed(self.0)
    }
}

/// Returns a place from 0 to `count - 1` for the low 32 bits of a number:
/// these bits times `count`, divided by `2^32`. For a count of at most
/// 4,096 the places differ in their chance by less than one in a million.
fn place(number: u64, count: u64) -> usize {
    usize::try_from((number & 0xFFFF_FFFF).wrapping_mul(count) >> 32).unwrap_or(0)
}

/// What the sampler knows about the hands and the boards. It is built once
/// and never changes.
///
/// A hand is named by its class and its place among the hands of the class
/// in the order of [`HandClass::combos`]. A way to choose gives every class
/// the hand at the place `way % count`, so the hand at a place of a class
/// is also the hand of the way with that number.
struct Tables {
    /// The number of hands of every class.
    count: Vec<u64>,
    /// For every way to choose and every class at `way * 169 + class`: the
    /// two cards of the hand as a set of bits.
    cards: Vec<u64>,
    /// The same sets in two halves, for every way: the cards with the
    /// identifiers below 32, and the others.
    halves: Vec<[[u32; CLASSES]; 2]>,
    /// The five cards of every board as a set of bits.
    board_cards: Vec<u64>,
    /// The strength of the hand of every way and class on every board, at
    /// `(board * 12 + way) * 169 + class`. A larger number is a better
    /// hand, and equal hands have equal numbers. A hand that holds a card
    /// of the board has 0.
    strengths: Vec<u16>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(Tables::new);

impl Tables {
    fn new() -> Tables {
        let classes: Vec<Vec<[Card; 2]>> = HandClass::all()
            .into_iter()
            .map(HandClass::combos)
            .collect();
        let count = classes
            .iter()
            .map(|combos| u64::try_from(combos.len()).unwrap_or(0))
            .collect();
        let mut hands: Vec<[Card; 2]> = Vec::with_capacity(CHOICES * CLASSES);
        for way in 0..CHOICES {
            for combos in &classes {
                hands.push(combos[way % combos.len().max(1)]);
            }
        }
        let cards: Vec<u64> = hands
            .iter()
            .map(|[high, low]| high.mask() | low.mask())
            .collect();

        let deck: Vec<Card> = Card::all().collect();
        let mut generator = SplitMix(SplitMix::mixed(BOARD_SEED));
        let mut board_cards = Vec::with_capacity(BOARDS);
        let mut strengths = Vec::with_capacity(BOARDS * CHOICES * CLASSES);
        // For every way and class: the first way with the same hand.
        let first: Vec<usize> = (0..CHOICES * CLASSES)
            .map(|place| {
                let (way, class) = (place / CLASSES, place % CLASSES);
                (way % classes[class].len().max(1)) * CLASSES + class
            })
            .collect();
        let mut order: Vec<(u32, usize)> = Vec::with_capacity(hands.len());
        for _ in 0..BOARDS {
            let board = board(&deck, &mut generator);
            let on_board = board.iter().fold(0, |cards, card| cards | card.mask());
            board_cards.push(on_board);
            // Every hand without a card of the board gets its score once,
            // at its first way. A hand that cannot make a flush on the
            // board has the score of every other such hand with the same
            // two ranks, so one evaluation serves them all.
            order.clear();
            let mut suits = [0_u8; 4];
            for card in &board {
                suits[usize::from(card.suit().index())] += 1;
            }
            let mut by_ranks = [None; 13 * 13];
            for (place, (hand, cards)) in hands.iter().zip(&cards).enumerate() {
                if first[place] != place || cards & on_board != 0 {
                    continue;
                }
                let score = || {
                    let seven = [
                        hand[0], hand[1], board[0], board[1], board[2], board[3], board[4],
                    ];
                    evaluate_unchecked(&seven).score()
                };
                let of_suit = |card: Card| suits[usize::from(card.suit().index())];
                let same = u8::from(hand[0].suit() == hand[1].suit());
                let flush =
                    of_suit(hand[0]).max(of_suit(hand[1])) + same >= 4 || suits.contains(&5);
                let ranks =
                    usize::from(hand[0].rank().index()) * 13 + usize::from(hand[1].rank().index());
                let score = if flush {
                    score()
                } else {
                    *by_ranks[ranks].get_or_insert_with(score)
                };
                order.push((score, place));
            }
            // The hands in the rising order of their scores: the strength
            // of a hand is the number of different scores up to its own.
            order.sort_unstable();
            let start = strengths.len();
            strengths.resize(start + hands.len(), 0);
            let (mut strength, mut before) = (0_u16, None);
            for &(score, place) in &order {
                if before != Some(score) {
                    strength = strength.saturating_add(1);
                    before = Some(score);
                }
                strengths[start + place] = strength;
            }
            // The other ways of a class with fewer than twelve hands
            // repeat its hands.
            for (place, first) in first.iter().enumerate() {
                strengths[start + place] = strengths[start + first];
            }
        }
        let halves = cards
            .as_chunks::<CLASSES>()
            .0
            .iter()
            .map(|way| {
                [
                    way.map(|cards| halves(cards)[0]),
                    way.map(|cards| halves(cards)[1]),
                ]
            })
            .collect();
        Tables {
            count,
            cards,
            halves,
            board_cards,
            strengths,
        }
    }
}

/// Returns a set of cards in two halves: the cards with the identifiers
/// below 32, and the others.
fn halves(cards: u64) -> [u32; 2] {
    let half = |bits: u64| u32::try_from(bits & 0xFFFF_FFFF).unwrap_or(0);
    [half(cards), half(cards >> 32)]
}

/// Deals five different cards: a partial shuffle of a copy of the deck, in
/// which every card has the same chance.
fn board(deck: &[Card], generator: &mut SplitMix) -> [Card; 5] {
    let mut cards = [0_usize; 5];
    let mut order: Vec<usize> = (0..deck.len()).collect();
    for (position, slot) in cards.iter_mut().enumerate() {
        let left = order.len() - position;
        // A number below `left`, with the same chance for each: numbers of
        // six bits, drawn until one is small enough.
        let other = loop {
            let drawn = usize::try_from(generator.next() >> 58).unwrap_or(usize::MAX);
            if drawn < left {
                break position + drawn;
            }
        };
        order.swap(position, other);
        *slot = order[position];
    }
    cards.map(|card| deck[card])
}

/// The number of equal parts into which the points of a range are cut,
/// each with the first class that it can hold.
const PARTS_OF_RANGE: usize = 256;

/// A range as the sampler draws from it.
struct Drawn {
    /// For every class: the weight of all hands of the classes up to it,
    /// as a share of the largest weight of a class.
    up_to: Vec<f64>,
    /// The weight of all hands of the range.
    total: f64,
    /// The weight that one point stands for: the total divided by `2^32`,
    /// which is exact.
    per_point: f64,
    /// For every part of the points: the first class that a point of the
    /// part can fall into. A search starts there and seldom goes far.
    start: Vec<u8>,
}

impl Drawn {
    fn new(range: &[f64], hands: &[f64]) -> Drawn {
        // The weights are divided by the largest one, so that their sum
        // stays finite whatever the scale of the range is.
        let largest = range.iter().copied().fold(0.0, f64::max);
        let mut sum = 0.0;
        let up_to: Vec<f64> = range
            .iter()
            .zip(hands)
            .map(|(weight, count)| {
                if largest > 0.0 {
                    sum += weight / largest * count;
                }
                sum
            })
            .collect();
        let mut drawn = Drawn {
            up_to,
            total: sum,
            per_point: sum / 4_294_967_296.0,
            start: Vec::with_capacity(PARTS_OF_RANGE),
        };
        let mut class = 0;
        for part in 0..PARTS_OF_RANGE {
            let first = u64::try_from(part).unwrap_or(0) << 24;
            class = drawn.search(class, first);
            drawn.start.push(u8::try_from(class).unwrap_or(u8::MAX));
        }
        drawn
    }

    /// Returns the weight at a point of the range. The points are the
    /// numbers below `2^32`, and a larger point has no smaller weight.
    fn weight_at(&self, point: u64) -> f64 {
        // A number beyond the points has the weight of the whole range.
        u32::try_from(point).map_or(self.total, |point| f64::from(point) * self.per_point)
    }

    /// Returns the first class from `from` on whose hands reach beyond a
    /// point, or the number of classes if there is none.
    fn search(&self, from: usize, point: u64) -> usize {
        let weight = self.weight_at(point);
        let mut class = from;
        while self.up_to.get(class).is_some_and(|up_to| *up_to <= weight) {
            class += 1;
        }
        class
    }

    /// Returns the class at a point of the range, given as a number below
    /// `2^32`. A class takes a part of the points in proportion to the
    /// weight of its hands. A larger number is taken as the end of the
    /// range.
    fn class(&self, point: u64) -> usize {
        let part = usize::try_from(point >> 24).unwrap_or(0);
        let from = self.start.get(part).copied().map_or(0, usize::from);
        let class = self.search(from, point);
        // Rounding can put a point at the end of the range. The last class
        // with a weight is then the one.
        if class < CLASSES {
            class
        } else {
            self.up_to
                .iter()
                .rposition(|up_to| *up_to < self.total)
                .map_or(0, |before| before + 1)
        }
    }
}

/// Returns the share of the pot of every hand class of every player at a
/// showdown, from `deals` sampled deals per player.
///
/// `ranges` holds a valid range for each of three to nine players, and
/// `hands` the number of hands of every class. A class of a player that
/// was dealt no hand, because every one of its hands shares a card with
/// the hands of the others in every deal, has no share.
pub(crate) fn counted_shares(
    ranges: &[&[f64]],
    hands: &[f64],
    deals: u32,
    seed: u64,
) -> Vec<Vec<Option<f64>>> {
    let tables = &*TABLES;
    let drawn: Vec<Drawn> = ranges
        .iter()
        .map(|range| Drawn::new(range, hands))
        .collect();
    (0..ranges.len())
        .map(|player| {
            let others: Vec<&Drawn> = drawn
                .iter()
                .enumerate()
                .filter(|&(other, _)| other != player)
                .map(|(_, drawn)| drawn)
                .collect();
            shares_of_one(tables, &others, deals, seed)
        })
        .collect()
}

/// Returns the shares of [`counted_shares`] with the share 0 for a class
/// that was dealt no hand.
#[cfg(test)]
pub(crate) fn shares(ranges: &[&[f64]], hands: &[f64], deals: u32, seed: u64) -> Vec<Vec<f64>> {
    counted_shares(ranges, hands, deals, seed)
        .into_iter()
        .map(|shares| shares.iter().map(|share| share.unwrap_or(0.0)).collect())
        .collect()
}

/// The parts of a pot in which the sampler counts: a number that 1 to 9
/// winners all divide, so that a split pot is counted without rounding.
const PARTS: u32 = 2_520;

/// One sampled deal of the others of a player.
struct Deal {
    /// The cards of the hands of the others and of the board, as a set of
    /// bits.
    cards: u64,
    /// The board, as its place in the list of boards.
    board: usize,
    /// The way that gives every class of the player its hand.
    way: usize,
}

/// Draws the deal with the given number of a sample: a hand for each of
/// the others, which goes to `held` as a class and a place in the class,
/// a board, and the way that chooses the hands of the player.
///
/// Returns `None` if the hands or the board still share a card after
/// [`ATTEMPTS`] draws. Such a deal is left out of the sample.
fn deal(
    tables: &Tables,
    others: &[&Drawn],
    seed: u64,
    number: u64,
    held: &mut [(usize, usize)],
) -> Option<Deal> {
    let mut generator = SplitMix::for_deal(seed, number);
    // A hand for each of the others. A deal in which two hands share a
    // card is dealt again as a whole, so that a set of hands comes as
    // often as the product of its weights says.
    let hands = (0..ATTEMPTS).find_map(|_| {
        let mut cards = 0_u64;
        for (range, slot) in others.iter().zip(held.iter_mut()) {
            let drawn = generator.next();
            let class = range.class(drawn >> 32);
            let within = place(drawn, tables.count[class]);
            let hand = tables.cards[within * CLASSES + class];
            if cards & hand != 0 {
                return None;
            }
            cards |= hand;
            *slot = (class, within);
        }
        Some(cards)
    })?;
    // A board without a card of these hands. Every such board of the list
    // has the same chance.
    let board = (0..ATTEMPTS).find_map(|_| {
        let board = place(generator.next() >> 32, BOARD_COUNT);
        (tables.board_cards[board] & hands == 0).then_some(board)
    })?;
    Some(Deal {
        cards: hands | tables.board_cards[board],
        board,
        way: place(generator.next() >> 32, CHOICE_COUNT),
    })
}

/// Returns the largest of some strengths and how many of them are that
/// large: the best hand of the others, and the number of them who hold it.
fn best_of(strengths: impl Iterator<Item = u16>) -> (u16, u32) {
    let (mut best, mut ties) = (0, 0);
    for strength in strengths {
        if strength > best {
            best = strength;
            ties = 1;
        } else if strength == best {
            ties += 1;
        }
    }
    (best, ties)
}

/// The largest number of deals whose parts are summed in 32 bits before
/// the sums go to 64 bits: a class wins at most 2,520 parts in a deal.
const DEALS_AT_ONCE: u64 = 1_000_000;

/// Returns the share of every hand class of one player against the ranges
/// of the others, and `None` for a class whose hand counted in no deal.
fn shares_of_one(tables: &Tables, others: &[&Drawn], deals: u32, seed: u64) -> Vec<Option<f64>> {
    let (won, counted) = sums_of_one(tables, others, deals, seed);
    won.iter()
        .zip(&counted)
        .map(|(won, counted)| {
            (*counted > 0).then(|| exact(*won) / (exact(u64::from(PARTS)) * exact(*counted)))
        })
        .collect()
}

/// The sums of a sample for every hand class of one player.
type Sums = [u64; CLASSES];

/// Returns, for every hand class of one player, the parts of a pot that it
/// won against the ranges of the others, and the number of deals in which
/// its hand counted.
fn sums_of_one(tables: &Tables, others: &[&Drawn], deals: u32, seed: u64) -> (Sums, Sums) {
    let mut won = [0_u64; CLASSES];
    let mut counted = [0_u64; CLASSES];
    // The hand of each of the others: its class and its place in it.
    let mut held = vec![(0_usize, 0_usize); others.len()];
    let strengths = tables.strengths.as_chunks::<CLASSES>().0;
    let deals = u64::from(deals);
    let mut number = 0;
    while number < deals {
        // The sums of some deals in 32 bits. The loop over the classes
        // below has no branch and no multiplication, so that a compiler
        // can do several classes in one step.
        let mut won_now = [0_u32; CLASSES];
        let mut counted_now = [0_u32; CLASSES];
        let end = deals.min(number + DEALS_AT_ONCE);
        while number < end {
            let found = deal(tables, others, seed, number, &mut held);
            number += 1;
            let Some(Deal { cards, board, way }) = found else {
                continue;
            };
            let of_others = held
                .iter()
                .map(|&(class, within)| strengths[board * CHOICES + within][class]);
            let (best, ties) = best_of(of_others);
            let split = PARTS / (ties + 1);
            // One hand of every class of the player. A hand that shares a
            // card with the deal does not count. A number that is 0 or 1
            // becomes a mask of no bits or of all bits.
            let [low, high] = halves(cards);
            let [lows, highs] = &tables.halves[way];
            let own = &strengths[board * CHOICES + way];
            let best = u32::from(best);
            for class in 0..CLASSES {
                let free = u32::from((lows[class] & low) | (highs[class] & high) == 0);
                let strength = u32::from(own[class]);
                let wins = u32::from(strength > best).wrapping_neg() & PARTS;
                let ties = u32::from(strength == best).wrapping_neg() & split;
                counted_now[class] += free;
                won_now[class] += free.wrapping_neg() & (wins | ties);
            }
        }
        for (sum, now) in won.iter_mut().zip(won_now) {
            *sum += u64::from(now);
        }
        for (sum, now) in counted.iter_mut().zip(counted_now) {
            *sum += u64::from(now);
        }
    }
    (won, counted)
}

/// Returns a count as a floating-point number. The counts of the sampler
/// are far below `2^53`, so the conversion is exact.
fn exact(count: u64) -> f64 {
    let (high, low) = (count >> 32, count & 0xFFFF_FFFF);
    let part = |part: u64| u32::try_from(part).map_or(0.0, f64::from);
    part(high) * 4_294_967_296.0 + part(low)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(name: &str) -> usize {
        HandClass::all()
            .iter()
            .position(|class| class.to_string() == name)
            .unwrap()
    }

    fn hands() -> Vec<f64> {
        HandClass::all()
            .iter()
            .map(|class| f64::from(u8::try_from(class.combo_count()).unwrap()))
            .collect()
    }

    /// A range with the given weights and 0 for every other class.
    fn range(weights: &[(&str, f64)]) -> Vec<f64> {
        let mut range = vec![0.0; CLASSES];
        for &(name, weight) in weights {
            range[class(name)] = weight;
        }
        range
    }

    /// The cards of a set of bits.
    fn cards_of(set: u64) -> Vec<Card> {
        Card::all().filter(|card| card.mask() & set != 0).collect()
    }

    #[test]
    fn the_generator_is_splitmix64() {
        // The first numbers of the published generator for the seed 0.
        let mut generator = SplitMix(0);
        assert_eq!(generator.next(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(generator.next(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(generator.next(), 0x06C4_5D18_8009_454F);
        // Every deal and every seed has its own sequence, also for seeds
        // that differ by the step of the generator.
        let first = |seed, deal| SplitMix::for_deal(seed, deal).next();
        let mut seen = vec![
            first(0, 0),
            first(0, 1),
            first(0, 2),
            first(1, 0),
            first(1, 1),
            first(SplitMix::STEP, 0),
            first(SplitMix::STEP, 1),
            first(u64::MAX, u64::from(u32::MAX)),
        ];
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 8);
        assert_eq!(first(7, 3), first(7, 3));
    }

    #[test]
    fn a_place_is_below_the_count() {
        for count in [1, 4, 6, 12, 4_096] {
            assert_eq!(place(0, count), 0);
            let last = usize::try_from(count).unwrap() - 1;
            assert_eq!(place(0xFFFF_FFFF, count), last);
            // Only the low 32 bits count.
            assert_eq!(place(0xABCD_0000_FFFF_FFFF, count), last);
        }
        // The places take equal parts of the numbers.
        assert_eq!(place(0x7FFF_FFFF, 12), 5);
        assert_eq!(place(0x8000_0000, 12), 6);
        assert_eq!(place(0x5555_5555, 12), 3);
        assert_eq!(place(0x5555_5556, 12), 4);
    }

    #[test]
    fn counts_are_converted_without_rounding() {
        assert_eq!(exact(0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(exact(2_520).to_bits(), 2_520.0_f64.to_bits());
        assert_eq!(exact(1 << 40).to_bits(), 1_099_511_627_776.0_f64.to_bits());
        assert_eq!(
            exact((1 << 40) + 12_345).to_bits(),
            1_099_511_640_121.0_f64.to_bits()
        );
        // Every number of winners divides the parts of a pot.
        for winners in 1..=9 {
            assert_eq!(PARTS % winners, 0);
        }
    }

    #[test]
    fn the_boards_have_five_cards_and_every_card_comes_about_equally_often() {
        let tables = &*TABLES;
        assert_eq!(tables.board_cards.len(), BOARDS);
        assert_eq!(u64::try_from(BOARDS).unwrap(), BOARD_COUNT);
        assert_eq!(u64::try_from(CHOICES).unwrap(), CHOICE_COUNT);
        assert!(BOARDS.is_power_of_two());
        let mut seen = [0_u32; 52];
        for board in &tables.board_cards {
            assert_eq!(board.count_ones(), 5);
            assert_eq!(board >> 52, 0);
            for card in cards_of(*board) {
                seen[usize::from(card.id())] += 1;
            }
        }
        // A card is on 5 of 52 boards: 394 of 4,096, with a standard
        // deviation of 19. The bounds are five of them wide.
        for count in seen {
            assert!((299..=489).contains(&count), "{count}");
        }
    }

    #[test]
    fn the_tables_are_pinned() {
        // The boards and the strengths follow from the seed of the boards
        // and from the evaluator. The values of every model depend on
        // them, so a change shows here.
        let tables = &*TABLES;
        let boards: Vec<String> = tables.board_cards[..3]
            .iter()
            .map(|board| {
                cards_of(*board)
                    .iter()
                    .map(ToString::to_string)
                    .collect::<String>()
            })
            .collect();
        let sum = |numbers: &mut dyn Iterator<Item = u64>| {
            numbers.fold(0_u64, |sum, number| {
                sum.wrapping_mul(0x0000_0100_0000_01B3).wrapping_add(number)
            })
        };
        let found = (
            boards,
            sum(&mut tables.board_cards.iter().copied()),
            sum(&mut tables.strengths.iter().map(|strength| u64::from(*strength))),
        );
        let boards = ["3s5s7d8sTs", "6d8cTsQsAs", "5c6hQcQdKc"].map(String::from);
        let expected = (
            boards.to_vec(),
            0x416c_959e_6ac8_3d4f,
            0xb9e4_1a4c_7f1b_8baa,
        );
        assert_eq!(found, expected, "{found:#x?}");
    }

    #[test]
    fn every_hand_of_a_class_is_the_hand_of_a_way() {
        let tables = &*TABLES;
        for (index, class) in HandClass::all().into_iter().enumerate() {
            let combos: Vec<u64> = class
                .combos()
                .iter()
                .map(|[high, low]| high.mask() | low.mask())
                .collect();
            assert_eq!(tables.count[index], u64::try_from(combos.len()).unwrap());
            // Every hand of the class comes in the same number of ways, and
            // the hand at a place is the hand of the way with that number.
            for (within, combo) in combos.iter().enumerate() {
                let ways = (0..CHOICES)
                    .filter(|way| tables.cards[way * CLASSES + index] == *combo)
                    .count();
                assert_eq!(ways, CHOICES / combos.len(), "{class}");
                assert_eq!(tables.cards[within * CLASSES + index], *combo);
            }
        }
    }

    #[test]
    fn strengths_order_the_hands_as_the_evaluator_does() {
        let tables = &*TABLES;
        // A few boards, and the first board with two, three, four and five
        // cards of its most frequent suit: the hands that can make a flush
        // differ between them.
        let most_of_a_suit = |board: &u64| {
            let mut suits = [0_u8; 4];
            for card in cards_of(*board) {
                suits[usize::from(card.suit().index())] += 1;
            }
            suits.into_iter().max().unwrap()
        };
        let mut boards = vec![0, 1, 777, BOARDS - 1];
        for most in 2..=5 {
            let first = tables
                .board_cards
                .iter()
                .position(|board| most_of_a_suit(board) == most);
            boards.push(first.unwrap());
        }
        for board in boards {
            let on_board = tables.board_cards[board];
            let strengths = &tables.strengths[board * CHOICES * CLASSES..][..CHOICES * CLASSES];
            let scores: Vec<Option<u32>> = tables
                .cards
                .iter()
                .map(|hand| {
                    (hand & on_board == 0).then(|| {
                        let mut seven = cards_of(*hand);
                        seven.extend(cards_of(on_board));
                        reisko_eval::evaluate(&seven).unwrap().score()
                    })
                })
                .collect();
            for (first, strength) in scores.iter().zip(strengths) {
                // A hand with a card of the board has no strength.
                assert_eq!(first.is_none(), *strength == 0);
            }
            // The order of any two hands is that of their scores. Every
            // seventh hand against all others keeps the test short.
            for (first, strength) in scores.iter().zip(strengths).step_by(7) {
                let Some(first) = first else { continue };
                for (second, other) in scores.iter().zip(strengths) {
                    let Some(second) = second else { continue };
                    assert_eq!(first.cmp(second), strength.cmp(other));
                }
            }
        }
    }

    #[test]
    fn a_class_is_drawn_in_proportion_to_the_weight_of_its_hands() {
        let hands = hands();
        // Aces with weight 1 have 6 hands, ace-king offsuit with weight
        // 0.25 has 12 hands that count as 3, and seven-two suited with
        // weight 0.5 has 4 hands that count as 2.
        let weights = range(&[("AA", 1.0), ("AKo", 0.25), ("72s", 0.5)]);
        let drawn = Drawn::new(&weights, &hands);
        let mut seen = vec![0_u32; CLASSES];
        let steps = 110_000_u64;
        for step in 0..steps {
            let point = step * 0xFFFF_FFFF / (steps - 1);
            let found = drawn.class(point);
            // The search from the start of a part finds what a search of
            // the whole range finds.
            let plain = drawn
                .up_to
                .partition_point(|up_to| *up_to <= drawn.weight_at(point));
            assert_eq!(found, plain.min(class("72s")));
            seen[found] += 1;
        }
        let share = |name: &str| f64::from(seen[class(name)]) / 110_000.0;
        assert!((share("AA") - 6.0 / 11.0).abs() < 1e-4);
        assert!((share("AKo") - 3.0 / 11.0).abs() < 1e-4);
        assert!((share("72s") - 2.0 / 11.0).abs() < 1e-4);
        assert_eq!(seen.iter().filter(|count| **count > 0).count(), 3);
        // The first and the last point fall into the first and the last
        // class with a weight.
        assert_eq!(drawn.class(0), class("AA"));
        assert_eq!(drawn.class(0xFFFF_FFFF), class("72s"));
        // A number beyond the points is taken as the end of the range.
        assert_eq!(drawn.class(1 << 32), class("72s"));
        assert_eq!(drawn.class(u64::MAX), class("72s"));

        // The scale of a range does not matter, also at the ends of the
        // numbers, and a weight of 0 is never drawn. A scale that is a
        // power of two changes no draw at all.
        for (scale, power_of_two) in [(1e-300, false), (0.25, true), (4.0, true), (1e300, false)] {
            let scaled: Vec<f64> = weights.iter().map(|weight| weight * scale).collect();
            let other = Drawn::new(&scaled, &hands);
            for step in 0..1_000_u64 {
                let point = step * 0xFFFF_FFFF / 999;
                let found = other.class(point);
                assert!(scaled[found] > 0.0);
                if power_of_two {
                    assert_eq!(found, drawn.class(point));
                }
            }
        }
        let largest = vec![f64::MAX; CLASSES];
        let drawn = Drawn::new(&largest, &hands);
        assert!(drawn.up_to.iter().all(|up_to| up_to.is_finite()));
        assert_eq!(drawn.class(0), 0);
        assert_eq!(drawn.class(0xFFFF_FFFF), CLASSES - 1);
        // One class with all the weight is drawn at every point.
        for name in ["AA", "32o", "T9s"] {
            let alone = Drawn::new(&range(&[(name, 3.0)]), &hands);
            assert_eq!(alone.class(0), class(name));
            assert_eq!(alone.class(0x8000_0000), class(name));
            assert_eq!(alone.class(0xFFFF_FFFF), class(name));
        }
    }

    #[test]
    fn a_deal_has_hands_without_a_shared_card_a_board_and_a_way() {
        let tables = &*TABLES;
        let hands = hands();
        // Two others whose ranges share cards: aces or ace-king suited,
        // and ace-king suited or kings with half the weight.
        let first = Drawn::new(&range(&[("AA", 1.0), ("AKs", 1.0)]), &hands);
        let second = Drawn::new(&range(&[("AKs", 1.0), ("KK", 0.5)]), &hands);
        let others = [&first, &second];
        let mut held = [(0, 0); 2];
        let deals = 24_000_u32;
        let mut ways = [0_u32; CHOICES];
        let mut boards = vec![0_u32; BOARDS];
        // How often the others hold each pair of classes, and how often
        // the first holds each of its hands.
        let mut pairs = std::collections::HashMap::new();
        let mut places = std::collections::HashMap::new();
        for number in 0..u64::from(deals) {
            let found = deal(tables, &others, 5, number, &mut held).unwrap();
            // Nine different cards: two hands and a board.
            assert_eq!(found.cards.count_ones(), 9);
            let [one, other] = held.map(|(class, within)| tables.cards[within * CLASSES + class]);
            assert_eq!(one | other | tables.board_cards[found.board], found.cards);
            ways[found.way] += 1;
            boards[found.board] += 1;
            *pairs.entry((held[0].0, held[1].0)).or_insert(0_u32) += 1;
            *places.entry(held[0]).or_insert(0_u32) += 1;
            // The same number gives the same deal again.
            let mut again = [(0, 0); 2];
            let repeated = deal(tables, &others, 5, number, &mut again).unwrap();
            assert_eq!((repeated.cards, repeated.board, repeated.way), {
                (found.cards, found.board, found.way)
            });
            assert_eq!(again, held);
        }
        // Every way comes in a twelfth of the deals: 2,000 times, with a
        // standard deviation of 43. The bounds are five of them wide.
        for count in ways {
            assert!((1_785..=2_215).contains(&count), "{count}");
        }
        // The boards are drawn from the whole list: a board comes 6 times
        // on average, and none comes far more often.
        assert!(boards.iter().filter(|count| **count > 0).count() > BOARDS * 9 / 10);
        assert!(boards.iter().all(|count| *count < 30));
        // The pairs of hands that share no card, by the weights: aces of
        // the first with 4 hands of ace-king suited that fit 3 of the 6
        // aces each and with 6 kings of half the weight, and so on.
        let weight = |one: &str, other: &str, pairs: f64, weight: f64| {
            ((class(one), class(other)), pairs * weight)
        };
        let expected = [
            weight("AA", "AKs", 12.0, 1.0),
            weight("AA", "KK", 36.0, 0.5),
            weight("AKs", "AKs", 12.0, 1.0),
            weight("AKs", "KK", 12.0, 0.5),
        ];
        let total: f64 = expected.iter().map(|(_, weight)| weight).sum();
        assert_eq!(pairs.len(), expected.len());
        for (classes, weight) in expected {
            let share = f64::from(pairs[&classes]) / f64::from(deals);
            assert!(
                (share - weight / total).abs() < 0.015,
                "{classes:?} {share}"
            );
        }
        // Every hand of a class of the first player is dealt: 6 of aces
        // and 4 of ace-king suited.
        assert_eq!(places.len(), 10);

        // Another seed gives other deals.
        let other = deal(tables, &others, 6, 0, &mut held).unwrap();
        let same = deal(tables, &others, 5, 0, &mut held).unwrap();
        assert_ne!((other.cards, other.board), (same.cards, same.board));
        // Three others with aces cannot be dealt.
        let aces = Drawn::new(&range(&[("AA", 1.0)]), &hands);
        let mut held = [(0, 0); 3];
        assert!(deal(tables, &[&aces, &aces, &aces], 0, 0, &mut held).is_none());
    }

    /// A hand with its weight and its score on every board of the tables,
    /// or `None` on a board that holds one of its cards. The scores come
    /// from the evaluator and not from the strengths of the tables.
    struct Listed {
        cards: u64,
        weight: f64,
        scores: Vec<Option<u32>>,
    }

    fn listed_hands(range: &[(&str, f64)]) -> Vec<Listed> {
        let tables = &*TABLES;
        let boards: Vec<Vec<Card>> = tables
            .board_cards
            .iter()
            .map(|board| cards_of(*board))
            .collect();
        range
            .iter()
            .flat_map(|&(name, weight)| {
                HandClass::all()[class(name)]
                    .combos()
                    .into_iter()
                    .map(move |hand| (hand, weight))
            })
            .map(|(hand, weight)| {
                let cards = hand[0].mask() | hand[1].mask();
                let scores = boards
                    .iter()
                    .zip(&tables.board_cards)
                    .map(|(board, on_board)| {
                        (cards & on_board == 0).then(|| {
                            let mut seven = hand.to_vec();
                            seven.extend_from_slice(board);
                            reisko_eval::evaluate(&seven).unwrap().score()
                        })
                    })
                    .collect();
                Listed {
                    cards,
                    weight,
                    scores,
                }
            })
            .collect()
    }

    /// Adds up, over every way to give the others from `next` on a hand
    /// without a shared card, what the hands of `own` win and how often
    /// they count: `sums` holds the two sums.
    fn list_deals(
        others: &[Vec<Listed>],
        own: &[Listed],
        held: &mut Vec<usize>,
        cards: u64,
        weight: f64,
        sums: &mut [f64; 2],
    ) {
        if let Some(range) = others.get(held.len()) {
            for (place, hand) in range.iter().enumerate() {
                if hand.cards & cards == 0 {
                    held.push(place);
                    list_deals(
                        others,
                        own,
                        held,
                        cards | hand.cards,
                        weight * hand.weight,
                        sums,
                    );
                    held.pop();
                }
            }
            return;
        }
        // Every board that fits the hands of the others has the same
        // chance. The best score of the others on a board and the number
        // of them who hold it, or `None` if the board holds a card of one
        // of their hands.
        let best = |board: usize| -> Option<(u32, u32)> {
            let (mut best, mut ties) = (0, 0);
            for (place, range) in held.iter().zip(others) {
                let score = range[*place].scores[board]?;
                if score > best {
                    (best, ties) = (score, 1);
                } else if score == best {
                    ties += 1;
                }
            }
            Some((best, ties))
        };
        let fitting = (0..BOARDS).filter(|board| best(*board).is_some()).count();
        let weight = weight / f64::from(u32::try_from(fitting).unwrap());
        for board in 0..BOARDS {
            let Some((best, ties)) = best(board) else {
                continue;
            };
            for hand in own {
                let Some(score) = hand.scores[board].filter(|_| hand.cards & cards == 0) else {
                    continue;
                };
                sums[1] += weight;
                if score > best {
                    sums[0] += weight;
                } else if score == best {
                    sums[0] += weight / f64::from(ties + 1);
                }
            }
        }
    }

    /// The share that a class wins against the ranges of others on the
    /// boards of the tables, from every deal: the hands of the others by
    /// their weights, every board that fits them, and every hand of the
    /// class that shares no card with the deal.
    fn listed(name: &str, others: &[&[(&str, f64)]]) -> f64 {
        let others: Vec<Vec<Listed>> = others.iter().map(|range| listed_hands(range)).collect();
        let own = listed_hands(&[(name, 1.0)]);
        let mut sums = [0.0; 2];
        list_deals(&others, &own, &mut Vec::new(), 0, 1.0, &mut sums);
        sums[0] / sums[1]
    }

    #[test]
    fn the_shares_are_those_of_every_deal_on_the_boards_of_the_tables() {
        // The hands of the others share cards with each other and with the
        // classes of the player, they tie often, and one class has half
        // the weight of the other.
        let others: [&[(&str, f64)]; 2] = [&[("AKs", 1.0)], &[("AKo", 1.0), ("QQ", 0.5)]];
        let hands = hands();
        let ranges = [vec![1.0; CLASSES], range(others[0]), range(others[1])];
        let slices: Vec<&[f64]> = ranges.iter().map(Vec::as_slice).collect();
        let found = shares(&slices, &hands, 200_000, 3);
        // The standard error of a share from 200,000 deals is below 0.002.
        for name in ["AKo", "AKs", "QQ", "AA", "72o", "JTs"] {
            let expected = listed(name, &others);
            let share = found[0][class(name)];
            assert!(
                (share - expected).abs() < 0.006,
                "{name}: {share} {expected}"
            );
        }
        // Ace-king offsuit ties with the others on most boards.
        let tied = found[0][class("AKo")];
        assert!(tied > 0.2 && tied < 0.45, "{tied}");
    }

    #[test]
    fn four_players_share_a_pot_as_every_deal_says() {
        // Three others who often tie with each other and with the player:
        // two of them can hold the same class, and the third holds a
        // weaker hand or the same one.
        let others: [&[(&str, f64)]; 3] = [
            &[("AKs", 1.0), ("QQ", 1.0)],
            &[("AKo", 0.5), ("QQ", 1.0)],
            &[("AKs", 1.0), ("JTs", 0.25)],
        ];
        let hands = hands();
        let ranges = [
            vec![1.0; CLASSES],
            range(others[0]),
            range(others[1]),
            range(others[2]),
        ];
        let slices: Vec<&[f64]> = ranges.iter().map(Vec::as_slice).collect();
        let found = shares(&slices, &hands, 200_000, 4);
        for name in ["AKo", "AKs", "QQ", "KK", "JTs", "98s"] {
            let expected = listed(name, &others);
            let share = found[0][class(name)];
            assert!(
                (share - expected).abs() < 0.006,
                "{name}: {share} {expected}"
            );
        }
    }

    #[test]
    fn the_best_of_the_others_counts_those_who_hold_it() {
        let best = |strengths: &[u16]| best_of(strengths.iter().copied());
        assert_eq!(best(&[7]), (7, 1));
        assert_eq!(best(&[7, 7]), (7, 2));
        assert_eq!(best(&[7, 9]), (9, 1));
        assert_eq!(best(&[9, 7]), (9, 1));
        // Two weaker hands that tie do not count for the best one.
        assert_eq!(best(&[5, 5, 9]), (9, 1));
        assert_eq!(best(&[9, 5, 9, 5, 5]), (9, 2));
        assert_eq!(best(&[4, 4, 4, 4, 4, 4, 4, 4]), (4, 8));
    }

    #[test]
    fn many_deals_are_counted_in_parts_without_a_loss() {
        // More deals than are summed at once: the sums of the parts are
        // moved to 64 bits in between. The player is against queens and
        // jacks.
        let tables = &*TABLES;
        let hands = hands();
        let queens = Drawn::new(&range(&[("QQ", 1.0)]), &hands);
        let jacks = Drawn::new(&range(&[("JJ", 1.0)]), &hands);
        let others = [&queens, &jacks];
        let more = 20_000_u32;
        let deals = u32::try_from(DEALS_AT_ONCE).unwrap() + more;
        let (won, counted) = sums_of_one(tables, &others, deals, 1);
        let (won_first, counted_first) = sums_of_one(tables, &others, more, 1);
        let kings = class("KK");
        // Two kings share no card with the pairs of the others. The five
        // cards of the board, from the 48 other cards, hold neither king
        // in 43 * 42 of 48 * 47 deals. Ace-queen suited also needs its
        // queen, which the queens of the other hold in half of the deals.
        let share = |count: u64, deals: u32| exact(count) / f64::from(deals);
        let free = 43.0 * 42.0 / (48.0 * 47.0);
        assert!((share(counted[kings], deals) - free).abs() < 0.003);
        assert!((share(counted_first[kings], more) - free).abs() < 0.015);
        assert!((share(counted[class("AQs")], deals) - free / 2.0).abs() < 0.003);
        // Kings win as often with many deals as with few, and they win a
        // whole pot or none against two lower pairs, but for a rare tie.
        let parts = |won: u64, counted: u64| exact(won) / exact(counted) / f64::from(PARTS);
        let many = parts(won[kings], counted[kings]);
        let few = parts(won_first[kings], counted_first[kings]);
        assert!((many - few).abs() < 0.02, "{many} {few}");
        assert!(many > 0.55 && many < 0.75, "{many}");
        // The first deals of the many are the few.
        for class in 0..CLASSES {
            assert!(won[class] >= won_first[class] && counted[class] >= counted_first[class]);
        }
    }

    /// A range with the weight 1 for the classes that `held` names by their
    /// row and column in the matrix of classes, and 0 for the others.
    fn range_by(held: impl Fn(usize, usize) -> bool) -> Vec<f64> {
        (0..CLASSES)
            .map(|class| f64::from(u8::from(held(class / 13, class % 13))))
            .collect()
    }

    /// About a fifth of the hands, 290 of 1,326: every pair, every suited
    /// hand with an ace or a king, and the offsuit hands of two cards from
    /// ace to ten. It is the range of the benchmark of the model.
    fn a_fifth_of_the_hands() -> Vec<f64> {
        range_by(|row, col| row == col || (row < col && row <= 1) || (row > col && row <= 4))
    }

    /// A range with the weight 1 for each of the named classes.
    fn classes(names: &[&str]) -> Vec<f64> {
        let weights: Vec<(&str, f64)> = names.iter().map(|name| (*name, 1.0)).collect();
        range(&weights)
    }

    /// Returns how many of the first deals of a sample with the seed 0
    /// are left out.
    fn left_out(tables: &Tables, others: &[&Drawn], deals: u64) -> u64 {
        let mut held = vec![(0, 0); others.len()];
        let left =
            (0..deals).filter(|number| deal(tables, others, 0, *number, &mut held).is_none());
        u64::try_from(left.count()).unwrap()
    }

    #[test]
    fn a_weight_far_below_the_largest_keeps_its_part_of_the_points() {
        // Four pairs with weights over six orders of magnitude, as the
        // ranges of a solver have them. Every class takes its part of the
        // points, also at a scale near the smallest numbers of a range.
        let hands = hands();
        // The weights in millionths: 1, 0.03, 0.001 and 0.000001.
        let weights: [(&str, u32); 4] =
            [("AA", 1_000_000), ("KK", 30_000), ("QQ", 1_000), ("JJ", 1)];
        let total: u64 = weights.iter().map(|(_, weight)| u64::from(*weight)).sum();
        for scale in [1.0, 1e-12, 1.0 / 1_099_511_627_776.0, 1e12] {
            let scaled: Vec<(&str, f64)> = weights
                .iter()
                .map(|(name, weight)| (*name, f64::from(*weight) / 1e6 * scale))
                .collect();
            let drawn = Drawn::new(&range(&scaled), &hands);
            let mut up_to = 0_u64;
            for pair in weights.windows(2) {
                // The first point of the second class of the pair, up to
                // the rounding of the sampler.
                up_to += u64::from(pair[0].1);
                let first = (up_to << 32) / total;
                assert_eq!(drawn.class(first - 3), class(pair[0].0), "{scale}");
                assert_eq!(drawn.class(first + 3), class(pair[1].0), "{scale}");
            }
            // Jacks have a millionth of the weight of aces: about 4,166 of
            // the points, at the end.
            assert_eq!(drawn.class(0xFFFF_FFFF - 4_100), class("JJ"));
            assert_eq!(drawn.class(0xFFFF_FFFF - 4_300), class("QQ"));
        }
    }

    #[test]
    fn a_draw_of_eight_hands_is_dealt_again_as_often_as_the_cards_say() {
        // Eight others with all hands: the chance that eight hands share no
        // card is the product of the chances that each next hand avoids the
        // cards before it. It is 0.0886, so 10.3 of 11.3 draws are dealt
        // again, as the benchmarks state.
        let pairs = |cards: u32| f64::from(cards * (cards - 1) / 2);
        let accepted: f64 = (0..8)
            .map(|hand| pairs(52 - 2 * hand) / pairs(52))
            .product();
        assert!((accepted - 0.0886).abs() < 0.00005, "{accepted}");
        assert!((1.0 / accepted - 11.3).abs() < 0.05);
        // The draws of the sampler agree: the classes by their weights and
        // the hands of a class by a place.
        let tables = &*TABLES;
        let all = Drawn::new(&vec![1.0; CLASSES], &hands());
        let mut generator = SplitMix(7);
        let tries = 100_000_u32;
        let mut fitting = 0_u32;
        for _ in 0..tries {
            let mut cards = 0_u64;
            let mut fits = true;
            for _ in 0..8 {
                let drawn = generator.next();
                let class = all.class(drawn >> 32);
                let hand = tables.cards[place(drawn, tables.count[class]) * CLASSES + class];
                fits &= cards & hand == 0;
                cards |= hand;
            }
            fitting += u32::from(fits);
        }
        let share = f64::from(fitting) / f64::from(tries);
        // The standard error of the share is 0.0009.
        assert!((share - accepted).abs() < 0.004, "{share}");
    }

    #[test]
    fn eight_others_and_a_board_share_no_card() {
        let tables = &*TABLES;
        let hands = hands();
        let all = Drawn::new(&vec![1.0; CLASSES], &hands);
        let fifth = Drawn::new(&a_fifth_of_the_hands(), &hands);
        for range in [&all, &fifth] {
            let others = [range; 8];
            let mut held = [(0, 0); 8];
            let mut dealt = 0;
            for number in 0..4_000 {
                let Some(found) = deal(tables, &others, 3, number, &mut held) else {
                    continue;
                };
                dealt += 1;
                // Sixteen cards of the hands and five of the board, all
                // different, and no hand with a card of the board.
                assert_eq!(found.cards.count_ones(), 21);
                let board = tables.board_cards[found.board];
                let mut seen = board;
                for (class, within) in held {
                    let hand = tables.cards[within * CLASSES + class];
                    assert_eq!(hand & seen, 0);
                    assert_ne!(
                        tables.strengths[(found.board * CHOICES + within) * CLASSES + class],
                        0
                    );
                    seen |= hand;
                }
                assert_eq!(seen, found.cards);
            }
            assert!(dealt > 3_800, "{dealt}");
        }
    }

    #[test]
    fn a_class_counts_in_the_deals_that_leave_its_hand_free() {
        // The share of a class is a mean over the deals in which its hand
        // shares no card with the deal. The documentation of the model
        // states how many deals that are.
        let tables = &*TABLES;
        let hands = hands();
        let all = Drawn::new(&vec![1.0; CLASSES], &hands);
        // All hands for the others: a hand of two cards avoids the 9, 15
        // or 21 cards of a deal of three, six or nine players in 903, 666
        // or 465 of 1,326 cases: 68, 50 and 35 percent.
        for (players, free) in [(3_usize, 903.0), (6, 666.0), (9, 465.0)] {
            let others = vec![&all; players - 1];
            let (_, counted) = sums_of_one(tables, &others, 100_000, 0);
            for count in counted {
                let share = exact(count) / 100_000.0;
                assert!((share - free / 1_326.0).abs() < 0.012, "{players}: {share}");
            }
            // With the default of 1,000 deals no class is far from it.
            let (_, counted) = sums_of_one(tables, &others, 1_000, 0);
            for count in counted {
                let share = exact(count) / 1_000.0;
                assert!((share - free / 1_326.0).abs() < 0.05, "{players}: {share}");
            }
        }

        // Two others with ace-king suited hold two aces and two kings. One
        // of the six hands of kings is left, and the board must not hold
        // its cards: 1/6 times 43 * 42 / (48 * 47), which is 13.3 percent.
        let suited = Drawn::new(&classes(&["AKs"]), &hands);
        let others = [&suited, &suited];
        let free = 43.0 * 42.0 / (48.0 * 47.0) / 6.0;
        let (_, counted) = sums_of_one(tables, &others, 100_000, 0);
        for name in ["KK", "AA"] {
            let share = exact(counted[class(name)]) / 100_000.0;
            assert!((share - free).abs() < 0.004, "{name}: {share}");
        }
        let (_, counted) = sums_of_one(tables, &others, 1_000, 0);
        assert_eq!((counted[class("KK")], counted[class("AA")]), (128, 127));
        // A class that the others do not block counts as often as the
        // board allows: 80 percent.
        assert_eq!(counted[class("QQ")], 788);

        // Two others with aces or kings: 84 pairs of hands without a
        // shared card. Aces and ace-king suited each have a hand left in
        // 18 of them on average, and the board must fit: 17 percent.
        let pairs = Drawn::new(&classes(&["AA", "KK"]), &hands);
        let others = [&pairs, &pairs];
        let free = 18.0 / 84.0 * 43.0 * 42.0 / (48.0 * 47.0);
        let (_, counted) = sums_of_one(tables, &others, 100_000, 0);
        for name in ["AA", "AKs"] {
            let share = exact(counted[class(name)]) / 100_000.0;
            assert!((share - free).abs() < 0.006, "{name}: {share}");
        }
        let (_, counted) = sums_of_one(tables, &others, 1_000, 0);
        assert_eq!((counted[class("AA")], counted[class("AKs")]), (177, 159));

        // Nine players, the others with a fifth of the hands: aces and
        // ace-king suited count in 13 percent of the deals, and seven-two
        // offsuit, which the others do not hold, in 44 percent.
        let fifth = Drawn::new(&a_fifth_of_the_hands(), &hands);
        let others = [&fifth; 8];
        let (_, counted) = sums_of_one(tables, &others, 1_000, 0);
        let found = ["AA", "AKs", "72o"].map(|name| counted[class(name)]);
        assert_eq!(found, [126, 136, 436]);
    }

    #[test]
    fn deals_of_many_players_with_narrow_ranges_are_left_out() {
        // A deal whose hands still share a card after 128 draws is left
        // out. The numbers are those in the documentation of the model:
        // of 10,000 deals with the seed 0, for the number of players and
        // the same range for each of the others.
        let tables = &*TABLES;
        let hands = hands();
        // 290 hands, 76 hands (99+, ATs+, AKo, AQo) and 34 hands (QQ+,
        // AKs, AKo).
        let fifth = a_fifth_of_the_hands();
        let narrow = classes(&[
            "AA", "KK", "QQ", "JJ", "TT", "99", "AKs", "AQs", "AJs", "ATs", "AKo", "AQo",
        ]);
        let tight = classes(&["AA", "KK", "QQ", "AKs", "AKo"]);
        let count = |range: &[f64]| -> f64 { range.iter().zip(&hands).map(|(w, h)| w * h).sum() };
        assert_eq!(
            (count(&fifth), count(&narrow), count(&tight)),
            (290.0, 76.0, 34.0)
        );
        // For 3 players and more, in a row.
        let documented: [(&[f64], &[u64]); 3] = [
            (&fifth, &[0, 0, 0, 0, 0, 2, 295]),
            (&narrow, &[0, 0, 0, 0, 253, 4_863, 9_027]),
            (&tight, &[0, 0, 2, 5_216, 9_836, 10_000, 10_000]),
        ];
        for (range, by_players) in documented {
            let drawn = Drawn::new(range, &hands);
            for (players, &expected) in (3..).zip(by_players) {
                let others = vec![&drawn; players - 1];
                let left = left_out(tables, &others, 10_000);
                assert_eq!(left, expected, "{players} players");
                // A deal that is left out counts for no class and wins
                // nothing: the sums are those of the deals that are left.
                let (won, counted) = sums_of_one(tables, &others, 10_000, 0);
                for (won, counted) in won.iter().zip(&counted) {
                    assert!(*counted <= 10_000 - left);
                    assert!(*won <= counted * u64::from(PARTS));
                }
                // A class that the others do not hold counts in a part of
                // the deals that are left: in none if none is left.
                let low = class("72o");
                assert_eq!(counted[low] == 0, left == 10_000, "{players} players");
                let share = shares_of_one(tables, &others, 10_000, 0)[low];
                assert_eq!(share.is_none(), left == 10_000);
                assert_eq!(share.unwrap_or(0.0) == 0.0, left == 10_000);
            }
        }
    }

    #[test]
    fn six_players_share_a_pot_as_every_deal_says() {
        // Five others with a few suited hands and a pair, who block each
        // other and tie. The board must not hold a card of any of them.
        let others: [&[(&str, f64)]; 5] = [
            &[("AKs", 1.0)],
            &[("AKs", 1.0), ("QJs", 0.5)],
            &[("QJs", 1.0)],
            &[("T9s", 1.0)],
            &[("T9s", 1.0), ("22", 0.25)],
        ];
        let hands = hands();
        let mut ranges = vec![vec![1.0; CLASSES]];
        ranges.extend(others.iter().map(|other| range(other)));
        let slices: Vec<&[f64]> = ranges.iter().map(Vec::as_slice).collect();
        let found = shares(&slices, &hands, 200_000, 6);
        for name in ["QQ", "KK", "AJo", "87s", "72o", "33", "AKs", "T9s"] {
            let expected = listed(name, &others);
            let share = found[0][class(name)];
            assert!(
                (share - expected).abs() < 0.008,
                "{name}: {share} {expected}"
            );
        }
    }

    #[test]
    fn deals_that_are_left_out_do_not_move_the_shares() {
        // Four others with aces or kings. Only two of them can hold aces
        // and two kings, so one draw in a hundred fits, and about a
        // quarter of the deals are left out after 128 draws. The shares of
        // the deals that are left are those of every deal.
        let others: [&[(&str, f64)]; 4] = [&[("AA", 1.0), ("KK", 1.0)]; 4];
        let tables = &*TABLES;
        let hands = hands();
        let drawn = Drawn::new(&range(others[0]), &hands);
        let left = left_out(tables, &[&drawn; 4], 10_000);
        assert_eq!(left, 2_645);
        let mut ranges = vec![vec![1.0; CLASSES]];
        ranges.extend(others.iter().map(|other| range(other)));
        let slices: Vec<&[f64]> = ranges.iter().map(Vec::as_slice).collect();
        let found = shares(&slices, &hands, 200_000, 0);
        for name in ["QQ", "JJ", "T9s", "72o", "22", "QJo"] {
            let expected = listed(name, &others);
            let share = found[0][class(name)];
            assert!(
                (share - expected).abs() < 0.008,
                "{name}: {share} {expected}"
            );
        }
        // The others hold every ace and every king.
        assert_eq!(found[0][class("AKs")], 0.0);
        assert_eq!(found[0][class("A5s")], 0.0);
    }

    #[test]
    fn hands_that_cannot_be_dealt_together_give_no_share() {
        let hands = hands();
        let aces = range(&[("AA", 1.0)]);
        let wide = range(&[("AA", 1.0), ("72o", 1.0)]);
        // Three players with aces need six aces. No deal of the others of
        // the fourth player exists, and the sampler gives up.
        let found = shares(&[&wide, &aces, &aces, &aces], &hands, 50, 0);
        assert!(found[0].iter().all(|share| *share == 0.0));
        // Two others with aces hold all four of them. The player is dealt
        // no hand with an ace, and every other class has a share.
        let found = shares(&[&wide, &aces, &aces], &hands, 400, 0);
        assert_eq!(found[0][class("AA")], 0.0);
        assert_eq!(found[0][class("AKs")], 0.0);
        assert!(found[0][class("72o")] > 0.0 && found[0][class("72o")] < 0.3);
        assert!(found[0][class("KK")] > 0.0);
        // The others of the second player are the first and the third.
        // With aces, the second player ties with the third, and the first
        // holds seven-two.
        let aces_of_second = found[1][class("AA")];
        assert!(
            aces_of_second > 0.3 && aces_of_second < 0.5,
            "{aces_of_second}"
        );
    }
}
