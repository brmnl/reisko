//! Tests of the multiway preflop solver against the multiway push/fold
//! solver and against a plain walk of every deal.

use reisko_preflop::{
    MultiwayOptions, MultiwaySolution, PreflopAction, PreflopConfig, PreflopError, PreflopNodeKind,
    PreflopTree, RaiseSizes, solve_multiway,
};
use reisko_pushfold::{
    Deals, IcmError, MultiwayGame, MultiwayStrategy, StackValue, icm, preflop_equity,
};
use reisko_ranges::HandClass;
use reisko_values::{
    Edge, EdgeValues, EquityModel, PositionValues, ValueError, ValueKind, class_index,
};

const CLASSES: usize = HandClass::COUNT;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A table with blinds of 50 and 100.
fn table(stacks: &[u32]) -> Result<PreflopConfig, PreflopError> {
    let largest = stacks.iter().copied().max().unwrap_or(0);
    PreflopConfig::new(stacks.len(), largest, 50, 100)?.with_stacks(stacks)
}

/// Runs a fixed number of iterations on a small sample.
fn options(deals: usize, seed: u64, iterations: u64) -> MultiwayOptions {
    MultiwayOptions::new()
        .with_deals(deals)
        .with_seed(seed)
        .with_target(0.0)
        .with_max_iterations(iterations)
}

/// Returns the share of a pot that the player at a position gets from the
/// source [`ByPosition`]: the first of `players` gets one part, the second
/// two parts, and so on.
fn share(position: usize, players: usize) -> f64 {
    let parts = |count: usize| f64::from(u32::try_from(count).unwrap_or(0));
    parts(position + 1) / parts(players * (players + 1) / 2)
}

/// A source that gives a player who acts later after the flop a larger
/// share of the pot, with every hand, and says that the values are solved.
struct ByPosition;

impl PositionValues for ByPosition {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let players = edge.players();
        let values = (0..players)
            .map(|position| vec![edge.pot() * share(position, players); CLASSES])
            .collect();
        Ok(EdgeValues::new(ValueKind::Solved, values))
    }
}

/// A plain walk of every deal: the game as the rules state it, without the
/// lists of the solver.
struct Plain<'a> {
    tree: &'a PreflopTree,
    solution: &'a MultiwaySolution,
    deals: Deals,
    classes: Vec<HandClass>,
}

impl Plain<'_> {
    fn seats(&self) -> usize {
        self.tree.config().players()
    }

    fn class(&self, deal: usize, seat: usize) -> usize {
        self.deals.class(deal, seat).unwrap_or(0)
    }

    /// Returns what a seat has put into the pot at a node.
    fn paid(&self, node: usize, seat: usize) -> f64 {
        f64::from(self.tree.nodes()[node].bets()[seat]) + f64::from(self.tree.config().ante())
    }

    /// Returns the probability of every action of a decision for a class.
    fn probabilities(&self, node: usize, class: usize) -> Vec<f64> {
        let Some(decision) = self.solution.decision(node) else {
            return Vec::new();
        };
        (0..decision.actions().len())
            .filter_map(|action| decision.frequencies(action))
            .map(|frequencies| frequencies[class])
            .collect()
    }

    /// Returns what every seat wins or loses at the end of a line in a
    /// deal. The pot is cut into slices at every amount that a seat paid.
    /// A slice goes to the best hand among the seats in the hand that paid
    /// up to its top. At a flop these seats share it as [`ByPosition`]
    /// says: the small blind acts first after the flop, then the big blind,
    /// then the other seats in their order.
    fn payoffs(&self, node: usize, deal: usize) -> Vec<f64> {
        let seats = self.seats();
        let tree_node = &self.tree.nodes()[node];
        let paid: Vec<f64> = (0..seats).map(|seat| self.paid(node, seat)).collect();
        let mut payoffs: Vec<f64> = paid.iter().map(|paid| -paid).collect();
        let left: Vec<usize> = (0..seats)
            .filter(|&seat| !tree_node.is_folded(seat))
            .collect();
        let flop = matches!(tree_node.kind(), PreflopNodeKind::Flop);
        let mut tops = paid.clone();
        tops.sort_by(f64::total_cmp);
        let mut bottom = 0.0;
        for top in tops {
            if top <= bottom {
                continue;
            }
            let payers = paid.iter().filter(|&&paid| paid >= top).count();
            let chips = (top - bottom) * f64::from(u32::try_from(payers).unwrap_or(0));
            let takers: Vec<usize> = left
                .iter()
                .copied()
                .filter(|&seat| paid[seat] >= top)
                .collect();
            if takers.len() == 1 {
                payoffs[takers[0]] += chips;
            } else if flop {
                let mut order: Vec<usize> = match seats {
                    2 => vec![1, 0],
                    _ => [seats - 2, seats - 1]
                        .into_iter()
                        .chain(0..seats - 2)
                        .collect(),
                };
                order.retain(|seat| takers.contains(seat));
                for (position, &taker) in order.iter().enumerate() {
                    payoffs[taker] += chips * share(position, order.len());
                }
            } else if let ([first, second], 2) = (&takers[..], left.len()) {
                // Two seats at a showdown: the exact equity of the classes.
                let equity = preflop_equity(
                    self.classes[self.class(deal, *first)],
                    self.classes[self.class(deal, *second)],
                );
                payoffs[*first] += chips * equity;
                payoffs[*second] += chips * (1.0 - equity);
            } else {
                let rank = |seat: usize| self.deals.rank(deal, seat).unwrap_or(u8::MAX);
                let best = takers.iter().map(|&seat| rank(seat)).min().unwrap_or(0);
                let winners: Vec<usize> = takers
                    .iter()
                    .copied()
                    .filter(|&seat| rank(seat) == best)
                    .collect();
                let count = f64::from(u32::try_from(winners.len()).unwrap_or(1));
                for winner in winners {
                    payoffs[winner] += chips / count;
                }
            }
            bottom = top;
        }
        payoffs
    }

    /// Returns what every seat wins or loses below a node in a deal when
    /// all follow the strategy.
    fn values(&self, node: usize, deal: usize) -> Vec<f64> {
        let PreflopNodeKind::Decision { seat, children, .. } = self.tree.nodes()[node].kind()
        else {
            return self.payoffs(node, deal);
        };
        let probabilities = self.probabilities(node, self.class(deal, *seat));
        let mut values = vec![0.0; self.seats()];
        for (&child, probability) in children.iter().zip(probabilities) {
            if probability > 0.0 {
                for (value, below) in values.iter_mut().zip(self.values(child, deal)) {
                    *value += probability * below;
                }
            }
        }
        values
    }

    /// Returns the value of every class of a seat below a node when the
    /// seat plays its best strategy and the others follow theirs. `weights`
    /// holds, for every deal, the probability that the others come here.
    fn best(&self, node: usize, hero: usize, weights: &[f64]) -> Vec<f64> {
        let PreflopNodeKind::Decision { seat, children, .. } = self.tree.nodes()[node].kind()
        else {
            let mut values = vec![0.0; CLASSES];
            for (deal, weight) in weights.iter().enumerate() {
                if *weight > 0.0 {
                    values[self.class(deal, hero)] += weight * self.payoffs(node, deal)[hero];
                }
            }
            return values;
        };
        if *seat == hero {
            let mut values = vec![f64::NEG_INFINITY; CLASSES];
            for &child in children {
                for (value, below) in values.iter_mut().zip(self.best(child, hero, weights)) {
                    *value = value.max(below);
                }
            }
            return values;
        }
        let mut values = vec![0.0; CLASSES];
        for (action, &child) in children.iter().enumerate() {
            let scaled: Vec<f64> = weights
                .iter()
                .enumerate()
                .map(|(deal, weight)| {
                    weight * self.probabilities(node, self.class(deal, *seat))[action]
                })
                .collect();
            for (value, below) in values.iter_mut().zip(self.best(child, hero, &scaled)) {
                *value += below;
            }
        }
        values
    }
}

/// Checks the values and the gains of a solution against the plain walk.
fn check_against_the_plain_walk(
    tree: &PreflopTree,
    solution: &MultiwaySolution,
    deals: usize,
    seed: u64,
) -> TestResult {
    let seats = tree.config().players();
    let plain = Plain {
        tree,
        solution,
        deals: Deals::new(seats, deals, seed).ok_or("a valid number of seats")?,
        classes: HandClass::all().into_iter().collect(),
    };
    let weight = 1.0 / f64::from(u32::try_from(deals)?);
    let mut values = vec![0.0; seats];
    for deal in 0..deals {
        for (value, found) in values.iter_mut().zip(plain.values(0, deal)) {
            *value += weight * found;
        }
    }
    for (seat, &value) in values.iter().enumerate() {
        let found = solution.values()[seat];
        assert!(
            (found - value).abs() < 1e-9,
            "seat {seat}: {found} against {value}"
        );
        let best: f64 = plain.best(0, seat, &vec![weight; deals]).iter().sum();
        let gain = solution.gains()[seat];
        assert!(
            (gain - (best - value)).abs() < 1e-9,
            "seat {seat}: a gain of {gain} against {}",
            best - value
        );
    }
    Ok(())
}

#[test]
fn a_tree_of_all_in_or_fold_matches_the_multiway_push_fold_solver() -> TestResult {
    for (seats, stack, ante) in [(3, 1_000u32, 0u32), (4, 800, 10), (5, 1_500, 0)] {
        let config = table(&vec![stack; seats])?
            .with_sizes(&RaiseSizes::new(&[], &[], &[]))?
            .with_ante(ante)?;
        let tree = PreflopTree::build(&config)?;
        let solution = solve_multiway(&tree, &EquityModel::new(), &options(1_500, 7, 20))?;
        assert_eq!(
            (solution.leaves().solved, solution.leaves().modeled),
            (0, 0)
        );

        // The same strategy in the push/fold game, on the same deals.
        let game = MultiwayGame::new(
            &vec![f64::from(stack); seats],
            50.0,
            100.0,
            f64::from(ante),
            StackValue::Chips,
        )?;
        let mut strategy = MultiwayStrategy::constant(seats, 0.0)?;
        let mut decisions = 0;
        for (node, tree_node) in tree.nodes().iter().enumerate() {
            let Some(decision) = solution.decision(node) else {
                continue;
            };
            // A fold and one more action: the all-in or the call.
            assert_eq!(decision.actions().len(), 2);
            assert_eq!(decision.actions()[0], PreflopAction::Fold);
            let all_in: Vec<usize> = (0..seats)
                .filter(|&seat| tree_node.is_all_in(seat))
                .collect();
            let frequencies = decision.frequencies(1).ok_or("the second action")?;
            strategy.set(decision.seat(), &all_in, frequencies)?;
            decisions += 1;
        }
        // Every seat but the big blind decides after every set of all-ins
        // before it, and the big blind after every set but the empty one.
        assert_eq!(decisions, (1 << seats) - 2);
        let sample = reisko_pushfold::MultiwayOptions::new()
            .with_deals(1_500)
            .with_seed(7);
        let evaluation = game.evaluate(&strategy, &sample)?;
        for seat in 0..seats {
            let profit = evaluation.values()[seat] - f64::from(stack);
            let found = solution.values()[seat];
            assert!(
                (profit - found).abs() < 1e-9,
                "{seats} seats, seat {seat}: {found} {profit}"
            );
            let gain = evaluation.best_response_gains()[seat];
            let found = solution.gains()[seat];
            assert!(
                (gain - found).abs() < 1e-9,
                "{seats} seats, seat {seat}: {found} {gain}"
            );
        }
        // Chips are conserved in every deal.
        assert!(solution.values().iter().sum::<f64>().abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn values_and_gains_match_a_plain_walk_of_every_deal() -> TestResult {
    // Three seats with unequal stacks: side pots, flops with two and three
    // seats, limps and an ante.
    let config = table(&[900, 2_000, 450])?.with_limp(true).with_ante(10)?;
    let tree = PreflopTree::build(&config)?;
    for iterations in [0, 3, 12] {
        let solution = solve_multiway(&tree, &ByPosition, &options(250, 3, iterations))?;
        check_against_the_plain_walk(&tree, &solution, 250, 3)?;
        // The source hands out the whole pot, so chips are conserved.
        assert!(solution.values().iter().sum::<f64>().abs() < 1e-9);
    }
    // Four seats, all-in or fold, with four different stacks.
    let config = table(&[600, 1_500, 300, 1_000])?.with_sizes(&RaiseSizes::new(&[], &[], &[]))?;
    let tree = PreflopTree::build(&config)?;
    let solution = solve_multiway(&tree, &ByPosition, &options(300, 11, 8))?;
    check_against_the_plain_walk(&tree, &solution, 300, 11)?;
    assert!(solution.values().iter().sum::<f64>().abs() < 1e-9);
    Ok(())
}

#[test]
fn three_players_come_close_to_an_equilibrium_of_the_sampled_game() -> TestResult {
    let tree = PreflopTree::build(&table(&[2_000; 3])?)?;
    let model = EquityModel::new();
    let early = solve_multiway(&tree, &model, &options(4_000, 1, 10))?;
    let late = solve_multiway(&tree, &model, &options(4_000, 1, 150))?;
    assert_eq!((early.iterations(), late.iterations()), (10, 150));
    assert!(!late.converged());
    // After 150 iterations no seat gains more than 0.04 big blinds.
    assert!(late.largest_gain() < 4.0, "{:?}", late.gains());
    assert!(
        late.largest_gain() < early.largest_gain() / 5.0,
        "{:?}",
        early.gains()
    );
    assert!(late.gains().iter().all(|gain| *gain >= 0.0));
    // The flops are valued by the model. The folds and showdowns are exact.
    let leaves = late.leaves();
    assert_eq!(leaves.solved, 0);
    assert!(leaves.modeled > 0 && leaves.exact > 0);
    let ends = tree
        .nodes()
        .iter()
        .filter(|node| !matches!(node.kind(), PreflopNodeKind::Decision { .. }))
        .count();
    assert_eq!(leaves.exact + leaves.modeled, ends);

    // The first seat never folds aces and folds its worst hand.
    let root = late.decision(0).ok_or("the root is a decision")?;
    assert_eq!(root.actions()[0], PreflopAction::Fold);
    let fold = root.frequencies(0).ok_or("the fold")?;
    let aces = class_index("AA".parse::<HandClass>()?);
    let worst = class_index("72o".parse::<HandClass>()?);
    assert!(
        fold[aces] < 1e-9 && fold[worst] > 0.99,
        "{} {}",
        fold[aces],
        fold[worst]
    );
    // Folding costs the first seat nothing, and aces are worth more.
    assert!(
        root.values(0)
            .ok_or("the fold")?
            .iter()
            .all(|value| value.abs() < 1e-9)
    );
    let best = (1..root.actions().len())
        .filter_map(|action| root.values(action))
        .map(|values| values[aces])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(best > 100.0, "{best}");

    // Every decision has frequencies that sum to one, and no action is
    // taken less than once in a thousand times.
    for node in 0..tree.len() {
        let Some(decision) = late.decision(node) else {
            assert!(!matches!(
                tree.nodes()[node].kind(),
                PreflopNodeKind::Decision { .. }
            ));
            continue;
        };
        for hand in 0..CLASSES {
            let mut total = 0.0;
            for action in 0..decision.actions().len() {
                let frequency = decision.frequencies(action).ok_or("frequencies")?[hand];
                assert!(frequency == 0.0 || frequency >= 0.001);
                total += frequency;
            }
            assert!((total - 1.0).abs() < 1e-9);
        }
    }

    // The same seed gives the same result, another seed another sample.
    assert_eq!(
        solve_multiway(&tree, &model, &options(4_000, 1, 150))?,
        late
    );
    let other = solve_multiway(&tree, &model, &options(4_000, 2, 150))?;
    assert_ne!(other.values(), late.values());
    Ok(())
}

/// A source that records what it is asked and answers like the equity
/// model.
struct Recorded {
    model: EquityModel,
    /// The pot, the stack and the number of players of every edge.
    edges: std::sync::Mutex<Vec<(f64, f64, usize)>>,
}

impl PositionValues for Recorded {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        if let Ok(mut edges) = self.edges.lock() {
            edges.push((edge.pot(), edge.stack(), edge.players()));
        }
        self.model.values(edge)
    }
}

#[test]
fn flops_are_valued_pot_by_pot() -> TestResult {
    // The button and the small blind have 2,000, the big blind has 450.
    let tree = PreflopTree::build(&table(&[2_000, 2_000, 450])?)?;
    let source = Recorded {
        model: EquityModel::new(),
        edges: std::sync::Mutex::new(Vec::new()),
    };
    solve_multiway(&tree, &source, &options(200, 1, 2))?;
    let edges = source.edges.lock().map_err(|_| "the list of edges")?;
    let asked = |pot: f64, stack: f64, players: usize| {
        edges
            .iter()
            .any(|&(found_pot, found_stack, found_players)| {
                (found_pot - pot).abs() < 1e-9
                    && (found_stack - stack).abs() < 1e-9
                    && found_players == players
            })
    };
    // The button opens to 250, the small blind folds and the big blind
    // calls: a pot of 550, and the big blind has 200 left.
    assert!(asked(550.0, 200.0, 2), "{edges:?}");
    // Both blinds call: a pot of 750 for three.
    assert!(asked(750.0, 200.0, 3));
    // The small blind raises to 750, the big blind calls all-in for 450
    // and the button calls. The main pot of 3 * 450 is for three seats,
    // one of them all-in. The side pot of 2 * 300 is for two seats with
    // 1,250 left each.
    assert!(asked(1_350.0, 0.0, 3), "{edges:?}");
    assert!(asked(600.0, 1_250.0, 2), "{edges:?}");
    // No pot of a flop is valued for a single seat.
    assert!(edges.iter().all(|&(_, _, players)| players >= 2));
    Ok(())
}

#[test]
fn the_result_does_not_depend_on_the_number_of_threads() -> TestResult {
    // Four players with side pots and limps: a tree large enough for
    // several threads.
    let config = table(&[10_000, 2_500, 10_000, 600])?.with_limp(true);
    let tree = PreflopTree::build(&config)?;
    assert!(tree.len() > 1_000, "{}", tree.len());
    let model = EquityModel::new().with_position_edge(0.05)?;
    let one = solve_multiway(&tree, &model, &options(200, 9, 8))?;
    for threads in [2, 3, 8] {
        let several = solve_multiway(&tree, &model, &options(200, 9, 8).with_threads(threads))?;
        assert_eq!(several, one, "{threads} threads");
    }
    // No threads means one thread.
    assert_eq!(MultiwayOptions::new().with_threads(0).threads(), 1);
    // More than 256 threads are 256.
    assert_eq!(MultiwayOptions::new().with_threads(100_000).threads(), 256);
    assert_eq!(MultiwayOptions::new().threads(), 1);
    Ok(())
}

/// Returns the strategy of a solution of a tree of all-in or fold as a
/// strategy of the push/fold game.
fn push_fold_strategy(
    tree: &PreflopTree,
    solution: &MultiwaySolution,
) -> Result<MultiwayStrategy, Box<dyn std::error::Error>> {
    let seats = tree.config().players();
    let mut strategy = MultiwayStrategy::constant(seats, 0.0)?;
    for (node, tree_node) in tree.nodes().iter().enumerate() {
        let Some(decision) = solution.decision(node) else {
            continue;
        };
        let all_in: Vec<usize> = (0..seats)
            .filter(|&seat| tree_node.is_all_in(seat))
            .collect();
        let frequencies = decision.frequencies(1).ok_or("the second action")?;
        strategy.set(decision.seat(), &all_in, frequencies)?;
    }
    Ok(strategy)
}

#[test]
fn a_tournament_of_all_in_or_fold_matches_the_push_fold_solver_with_icm() -> TestResult {
    // Three and four seats at the table, with and without other players
    // of the tournament.
    let cases: [(usize, u32, &[f64], &[f64]); 3] = [
        (3, 1_000, &[], &[50.0, 30.0, 20.0]),
        (3, 1_200, &[400.0, 2_500.0], &[50.0, 30.0, 20.0]),
        (4, 800, &[1_500.0], &[60.0, 40.0]),
    ];
    for (seats, stack, others, payouts) in cases {
        let tournament = StackValue::Icm {
            other_stacks: others.to_vec(),
            payouts: payouts.to_vec(),
        };
        let config = table(&vec![stack; seats])?.with_sizes(&RaiseSizes::new(&[], &[], &[]))?;
        let tree = PreflopTree::build(&config)?;
        let options = options(1_200, 4, 15).with_stack_value(tournament.clone());
        assert_eq!(options.stack_value(), &tournament);
        let solution = solve_multiway(&tree, &EquityModel::new(), &options)?;
        assert!(solution.is_prize_equity());

        let stacks = vec![f64::from(stack); seats];
        let game = MultiwayGame::new(&stacks, 50.0, 100.0, 0.0, tournament)?;
        let sample = reisko_pushfold::MultiwayOptions::new()
            .with_deals(1_200)
            .with_seed(4);
        let evaluation = game.evaluate(&push_fold_strategy(&tree, &solution)?, &sample)?;
        // The push/fold game states the prize equity after the hand. The
        // solution states the change against the stacks before the hand.
        let mut all = stacks.clone();
        all.extend_from_slice(others);
        let before = icm(&all, payouts)?;
        for (seat, before) in before.iter().take(seats).enumerate() {
            let change = evaluation.values()[seat] - before;
            let found = solution.values()[seat];
            assert!(
                (change - found).abs() < 1e-9,
                "{seats} seats, seat {seat}: {found} {change}"
            );
            let gain = evaluation.best_response_gains()[seat];
            let found = solution.gains()[seat];
            assert!(
                (gain - found).abs() < 1e-9,
                "{seats} seats, seat {seat}: {found} {gain}"
            );
        }
    }
    Ok(())
}

#[test]
fn one_prize_for_the_winner_is_the_game_for_chips() -> TestResult {
    // With a single prize and no other players, prize equity is the share
    // of the chips. So every value is the one for chips in another unit: a
    // prize of 67 for 3,350 chips makes a chip worth 0.02. This holds for
    // folds, showdowns with side pots and flops alike.
    //
    // The strategy is the one before the first iteration, which takes
    // every action equally often. Later strategies differ, because sums
    // that are exactly zero for chips are not exactly zero for prizes.
    let config = table(&[900, 2_000, 450])?.with_limp(true).with_ante(10)?;
    let tree = PreflopTree::build(&config)?;
    let tournament = StackValue::Icm {
        other_stacks: Vec::new(),
        payouts: vec![67.0],
    };
    let model = EquityModel::new().with_position_edge(0.1)?;
    let sources: [&(dyn PositionValues + Sync); 2] = [&model, &ByPosition];
    for source in sources {
        let chips = solve_multiway(&tree, source, &options(600, 2, 0))?;
        assert!(!chips.is_prize_equity());
        let options = options(600, 2, 0).with_stack_value(tournament.clone());
        let prizes = solve_multiway(&tree, source, &options)?;
        assert!(prizes.is_prize_equity());
        for seat in 0..3 {
            let expected = chips.values()[seat] * 0.02;
            assert!(
                (prizes.values()[seat] - expected).abs() < 1e-9,
                "seat {seat}"
            );
            let expected = chips.gains()[seat] * 0.02;
            assert!(
                (prizes.gains()[seat] - expected).abs() < 1e-9,
                "seat {seat}"
            );
        }
        // The values of the actions at the first decision.
        let (found, expected) = (prizes.decision(0), chips.decision(0));
        let (found, expected) = (found.ok_or("the root")?, expected.ok_or("the root")?);
        for action in 0..found.actions().len() {
            let found = found.values(action).ok_or("values")?;
            let expected = expected.values(action).ok_or("values")?;
            for (found, expected) in found.iter().zip(expected) {
                assert!((found - expected * 0.02).abs() < 1e-9);
            }
        }
    }
    Ok(())
}

#[test]
fn a_tournament_makes_calls_tighter() -> TestResult {
    // Three seats with 10 big blinds and a fourth player with a short
    // stack who is not in the hand. Three places are paid, so a seat that
    // loses an all-in may leave without a prize.
    let config = table(&[1_000; 3])?.with_sizes(&RaiseSizes::new(&[], &[], &[]))?;
    let tree = PreflopTree::build(&config)?;
    let tournament = StackValue::Icm {
        other_stacks: vec![300.0],
        payouts: vec![50.0, 30.0, 20.0],
    };
    let model = EquityModel::new();
    let chips = solve_multiway(&tree, &model, &options(3_000, 6, 120))?;
    let prizes = solve_multiway(
        &tree,
        &model,
        &options(3_000, 6, 120).with_stack_value(tournament),
    )?;
    // The big blind after two folds and an all-in of the small blind.
    let all_in = PreflopAction::AllIn(1_000);
    let line = [PreflopAction::Fold, all_in];
    let mut node = 0;
    for action in line {
        let PreflopNodeKind::Decision {
            actions, children, ..
        } = tree.nodes()[node].kind()
        else {
            return Err("the line is in the tree".into());
        };
        let index = actions
            .iter()
            .position(|found| *found == action)
            .ok_or("the action")?;
        node = children[index];
    }
    let calls = |solution: &MultiwaySolution| -> Result<f64, Box<dyn std::error::Error>> {
        let decision = solution.decision(node).ok_or("the big blind decides")?;
        assert_eq!(
            (decision.seat(), decision.actions()[1]),
            (2, PreflopAction::Call)
        );
        let frequencies = decision.frequencies(1).ok_or("the call")?;
        Ok(HandClass::all()
            .iter()
            .zip(frequencies)
            .map(|(class, frequency)| {
                f64::from(u8::try_from(class.combos().len()).unwrap_or(0)) * frequency
            })
            .sum::<f64>()
            / 1_326.0)
    };
    let (for_chips, for_prizes) = (calls(&chips)?, calls(&prizes)?);
    assert!(
        for_prizes < for_chips - 0.05,
        "{for_prizes} against {for_chips}"
    );
    assert!(for_prizes > 0.05);
    Ok(())
}

#[test]
fn an_invalid_tournament_is_rejected() -> TestResult {
    let tree = PreflopTree::build(&table(&[1_000; 5])?)?;
    let model = EquityModel::new();
    // Five seats and five other players are more than nine.
    let crowded = StackValue::Icm {
        other_stacks: vec![1_000.0; 5],
        payouts: vec![10.0],
    };
    assert_eq!(
        solve_multiway(&tree, &model, &options(100, 1, 1).with_stack_value(crowded)),
        Err(PreflopError::Icm(IcmError::PlayerCount(10)))
    );
    let negative = StackValue::Icm {
        other_stacks: Vec::new(),
        payouts: vec![10.0, -1.0],
    };
    assert_eq!(
        solve_multiway(
            &tree,
            &model,
            &options(100, 1, 1).with_stack_value(negative)
        ),
        Err(PreflopError::Icm(IcmError::InvalidPayout(1)))
    );
    for error in [
        PreflopError::Icm(IcmError::NoChips),
        PreflopError::UnknownStackValue,
    ] {
        assert!(error.to_string().len() > 10);
    }
    Ok(())
}

#[test]
fn a_flop_of_four_players_is_never_worth_more_than_its_pot() -> TestResult {
    // Four players limp to the flop: a pot of 400, of which each paid 100.
    // With the strategy before the first iteration, the check of the big
    // blind leads straight to the flop, so its value is the value of the
    // flop: at most the 300 chips of the others, for any hand.
    let config = table(&[10_000; 4])?.with_limp(true).with_all_in(false);
    let tree = PreflopTree::build(&config)?;
    let solution = solve_multiway(&tree, &EquityModel::new(), &options(1_500, 3, 0))?;
    let mut node = 0;
    for _ in 0..3 {
        let PreflopNodeKind::Decision {
            actions, children, ..
        } = tree.nodes()[node].kind()
        else {
            return Err("the line is in the tree".into());
        };
        let call = actions
            .iter()
            .position(|action| *action == PreflopAction::Call);
        node = children[call.ok_or("a call")?];
    }
    let decision = solution.decision(node).ok_or("the big blind decides")?;
    assert_eq!(
        (decision.seat(), decision.actions()[0]),
        (3, PreflopAction::Check)
    );
    let values = decision.values(0).ok_or("the check has values")?;
    let aces = values[class_index("AA".parse::<HandClass>()?)];
    assert!(
        values.iter().all(|value| (-100.0..=300.0).contains(value)),
        "{aces}"
    );
    // Aces are worth the most, and clearly more than a quarter of the pot.
    assert!(values.iter().all(|value| *value <= aces));
    assert!(aces > 100.0, "{aces}");
    Ok(())
}

/// A source that covers nothing.
struct Nothing;

impl PositionValues for Nothing {
    fn values(&self, _edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        Err(ValueError::NotCovered)
    }
}

#[test]
fn options_and_limits_are_checked() -> TestResult {
    let tree = PreflopTree::build(&table(&[1_500; 3])?)?;
    let model = EquityModel::new();
    assert_eq!(
        solve_multiway(&tree, &model, &options(0, 1, 5)),
        Err(PreflopError::InvalidDeals(0))
    );
    // The tables need 16 bytes per action, decision and hand class, and a
    // deal needs 2 bytes per seat and 8 more.
    let entries: usize = tree
        .nodes()
        .iter()
        .map(|node| match node.kind() {
            PreflopNodeKind::Decision { actions, .. } => actions.len() * CLASSES,
            _ => 0,
        })
        .sum();
    let needed = entries * 16 + 100 * 14;
    assert_eq!(
        solve_multiway(
            &tree,
            &model,
            &options(100, 1, 5).with_memory_limit(needed - 1)
        ),
        Err(PreflopError::MemoryLimit {
            needed,
            limit: needed - 1
        })
    );
    assert!(solve_multiway(&tree, &model, &options(100, 1, 5).with_memory_limit(needed)).is_ok());
    // An error of the source is passed on.
    assert_eq!(
        solve_multiway(&tree, &Nothing, &options(100, 1, 5)),
        Err(PreflopError::Values(ValueError::NotCovered))
    );
    // A solved source is reported as such.
    let solution = solve_multiway(&tree, &ByPosition, &options(100, 1, 5))?;
    assert!(solution.leaves().solved > 0);
    assert_eq!(solution.leaves().modeled, 0);
    // Two players are solved on a sample too.
    let heads_up = PreflopTree::build(&table(&[1_500; 2])?)?;
    let solution = solve_multiway(&heads_up, &model, &options(500, 1, 5))?;
    assert_eq!(solution.values().len(), 2);

    let defaults = MultiwayOptions::default();
    assert_eq!(defaults, MultiwayOptions::new());
    assert_eq!(
        (defaults.deals(), defaults.seed(), defaults.max_iterations()),
        (50_000, 0, 300)
    );
    assert!((defaults.target() - 0.01).abs() < 1e-15);
    assert_eq!(defaults.memory_limit(), 2 << 30);
    assert_eq!(defaults.discount(), reisko_cfr::Discount::dcfr());
    let changed = defaults.with_discount(reisko_cfr::Discount::cfr_plus());
    assert_eq!(changed.discount(), reisko_cfr::Discount::cfr_plus());
    for error in [
        PreflopError::InvalidDeals(0),
        PreflopError::MemoryLimit {
            needed: 2,
            limit: 1,
        },
    ] {
        assert!(error.to_string().len() > 10);
    }
    Ok(())
}

/// Returns how far the first decisions of two solutions are apart: the
/// mean distance of the frequencies of an action over the 1,326 hands and
/// the actions.
fn first_decisions_apart(one: &MultiwaySolution, other: &MultiwaySolution) -> Option<f64> {
    let (one, other) = (one.decision(0)?, other.decision(0)?);
    let classes = HandClass::all();
    let (mut sum, mut hands) = (0.0, 0.0);
    for action in 0..one.actions().len() {
        let pairs = one
            .frequencies(action)?
            .iter()
            .zip(other.frequencies(action)?);
        for ((first, second), class) in pairs.zip(&classes) {
            let count = f64::from(u8::try_from(class.combo_count()).ok()?);
            sum += count * (first - second).abs();
            hands += count;
        }
    }
    Some(sum / hands)
}

/// Returns how far the first decisions of solutions of three players at
/// 100 big blinds are apart on average: with three seeds of the model, and
/// with three seeds of the deals of the solver. The other options are the
/// default ones.
fn apart_by_seed(model: &EquityModel) -> Result<(f64, f64), Box<dyn std::error::Error>> {
    // The flops of three players are valued by sampled showdown equities,
    // so the solution depends on two samples: the 50,000 deals of the
    // solver and the deals of the model. Each gets three seeds, and the
    // first decisions of the solutions are compared.
    let tree = PreflopTree::build(&table(&[10_000; 3])?)?;
    let solve = |model_seed: u64, deal_seed: u64| {
        let model = model.clone().with_seed(model_seed);
        let options = MultiwayOptions::new().with_seed(deal_seed).with_threads(4);
        solve_multiway(&tree, &model, &options)
    };
    let mean = |solutions: [&MultiwaySolution; 3]| -> Option<f64> {
        let [first, second, third] = solutions;
        let apart = [
            first_decisions_apart(first, second)?,
            first_decisions_apart(first, third)?,
            first_decisions_apart(second, third)?,
        ];
        Some(apart.iter().sum::<f64>() / 3.0)
    };
    let base = solve(0, 0)?;
    let (model_one, model_two) = (solve(1, 0)?, solve(2, 0)?);
    let (deals_one, deals_two) = (solve(0, 1)?, solve(0, 2)?);
    let by_model = mean([&base, &model_one, &model_two]).ok_or("a first decision")?;
    let by_deals = mean([&base, &deals_one, &deals_two]).ok_or("a first decision")?;
    Ok((by_model, by_deals))
}

#[test]
#[ignore = "five solves of three players at 100 big blinds: minutes"]
fn the_seed_of_the_model_moves_a_solution_less_than_the_seed_of_the_deals() -> TestResult {
    // The model without the line, as decision record 0027 measured it.
    let (by_model, by_deals) = apart_by_seed(&EquityModel::new().without_line())?;
    println!("without the line: the model {by_model:.4}, the deals {by_deals:.4}");
    // The numbers of the decision record on the sampled model: the seed
    // of the model moves a frequency of the first decision by about 0.01
    // on average, and the seed of the deals by more than twice as much.
    assert!(by_model < 0.015, "{by_model} {by_deals}");
    assert!(by_model < 0.5 * by_deals, "{by_model} {by_deals}");
    Ok(())
}

#[test]
#[ignore = "five solves of three players at 100 big blinds: minutes"]
fn the_seed_of_the_model_moves_a_solution_on_the_line_as_documented() -> TestResult {
    // The line multiplies the sampling error of a share by one plus the
    // slope. The numbers of decision record 0028: on the line the seed of
    // the model moves a frequency of the first decision by 0.009 on
    // average, and the seed of the deals by 0.049.
    let (by_model, by_deals) = apart_by_seed(&EquityModel::new())?;
    println!("on the line: the model {by_model:.4}, the deals {by_deals:.4}");
    assert!(by_model < 0.02, "{by_model} {by_deals}");
    assert!(by_model < 0.5 * by_deals, "{by_model} {by_deals}");
    Ok(())
}

/// A step of a line before the flop.
#[derive(Debug, Clone, Copy)]
enum Step {
    Fold,
    Call,
    /// The smallest raise of the decision that is not an all-in.
    Raise,
}

/// Returns the node that a line leads to from the start of the hand.
fn node_after(tree: &PreflopTree, line: &[Step]) -> Option<usize> {
    let mut node = 0;
    for step in line {
        let PreflopNodeKind::Decision {
            actions, children, ..
        } = tree.node(node)?.kind()
        else {
            return None;
        };
        let taken = actions.iter().position(|action| match step {
            Step::Fold => *action == PreflopAction::Fold,
            Step::Call => *action == PreflopAction::Call,
            Step::Raise => matches!(action, PreflopAction::Raise(_)),
        })?;
        node = *children.get(taken)?;
    }
    Some(node)
}

/// Returns the share of all 1,326 hands that take an action at a decision.
fn taken(solution: &MultiwaySolution, node: usize, action: PreflopAction) -> Option<f64> {
    let decision = solution.decision(node)?;
    let place = decision.actions().iter().position(|own| *own == action)?;
    let mut sum = 0.0;
    for (frequency, class) in decision.frequencies(place)?.iter().zip(HandClass::all()) {
        sum += frequency * f64::from(u8::try_from(class.combo_count()).ok()?);
    }
    Some(sum / 1_326.0)
}

#[test]
fn the_big_blind_folds_a_part_of_its_hands_to_a_raise() -> TestResult {
    // Three players at 100 big blinds with the default options of the
    // solver and of the model: `reisko solve preflop --players 3 --stack
    // 10000`. The number of threads does not change the result.
    let tree = PreflopTree::build(&table(&[10_000; 3])?)?;
    let options = MultiwayOptions::new().with_threads(4);
    let solution = solve_multiway(&tree, &EquityModel::new(), &options)?;

    // The button raises and the small blind calls. The big blind closes
    // the betting of a pot of three. With showdown shares alone it folded
    // 3.0 percent of its hands. On the line of the model it folds 37.0
    // percent, and 41.0 and 41.3 percent with the seeds 1 and 2 of the deals.
    let closing = node_after(&tree, &[Step::Raise, Step::Call]).ok_or("the line")?;
    let fold = taken(&solution, closing, PreflopAction::Fold).ok_or("the fold")?;
    assert!(
        (FOLD_OF_THREE.0..=FOLD_OF_THREE.1).contains(&fold),
        "{fold}"
    );

    // The button raises and the small blind folds: a flop of two players
    // in a game of three. It is on the line too. With showdown shares
    // alone the big blind folded no hand here. On the line it folds 48.5
    // percent, and 49.9 and 47.7 percent with the seeds 1 and 2.
    let alone = node_after(&tree, &[Step::Raise, Step::Fold]).ok_or("the line")?;
    let fold = taken(&solution, alone, PreflopAction::Fold).ok_or("the fold")?;
    assert!((FOLD_OF_TWO.0..=FOLD_OF_TWO.1).contains(&fold), "{fold}");
    Ok(())
}

/// The range that pins the share of its hands that the big blind folds
/// after a raise of the button and a call of the small blind, with three
/// players at 100 big blinds and the default options.
const FOLD_OF_THREE: (f64, f64) = (0.30, 0.48);

/// The same range after a raise of the button and a fold of the small
/// blind.
const FOLD_OF_TWO: (f64, f64) = (0.40, 0.58);

/// A source that records the players and the game of every edge and
/// answers like the equity model.
struct Games {
    model: EquityModel,
    edges: std::sync::Mutex<Vec<(usize, usize)>>,
}

impl PositionValues for Games {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        if let Ok(mut edges) = self.edges.lock() {
            edges.push((edge.players(), edge.game_players()));
        }
        self.model.values(edge)
    }
}

/// A source that forgets the game of an edge: it asks the equity model
/// about the same pot, stack and ranges as an edge of its own.
struct Stripped(EquityModel);

impl PositionValues for Stripped {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let plain = Edge::new(edge.pot(), edge.stack(), edge.ranges())?;
        self.0.values(&plain)
    }
}

#[test]
fn every_flop_is_asked_with_the_players_of_its_game() -> TestResult {
    // Three and four players, with a short stack that makes side pots. A
    // pot can have fewer players than the game: after a fold, and where a
    // side pot leaves a player out.
    for stacks in [&[2_000, 2_000, 450][..], &[2_000, 900, 2_000, 2_000]] {
        let tree = PreflopTree::build(&table(stacks)?)?;
        let source = Games {
            model: EquityModel::new(),
            edges: std::sync::Mutex::new(Vec::new()),
        };
        solve_multiway(&tree, &source, &options(200, 1, 2))?;
        let edges = source.edges.lock().map_err(|_| "the list of edges")?;
        assert!(edges.iter().all(|&(_, game)| game == stacks.len()));
        for players in 2..=stacks.len() {
            assert!(
                edges.iter().any(|&(found, _)| found == players),
                "{players}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_flop_of_two_players_is_valued_by_the_game_of_three() -> TestResult {
    let tree = PreflopTree::build(&table(&[2_000; 3])?)?;
    let options = options(1_500, 3, 20);
    let model = EquityModel::new();
    let whole = solve_multiway(&tree, &model, &options)?;
    // A source that forgets the game values a flop of three players as
    // before and a flop of two players without the line. So the two
    // solutions differ by the flops of two players alone.
    let stripped = solve_multiway(&tree, &Stripped(model.clone()), &options)?;
    assert_ne!(whole, stripped);
    // The big blind calls a raise of the button after a fold of the small
    // blind: its weakest hand is worth less on the line.
    let alone = node_after(&tree, &[Step::Raise, Step::Fold]).ok_or("the line")?;
    let low = class_index("72o".parse::<HandClass>()?);
    let call = |solution: &MultiwaySolution| -> Option<f64> {
        let decision = solution.decision(alone)?;
        let call = decision
            .actions()
            .iter()
            .position(|action| *action == PreflopAction::Call)?;
        Some(decision.values(call)?[low])
    };
    let (on_line, plain) = (call(&whole), call(&stripped));
    assert!(on_line < plain, "{on_line:?} {plain:?}");
    // Without the line the game of an edge changes nothing.
    let plain = model.without_line();
    assert_eq!(
        solve_multiway(&tree, &plain, &options)?,
        solve_multiway(&tree, &Stripped(plain.clone()), &options)?
    );
    Ok(())
}

#[test]
fn the_line_does_not_depend_on_the_number_of_threads() -> TestResult {
    // Three players with a short stack: flops of two and of three players
    // with and without a stack behind, on the line of the model.
    let tree = PreflopTree::build(&table(&[3_000, 3_000, 700])?)?;
    let model = EquityModel::new();
    let one = solve_multiway(&tree, &model, &options(300, 5, 6))?;
    for threads in 2..=4 {
        let several = solve_multiway(&tree, &model, &options(300, 5, 6).with_threads(threads))?;
        assert_eq!(format!("{several:?}"), format!("{one:?}"), "{threads}");
    }
    // The same solve again gives the same bits.
    let again = solve_multiway(&tree, &model, &options(300, 5, 6))?;
    assert_eq!(format!("{again:?}"), format!("{one:?}"));
    Ok(())
}
