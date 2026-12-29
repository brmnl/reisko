//! Tests of the heads-up preflop solver against the push/fold solver, the
//! generic engine and values worked out by hand.

use reisko_cfr::{Game, GameTree, Limits, Player, StateKind};
use reisko_preflop::{
    HeadsUpSolution, PreflopAction, PreflopConfig, PreflopError, PreflopNode, PreflopNodeKind,
    PreflopTree, RaiseSizes, SolveOptions, solve_heads_up,
};
use reisko_pushfold::{
    HeadsUpGame, HeadsUpStrategy, IcmError, StackValue, hand_pairs, icm, preflop_equity,
};
use reisko_ranges::HandClass;
use reisko_values::{
    Edge, EdgeValues, EquityModel, PositionValues, ValueError, ValueKind, class_index,
};

const CLASSES: usize = HandClass::COUNT;

/// The number of pairs of hands of two players without a shared card.
const DEALS: f64 = 1_624_350.0;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A table of two players with blinds of 50 and 100.
fn table(stacks: [u32; 2]) -> Result<PreflopConfig, PreflopError> {
    PreflopConfig::new(2, stacks[0].max(stacks[1]), 50, 100)?.with_stacks(&stacks)
}

/// A table on which the only raise is the all-in.
fn all_in_or_fold(stacks: [u32; 2], ante: u32) -> Result<PreflopTree, PreflopError> {
    let config = table(stacks)?
        .with_sizes(&RaiseSizes::new(&[], &[], &[]))?
        .with_ante(ante)?;
    PreflopTree::build(&config)
}

/// Runs a fixed number of iterations.
fn iterations(count: u64) -> SolveOptions {
    SolveOptions::new()
        .with_target(0.0)
        .with_max_iterations(count)
}

/// Returns the index of a hand class given in the usual notation.
fn class(name: &str) -> Result<usize, Box<dyn std::error::Error>> {
    Ok(class_index(name.parse::<HandClass>()?))
}

/// Returns the frequencies of an action at a node.
fn frequencies(
    solution: &HeadsUpSolution,
    node: usize,
    action: PreflopAction,
) -> Result<&[f64], Box<dyn std::error::Error>> {
    let decision = solution.decision(node).ok_or("the node is a decision")?;
    let index = decision
        .actions()
        .iter()
        .position(|found| *found == action)
        .ok_or("the decision has the action")?;
    Ok(decision
        .frequencies(index)
        .ok_or("the action has frequencies")?)
}

/// Returns the child of a decision node for an action.
fn child(tree: &PreflopTree, node: usize, action: PreflopAction) -> Option<usize> {
    let PreflopNodeKind::Decision {
        actions, children, ..
    } = tree.node(node)?.kind()
    else {
        return None;
    };
    let index = actions.iter().position(|found| *found == action)?;
    children.get(index).copied()
}

/// The preflop game of two players as a game of the generic engine: chance
/// deals a pair of hand classes, then the players act on the tree. A flop
/// is worth the equity of the two classes, where the big blind keeps only a
/// part of it.
struct Explicit<'a> {
    tree: &'a PreflopTree,
    /// The share of their equity that the big blind keeps at a flop.
    kept: f64,
    classes: Vec<HandClass>,
}

impl<'a> Explicit<'a> {
    fn new(tree: &'a PreflopTree, position_edge: f64) -> Explicit<'a> {
        Explicit {
            tree,
            kept: 1.0 - position_edge,
            classes: HandClass::all().into_iter().collect(),
        }
    }

    fn key(seat: usize, hand: usize, node: usize) -> String {
        format!("{seat}/{hand}/{node}")
    }

    /// Returns what a seat has put into the pot at a node.
    fn paid(&self, node: usize, seat: usize) -> f64 {
        let bet = self.tree.node(node).map_or(0, |node| node.bets()[seat]);
        f64::from(bet) + f64::from(self.tree.config().ante())
    }
}

impl Game for Explicit<'_> {
    /// The classes of the two seats, once dealt, and the node of the tree.
    type State = (Option<[usize; 2]>, usize);

    fn initial_state(&self) -> Self::State {
        (None, 0)
    }

    fn kind(&self, state: &Self::State) -> StateKind {
        let (Some(deal), place) = *state else {
            let mut probabilities = Vec::with_capacity(CLASSES * CLASSES);
            for &first in &self.classes {
                for &second in &self.classes {
                    probabilities.push(f64::from(hand_pairs(first, second)) / DEALS);
                }
            }
            return StateKind::Chance { probabilities };
        };
        let Some(tree_node) = self.tree.node(place) else {
            return StateKind::Terminal { utility: 0.0 };
        };
        // The equity of seat 0.
        let equity = preflop_equity(self.classes[deal[0]], self.classes[deal[1]]);
        let utility = match tree_node.kind() {
            PreflopNodeKind::Decision { seat, actions, .. } => {
                return StateKind::Decision {
                    player: Player::ALL[*seat],
                    actions: actions.len(),
                    info_set: Explicit::key(*seat, deal[*seat], place),
                };
            }
            PreflopNodeKind::Fold { winner: 0 } => self.paid(place, 1),
            PreflopNodeKind::Fold { .. } => -self.paid(place, 0),
            PreflopNodeKind::Showdown => {
                let both = self.paid(place, 0).min(self.paid(place, 1));
                both * (2.0 * equity - 1.0)
            }
            PreflopNodeKind::Flop => {
                // The big blind is out of position and keeps a part of its
                // equity. Seat 0 gets the rest of the pot.
                let pot = f64::from(tree_node.pot());
                pot - pot * self.kept * (1.0 - equity) - self.paid(place, 0)
            }
        };
        StateKind::Terminal { utility }
    }

    fn next_state(&self, state: &Self::State, index: usize) -> Self::State {
        let (Some(deal), node) = *state else {
            return (Some([index / CLASSES, index % CLASSES]), 0);
        };
        let next = match self.tree.node(node).map(PreflopNode::kind) {
            Some(PreflopNodeKind::Decision { children, .. }) => children[index],
            _ => node,
        };
        (Some(deal), next)
    }
}

/// Checks a solution against the generic engine: the strategy of the
/// solution must have the same value and the same exploitability there.
fn check_against_the_generic_engine(
    tree: &PreflopTree,
    position_edge: f64,
    options: &SolveOptions,
) -> TestResult {
    let model = EquityModel::new().with_position_edge(position_edge)?;
    let solution = solve_heads_up(tree, &model, options)?;
    let game = Explicit::new(tree, position_edge);
    let generic = GameTree::build(&game, Limits::new().with_max_nodes(2_000_000))?;
    let mut strategy = generic.uniform_strategy();
    for node in 0..tree.len() {
        let Some(decision) = solution.decision(node) else {
            continue;
        };
        for hand in 0..CLASSES {
            let probabilities: Vec<f64> = (0..decision.actions().len())
                .filter_map(|action| decision.frequencies(action))
                .map(|frequencies| frequencies[hand])
                .collect();
            strategy.set(&Explicit::key(decision.seat(), hand, node), &probabilities)?;
        }
    }
    let value = generic.value(&strategy)?;
    let exploitability = generic.exploitability(&strategy)?;
    assert!(
        (value - solution.values()[0]).abs() < 1e-9,
        "value {value} against {:?}",
        solution.values()
    );
    assert!(
        (exploitability - solution.exploitability()).abs() < 1e-9,
        "exploitability {exploitability} against {}",
        solution.exploitability()
    );
    // The gain of each seat alone.
    for player in Player::ALL {
        let best = generic.best_response_value(&strategy, player)?;
        let gain = best - solution.values()[player.index()];
        assert!((gain - solution.gains()[player.index()]).abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn a_tree_of_all_in_or_fold_matches_the_push_fold_solver() -> TestResult {
    for (stacks, ante) in [
        ([1_000, 1_000], 0),
        ([2_000, 2_000], 0),
        ([1_500, 800], 0),
        ([700, 1_800], 10),
    ] {
        let tree = all_in_or_fold(stacks, ante)?;
        assert_eq!(tree.len(), 5);
        let options = SolveOptions::new()
            .with_target(1e-5)
            .with_max_iterations(20_000);
        let solution = solve_heads_up(&tree, &EquityModel::new(), &options)?;
        assert!(
            solution.converged(),
            "{stacks:?}: {}",
            solution.exploitability()
        );

        let game = HeadsUpGame::new(
            stacks.map(f64::from),
            50.0,
            100.0,
            f64::from(ante),
            StackValue::Chips,
        )?;
        // The strategy of this solver has the same values and the same
        // gains in the push/fold game.
        let all_in = PreflopAction::AllIn(stacks[0] - ante);
        let calls = child(&tree, 0, all_in).ok_or("the all-in leads to a decision")?;
        let strategy = HeadsUpStrategy::new(
            frequencies(&solution, 0, all_in)?,
            frequencies(&solution, calls, PreflopAction::Call)?,
        )?;
        let evaluation = game.evaluate(&strategy);
        for seat in 0..2 {
            let profit = evaluation.values()[seat] - f64::from(stacks[seat]);
            assert!(
                (profit - solution.values()[seat]).abs() < 1e-9,
                "{stacks:?} seat {seat}"
            );
            let gain = evaluation.best_response_gains()[seat];
            assert!(
                (gain - solution.gains()[seat]).abs() < 1e-9,
                "{stacks:?} seat {seat}"
            );
        }

        // The equilibrium of the push/fold solver has the same value.
        let reference = game.solve(&reisko_pushfold::SolveOptions::new());
        assert!(reference.converged());
        let profit = reference.evaluation().values()[0] - f64::from(stacks[0]);
        let slack = 2.0 * (solution.exploitability() + reference.evaluation().exploitability());
        assert!(
            (profit - solution.values()[0]).abs() <= slack + 1e-9,
            "{stacks:?}: {profit} against {}",
            solution.values()[0]
        );
        // Both move all-in with a similar part of all hands.
        let share = |frequencies: &[f64]| -> f64 {
            HandClass::all()
                .into_iter()
                .zip(frequencies)
                .map(|(class, frequency)| {
                    f64::from(u32::try_from(class.combos().len()).unwrap_or(0)) * frequency
                })
                .sum::<f64>()
                / 1_326.0
        };
        let ours = share(frequencies(&solution, 0, all_in)?);
        let theirs = share(reference.strategy().all_in_frequencies());
        assert!(
            (ours - theirs).abs() < 0.01,
            "{stacks:?}: {ours} against {theirs}"
        );
    }
    Ok(())
}

#[test]
fn values_and_exploitability_match_the_generic_engine() -> TestResult {
    // A tree with flops after a call of the open, the 3-bet and the 4-bet,
    // after few and after more iterations, without and with a position
    // edge.
    let deep = PreflopTree::build(&table([10_000, 10_000])?.with_all_in(false))?;
    assert_eq!(deep.len(), 14);
    check_against_the_generic_engine(&deep, 0.0, &iterations(0))?;
    check_against_the_generic_engine(&deep, 0.0, &iterations(7))?;
    check_against_the_generic_engine(&deep, 0.15, &iterations(40))?;
    // Unequal stacks, a limp and an ante.
    let config = table([2_500, 1_200])?.with_limp(true).with_ante(10)?;
    let short = PreflopTree::build(&config)?;
    check_against_the_generic_engine(&short, 0.05, &iterations(20))?;
    Ok(())
}

#[test]
fn the_default_tree_is_solved_to_the_target() -> TestResult {
    let tree = PreflopTree::build(&table([10_000, 10_000])?)?;
    let solution = solve_heads_up(&tree, &EquityModel::new(), &SolveOptions::new())?;
    assert!(solution.converged());
    // The target is 0.001 big blinds: 0.1 chips.
    assert!(
        solution.exploitability() <= 0.1,
        "{}",
        solution.exploitability()
    );
    assert!(solution.iterations() > 0 && solution.iterations() % 10 == 0);
    assert!(solution.gains().iter().all(|gain| *gain >= 0.0));
    // Without rake the two values sum to zero.
    let [first, second] = solution.values();
    assert!((first + second).abs() < 1e-9, "{first} {second}");
    // 8 folds and 4 called all-ins are exact, 3 flops come from the model.
    let leaves = solution.leaves();
    assert_eq!((leaves.exact, leaves.solved, leaves.modeled), (12, 0, 3));

    for node in 0..tree.len() {
        let is_decision = matches!(tree.nodes()[node].kind(), PreflopNodeKind::Decision { .. });
        let Some(decision) = solution.decision(node) else {
            assert!(!is_decision);
            continue;
        };
        assert!(is_decision);
        let PreflopNodeKind::Decision { seat, actions, .. } = tree.nodes()[node].kind() else {
            continue;
        };
        assert_eq!((decision.seat(), decision.actions()), (*seat, &actions[..]));
        assert!(decision.frequencies(actions.len()).is_none());
        assert!(decision.values(actions.len()).is_none());
        // The frequencies of every class sum to one.
        for hand in 0..CLASSES {
            let total: f64 = (0..actions.len())
                .filter_map(|action| decision.frequencies(action))
                .map(|frequencies| frequencies[hand])
                .sum();
            assert!((total - 1.0).abs() < 1e-9);
        }
    }
    assert!(solution.decision(tree.len()).is_none());

    // The small blind never folds aces, and aces are worth more than kings.
    let root = solution.decision(0).ok_or("the root is a decision")?;
    let (aces, kings) = (class("AA")?, class("KK")?);
    assert!(root.frequencies(0).ok_or("the fold")?[aces] < 1e-6);
    let best = |hand: usize| {
        (0..root.actions().len())
            .filter_map(|action| root.values(action))
            .map(|values| values[hand])
            .fold(f64::NEG_INFINITY, f64::max)
    };
    assert!(best(aces) > best(kings) && best(kings) > 0.0);

    // The same input gives the same output.
    let again = solve_heads_up(&tree, &EquityModel::new(), &SolveOptions::new())?;
    assert_eq!(again, solution);
    Ok(())
}

#[test]
fn action_values_add_up_to_the_value_of_the_game() -> TestResult {
    let tree = PreflopTree::build(&table([4_000, 4_000])?.with_limp(true).with_ante(10)?)?;
    let solution = solve_heads_up(&tree, &EquityModel::new(), &iterations(60))?;
    let root = solution.decision(0).ok_or("the root is a decision")?;
    // A fold of the small blind loses the small blind and the ante with
    // every hand.
    assert_eq!(root.actions()[0], PreflopAction::Fold);
    for value in root.values(0).ok_or("the fold has values")? {
        assert!((value + 60.0).abs() < 1e-9, "{value}");
    }
    // The values of the actions, weighted with the frequencies and the
    // number of hands of every class, give the value of the small blind.
    let mut total = 0.0;
    for (hand, class) in HandClass::all().into_iter().enumerate() {
        let hands = f64::from(u32::try_from(class.combos().len())?);
        for action in 0..root.actions().len() {
            let frequency = root.frequencies(action).ok_or("frequencies")?[hand];
            let value = root.values(action).ok_or("values")?[hand];
            total += hands / 1_326.0 * frequency * value;
        }
    }
    assert!((total - solution.values()[0]).abs() < 1e-9, "{total}");

    // The big blind after a limp: a check with a hand is worth the equity
    // in the pot of 220 against the limping range, less the 110 paid. Aces
    // have more than half of the pot against any range.
    let after_limp = child(&tree, 0, PreflopAction::Call).ok_or("the limp")?;
    let option = solution
        .decision(after_limp)
        .ok_or("the big blind has the option")?;
    assert_eq!(
        (option.seat(), option.actions()[0]),
        (1, PreflopAction::Check)
    );
    let check = option.values(0).ok_or("the check has values")?;
    assert!(check[class("AA")?] > 50.0 && check[class("AA")?] < 110.0);
    assert!(check[class("32o")?] < 0.0 && check[class("32o")?] > -110.0);
    Ok(())
}

/// A source that labels the values of the equity model as solved.
struct Labeled(EquityModel);

impl PositionValues for Labeled {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let values = self.0.values(edge)?;
        let lists = (0..values.players())
            .filter_map(|player| values.player(player))
            .map(<[f64]>::to_vec)
            .collect();
        Ok(EdgeValues::new(ValueKind::Solved, lists))
    }
}

/// A source that covers nothing.
struct Nothing;

impl PositionValues for Nothing {
    fn values(&self, _edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        Err(ValueError::NotCovered)
    }
}

/// A source that checks what the solver asks for and then answers like the
/// equity model.
struct Checked {
    model: EquityModel,
    /// The pot and the smallest stack behind of every flop of the tree.
    flops: Vec<(f64, f64)>,
}

impl PositionValues for Checked {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let known = self.flops.iter().any(|&(pot, stack)| {
            (pot - edge.pot()).abs() < 1e-9 && (stack - edge.stack()).abs() < 1e-9
        });
        if !known || edge.players() != 2 {
            return Err(ValueError::NotCovered);
        }
        self.model.values(edge)
    }
}

/// A source that answers like the equity model, with one value replaced.
struct Odd(EquityModel, f64);

impl PositionValues for Odd {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        let values = self.0.values(edge)?;
        let mut lists: Vec<Vec<f64>> = (0..values.players())
            .filter_map(|player| values.player(player))
            .map(<[f64]>::to_vec)
            .collect();
        lists[0][0] = self.1;
        Ok(EdgeValues::new(values.kind(), lists))
    }
}

#[test]
fn a_value_that_is_not_a_finite_number_is_an_error() -> TestResult {
    // One value of a source that is not a number would spread through the
    // whole solution, or count as a loss of all chips in a tournament.
    let tree = PreflopTree::build(&table([2_000, 2_000])?.with_limp(true))?;
    let prizes = StackValue::Icm {
        other_stacks: vec![1_000.0],
        payouts: vec![50.0, 30.0, 20.0],
    };
    for options in [iterations(3), iterations(3).with_stack_value(prizes)] {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let source = Odd(EquityModel::new(), value);
            assert!(
                matches!(
                    solve_heads_up(&tree, &source, &options),
                    Err(PreflopError::Values(ValueError::NotFinite))
                ),
                "{value}"
            );
        }
        // A finite value of any size is taken.
        for value in [-1e300, 0.0, 1e300] {
            let source = Odd(EquityModel::new(), value);
            assert!(solve_heads_up(&tree, &source, &options).is_ok(), "{value}");
        }
    }
    Ok(())
}

#[test]
fn the_source_of_the_flop_values_is_used_and_reported() -> TestResult {
    let tree = PreflopTree::build(&table([10_000, 6_000])?.with_ante(25)?)?;
    let options = iterations(20);
    let model = EquityModel::new();
    let plain = solve_heads_up(&tree, &model, &options)?;
    assert_eq!(plain.leaves().solved, 0);
    assert!(plain.leaves().modeled > 0);

    // The same values with another label: the same strategy, and the flops
    // are reported as solved.
    let labeled = solve_heads_up(&tree, &Labeled(model.clone()), &options)?;
    assert_eq!(labeled.values(), plain.values());
    assert_eq!(labeled.leaves().solved, plain.leaves().modeled);
    assert_eq!(
        (labeled.leaves().modeled, labeled.leaves().exact),
        (0, plain.leaves().exact)
    );

    // The solver asks for the pot with the antes and for the smaller of the
    // two stacks behind. After the open to 250 and a call the pot is 550,
    // and the shorter stack has 6,000 - 25 - 250 left.
    let flops: Vec<(f64, f64)> = tree
        .nodes()
        .iter()
        .filter(|node| matches!(node.kind(), PreflopNodeKind::Flop))
        .map(|node| {
            let largest = node.bets().iter().copied().max().unwrap_or(0);
            (f64::from(node.pot()), f64::from(6_000 - 25 - largest))
        })
        .collect();
    assert!(flops.contains(&(550.0, 5_725.0)), "{flops:?}");
    let checked = Checked { model, flops };
    assert_eq!(
        solve_heads_up(&tree, &checked, &options)?.values(),
        plain.values()
    );

    // An error of the source is passed on.
    assert_eq!(
        solve_heads_up(&tree, &Nothing, &options),
        Err(PreflopError::Values(ValueError::NotCovered))
    );
    // A tree without flops does not need the source.
    let solution = solve_heads_up(&all_in_or_fold([1_000, 1_000], 0)?, &Nothing, &options)?;
    assert_eq!((solution.leaves().exact, solution.leaves().modeled), (3, 0));
    Ok(())
}

#[test]
fn a_position_edge_moves_value_to_the_small_blind() -> TestResult {
    let tree = PreflopTree::build(&table([10_000, 10_000])?)?;
    let options = SolveOptions::new().with_target(0.002);
    let even = solve_heads_up(&tree, &EquityModel::new(), &options)?;
    let edge = solve_heads_up(
        &tree,
        &EquityModel::new().with_position_edge(0.1)?,
        &options,
    )?;
    assert!(even.converged() && edge.converged());
    // The small blind has position after the flop.
    let slack = 2.0 * (even.exploitability() + edge.exploitability());
    assert!(edge.values()[0] > even.values()[0] + slack);
    Ok(())
}

#[test]
fn a_tournament_of_all_in_or_fold_matches_the_push_fold_solver_with_icm() -> TestResult {
    // The stacks, the ante, the other stacks and the prizes.
    type Case<'a> = ([u32; 2], u32, &'a [f64], &'a [f64]);
    let cases: [Case<'_>; 3] = [
        ([1_000, 1_000], 0, &[1_000.0], &[50.0, 30.0, 20.0]),
        ([1_500, 800], 0, &[400.0, 2_500.0], &[50.0, 30.0, 20.0]),
        ([700, 1_800], 10, &[], &[65.0, 35.0]),
    ];
    for (stacks, ante, others, payouts) in cases {
        let tournament = StackValue::Icm {
            other_stacks: others.to_vec(),
            payouts: payouts.to_vec(),
        };
        let tree = all_in_or_fold(stacks, ante)?;
        let options = iterations(60).with_stack_value(tournament.clone());
        assert_eq!(options.stack_value(), &tournament);
        let solution = solve_heads_up(&tree, &EquityModel::new(), &options)?;
        assert!(solution.is_prize_equity());

        let game = HeadsUpGame::new(
            stacks.map(f64::from),
            50.0,
            100.0,
            f64::from(ante),
            tournament,
        )?;
        let all_in = PreflopAction::AllIn(stacks[0] - ante);
        let calls = child(&tree, 0, all_in).ok_or("the all-in leads to a decision")?;
        let strategy = HeadsUpStrategy::new(
            frequencies(&solution, 0, all_in)?,
            frequencies(&solution, calls, PreflopAction::Call)?,
        )?;
        let evaluation = game.evaluate(&strategy);
        // The push/fold game states the prize equity after the hand. The
        // solution states the change against the stacks before the hand.
        let mut all: Vec<f64> = stacks.iter().map(|&stack| f64::from(stack)).collect();
        all.extend_from_slice(others);
        let before = icm(&all, payouts)?;
        for (seat, before) in before.iter().take(2).enumerate() {
            let change = evaluation.values()[seat] - before;
            let found = solution.values()[seat];
            assert!(
                (change - found).abs() < 1e-9,
                "{stacks:?} seat {seat}: {found} {change}"
            );
            let gain = evaluation.best_response_gains()[seat];
            let found = solution.gains()[seat];
            assert!(
                (gain - found).abs() < 1e-9,
                "{stacks:?} seat {seat}: {found} {gain}"
            );
        }
    }
    Ok(())
}

#[test]
fn one_prize_for_the_winner_is_the_game_for_chips() -> TestResult {
    // With a single prize and no other players, prize equity is the share
    // of the chips: a prize of 68 for 3,400 chips makes a chip worth 0.02.
    // The strategy is the one before the first iteration.
    let config = table([2_500, 900])?.with_limp(true).with_ante(10)?;
    let tree = PreflopTree::build(&config)?;
    let model = EquityModel::new().with_position_edge(0.1)?;
    let chips = solve_heads_up(&tree, &model, &iterations(0))?;
    assert!(!chips.is_prize_equity());
    let tournament = StackValue::Icm {
        other_stacks: Vec::new(),
        payouts: vec![68.0],
    };
    let prizes = solve_heads_up(&tree, &model, &iterations(0).with_stack_value(tournament))?;
    assert!(prizes.leaves().modeled > 0);
    for seat in 0..2 {
        assert!((prizes.values()[seat] - chips.values()[seat] * 0.02).abs() < 1e-9);
        assert!((prizes.gains()[seat] - chips.gains()[seat] * 0.02).abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn a_tournament_makes_the_call_of_an_all_in_tighter() -> TestResult {
    // Two seats with 10 big blinds and a third player with a short stack.
    // Second place pays, so the seat that loses an all-in loses more than
    // the other one wins.
    let tree = all_in_or_fold([1_000, 1_000], 0)?;
    let tournament = StackValue::Icm {
        other_stacks: vec![300.0],
        payouts: vec![60.0, 40.0],
    };
    let chips = solve_heads_up(&tree, &EquityModel::new(), &iterations(300))?;
    let options = iterations(300).with_stack_value(tournament);
    let prizes = solve_heads_up(&tree, &EquityModel::new(), &options)?;
    // Both are close to an equilibrium: no seat gains more than a
    // thousandth of a big blind, or of its share of the prizes.
    assert!(
        chips.gains().iter().all(|gain| *gain < 0.1),
        "{:?}",
        chips.gains()
    );
    let unit = 100.0 * 100.0 / 2_300.0;
    assert!(
        prizes.gains().iter().all(|gain| *gain < 0.001 * unit),
        "{:?}",
        prizes.gains()
    );
    let calls = child(&tree, 0, PreflopAction::AllIn(1_000)).ok_or("the all-in")?;
    let share = |solution: &HeadsUpSolution| -> Result<f64, Box<dyn std::error::Error>> {
        let hands = HandClass::all();
        let weighted = hands
            .iter()
            .zip(frequencies(solution, calls, PreflopAction::Call)?)
            .map(|(class, frequency)| {
                f64::from(u8::try_from(class.combos().len()).unwrap_or(0)) * frequency
            });
        Ok(weighted.sum::<f64>() / 1_326.0)
    };
    let (for_chips, for_prizes) = (share(&chips)?, share(&prizes)?);
    assert!(
        for_prizes < for_chips - 0.05,
        "{for_prizes} against {for_chips}"
    );
    // Aces still call.
    let aces = class("AA")?;
    assert!(frequencies(&prizes, calls, PreflopAction::Call)?[aces] > 0.99);
    assert!(for_prizes > 0.0, "{for_prizes}");

    // An invalid tournament is rejected.
    let negative = StackValue::Icm {
        other_stacks: Vec::new(),
        payouts: vec![10.0, -1.0],
    };
    assert_eq!(
        solve_heads_up(
            &tree,
            &EquityModel::new(),
            &iterations(1).with_stack_value(negative)
        ),
        Err(PreflopError::Icm(IcmError::InvalidPayout(1)))
    );
    Ok(())
}

#[test]
fn only_trees_of_two_players_are_solved() -> TestResult {
    let tree = PreflopTree::build(&PreflopConfig::new(3, 1_000, 50, 100)?)?;
    assert_eq!(
        solve_heads_up(&tree, &EquityModel::new(), &SolveOptions::new()),
        Err(PreflopError::NotHeadsUp(3))
    );
    assert!(PreflopError::NotHeadsUp(3).to_string().contains('3'));
    let error = PreflopError::from(ValueError::NotCovered);
    assert!(error.to_string().contains("not covered"));

    let options = SolveOptions::default();
    assert_eq!(options, SolveOptions::new());
    assert!((options.target() - 0.001).abs() < 1e-15);
    assert_eq!(options.max_iterations(), 5_000);
    assert_eq!(options.discount(), reisko_cfr::Discount::dcfr());
    let options = options.with_discount(reisko_cfr::Discount::cfr_plus());
    assert_eq!(options.discount(), reisko_cfr::Discount::cfr_plus());

    // No iterations: every action is taken equally often.
    let tree = PreflopTree::build(&table([10_000, 10_000])?)?;
    let solution = solve_heads_up(&tree, &EquityModel::new(), &iterations(0))?;
    assert_eq!((solution.iterations(), solution.converged()), (0, false));
    let root = solution.decision(0).ok_or("the root is a decision")?;
    assert!(
        root.frequencies(0)
            .ok_or("the fold")?
            .iter()
            .all(|f| (f - 1.0 / 3.0).abs() < 1e-12)
    );
    Ok(())
}

/// A source that records the players and the game of every edge and
/// answers like the equity model.
struct Games(EquityModel, std::sync::Mutex<Vec<(usize, usize)>>);

impl PositionValues for Games {
    fn values(&self, edge: &Edge<'_>) -> Result<EdgeValues, ValueError> {
        if let Ok(mut edges) = self.1.lock() {
            edges.push((edge.players(), edge.game_players()));
        }
        self.0.values(edge)
    }
}

#[test]
fn a_game_of_two_players_is_not_valued_on_the_line() -> TestResult {
    // The line of the equity model belongs to games of three or more
    // players. A solve of two players asks about flops of a game of two,
    // and its result has the bits of the model without the line, with and
    // without a position edge and with limps.
    for (stacks, limp, position_edge) in [
        ([10_000, 10_000], false, 0.0),
        ([2_000, 2_000], true, 0.1),
        ([4_000, 1_500], false, 0.0),
    ] {
        let tree = PreflopTree::build(&table(stacks)?.with_limp(limp))?;
        let model = EquityModel::new().with_position_edge(position_edge)?;
        assert!(model.slope() > 0.0 && model.position_shift() > 0.0);
        let source = Games(model.clone(), std::sync::Mutex::new(Vec::new()));
        let found = solve_heads_up(&tree, &source, &iterations(40))?;
        let plain = solve_heads_up(&tree, &model.clone().without_line(), &iterations(40))?;
        // The text of a number is its shortest form that reads back to
        // the same bits, so equal texts are equal bits.
        assert_eq!(format!("{found:?}"), format!("{plain:?}"));
        let edges = source.1.lock().map_err(|_| "the list of edges")?;
        assert!(!edges.is_empty());
        assert!(edges.iter().all(|&edge| edge == (2, 2)), "{edges:?}");
    }
    Ok(())
}
