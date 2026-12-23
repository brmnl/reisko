//! Tests of subgames with rake: a closed form, agreement with the generic
//! engine and properties.

mod common;

use common::{Explicit, Utility, range, transfer};
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_cfr::{CfrError, Discount, GameTree, Limits, Player};
use reisko_eval::{EquityOptions, WeightedHand, equity};
use reisko_postflop::{Solver, Subgame};
use reisko_ranges::HandRange;
use reisko_tree::{
    Action, BetSizes, BetTree, NodeKind, Position, Rake, Street, TreeConfig, TreeError,
};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

fn river_board() -> Vec<Card> {
    Card::parse_list("Ks 7d 4c 3h 2s").unwrap_or_default()
}

fn notation(text: &str) -> Vec<WeightedHand> {
    text.parse::<HandRange>()
        .map_or_else(|_| Vec::new(), |range| range.iter().collect())
}

fn rake(rate: f64, cap: u32) -> Result<Rake, TreeError> {
    Rake::new(rate, cap, false)
}

/// Returns the node that an action of a decision node leads to.
fn child(solver: &Solver, node: usize, action: usize) -> Option<usize> {
    match solver.subgame().tree().nodes().get(node)?.kind() {
        NodeKind::Decision { children, .. } => children.get(action).copied(),
        _ => None,
    }
}

/// Checks the vector solver against the generic engine for each player.
///
/// The generic engine needs a zero-sum game, and a game with rake is not
/// one. So the subgame is written out twice, each time with the payoff of
/// one player as the utility. In that game the value and the best response
/// value of this player are those of the subgame.
fn assert_agreement(solver: &Solver) -> Result<(), CfrError> {
    let values = solver.values();
    let best = solver.best_response_values();
    for (position, player, sign) in [(OOP, Player::First, 1.0), (IP, Player::Second, -1.0)] {
        let explicit = Explicit::with_utility(solver.subgame(), Utility::Of(position));
        let tree = GameTree::build(&explicit, Limits::new().with_max_nodes(20_000_000))?;
        let strategy = transfer(solver, &tree);
        // The value is stated for the first player of the generic engine.
        let value = sign * tree.value(&strategy)?;
        assert!(
            (value - values[position.index()]).abs() < 1e-7,
            "{position}: value {} from the vector solver, {value} from the generic engine",
            values[position.index()]
        );
        let best_value = tree.best_response_value(&strategy, player)?;
        assert!(
            (best_value - best[position.index()]).abs() < 1e-7,
            "{position}: best response value {} from the vector solver, {best_value} from the \
             generic engine",
            best[position.index()]
        );
    }
    Ok(())
}

#[test]
fn the_half_street_game_with_rake_matches_its_closed_form() {
    // The player out of position holds three kings with probability q and
    // queen high otherwise. The player in position holds top pair. Only the
    // player out of position can bet, with one size B into a pot P.
    //
    // The rake is R0 if the hand ends with the starting pot: after a check
    // and after a bet and a fold, because the uncalled bet pays no rake. It
    // is R1 if the bet is called. The payoffs are then:
    //
    // - check: the better hand wins P - R0.
    // - bet and fold: the bettor wins P - R0.
    // - bet and call: the winner gains P + B - R1 and the loser loses B.
    //
    // Top pair is indifferent to a bet if the bettor bluffs queen high with
    // probability b, where (1 - q) * b * (P + B - R1) = q * B. Queen high is
    // indifferent between a check, worth 0, and a bet if top pair calls with
    // probability c, where (1 - c) * (P - R0) = c * B. So:
    //
    //   b = q / (1 - q) * B / (P + B - R1)
    //   c = (P - R0) / (P - R0 + B)
    //
    // Queen high wins nothing. Three kings bet and win
    // (P - R0) + c * (B - R1 + R0). Top pair wins nothing against a bet and
    // P - R0 when queen high checks.
    //
    // Each row: P, the bet as a share of the pot, q, the rate, the cap, and
    // R0 and R1 calculated by hand.
    for (pot, fraction, nuts, rate, cap, rake_small, rake_called) in [
        // 5% of 100 and 5% of 300, capped at 10.
        (100, 1.0, 0.5, 0.05, 10, 5.0, 10.0),
        // 5% of 100 and 5% of 200, no cap in reach.
        (100, 0.5, 0.5, 0.05, 1_000, 5.0, 10.0),
        // 10% of 300 and of 1,500, both capped at 20.
        (300, 2.0, 0.25, 0.1, 20, 20.0, 20.0),
        // 3% of 90 is 2.7, rounded down. 3% of 180 is 5.4, rounded down.
        (90, 0.5, 0.4, 0.03, 6, 2.0, 5.0),
        // No rake: the closed form of the game without rake.
        (100, 1.0, 0.5, 0.0, 0, 0.0, 0.0),
    ] {
        let config = TreeConfig::new(Street::River, pot, 100_000)
            .with_sizes_for(Street::River, OOP, BetSizes::new(&[fraction], &[]))
            .with_sizes_for(Street::River, IP, BetSizes::none())
            .with_all_in(false)
            .with_max_raises(0)
            .with_rake(rake(rate, cap).unwrap());
        let subgame = Subgame::new(
            &river_board(),
            &range(&[("Kc Kd", nuts), ("Qh Jh", 1.0 - nuts)]),
            &range(&[("Ah Kh", 1.0)]),
            BetTree::build(&config).unwrap(),
        )
        .unwrap();
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(4_000);

        let root = solver.strategy(0).unwrap();
        let Action::Bet(bet) = root.actions()[1] else {
            panic!("the second action is a bet");
        };
        let (pot, bet) = (f64::from(pot), f64::from(bet));
        let bluff = nuts / (1.0 - nuts) * bet / (pot + bet - rake_called);
        let call = (pot - rake_small) / (pot - rake_small + bet);
        let bettor = nuts * ((pot - rake_small) + call * (bet - rake_called + rake_small));
        let caller = (1.0 - nuts) * (1.0 - bluff) * (pot - rake_small);

        let tolerance = 5e-3;
        let label = format!("pot {pot}, bet {bet}, rate {rate}, cap {cap}");
        // The hands are in canonical order: three kings, then queen high.
        assert!(root.hand(0).unwrap()[1] > 1.0 - tolerance, "{label}");
        assert!(
            (root.hand(1).unwrap()[1] - bluff).abs() < tolerance,
            "{label}: bluffs {} but expected {bluff}",
            root.hand(1).unwrap()[1]
        );
        let facing_bet = child(&solver, 0, 1).unwrap();
        let response = solver.strategy(facing_bet).unwrap();
        assert_eq!(response.actions(), [Action::Fold, Action::Call]);
        assert!(
            (response.hand(0).unwrap()[1] - call).abs() < tolerance,
            "{label}: calls {} but expected {call}",
            response.hand(0).unwrap()[1]
        );
        let values = solver.values();
        assert!(
            (values[0] - bettor).abs() < tolerance * pot,
            "{label}: {} but expected {bettor}",
            values[0]
        );
        assert!(
            (values[1] - caller).abs() < tolerance * pot,
            "{label}: {} but expected {caller}",
            values[1]
        );
        // No player can gain much by changing their strategy.
        let gains = solver.gains();
        assert!(gains[0] >= -1e-9 && gains[0] < 1e-3 * pot, "{label}");
        assert!(gains[1] >= -1e-9 && gains[1] < 1e-3 * pot, "{label}");
        assert!((solver.exploitability() - f64::midpoint(gains[0], gains[1])).abs() < 1e-12);
    }
}

#[test]
fn checking_down_pays_the_rake_once() {
    // No bets: every hand ends at a showdown for the starting pot of 100.
    // 5% of it is 5 chips, so the players share 95 chips by their equity.
    let out_of_position = range(&[("Kc Kd", 1.0), ("Ah Qh", 0.5), ("6h 5h", 1.0)]);
    let in_position = range(&[("Ad Kh", 1.0), ("7h 7c", 1.0), ("6s 5s", 0.5)]);
    let players: [&[WeightedHand]; 2] = [&out_of_position, &in_position];
    let exact = EquityOptions::new().with_exhaustive_limit(u64::MAX);
    for (street, cards) in [
        (Street::River, "Ks 7d 4c 3h 2s"),
        (Street::Turn, "Ks 7d 4c 3h"),
        (Street::Flop, "Ks 7d 4c"),
    ] {
        let board = Card::parse_list(cards).unwrap();
        let config = TreeConfig::new(street, 100, 200)
            .with_sizes(&BetSizes::none())
            .with_all_in(false)
            .with_rake(rake(0.05, 30).unwrap());
        let tree = BetTree::build(&config).unwrap();
        let subgame = Subgame::new(&board, &out_of_position, &in_position, tree).unwrap();
        let solver = Solver::new(subgame, Discount::dcfr());

        let result = equity(&players, &board, &[], &exact).unwrap();
        let values = solver.values();
        for position in Position::ALL {
            let expected = 95.0 * result.players()[position.index()].equity();
            assert!(
                (values[position.index()] - expected).abs() < 1e-9,
                "{street}: {} but expected {expected}",
                values[position.index()]
            );
        }
        assert!((values[0] + values[1] - 95.0).abs() < 1e-9);
        assert_eq!(solver.gains().map(|gain| gain.abs() < 1e-9), [true, true]);
    }
}

#[test]
fn raked_games_agree_with_the_generic_engine() {
    let first = range(&[
        ("Kc Kd", 1.0),
        ("Ah Qh", 0.5),
        ("Qh Jh", 1.0),
        ("9h 8h", 1.0),
    ]);
    let second = range(&[
        ("Ad Kh", 1.0),
        ("7h 7c", 1.0),
        ("9c 8c", 0.5),
        ("Kc Qc", 1.0),
    ]);
    // The cap of 12 is reached in the lines with large pots only.
    let river = TreeConfig::new(Street::River, 100, 200).with_max_raises(2);
    let turn = TreeConfig::new(Street::Turn, 100, 150)
        .with_sizes(&BetSizes::new(&[0.75], &[1.0]))
        .with_max_raises(1);
    let flop = TreeConfig::new(Street::Flop, 100, 60).with_sizes(&BetSizes::none());
    for (config, cards, iterations) in [
        (river, "Ks 7d 4c 3h 2s", 200),
        (turn, "Ks 7d 4c 3h", 30),
        (flop, "Ks 7d 4c", 6),
    ] {
        let config = config.with_rake(rake(0.05, 12).unwrap());
        let subgame = Subgame::new(
            &Card::parse_list(cards).unwrap(),
            &first,
            &second,
            BetTree::build(&config).unwrap(),
        )
        .unwrap();
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(2);
        solver.run(iterations);
        assert_agreement(&solver).unwrap();
        // The rake is at least 5% of the starting pot and at most the cap.
        let values = solver.values();
        let paid = 100.0 - values[0] - values[1];
        assert!((5.0 - 1e-9..=12.0 + 1e-9).contains(&paid), "{paid}");
    }
}

#[test]
fn a_rake_of_zero_changes_nothing() {
    let solve = |rake: Rake| {
        let config = TreeConfig::new(Street::River, 100, 200)
            .with_max_raises(1)
            .with_rake(rake);
        let subgame = Subgame::new(
            &river_board(),
            &notation("KK, AQs, QJs, 98s"),
            &notation("AKo, 77, KQs, 65s"),
            BetTree::build(&config).unwrap(),
        )
        .unwrap();
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(40);
        let strategies: Vec<_> = (0..solver.subgame().tree().len())
            .map(|node| solver.strategy(node))
            .collect();
        (strategies, solver.values(), solver.best_response_values())
    };
    let plain = solve(Rake::NONE);
    assert!((plain.1[0] + plain.1[1] - 100.0).abs() < 1e-9);
    // A rate of zero and a cap of zero both mean that nothing is taken.
    assert_eq!(solve(rake(0.0, 50).unwrap()), plain);
    assert_eq!(solve(rake(0.05, 0).unwrap()), plain);
    // A real rake changes the result.
    assert_ne!(solve(rake(0.05, 50).unwrap()), plain);
}

#[test]
fn a_raked_game_with_wide_ranges_converges() {
    let config = TreeConfig::new(Street::River, 1_000, 2_000)
        .with_max_raises(1)
        .with_rake(rake(0.05, 150).unwrap());
    let subgame = Subgame::new(
        &river_board(),
        &notation("random"),
        &notation("random"),
        BetTree::build(&config).unwrap(),
    )
    .unwrap();
    let mut solver = Solver::new(subgame, Discount::dcfr());
    let start = solver.exploitability_share();
    solver.run(60);
    let share = solver.exploitability_share();
    assert!(share < start / 10.0, "{share} after {start}");
    assert!(share < 0.02, "{share}");
    let gains = solver.gains();
    assert!(gains[0] >= -1e-9 && gains[1] >= -1e-9);
    // The players pay at least the rake of the starting pot and at most the
    // cap.
    let values = solver.values();
    let paid = 1_000.0 - values[0] - values[1];
    assert!((50.0 - 1e-6..=150.0 + 1e-6).contains(&paid), "{paid}");
}

/// Hands that cover every strength on the board and share cards.
const POOL: [&str; 10] = [
    "Kc Kd", "Ah Kh", "Ad Kh", "Ah Qh", "Qh Jh", "7h 7c", "9h 8h", "9c 8c", "Kc Qc", "6s 5s",
];

fn pool_range() -> impl Strategy<Value = Vec<WeightedHand>> {
    proptest::sample::subsequence(POOL.to_vec(), 1..=5).prop_flat_map(|hands| {
        let count = hands.len();
        (
            Just(hands),
            proptest::collection::vec(proptest::sample::select(vec![1.0, 0.5, 0.1]), count),
        )
            .prop_map(|(hands, weights)| {
                let pairs: Vec<(&str, f64)> = hands.into_iter().zip(weights).collect();
                range(&pairs)
            })
    })
}

fn raked_config() -> impl Strategy<Value = TreeConfig> {
    (
        proptest::sample::select(vec![50u32, 100, 333]),
        proptest::sample::select(vec![0u32, 40, 150, 1_000]),
        proptest::sample::subsequence(vec![0.33, 0.75, 1.5], 0..=2),
        0u8..=2,
        any::<bool>(),
        proptest::sample::select(vec![0.0, 0.025, 0.05, 0.2]),
        proptest::sample::select(vec![0u32, 3, 10, 10_000]),
    )
        .prop_filter_map(
            "a valid rake",
            |(pot, stack, bets, max_raises, all_in, rate, cap)| {
                Some(
                    TreeConfig::new(Street::River, pot, stack)
                        .with_sizes(&BetSizes::new(&bets, &[1.0]))
                        .with_max_raises(max_raises)
                        .with_all_in(all_in)
                        .with_rake(rake(rate, cap).ok()?),
                )
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn random_raked_games_agree_with_the_generic_engine(
        first in pool_range(),
        second in pool_range(),
        config in raked_config(),
        iterations in 0u64..40,
    ) {
        let tree = BetTree::build(&config).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let Ok(subgame) = Subgame::new(&river_board(), &first, &second, tree) else {
            // The ranges share all their cards.
            return Ok(());
        };
        let pot = subgame.starting_pot();
        let mut solver = Solver::new(subgame, Discount::dcfr());
        solver.run(iterations);
        assert_agreement(&solver).map_err(|error| TestCaseError::fail(error.to_string()))?;

        // The players never receive more than the pot, and the rake is never
        // above its cap.
        let values = solver.values();
        let paid = pot - values[0] - values[1];
        let cap = f64::from(config.rake().cap());
        prop_assert!(paid >= -1e-9, "{}", paid);
        prop_assert!(paid <= cap + 1e-9, "{} above the cap {}", paid, cap);
        let gains = solver.gains();
        prop_assert!(gains[0] >= -1e-9 && gains[1] >= -1e-9);
    }
}
