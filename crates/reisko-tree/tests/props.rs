//! Property tests for the betting tree on random configurations.

use proptest::prelude::*;
use reisko_tree::{
    Action, BetSizes, BetTree, NodeId, NodeKind, Position, Rake, Street, TreeConfig, TreeError,
};

const SIZES: [f64; 7] = [0.25, 0.33, 0.5, 0.75, 1.0, 1.5, 2.0];

fn sizes() -> impl Strategy<Value = BetSizes> {
    (
        proptest::sample::subsequence(SIZES.to_vec(), 0..=2),
        proptest::sample::subsequence(SIZES.to_vec(), 0..=2),
    )
        .prop_map(|(bets, raises)| BetSizes::new(&bets, &raises))
}

fn config() -> impl Strategy<Value = TreeConfig> {
    (
        (
            proptest::sample::select(Street::ALL.to_vec()),
            1u32..2_000,
            0u32..5_000,
            sizes(),
            sizes(),
        ),
        (
            0u8..=2,
            proptest::sample::select(vec![0.5, 0.67, 1.0]),
            any::<bool>(),
            any::<bool>(),
            proptest::option::of(proptest::sample::select(Position::ALL.to_vec())),
            proptest::sample::select(vec![1u32, 10, 50]),
            proptest::sample::select(vec![0.0, 0.05]),
        ),
    )
        .prop_map(
            |(
                (street, pot, stack, oop_sizes, ip_sizes),
                (max_raises, threshold, all_in, donk, aggressor, min_bet, rake),
            )| {
                let mut config = TreeConfig::new(street, pot, stack)
                    .with_max_raises(max_raises)
                    .with_all_in_threshold(threshold)
                    .with_all_in(all_in)
                    .with_donk_bets(donk)
                    .with_previous_aggressor(aggressor)
                    .with_min_bet(min_bet)
                    .with_max_nodes(200_000);
                if let Ok(rake) = Rake::new(rake, 30, false) {
                    config = config.with_rake(rake);
                }
                for street in Street::ALL {
                    config = config
                        .with_sizes_for(street, Position::OutOfPosition, oop_sizes.clone())
                        .with_sizes_for(street, Position::InPosition, ip_sizes.clone());
                }
                config
            },
        )
}

/// Builds the tree, or returns `None` if it is above the node limit.
fn build(config: &TreeConfig) -> Result<Option<BetTree>, TreeError> {
    match BetTree::build(config) {
        Ok(tree) => Ok(Some(tree)),
        Err(TreeError::TooManyNodes(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The rank of an action in the documented order.
fn order(action: Action) -> (u8, u32) {
    match action {
        Action::Fold => (0, 0),
        Action::Check | Action::Call => (1, 0),
        Action::Bet(chips) | Action::Raise(chips) => (2, chips),
        Action::AllIn(chips) => (3, chips),
    }
}

/// Checks that a tree built on its own equals the part of a larger tree
/// below a node. `before` is what each player had put in before that node.
fn same_below(
    full: (&BetTree, NodeId),
    own: (&BetTree, NodeId),
    before: u32,
) -> Result<(), TestCaseError> {
    let (full_tree, full_id) = full;
    let (own_tree, own_id) = own;
    let (a, b) = (&full_tree.nodes()[full_id], &own_tree.nodes()[own_id]);
    prop_assert_eq!(a.street(), b.street());
    prop_assert_eq!(a.pot(), b.pot());
    for position in Position::ALL {
        prop_assert_eq!(a.invested(position), b.invested(position) + before);
    }
    prop_assert_eq!(full_tree.rake(full_id), own_tree.rake(own_id));
    // A payoff in the larger tree also counts the chips from before.
    let same_payoffs = |winner: Option<Position>| {
        let shifted = own_tree
            .payoffs(own_id, winner)
            .map(|payoffs| payoffs.map(|payoff| payoff - f64::from(before)));
        full_tree.payoffs(full_id, winner) == shifted
    };
    match (a.kind(), b.kind()) {
        (
            NodeKind::Decision {
                player,
                actions,
                children,
            },
            NodeKind::Decision {
                player: own_player,
                actions: own_actions,
                children: own_children,
            },
        ) => {
            prop_assert_eq!(player, own_player);
            prop_assert_eq!(actions, own_actions);
            prop_assert_eq!(children.len(), own_children.len());
            for (&child, &own_child) in children.iter().zip(own_children) {
                same_below((full_tree, child), (own_tree, own_child), before)?;
            }
        }
        (NodeKind::Chance { child }, NodeKind::Chance { child: own_child }) => {
            same_below((full_tree, *child), (own_tree, *own_child), before)?;
        }
        (NodeKind::Fold { folder }, NodeKind::Fold { folder: own_folder }) => {
            prop_assert_eq!(folder, own_folder);
            prop_assert!(same_payoffs(None));
        }
        (NodeKind::Showdown, NodeKind::Showdown) => {
            prop_assert!(same_payoffs(None));
            prop_assert!(same_payoffs(Some(Position::OutOfPosition)));
            prop_assert!(same_payoffs(Some(Position::InPosition)));
        }
        (kind, own_kind) => prop_assert!(false, "{:?} and {:?}", kind, own_kind),
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn chips_are_conserved_and_stacks_are_respected(config in config()) {
        let Some(tree) = build(&config).unwrap() else { return Ok(()); };
        for node in tree.nodes() {
            let invested = [
                node.invested(Position::OutOfPosition),
                node.invested(Position::InPosition),
            ];
            prop_assert_eq!(node.pot(), config.starting_pot() + invested[0] + invested[1]);
            prop_assert!(invested[0] <= config.effective_stack());
            prop_assert!(invested[1] <= config.effective_stack());
            match node.kind() {
                NodeKind::Showdown | NodeKind::Chance { .. } => {
                    prop_assert_eq!(invested[0], invested[1]);
                }
                NodeKind::Fold { folder } => {
                    prop_assert!(invested[folder.index()] < invested[folder.opponent().index()]);
                }
                NodeKind::Decision { .. } => {}
            }
        }
    }

    #[test]
    fn the_structure_is_a_tree_in_depth_first_order(config in config()) {
        let Some(tree) = build(&config).unwrap() else { return Ok(()); };
        let mut parents = vec![0usize; tree.len()];
        for (id, node) in tree.nodes().iter().enumerate() {
            match node.kind() {
                NodeKind::Decision { actions, children, .. } => {
                    prop_assert!(!actions.is_empty());
                    prop_assert_eq!(actions.len(), children.len());
                    // The first child follows its parent directly, and the
                    // children are in increasing order.
                    prop_assert_eq!(children[0], id + 1);
                    prop_assert!(children.windows(2).all(|pair| pair[0] < pair[1]));
                    for &child in children {
                        prop_assert!(child < tree.len());
                        parents[child] += 1;
                    }
                }
                NodeKind::Chance { child } => {
                    prop_assert_eq!(*child, id + 1);
                    parents[*child] += 1;
                    let next = &tree.nodes()[*child];
                    prop_assert_eq!(Some(next.street()), node.street().next());
                    let starts_out_of_position = matches!(
                        next.kind(),
                        NodeKind::Decision { player: Position::OutOfPosition, .. }
                    );
                    prop_assert!(starts_out_of_position);
                }
                NodeKind::Fold { .. } | NodeKind::Showdown => {
                    prop_assert!(node.is_terminal());
                }
            }
        }
        // Every node except the root has exactly one parent.
        prop_assert_eq!(parents[0], 0);
        prop_assert!(parents[1..].iter().all(|&count| count == 1));
        let root_is_out_of_position = matches!(
            tree.nodes()[0].kind(),
            NodeKind::Decision { player: Position::OutOfPosition, .. }
        );
        prop_assert!(root_is_out_of_position);
        prop_assert_eq!(tree.nodes()[0].street(), config.start_street());
    }

    #[test]
    fn the_players_take_turns_and_no_card_is_dealt_after_the_river(config in config()) {
        // The postflop solver relies on both for the folds that it does
        // not visit.
        let Some(tree) = build(&config).unwrap() else { return Ok(()); };
        for node in tree.nodes() {
            let NodeKind::Decision { player, children, .. } = node.kind() else { continue; };
            for &child in children {
                let below = &tree.nodes()[child];
                match below.kind() {
                    NodeKind::Decision { player: next, .. } => {
                        prop_assert_eq!(*next, player.opponent());
                        prop_assert_eq!(below.street(), node.street());
                    }
                    NodeKind::Chance { .. } => {
                        prop_assert!(node.street() != Street::River);
                    }
                    NodeKind::Fold { .. } | NodeKind::Showdown => {}
                }
            }
        }
    }

    #[test]
    fn actions_are_legal_and_in_the_documented_order(config in config()) {
        let Some(tree) = build(&config).unwrap() else { return Ok(()); };
        let stack = config.effective_stack();
        for node in tree.nodes() {
            let NodeKind::Decision { player, actions, children } = node.kind() else {
                continue;
            };
            let own = node.invested(*player);
            let other = node.invested(player.opponent());
            prop_assert!(actions.windows(2).all(|pair| order(pair[0]) < order(pair[1])));
            let facing_bet = other > own;
            prop_assert_eq!(actions.contains(&Action::Fold), facing_bet);
            prop_assert_eq!(actions.contains(&Action::Call), facing_bet);
            prop_assert_eq!(actions.contains(&Action::Check), !facing_bet);
            for (action, &child) in actions.iter().zip(children) {
                let after = &tree.nodes()[child];
                let now = after.invested(*player);
                match action {
                    Action::Fold => {
                        prop_assert_eq!(after.kind(), &NodeKind::Fold { folder: *player });
                        prop_assert_eq!(now, own);
                    }
                    Action::Check => prop_assert_eq!(now, own),
                    Action::Call => prop_assert_eq!(now, other),
                    Action::Bet(chips) => {
                        prop_assert!(!facing_bet);
                        prop_assert_eq!(now, own + chips);
                        prop_assert!(now < stack);
                    }
                    Action::Raise(_) => {
                        prop_assert!(facing_bet);
                        prop_assert!(now > other && now < stack);
                    }
                    Action::AllIn(_) => prop_assert_eq!(now, stack),
                }
                if action.is_aggressive() {
                    let responder_is_opponent = matches!(
                        after.kind(),
                        NodeKind::Decision { player: next, .. } if *next == player.opponent()
                    );
                    prop_assert!(responder_is_opponent);
                }
            }
        }
    }

    #[test]
    fn the_raise_cap_holds_on_every_path(config in config()) {
        let Some(tree) = build(&config).unwrap() else { return Ok(()); };
        // The number of bets and raises on the current street for each node,
        // filled from the root down.
        let mut aggressions = vec![0u32; tree.len()];
        let mut stack: Vec<NodeId> = vec![0];
        while let Some(id) = stack.pop() {
            match tree.nodes()[id].kind() {
                NodeKind::Decision { actions, children, .. } => {
                    for (action, &child) in actions.iter().zip(children) {
                        aggressions[child] = aggressions[id] + u32::from(action.is_aggressive());
                        stack.push(child);
                    }
                }
                NodeKind::Chance { child } => {
                    aggressions[*child] = 0;
                    stack.push(*child);
                }
                NodeKind::Fold { .. } | NodeKind::Showdown => {}
            }
        }
        // One opening bet plus the allowed raises.
        let limit = 1 + u32::from(config.max_raises());
        prop_assert!(aggressions.iter().all(|&count| count <= limit));
    }

    #[test]
    fn the_statistics_match_the_tree(config in config()) {
        let Some(tree) = build(&config).unwrap() else { return Ok(()); };
        let stats = config.stats().unwrap();
        prop_assert_eq!(stats, tree.stats());
        prop_assert_eq!(stats.nodes(), tree.len());
        let count = |wanted: fn(&NodeKind) -> bool| {
            tree.nodes().iter().filter(|node| wanted(node.kind())).count()
        };
        prop_assert_eq!(stats.chances(), count(|kind| matches!(kind, NodeKind::Chance { .. })));
        prop_assert_eq!(stats.folds(), count(|kind| matches!(kind, NodeKind::Fold { .. })));
        prop_assert_eq!(stats.showdowns(), count(|kind| matches!(kind, NodeKind::Showdown)));
        for street in Street::ALL {
            let decisions = tree.nodes().iter().filter(|node| {
                node.street() == street && matches!(node.kind(), NodeKind::Decision { .. })
            });
            let actions: usize = decisions
                .clone()
                .map(|node| match node.kind() {
                    NodeKind::Decision { actions, .. } => actions.len(),
                    _ => 0,
                })
                .sum();
            prop_assert_eq!(stats.decisions(street), decisions.count());
            prop_assert_eq!(stats.actions(street), actions);
        }
        // The same configuration gives the same tree.
        prop_assert_eq!(BetTree::build(&config).unwrap(), tree);
    }

    #[test]
    fn payoffs_sum_to_the_starting_pot_less_the_rake(config in config()) {
        let Some(tree) = build(&config).unwrap() else { return Ok(()); };
        for (id, node) in tree.nodes().iter().enumerate() {
            let winners = [None, Some(Position::OutOfPosition), Some(Position::InPosition)];
            for winner in winners {
                let payoffs = tree.payoffs(id, winner);
                prop_assert_eq!(payoffs.is_some(), node.is_terminal());
                if let Some([first, second]) = payoffs {
                    let rake = tree.rake(id).unwrap();
                    // Only matched chips are raked.
                    let matched = node
                        .invested(Position::OutOfPosition)
                        .min(node.invested(Position::InPosition));
                    let raked_pot = config.starting_pot() + 2 * matched;
                    prop_assert_eq!(rake, config.rake().amount(raked_pot, true));
                    let expected = f64::from(config.starting_pot()) - f64::from(rake);
                    prop_assert!((first + second - expected).abs() < 1e-9);
                    prop_assert!(rake <= 30);
                }
            }
        }
    }

    #[test]
    fn the_tree_at_a_street_start_equals_the_part_below_it(config in config()) {
        let Some(tree) = build(&config)? else { return Ok(()); };
        prop_assert_eq!(tree.config_at(0), Some(config));
        prop_assert_eq!(tree.config_at(tree.len()), None);
        let mut starts = vec![0];
        for node in tree.nodes() {
            if let NodeKind::Chance { child } = node.kind() {
                starts.push(*child);
            }
        }
        for id in 0..tree.len() {
            let found = tree.config_at(id);
            if !starts.contains(&id) {
                // Only the root and the first node of a street start a tree.
                prop_assert_eq!(found, None);
                continue;
            }
            let Some(found) = found else {
                return Err(TestCaseError::fail("no configuration at a street start"));
            };
            let node = &tree.nodes()[id];
            let before = node.invested(Position::OutOfPosition);
            prop_assert_eq!(before, node.invested(Position::InPosition));
            prop_assert_eq!(found.start_street(), node.street());
            prop_assert_eq!(found.starting_pot(), node.pot());
            prop_assert_eq!(found.effective_stack() + before, tree.config().effective_stack());
            let own = BetTree::build(&found)
                .map_err(|error| TestCaseError::fail(error.to_string()))?;
            same_below((&tree, id), (&own, 0), before)?;
        }
    }
}
