//! Tests of the reference game of the speed targets. They pin its
//! definition: the published numbers refer to these subgames.

use std::collections::HashSet;

use reisko_cards::Card;
use reisko_cfr::Discount;
use reisko_postflop::reference::{BIG_BLIND, BUTTON, FLOP_LINE, ReferenceSubgame};
use reisko_postflop::{SolveOptions, Solver, Storage};
use reisko_ranges::HandRange;
use reisko_tree::{BetTree, NodeKind, Position, Street, TreeConfig};

const OOP: Position = Position::OutOfPosition;
const IP: Position = Position::InPosition;

/// What a subgame is pinned to.
struct Pinned {
    subgame: ReferenceSubgame,
    name: &'static str,
    board: &'static str,
    nodes: usize,
    pot: u32,
    stack: u32,
    max_raises: u8,
    /// Whether the button is the previous aggressor, so that the big blind
    /// checks first.
    button_was_aggressor: bool,
    /// The hands of the player out of position and of the player in
    /// position on the board.
    hands: [usize; 2],
    /// The bytes of the stored values with full and with compact storage.
    memory: [u64; 2],
}

const PINNED: [Pinned; 7] = [
    Pinned {
        subgame: ReferenceSubgame::River,
        name: "reference-river",
        board: "Ks 7d 4c 3h 2s",
        nodes: 57,
        pot: 550,
        stack: 9_750,
        max_raises: 1,
        button_was_aggressor: false,
        hands: [422, 511],
        memory: [208_992, 123_156],
    },
    Pinned {
        subgame: ReferenceSubgame::Turn,
        name: "reference-turn",
        board: "Ks 7d 4c 3h",
        nodes: 270,
        pot: 914,
        stack: 9_568,
        max_raises: 1,
        button_was_aggressor: true,
        hands: [412, 518],
        memory: [41_815_392, 24_827_364],
    },
    Pinned {
        subgame: ReferenceSubgame::Flop,
        name: "reference-flop",
        board: "Ks 7d 4c",
        nodes: 2_106,
        pot: 550,
        stack: 9_750,
        max_raises: 1,
        button_was_aggressor: true,
        hands: [437, 527],
        memory: [15_405_382_840, 9_195_809_714],
    },
    Pinned {
        subgame: ReferenceSubgame::FlopWithoutRaises,
        name: "reference-flop-no-raises",
        board: "Ks 7d 4c",
        nodes: 234,
        pot: 550,
        stack: 9_750,
        max_raises: 0,
        button_was_aggressor: true,
        hands: [437, 527],
        memory: [1_498_135_976, 904_799_046],
    },
    Pinned {
        subgame: ReferenceSubgame::DefaultTreeRiver,
        name: "river",
        board: "Ks 7d 4c 3h 2s",
        nodes: 207,
        pot: 550,
        stack: 9_750,
        max_raises: 3,
        button_was_aggressor: false,
        hands: [422, 511],
        memory: [768_792, 449_706],
    },
    Pinned {
        subgame: ReferenceSubgame::DefaultTreeTurn,
        name: "turn",
        board: "Ks 7d 4c 3h",
        nodes: 1_716,
        pot: 550,
        stack: 9_750,
        max_raises: 3,
        button_was_aggressor: false,
        hands: [429, 518],
        memory: [267_754_024, 158_503_558],
    },
    Pinned {
        subgame: ReferenceSubgame::DefaultTreeFlop,
        name: "flop",
        board: "Ks 7d 4c",
        nodes: 459,
        pot: 550,
        stack: 9_750,
        max_raises: 0,
        button_was_aggressor: false,
        hands: [437, 527],
        memory: [2_982_936_048, 1_799_596_164],
    },
];

#[test]
fn every_subgame_is_pinned() {
    let subgames: Vec<ReferenceSubgame> = PINNED.iter().map(|pinned| pinned.subgame).collect();
    assert_eq!(subgames, ReferenceSubgame::ALL);

    for pinned in &PINNED {
        let name = pinned.name;
        assert_eq!(pinned.subgame.name(), name);
        let board = Card::parse_list(pinned.board).unwrap();
        assert_eq!(pinned.subgame.board(), board, "{name}");

        // The tree: the default sizes and the all-in, with the raises and
        // the previous aggressor of the subgame.
        let config = pinned.subgame.config();
        let street = pinned.subgame.street();
        assert_eq!(config.start_street(), street, "{name}");
        assert_eq!(config.starting_pot(), pinned.pot, "{name}");
        assert_eq!(config.effective_stack(), pinned.stack, "{name}");
        assert_eq!(config.max_raises(), pinned.max_raises, "{name}");
        let aggressor = pinned.button_was_aggressor.then_some(IP);
        let default = TreeConfig::new(street, pinned.pot, pinned.stack)
            .with_max_raises(pinned.max_raises)
            .with_previous_aggressor(aggressor);
        assert_eq!(config, default, "{name}");

        let subgame = pinned.subgame.subgame().unwrap();
        assert_eq!(subgame.board(), board, "{name}");
        assert_eq!(subgame.tree().len(), pinned.nodes, "{name}");
        assert_eq!(subgame.tree().config(), &config, "{name}");
        let hands = [subgame.hands(OOP).len(), subgame.hands(IP).len()];
        assert_eq!(hands, pinned.hands, "{name}");
        assert_eq!(subgame.storage(), Storage::Full, "{name}");
        let memory = [
            subgame.memory_bytes(),
            subgame.with_storage(Storage::Compact).memory_bytes(),
        ];
        assert_eq!(memory, pinned.memory, "{name}");
    }
}

#[test]
fn the_ranges_of_the_flop_are_the_two_notations() {
    let big_blind: HandRange = BIG_BLIND.parse().unwrap();
    let button: HandRange = BUTTON.parse().unwrap();
    assert_eq!((big_blind.len(), button.len()), (488, 586));
    assert!(!big_blind.is_weighted());
    assert!(!button.is_weighted());
    for subgame in ReferenceSubgame::ALL {
        if subgame == ReferenceSubgame::Turn {
            continue;
        }
        let [out_of_position, in_position] = subgame.ranges().unwrap();
        assert_eq!(out_of_position, big_blind.iter().collect::<Vec<_>>());
        assert_eq!(in_position, button.iter().collect::<Vec<_>>());
    }
}

/// Follows the line of the flop of the reference game in the tree of a
/// flop and returns the configuration of the tree that starts on the turn
/// after it. Returns `None` if the tree does not have the line, or if the
/// line does not end where the turn is dealt.
fn after_the_line(flop: ReferenceSubgame) -> Option<TreeConfig> {
    let tree = BetTree::build(&flop.config()).ok()?;
    let mut node = 0;
    for taken in FLOP_LINE {
        let NodeKind::Decision {
            actions, children, ..
        } = tree.node(node)?.kind()
        else {
            return None;
        };
        let index = actions.iter().position(|action| *action == taken)?;
        node = *children.get(index)?;
    }
    let NodeKind::Chance { child } = tree.node(node)?.kind() else {
        return None;
    };
    tree.config_at(*child)
}

#[test]
fn the_turn_starts_where_the_line_of_the_flop_ends() {
    // The turn of the reference game is the game below the line in the
    // flop of the reference game: the same tree, pot, chips behind and
    // previous aggressor.
    let turn = ReferenceSubgame::Turn.config();
    assert_eq!(after_the_line(ReferenceSubgame::Flop), Some(turn.clone()));
    assert_eq!(turn.previous_aggressor(), Some(IP));
    assert_eq!(turn.start_street(), Street::Turn);
    // The bet of the line is 33 percent of the pot of 550 chips.
    assert_eq!(turn.starting_pot(), 550 + 2 * 182);
    assert_eq!(turn.effective_stack(), 9_750 - 182);

    // The flop that the ranges come from has the line too. Its tree
    // differs from the reference tree only in its raises.
    let without_raises = after_the_line(ReferenceSubgame::FlopWithoutRaises).unwrap();
    assert_eq!(without_raises.max_raises(), 0);
    assert_eq!(without_raises.with_max_raises(1), turn);

    // On both flops the big blind can only check first.
    for flop in [ReferenceSubgame::Flop, ReferenceSubgame::FlopWithoutRaises] {
        let tree = BetTree::build(&flop.config()).unwrap();
        let NodeKind::Decision {
            player, actions, ..
        } = tree.nodes()[0].kind()
        else {
            panic!("the flop starts with a decision");
        };
        assert_eq!(*player, OOP);
        assert_eq!(actions.as_slice(), &FLOP_LINE[..1]);
    }
}

#[test]
fn the_steps_from_the_default_tree_to_the_reference_game_are_as_stated() {
    // The nodes that the benchmarks page states for each step.
    let nodes = |config: &TreeConfig| BetTree::build(config).unwrap().len();

    // The turn: one raise instead of three, then the pot and the chips
    // behind after the flop, then the check of the big blind.
    let default = TreeConfig::new(Street::Turn, 550, 9_750);
    let one_raise = default.clone().with_max_raises(1);
    let after_the_flop = TreeConfig::new(Street::Turn, 914, 9_568).with_max_raises(1);
    let checked_to = after_the_flop.clone().with_previous_aggressor(Some(IP));
    assert_eq!(nodes(&default), 1_716);
    assert_eq!(nodes(&one_raise), 591);
    assert_eq!(nodes(&after_the_flop), 474);
    assert_eq!(nodes(&checked_to), 270);
    assert_eq!(checked_to, ReferenceSubgame::Turn.config());

    // The flop: one raise instead of three, then the check of the big
    // blind.
    let default = TreeConfig::new(Street::Flop, 550, 9_750);
    let one_raise = default.clone().with_max_raises(1);
    let checked_to = one_raise.clone().with_previous_aggressor(Some(IP));
    assert_eq!(nodes(&default), 7_779);
    assert_eq!(nodes(&one_raise), 3_582);
    assert_eq!(nodes(&checked_to), 2_106);
    assert_eq!(checked_to, ReferenceSubgame::Flop.config());
}

#[test]
fn the_ranges_of_the_turn_are_parts_of_the_ranges_of_the_flop() {
    let turn_card = ReferenceSubgame::Turn.board()[3];
    let [flop_out, flop_in] = ReferenceSubgame::Flop.ranges().unwrap();
    let [turn_out, turn_in] = ReferenceSubgame::Turn.ranges().unwrap();
    // The hands and the total weight of each range, in units of 1/65,535:
    // 288.41 and 344.01 hands.
    let pinned = [
        (flop_out, turn_out, 412, 18_900_917.0),
        (flop_in, turn_in, 518, 22_544_967.0),
    ];
    for (flop, turn, hands, units) in pinned {
        assert_eq!(turn.len(), hands);
        let held: HashSet<[Card; 2]> = flop.iter().map(|(hand, _)| *hand).collect();
        let mut seen = HashSet::new();
        let mut total = 0.0;
        for (hand, weight) in &turn {
            // A hand of the flop that can be held on the turn, once.
            assert!(held.contains(hand), "{hand:?}");
            assert!(!hand.contains(&turn_card), "{hand:?}");
            assert!(seen.insert(*hand), "{hand:?}");
            // A weight above 0 and at most 1, in whole units.
            let in_units = weight * 65_535.0;
            assert!((in_units - in_units.round()).abs() < 1e-9, "{hand:?}");
            assert!((1.0..=65_535.0).contains(&in_units.round()), "{hand:?}");
            total += in_units.round();
        }
        assert_eq!(total.to_bits(), f64::to_bits(units));
    }
}

#[test]
fn the_rivers_are_solved_in_the_stated_iterations() {
    // The iterations of the benchmarks page: to 0.5 percent of the pot and
    // to 0.3 percent. A change of the solver that changes them changes the
    // page.
    let stated = [
        (ReferenceSubgame::River, 180, 240),
        (ReferenceSubgame::DefaultTreeRiver, 210, 310),
    ];
    for (river, live, stored) in stated {
        let mut solver = Solver::new(river.subgame().unwrap(), Discount::dcfr());
        let report = solver.solve(&SolveOptions::new().with_target(0.005));
        assert!(report.converged());
        assert_eq!(report.iterations(), live, "{}", river.name());
        let report = solver.solve(&SolveOptions::new());
        assert!(report.converged());
        assert_eq!(report.iterations(), stored, "{}", river.name());
    }
}

#[test]
#[ignore = "solves the turn of the reference game twice: about a minute"]
fn the_turn_of_the_reference_game_is_solved_in_the_stated_iterations() {
    // The iterations of the benchmarks page, on one thread and on four.
    for threads in [1, 4] {
        let subgame = ReferenceSubgame::Turn.subgame().unwrap();
        let mut solver = Solver::new(subgame, Discount::dcfr()).with_threads(threads);
        let report = solver.solve(&SolveOptions::new().with_target(0.005));
        assert!(report.converged());
        assert_eq!(report.iterations(), 140, "{threads} threads");
        let report = solver.solve(&SolveOptions::new());
        assert!(report.converged());
        assert_eq!(report.iterations(), 190, "{threads} threads");
    }
}
