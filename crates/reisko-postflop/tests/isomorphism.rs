//! Tests of suit isomorphism: equivalent turn and river cards are solved
//! once.

mod common;

use common::{Explicit, deals_of, range, transfer};
use reisko_cards::{Card, Suit};
use reisko_cfr::{CfrError, Discount, GameTree, Limits};
use reisko_eval::WeightedHand;
use reisko_postflop::{Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{BetSizes, BetTree, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

/// Ranges that treat all suits alike.
const FIRST: &str = "AA, QQ, AKo, KQs, 76s";
const SECOND: &str = "KK, JJ, AQs, JTs, 98o";

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn street_of(board: &[Card]) -> Street {
    match board.len() {
        3 => Street::Flop,
        4 => Street::Turn,
        _ => Street::River,
    }
}

/// A tree without bets: both players check to the showdown.
fn check_down(street: Street) -> TreeConfig {
    TreeConfig::new(street, 100, 200)
        .with_sizes(&BetSizes::none())
        .with_all_in(false)
}

/// A tree with one bet size and no raises.
fn one_bet(street: Street) -> TreeConfig {
    TreeConfig::new(street, 100, 300)
        .with_sizes(&BetSizes::new(&[0.75], &[]))
        .with_all_in(false)
        .with_max_raises(0)
}

fn subgame(
    cards: &str,
    first: &[WeightedHand],
    second: &[WeightedHand],
    config: fn(Street) -> TreeConfig,
) -> Result<Subgame, Box<dyn std::error::Error>> {
    let board = Card::parse_list(cards)?;
    let tree = BetTree::build(&config(street_of(&board)))?;
    Ok(Subgame::new(&board, first, second, tree)?)
}

/// Returns the index of a hand of a player.
fn hand_index(subgame: &Subgame, position: Position, codes: &str) -> Option<usize> {
    let mut cards = Card::parse_list(codes).ok()?;
    cards.sort_unstable_by(|a, b| b.cmp(a));
    subgame
        .hands(position)
        .iter()
        .position(|hand| hand.as_slice() == cards.as_slice())
}

/// Returns the largest difference between the strategies of two solvers of
/// the same subgame, over every decision node, every list of dealt cards
/// and every hand that can be held on the board.
fn largest_strategy_difference(one: &Solver, other: &Solver) -> f64 {
    let subgame = one.subgame();
    let start = subgame.tree().config().start_street();
    let mut largest: f64 = 0.0;
    for (node, tree_node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision { player, .. } = tree_node.kind() else {
            continue;
        };
        let depth = tree_node.street().index() - start.index();
        for dealt in deals_of(subgame.board(), depth) {
            let (Some(a), Some(b)) = (
                one.strategy_at(node, &dealt),
                other.strategy_at(node, &dealt),
            ) else {
                return f64::INFINITY;
            };
            for (hand, cards) in subgame.hands(*player).iter().enumerate() {
                if cards.iter().any(|card| dealt.contains(card)) {
                    continue;
                }
                let (Some(a), Some(b)) = (a.hand(hand), b.hand(hand)) else {
                    return f64::INFINITY;
                };
                for (x, y) in a.iter().zip(&b) {
                    largest = largest.max((x - y).abs());
                }
            }
        }
    }
    largest
}

/// Returns the largest difference between the strategy of a hand and the
/// strategy of its mirror image, in which diamonds and clubs are swapped.
/// It covers every decision before the river, and those of the river too
/// if `rivers` is set, and every hand that can be held. The swap must be a
/// symmetry of the subgame.
fn largest_mirror_difference_on(solver: &Solver, rivers: bool) -> Option<f64> {
    let mirror = |card: Card| match card.suit() {
        Suit::Diamonds => Card::new(card.rank(), Suit::Clubs),
        Suit::Clubs => Card::new(card.rank(), Suit::Diamonds),
        Suit::Hearts | Suit::Spades => card,
    };
    let subgame = solver.subgame();
    let start = subgame.tree().config().start_street();
    let mut largest: f64 = 0.0;
    for (node, tree_node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision { player, .. } = tree_node.kind() else {
            continue;
        };
        let depth = tree_node.street().index() - start.index();
        if tree_node.street() == Street::River && !rivers {
            continue;
        }
        let hands = subgame.hands(*player);
        for dealt in deals_of(subgame.board(), depth) {
            let mirrored: Vec<Card> = dealt.iter().copied().map(mirror).collect();
            let one = solver.strategy_at(node, &dealt)?;
            let other = solver.strategy_at(node, &mirrored)?;
            for (hand, cards) in hands.iter().enumerate() {
                if cards.iter().any(|card| dealt.contains(card)) {
                    continue;
                }
                let mut image = cards.map(mirror);
                image.sort_unstable_by(|a, b| b.cmp(a));
                let image = hands.iter().position(|hand| *hand == image)?;
                for (x, y) in one.hand(hand)?.iter().zip(other.hand(image)?) {
                    largest = largest.max((x - y).abs());
                }
            }
        }
    }
    Some(largest)
}

/// Returns the largest difference between the strategy of a hand and the
/// strategy of its mirror image before the river. See
/// [`largest_mirror_difference_on`].
fn largest_mirror_difference(solver: &Solver) -> Option<f64> {
    largest_mirror_difference_on(solver, false)
}

#[test]
fn equivalent_cards_are_grouped() {
    // Each row: the board, the number of symmetries, and the numbers of
    // turn boards and river boards that are solved. The counts are derived
    // by hand:
    //
    // - Three spades: the other three suits can be renamed in 6 ways. The
    //   turn is one of 10 spades or one of 13 ranks in another suit: 23.
    //   After a spade the river is one of 9 spades or one of 13 ranks: 22.
    //   After a diamond only clubs and hearts are alike, so the river is
    //   one of 10 spades, 12 diamonds or 13 ranks: 35.
    //   10 * 22 + 13 * 35 = 675.
    // - Two spades and a diamond: clubs and hearts are alike. The turn is
    //   one of 11 spades, 12 diamonds or 13 ranks: 36. After a spade or a
    //   diamond the river is one of 22 such cards or 13 ranks: 35. After a
    //   club all 48 cards differ. 23 * 35 + 13 * 48 = 1,429.
    // - A pair in spades and diamonds with a club: spades and diamonds are
    //   alike. The turn is one of 12 clubs, 13 hearts or 12 ranks: 37.
    //   After a club or a heart the river is one of 24 such cards or 12
    //   ranks: 36. After a spade all 48 cards differ.
    //   25 * 36 + 12 * 48 = 1,476.
    // - Three kings: spades, diamonds and clubs are alike. The turn is one
    //   of 13 hearts or 12 ranks: 25. After a heart the river is one of 12
    //   hearts or 12 ranks: 24. After a spade diamonds and clubs are alike,
    //   so the river is one of 13 hearts, 11 spades or 12 ranks: 36.
    //   13 * 24 + 12 * 36 = 744.
    // - Three suits with different ranks: no two suits are alike.
    // - Four spades: 9 spades or 13 ranks on the river.
    // - Three spades and a diamond: 10 spades, 12 diamonds or 13 ranks.
    for (cards, symmetries, turns, rivers) in [
        ("Ks 7s 4s", 6, 23, 675),
        ("Ks 7s 4d", 2, 36, 1_429),
        ("Ks Kd 4c", 2, 37, 1_476),
        ("Ks Kd Kc", 6, 25, 744),
        ("Ks 7d 4c", 1, 49, 2_352),
        ("Ks 7s 4s 2s", 6, 22, 0),
        ("Ks 7s 4s 2d", 2, 35, 0),
        ("Ks 7s 4s 2s 9d", 1, 0, 0),
    ] {
        let subgame = subgame(cards, &notation(FIRST), &notation(SECOND), check_down).unwrap();
        assert!(subgame.isomorphism());
        assert_eq!(subgame.symmetry_count(), symmetries, "{cards}");
        assert_eq!(subgame.board_count(0), 1, "{cards}");
        assert_eq!(subgame.board_count(1), turns, "{cards}");
        assert_eq!(subgame.board_count(2), rivers, "{cards}");
        assert_eq!(subgame.board_count(3), 0, "{cards}");

        // Checking down has two decisions with one action on every street.
        // So the solver stores one value pair of 8 bytes per hand of both
        // players and board.
        let hands = subgame.hands(OOP).len() + subgame.hands(IP).len();
        let bytes = |boards: usize| u64::try_from(hands * boards * 8).unwrap();
        assert_eq!(subgame.memory_bytes(), bytes(1 + turns + rivers), "{cards}");

        // Without isomorphism every card is solved.
        let dealt = 5 - Card::parse_list(cards).unwrap().len();
        let all = [[0, 0], [48, 0], [49, 49 * 48]][dealt];
        let plain = subgame.with_isomorphism(false);
        assert!(!plain.isomorphism());
        assert_eq!(plain.symmetry_count(), 1, "{cards}");
        assert_eq!([plain.board_count(1), plain.board_count(2)], all, "{cards}");
        assert_eq!(plain.memory_bytes(), bytes(1 + all[0] + all[1]), "{cards}");
        // Switching it on again gives the first layout.
        let again = plain.with_isomorphism(true);
        assert_eq!(again.symmetry_count(), symmetries, "{cards}");
        assert_eq!(
            [again.board_count(1), again.board_count(2)],
            [turns, rivers]
        );
    }
}

#[test]
fn a_symmetry_must_keep_both_ranges() {
    let count = |first: &[WeightedHand], second: &[WeightedHand]| {
        subgame("Ks 7s 4s", first, second, check_down)
            .unwrap()
            .symmetry_count()
    };
    let aces = notation("AA");
    let suited = |weights: [f64; 3]| {
        let mut hands = notation("AA");
        hands.extend(range(&[
            ("Qd Jd", weights[0]),
            ("Qc Jc", weights[1]),
            ("Qh Jh", weights[2]),
        ]));
        hands
    };
    // All three suits are alike.
    assert_eq!(count(&suited([1.0, 1.0, 1.0]), &aces), 6);
    assert_eq!(count(&suited([0.5, 0.5, 0.5]), &aces), 6);
    // A different weight for the diamonds: only clubs and hearts are alike.
    assert_eq!(count(&suited([0.5, 1.0, 1.0]), &aces), 2);
    // A hand that is missing counts like a different weight.
    assert_eq!(count(&suited([1.0, 1.0, 0.0]), &aces), 2);
    // Three different weights: no two suits are alike.
    assert_eq!(count(&suited([0.5, 1.0, 0.25]), &aces), 1);
    // The range of the other player counts too.
    assert_eq!(count(&aces, &suited([0.5, 1.0, 1.0])), 2);
    assert_eq!(count(&suited([1.0, 0.5, 1.0]), &suited([0.5, 1.0, 1.0])), 1);
    assert_eq!(
        count(&suited([0.5, 1.0, 1.0]), &suited([0.25, 1.0, 1.0])),
        2
    );
}

/// Checks that the generic engine gives the vector solver's strategy the
/// same value and the same exploitability as the vector solver itself. The
/// generic engine knows nothing of isomorphism: it deals every card.
fn assert_agreement(solver: &Solver) -> Result<(), CfrError> {
    let pot = solver.subgame().starting_pot();
    let explicit = Explicit::new(solver.subgame());
    let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(30_000_000))?;
    let strategy = transfer(solver, &tree);

    let values = solver.values();
    let generic_value = tree.value(&strategy)? + pot / 2.0;
    assert!(
        (generic_value - values[0]).abs() < 1e-7,
        "value {} from the vector solver, {generic_value} from the generic engine",
        values[0]
    );
    let exploitability = solver.exploitability();
    let generic_exploitability = tree.exploitability(&strategy)?;
    assert!(
        (generic_exploitability - exploitability).abs() < 1e-7,
        "exploitability {exploitability} from the vector solver, {generic_exploitability} from \
         the generic engine"
    );
    Ok(())
}

#[test]
fn turn_games_with_isomorphism_agree_with_the_generic_engine() {
    for (cards, symmetries) in [("Ks 7s 4s 2s", 6), ("Ks 7s 4s 2d", 2), ("Ks Kd 4c 4h", 4)] {
        let subgame = subgame(
            cards,
            &notation("QQ, AJs, 98s"),
            &notation("TT, AQs"),
            |street| {
                TreeConfig::new(street, 100, 150)
                    .with_sizes(&BetSizes::new(&[0.75], &[1.0]))
                    .with_max_raises(1)
            },
        )
        .unwrap();
        assert_eq!(subgame.symmetry_count(), symmetries, "{cards}");
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(2);
        solver.run(25);
        assert_agreement(&solver).unwrap();
    }
}

#[test]
fn a_flop_game_with_isomorphism_agrees_with_the_generic_engine() {
    // Three spades. Queens against jack-ten suited: 6 and 3 hands.
    let subgame = subgame("Ks 7s 4s", &notation("QQ"), &notation("JTs"), one_bet).unwrap();
    assert_eq!(subgame.symmetry_count(), 6);
    assert_eq!(subgame.hands(OOP).len(), 6);
    assert_eq!(subgame.hands(IP).len(), 4);
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(3);
    solver.run(8);
    assert_agreement(&solver).unwrap();
}

/// Solves a subgame with and without isomorphism.
fn solve_both(cards: &str, iterations: u64) -> Result<[Solver; 2], Box<dyn std::error::Error>> {
    let with = subgame(cards, &notation(FIRST), &notation(SECOND), one_bet)?;
    let without = with.clone().with_isomorphism(false);
    Ok([with, without].map(|subgame| {
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(4);
        solver.run(iterations);
        solver
    }))
}

#[test]
fn the_first_iterations_agree_with_and_without_isomorphism() {
    // Both solves run the same algorithm on the same game, so they agree up
    // to rounding, on a monotone, a two-tone, a rainbow and a paired flop.
    //
    // An iteration computes with 32 bits, and the two solves add up the
    // values of the cards in different orders. No value of these games is
    // above the 400 chips of the pot and a stack. Two neighbors among the
    // 32-bit numbers from 256 to 512 are 1/32,768 of a chip apart, about
    // 0.00003 chips, so values and exploitability within this step are
    // equal as far as an iteration can tell. Measured, they differ by less
    // than a tenth of it: by 0.000002 chips at most. Every probability is
    // within a millionth.
    //
    // This holds for the first iterations only. Later, rounding breaks a
    // tie between two actions differently somewhere, and the two solves
    // take different paths to the equilibrium. The next test covers that.
    let step = f64::from(f32::EPSILON) * 256.0;
    for cards in ["Ks 7s 4s", "Ks 7s 4d", "Ks 7d 4c", "Ks Kd 4c"] {
        let [with, without] = solve_both(cards, 3).unwrap();
        let (values, plain) = (with.values(), without.values());
        for position in Position::ALL {
            let difference = (values[position.index()] - plain[position.index()]).abs();
            assert!(difference < step, "{cards}: values differ by {difference}");
        }
        let difference = (with.exploitability() - without.exploitability()).abs();
        assert!(
            difference < step,
            "{cards}: exploitability differs by {difference}"
        );
        let difference = largest_strategy_difference(&with, &without);
        assert!(
            difference < 1e-6,
            "{cards}: strategies differ by {difference}"
        );
        for position in Position::ALL {
            for (x, y) in with
                .hand_values(position)
                .iter()
                .zip(without.hand_values(position))
            {
                assert!(x.abs() < 400.0 && y.abs() < 400.0);
                assert!((x - y).abs() < step, "{cards}: hand values {x} and {y}");
            }
        }
    }
}

#[test]
fn both_ways_converge_to_the_same_value() {
    // In a zero-sum game the value of a strategy pair is within twice its
    // exploitability of the value of the game. So the values of two solves
    // differ by at most twice the sum of their exploitabilities. Observed
    // differences are far smaller: below a thousandth of the pot here.
    for cards in ["Ks 7s 4s", "Ks Kd 4c"] {
        let [with, without] = solve_both(cards, 40).unwrap();
        let bound = 2.0 * (with.exploitability() + without.exploitability());
        let difference = (with.values()[0] - without.values()[0]).abs();
        assert!(difference <= bound, "{cards}: {difference} above {bound}");
        assert!(difference < 0.1, "{cards}: values differ by {difference}");
        // Both solves are near an equilibrium.
        assert!(with.exploitability_share() < 0.03, "{cards}");
        assert!(without.exploitability_share() < 0.03, "{cards}");
    }
}

#[test]
fn equivalent_hands_stay_exactly_alike() {
    // On three spades, a hand and its mirror image with diamonds and clubs
    // swapped are in the same situation on the flop. With isomorphism they
    // have the same strategy bit for bit, after any number of iterations.
    // Without it, the rounding of the 32 bits of an iteration lets the two
    // drift apart: by 0.0002 after 12 iterations.
    let [mut with, mut without] = solve_both("Ks 7s 4s", 0).unwrap();
    assert_eq!(largest_mirror_difference(&with), Some(0.0));
    assert_eq!(largest_mirror_difference(&without), Some(0.0));
    with.run(12);
    without.run(12);
    assert_eq!(largest_mirror_difference(&with), Some(0.0));
    assert!(largest_mirror_difference(&without).unwrap() > 1e-6);
}

#[test]
fn equivalent_hands_stay_exactly_alike_on_the_river() {
    // Wide ranges on a turn where diamonds and clubs are alike. Many hands
    // of the other player share a card with a hand, so the sums of their
    // reach are rounded differently for a hand and its mirror image.
    let wide = notation("22+, A2s+, K9s+, QTs+, JTs, A9o+, KTo+");
    let subgame = subgame("Ks 7s 4s 2h", &wide, &wide, one_bet).unwrap();
    assert_eq!(subgame.symmetry_count(), 2);
    let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(4);
    solver.run(30);
    assert_eq!(largest_mirror_difference_on(&solver, true), Some(0.0));
}

#[test]
fn equivalent_cards_have_the_same_strategy_with_the_suits_renamed() {
    let subgame = subgame("Ks 7s 4s 2s", &notation(FIRST), &notation(SECOND), one_bet).unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    solver.run(30);
    let river_node = solver
        .subgame()
        .tree()
        .nodes()
        .iter()
        .position(|node| {
            node.street() == Street::River && matches!(node.kind(), NodeKind::Decision { .. })
        })
        .unwrap();
    let card = |code: &str| Card::parse_list(code).unwrap();
    let strategy = |river: &str, hand: &str| {
        let index = hand_index(solver.subgame(), OOP, hand).unwrap();
        solver
            .strategy_at(river_node, &card(river))
            .unwrap()
            .hand(index)
            .unwrap()
    };
    // The nine of diamonds, clubs or hearts: the same situation.
    let reference = strategy("9d", "7d 6d");
    assert_eq!(strategy("9c", "7c 6c"), reference);
    assert_eq!(strategy("9h", "7h 6h"), reference);
    assert_eq!(strategy("9d", "Ac Kh"), strategy("9h", "Ad Kc"));
    assert_eq!(strategy("9d", "Ad Kh"), strategy("9c", "Ac Kd"));
    // Another river card is a different situation.
    assert_ne!(strategy("Ad", "7d 6d"), reference);
    // On the turn the diamonds, the clubs and the hearts are alike, so
    // hands that differ by a renaming of these suits play the same.
    let root = solver.strategy(0).unwrap();
    let at_root = |hand: &str| {
        root.hand(hand_index(solver.subgame(), OOP, hand).unwrap())
            .unwrap()
    };
    assert_eq!(at_root("Ad Kc"), at_root("Ac Kd"));
    assert_eq!(at_root("Ad Kc"), at_root("Ah Kd"));
    assert_eq!(at_root("Qd Qc"), at_root("Qc Qh"));
    assert_eq!(at_root("Qs Qd"), at_root("Qs Qh"));
    // A card that is on the board has no strategy.
    assert!(solver.strategy_at(river_node, &card("2s")).is_none());
    // Every hand has probabilities that sum to one on every river card.
    for river in deals_of(solver.subgame().board(), 1) {
        let node = solver.strategy_at(river_node, &river).unwrap();
        for hand in 0..solver.subgame().hands(OOP).len() {
            let sum: f64 = node.hand(hand).unwrap().iter().sum();
            assert!((sum - 1.0).abs() < 1e-9);
        }
    }
}

#[test]
fn a_subgame_without_symmetries_is_solved_as_before() {
    // The ranges name single hands, so no two suits are alike.
    let first = range(&[("Kc Kd", 1.0), ("6h 5h", 1.0), ("Ah Qh", 0.5)]);
    let second = range(&[("Ad Kh", 1.0), ("7h 7c", 0.5), ("Qh Jh", 1.0)]);
    let with = subgame("Ks 7s 4s 2s", &first, &second, one_bet).unwrap();
    assert_eq!(with.symmetry_count(), 1);
    let without = with.clone().with_isomorphism(false);
    let solve = |subgame: Subgame| {
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(20);
        solver
    };
    let (with, without) = (solve(with), solve(without));
    assert_eq!(with.values(), without.values());
    assert_eq!(with.best_response_values(), without.best_response_values());
    assert!(largest_strategy_difference(&with, &without).abs() < f64::EPSILON);
}
