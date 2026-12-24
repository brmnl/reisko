//! Fixture tests of the preflop betting tree, with lines written out by hand.

use reisko_preflop::{
    PreflopAction, PreflopConfig, PreflopError, PreflopNode, PreflopNodeKind, PreflopTree,
    RaiseSizes,
};

use PreflopAction::{AllIn, Call, Check, Fold, Raise};

/// Follows a line of actions from the root and returns the node it ends at.
fn walk<'a>(tree: &'a PreflopTree, line: &[PreflopAction]) -> &'a PreflopNode {
    let mut node = &tree.nodes()[0];
    for action in line {
        let PreflopNodeKind::Decision {
            actions, children, ..
        } = node.kind()
        else {
            panic!("the line {line:?} goes on after the hand has ended");
        };
        let index = actions
            .iter()
            .position(|found| found == action)
            .unwrap_or_else(|| panic!("{action:?} is not one of {actions:?}"));
        node = &tree.nodes()[children[index]];
    }
    node
}

/// Returns the seat and the actions of the decision at the end of a line.
fn decision(tree: &PreflopTree, line: &[PreflopAction]) -> (usize, Vec<PreflopAction>) {
    match walk(tree, line).kind() {
        PreflopNodeKind::Decision { seat, actions, .. } => (*seat, actions.clone()),
        other => panic!("expected a decision after {line:?}, found {other:?}"),
    }
}

/// A table with 100 big blinds per player and blinds of 50 and 100.
fn table(players: usize) -> PreflopConfig {
    PreflopConfig::new(players, 10_000, 50, 100)
        .unwrap_or_else(|error| panic!("the table is valid: {error}"))
}

fn heads_up() -> PreflopConfig {
    table(2)
}

fn six_players() -> PreflopConfig {
    table(6)
}

#[test]
fn the_heads_up_tree_with_the_default_sizes() {
    let tree = PreflopTree::build(&heads_up()).unwrap();
    assert_eq!(tree.config(), &heads_up());
    assert!(!tree.is_empty());
    assert!(tree.node(tree.len()).is_none());

    // The small blind has the button and acts first. Limping is off.
    assert_eq!(
        decision(&tree, &[]),
        (0, vec![Fold, Raise(250), AllIn(10_000)])
    );
    let root = walk(&tree, &[]);
    assert_eq!(
        (root.bets(), root.pot(), root.players_left()),
        (&[50, 100][..], 150, 2)
    );

    // A fold gives the pot to the big blind.
    let folded = walk(&tree, &[Fold]);
    assert_eq!(folded.kind(), &PreflopNodeKind::Fold { winner: 1 });
    assert!(folded.is_folded(0) && !folded.is_folded(1));

    // An open to 2.5 big blinds. The 3-bet is 3 times that.
    assert_eq!(
        decision(&tree, &[Raise(250)]),
        (1, vec![Fold, Call, Raise(750), AllIn(10_000)])
    );
    let flop = walk(&tree, &[Raise(250), Call]);
    assert_eq!(flop.kind(), &PreflopNodeKind::Flop);
    assert_eq!((flop.bets(), flop.pot()), (&[250, 250][..], 500));

    // The 4-bet is 2.3 times the 3-bet: 1,725.
    assert_eq!(
        decision(&tree, &[Raise(250), Raise(750)]),
        (0, vec![Fold, Call, Raise(1_725), AllIn(10_000)])
    );
    // After a 4-bet the only raise is the all-in.
    assert_eq!(
        decision(&tree, &[Raise(250), Raise(750), Raise(1_725)]),
        (1, vec![Fold, Call, AllIn(10_000)])
    );
    // An all-in is called or folded to.
    let line = [Raise(250), Raise(750), Raise(1_725), AllIn(10_000)];
    assert_eq!(decision(&tree, &line), (0, vec![Fold, Call]));
    let showdown = walk(
        &tree,
        &[Raise(250), Raise(750), Raise(1_725), AllIn(10_000), Call],
    );
    assert_eq!(showdown.kind(), &PreflopNodeKind::Showdown);
    assert_eq!(
        (showdown.bets(), showdown.pot()),
        (&[10_000, 10_000][..], 20_000)
    );
    assert!(showdown.is_all_in(0) && showdown.is_all_in(1));
    assert!(!showdown.is_all_in(9) && !showdown.is_folded(9));

    assert_eq!(decision(&tree, &[AllIn(10_000)]), (1, vec![Fold, Call]));
    assert_eq!(
        walk(&tree, &[AllIn(10_000), Fold]).kind(),
        &PreflopNodeKind::Fold { winner: 0 }
    );
}

#[test]
fn limping_gives_the_big_blind_an_option() {
    let tree = PreflopTree::build(&heads_up().with_limp(true)).unwrap();
    assert_eq!(
        decision(&tree, &[]),
        (0, vec![Fold, Call, Raise(250), AllIn(10_000)])
    );
    // After a limp the big blind checks or raises. A raise grows by one
    // bet per caller: 100 * (2.5 + 1) = 350.
    assert_eq!(
        decision(&tree, &[Call]),
        (1, vec![Check, Raise(350), AllIn(10_000)])
    );
    let flop = walk(&tree, &[Call, Check]);
    assert_eq!(flop.kind(), &PreflopNodeKind::Flop);
    assert_eq!(flop.bets(), [100, 100]);
    // The raise reopens the betting for the limper: a 3-bet of 3 * 350.
    assert_eq!(
        decision(&tree, &[Call, Raise(350)]),
        (0, vec![Fold, Call, Raise(1_050), AllIn(10_000)])
    );
}

#[test]
fn six_players_act_in_the_order_of_their_seats() {
    let tree = PreflopTree::build(&six_players()).unwrap();
    assert_eq!(
        decision(&tree, &[]),
        (0, vec![Fold, Raise(250), AllIn(10_000)])
    );
    // Everyone folds: the big blind wins the blinds without acting.
    let walked = walk(&tree, &[Fold; 5]);
    assert_eq!(walked.kind(), &PreflopNodeKind::Fold { winner: 5 });
    assert_eq!(
        (walked.bets(), walked.pot()),
        (&[0, 0, 0, 0, 50, 100][..], 150)
    );
    // Folded to the small blind: no limp, so fold or raise.
    assert_eq!(
        decision(&tree, &[Fold; 4]),
        (4, vec![Fold, Raise(250), AllIn(10_000)])
    );

    // An open, a call on the button and two folds: a flop with two players.
    let line = [Raise(250), Fold, Fold, Call, Fold, Fold];
    let flop = walk(&tree, &line);
    assert_eq!(flop.kind(), &PreflopNodeKind::Flop);
    assert_eq!(
        (flop.bets(), flop.pot()),
        (&[250, 0, 0, 250, 50, 100][..], 650)
    );
    assert_eq!(flop.players_left(), 2);
    // Both blinds call too: four players.
    let flop = walk(&tree, &[Raise(250), Fold, Fold, Call, Call, Call]);
    assert_eq!((flop.kind(), flop.pot()), (&PreflopNodeKind::Flop, 1_000));
    assert_eq!(flop.players_left(), 4);

    // A squeeze from the small blind after an open and a call:
    // 250 * (3 + 1) = 1,000.
    assert_eq!(
        decision(&tree, &[Raise(250), Fold, Fold, Call]),
        (4, vec![Fold, Call, Raise(1_000), AllIn(10_000)])
    );
    // The opener can 4-bet the squeeze, and the caller in between cannot
    // act before the big blind has.
    assert_eq!(
        decision(&tree, &[Raise(250), Fold, Fold, Call, Raise(1_000)]).0,
        5
    );
    let line = [Raise(250), Fold, Fold, Call, Raise(1_000), Fold];
    assert_eq!(
        decision(&tree, &line),
        (0, vec![Fold, Call, Raise(2_300), AllIn(10_000)])
    );
}

#[test]
fn an_all_in_below_a_full_raise_does_not_reopen_the_betting() {
    // Seat 1 has 399 chips. The open to 250 raised by 150, so an all-in to
    // 399 raises by 149, which is one chip short of a full raise.
    let config = six_players()
        .with_stacks(&[10_000, 399, 10_000, 10_000, 10_000, 10_000])
        .unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    // The 3-bet to 750 is more than the stack, so the all-in stands for it.
    assert_eq!(
        decision(&tree, &[Raise(250)]),
        (1, vec![Fold, Call, AllIn(399)])
    );
    // A player who has not acted yet may raise. The smallest raise is still
    // by 150: to 549. The all-in is not a full raise, so the sized raise is
    // still a 3-bet, of the bet to match with the all-in as one caller:
    // 399 * (3 + 1) = 1,596.
    let line = [Raise(250), AllIn(399)];
    assert_eq!(
        decision(&tree, &line),
        (2, vec![Fold, Call, Raise(1_596), AllIn(10_000)])
    );
    // Back at the opener after folds: call or fold, no raise.
    let line = [Raise(250), AllIn(399), Fold, Fold, Fold, Fold];
    assert_eq!(decision(&tree, &line), (0, vec![Fold, Call]));
    // The call ends the betting with one player all-in: a showdown. The
    // opener put in 399 like the all-in player.
    let showdown = walk(
        &tree,
        &[Raise(250), AllIn(399), Fold, Fold, Fold, Fold, Call],
    );
    assert_eq!(showdown.kind(), &PreflopNodeKind::Showdown);
    assert_eq!(showdown.bets(), [399, 399, 0, 0, 50, 100]);
    assert!(showdown.is_all_in(1) && !showdown.is_all_in(0));
    // A call by a third player keeps two players with chips: a flop, with
    // the short stack all-in.
    let flop = walk(
        &tree,
        &[Raise(250), AllIn(399), Call, Fold, Fold, Fold, Call],
    );
    assert_eq!(flop.kind(), &PreflopNodeKind::Flop);
    assert_eq!(flop.players_left(), 3);

    // With exactly 400 chips the all-in is a full raise, and the opener may
    // raise again.
    let config = six_players()
        .with_stacks(&[10_000, 400, 10_000, 10_000, 10_000, 10_000])
        .unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    let line = [Raise(250), AllIn(400), Fold, Fold, Fold, Fold];
    assert_eq!(decision(&tree, &line).1, vec![Fold, Call]);
}

#[test]
fn a_full_all_in_reopens_the_betting_when_another_player_can_answer() {
    // Seat 1 has 400 chips and seat 2 calls the all-in. The opener then
    // faces a full raise with another player who has chips, and may raise.
    let config = six_players()
        .with_stacks(&[10_000, 400, 10_000, 10_000, 10_000, 10_000])
        .unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    let line = [Raise(250), AllIn(400), Call, Fold, Fold, Fold];
    let (seat, actions) = decision(&tree, &line);
    assert_eq!(seat, 0);
    assert!(
        actions.iter().any(|action| action.is_raise()),
        "{actions:?}"
    );
    // Without the caller nobody could answer a raise, so there is none.
    let line = [Raise(250), AllIn(400), Fold, Fold, Fold, Fold];
    assert_eq!(decision(&tree, &line), (0, vec![Fold, Call]));
}

#[test]
fn antes_and_a_straddle_are_posted_before_the_first_action() {
    let config = six_players().with_ante(10).unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    assert_eq!(walk(&tree, &[]).pot(), 150 + 60);
    // An ante is not part of a bet: an all-in is for the stack less the
    // ante.
    assert_eq!(
        decision(&tree, &[]),
        (0, vec![Fold, Raise(250), AllIn(9_990)])
    );

    // Seat 0 straddles to 200 and acts last. The open is 2.5 times the
    // straddle.
    let config = six_players()
        .with_straddle(Some(200))
        .unwrap()
        .with_limp(true);
    let tree = PreflopTree::build(&config).unwrap();
    let root = walk(&tree, &[]);
    assert_eq!(
        (root.bets(), root.pot()),
        (&[200, 0, 0, 0, 50, 100][..], 350)
    );
    assert_eq!(
        decision(&tree, &[]),
        (1, vec![Fold, Call, Raise(500), AllIn(10_000)])
    );
    // Everyone folds to the straddle.
    assert_eq!(
        walk(&tree, &[Fold; 5]).kind(),
        &PreflopNodeKind::Fold { winner: 0 }
    );
    // A limp, folds, and the straddler has the option.
    let line = [Call, Fold, Fold, Fold, Fold];
    assert_eq!(
        decision(&tree, &line),
        (0, vec![Check, Raise(700), AllIn(10_000)])
    );
    assert_eq!(
        walk(&tree, &[Call, Fold, Fold, Fold, Fold, Check]).kind(),
        &PreflopNodeKind::Flop
    );
}

#[test]
fn three_players_limp_to_the_big_blind() {
    let config = PreflopConfig::new(3, 10_000, 50, 100)
        .unwrap()
        .with_limp(true);
    let tree = PreflopTree::build(&config).unwrap();
    // The button limps, the small blind completes: 100 * (2.5 + 2) = 450.
    assert_eq!(
        decision(&tree, &[Call, Call]),
        (2, vec![Check, Raise(450), AllIn(10_000)])
    );
    let flop = walk(&tree, &[Call, Call, Check]);
    assert_eq!(
        (flop.kind(), flop.pot(), flop.players_left()),
        (&PreflopNodeKind::Flop, 300, 3)
    );
}

#[test]
fn sizes_and_the_all_in_option_can_be_changed() {
    // Two open sizes for the small blind only, no all-in option.
    let sizes = RaiseSizes::new(&[2.0, 3.0], &[4.0], &[2.5]).with_per_caller(0.5);
    assert_eq!(
        (
            sizes.open(),
            sizes.three_bet(),
            sizes.four_bet(),
            sizes.per_caller()
        ),
        (&[2.0, 3.0][..], &[4.0][..], &[2.5][..], 0.5)
    );
    let config = heads_up()
        .with_sizes_for(0, sizes)
        .unwrap()
        .with_all_in(false);
    assert!(!config.all_in() && !config.limp());
    let tree = PreflopTree::build(&config).unwrap();
    assert_eq!(
        decision(&tree, &[]),
        (0, vec![Fold, Raise(200), Raise(300)])
    );
    // The big blind has the default sizes.
    assert_eq!(
        decision(&tree, &[Raise(300)]),
        (1, vec![Fold, Call, Raise(900)])
    );
    // The small blind 4-bets 2.5 times, and after that the only raise is
    // the all-in, although the option is off.
    assert_eq!(
        decision(&tree, &[Raise(300), Raise(900)]),
        (0, vec![Fold, Call, Raise(2_250)])
    );
    assert_eq!(
        decision(&tree, &[Raise(300), Raise(900), Raise(2_250)]),
        (1, vec![Fold, Call, AllIn(10_000)])
    );
}

#[test]
fn short_stacks_are_all_in_or_fold() {
    // Two big blinds: the open to 250 is more than the stack.
    let config = PreflopConfig::new(2, 200, 50, 100).unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    assert_eq!(decision(&tree, &[]), (0, vec![Fold, AllIn(200)]));
    assert_eq!(decision(&tree, &[AllIn(200)]), (1, vec![Fold, Call]));
    assert_eq!(
        walk(&tree, &[AllIn(200), Call]).kind(),
        &PreflopNodeKind::Showdown
    );
    assert_eq!(tree.len(), 5);

    // The big blind is all-in by posting. The small blind cannot raise, so
    // the call is allowed although limping is off.
    let config = PreflopConfig::new(2, 1_000, 50, 100)
        .unwrap()
        .with_stacks(&[1_000, 100])
        .unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    assert!(walk(&tree, &[]).is_all_in(1));
    assert_eq!(decision(&tree, &[]), (0, vec![Fold, Call]));
    assert_eq!(walk(&tree, &[Call]).kind(), &PreflopNodeKind::Showdown);
}

#[test]
fn invalid_configurations_are_rejected() {
    for players in [0, 1, 10] {
        assert_eq!(
            PreflopConfig::new(players, 1_000, 50, 100),
            Err(PreflopError::PlayerCount(players))
        );
    }
    assert_eq!(
        PreflopConfig::new(2, 1_000, 50, 0),
        Err(PreflopError::InvalidBlinds)
    );
    assert_eq!(
        PreflopConfig::new(2, 1_000, 150, 100),
        Err(PreflopError::InvalidBlinds)
    );
    assert_eq!(
        PreflopConfig::new(3, 99, 50, 100),
        Err(PreflopError::StackTooSmall(0))
    );
    let config = six_players();
    assert_eq!(
        config.clone().with_stacks(&[1_000; 5]),
        Err(PreflopError::StackCount {
            players: 6,
            found: 5
        })
    );
    assert_eq!(
        config
            .clone()
            .with_stacks(&[1_000, 1_000, 99, 1_000, 1_000, 1_000]),
        Err(PreflopError::StackTooSmall(2))
    );
    assert_eq!(
        PreflopConfig::new(6, 105, 50, 100).unwrap().with_ante(10),
        Err(PreflopError::StackTooSmall(0))
    );
    assert_eq!(
        config.clone().with_straddle(Some(100)),
        Err(PreflopError::InvalidStraddle)
    );
    assert_eq!(
        heads_up().with_straddle(Some(200)),
        Err(PreflopError::InvalidStraddle)
    );
    assert!(config.clone().with_straddle(None).is_ok());
    for sizes in [
        RaiseSizes::new(&[1.0], &[3.0], &[2.3]),
        RaiseSizes::new(&[2.5], &[f64::NAN], &[2.3]),
        RaiseSizes::new(&[2.5], &[3.0], &[f64::INFINITY]),
        RaiseSizes::default().with_per_caller(-1.0),
    ] {
        assert_eq!(
            config.clone().with_sizes(&sizes),
            Err(PreflopError::InvalidSizes)
        );
        assert_eq!(
            config.clone().with_sizes_for(0, sizes),
            Err(PreflopError::InvalidSizes)
        );
    }
    assert_eq!(
        config.clone().with_sizes_for(6, RaiseSizes::default()),
        Err(PreflopError::InvalidSizes)
    );
    for error in [
        PreflopError::PlayerCount(1),
        PreflopError::InvalidBlinds,
        PreflopError::InvalidStraddle,
        PreflopError::StackCount {
            players: 2,
            found: 3,
        },
        PreflopError::StackTooSmall(0),
        PreflopError::InvalidSizes,
        PreflopError::TooManyNodes(5),
    ] {
        assert!(error.to_string().len() > 10);
    }
    // The getters return what was set.
    let config = six_players()
        .with_ante(5)
        .unwrap()
        .with_straddle(Some(300))
        .unwrap();
    assert_eq!(
        (config.players(), config.small_blind(), config.big_blind()),
        (6, 50, 100)
    );
    assert_eq!(
        (config.ante(), config.straddle(), config.max_nodes()),
        (5, Some(300), 2_000_000)
    );
    assert_eq!(config.stacks(), [10_000; 6]);
    assert_eq!(config.sizes(0), Some(&RaiseSizes::default()));
    assert_eq!(config.sizes(6), None);
}

#[test]
fn the_node_limit_is_enforced() {
    // The heads-up tree has 23 nodes: 8 decisions, a fold at each of them, 3
    // flops after a call of the open, the 3-bet and the 4-bet, and 4
    // showdowns after a called all-in. A limit of 22 is too small.
    let tree = PreflopTree::build(&heads_up()).unwrap();
    assert_eq!(tree.len(), 23);
    let count = |wanted: fn(&PreflopNodeKind) -> bool| {
        tree.nodes()
            .iter()
            .filter(|node| wanted(node.kind()))
            .count()
    };
    assert_eq!(
        count(|kind| matches!(kind, PreflopNodeKind::Decision { .. })),
        8
    );
    assert_eq!(
        count(|kind| matches!(kind, PreflopNodeKind::Fold { .. })),
        8
    );
    assert_eq!(count(|kind| matches!(kind, PreflopNodeKind::Flop)), 3);
    assert_eq!(count(|kind| matches!(kind, PreflopNodeKind::Showdown)), 4);
    assert!(PreflopTree::build(&heads_up().with_max_nodes(23)).is_ok());
    assert_eq!(
        PreflopTree::build(&heads_up().with_max_nodes(22)),
        Err(PreflopError::TooManyNodes(22))
    );
}

#[test]
fn all_ins_that_add_up_to_a_full_raise_reopen_the_betting() {
    // The open to 250 is a raise of 150. Seat 1 is all-in for 350 and seat
    // 2 for 450: each raises by 100, less than a full raise.
    let config = six_players()
        .with_stacks(&[10_000, 350, 450, 10_000, 10_000, 10_000])
        .unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    // After the first all-in the opener would face 100 more: no raise.
    let line = [Raise(250), AllIn(350), Fold, Fold, Fold, Fold];
    assert_eq!(decision(&tree, &line), (0, vec![Fold, Call]));
    // After both, the opener faces 200 more, which is a full raise, and
    // seat 3 has called and can answer. The opener may raise: the 3-bet of
    // 450 with three callers is 450 * (3 + 3) = 2,700.
    let line = [Raise(250), AllIn(350), AllIn(450), Call, Fold, Fold];
    assert_eq!(
        decision(&tree, &line),
        (0, vec![Fold, Call, Raise(2_700), AllIn(10_000)])
    );
    // Seat 3 has not acted before and may raise in any case. The all-ins
    // are no full raises, so the sizes are still those of a 3-bet:
    // 450 * (3 + 2) = 2,250. The smallest raise would be to 600.
    let line = [Raise(250), AllIn(350), AllIn(450)];
    assert_eq!(
        decision(&tree, &line),
        (3, vec![Fold, Call, Raise(2_250), AllIn(10_000)])
    );
    // If the opener only calls the 450, the betting is closed for seat 3,
    // who called 450 and faces nothing more.
    let line = [Raise(250), AllIn(350), AllIn(450), Call, Fold, Fold, Call];
    assert_eq!(walk(&tree, &line).kind(), &PreflopNodeKind::Flop);

    // The same with limps: a limp of 100, then all-ins to 150 and to 200.
    // The limper faces 100 more, which is a full raise of the big blind.
    let config = six_players()
        .with_stacks(&[10_000, 150, 200, 10_000, 10_000, 10_000])
        .unwrap()
        .with_limp(true);
    let tree = PreflopTree::build(&config).unwrap();
    let line = [Call, AllIn(150), AllIn(200), Call, Fold, Fold];
    let (seat, actions) = decision(&tree, &line);
    assert_eq!(seat, 0);
    assert!(
        actions.iter().any(|action| action.is_raise()),
        "{actions:?}"
    );
    // After one of the all-ins the limper faces 50 more: no raise.
    let line = [Call, AllIn(150), Fold, Call, Fold, Fold];
    assert_eq!(decision(&tree, &line), (0, vec![Fold, Call]));
}

#[test]
fn sizes_that_give_the_same_chips_are_one_raise() {
    // Two open sizes that round to 200 chips, without the all-in option.
    for sizes in [[2.0, 2.004], [1.5, 2.0]] {
        let sizes = RaiseSizes::new(&sizes, &[3.0], &[2.3]);
        let config = heads_up().with_sizes(&sizes).unwrap().with_all_in(false);
        let tree = PreflopTree::build(&config).unwrap();
        assert_eq!(decision(&tree, &[]), (0, vec![Fold, Raise(200)]));
    }
    // A size that the stack does not cover still becomes the all-in.
    let sizes = RaiseSizes::new(&[2.0, 30.0], &[3.0], &[2.3]);
    let config = table(2)
        .with_stacks(&[2_000, 2_000])
        .unwrap()
        .with_sizes(&sizes)
        .unwrap()
        .with_all_in(false);
    let tree = PreflopTree::build(&config).unwrap();
    assert_eq!(
        decision(&tree, &[]),
        (0, vec![Fold, Raise(200), AllIn(2_000)])
    );
}

#[test]
fn a_seat_without_a_raise_may_call() {
    // No open sizes, no all-in option and no limping: a seat that faces
    // the big blind has no raise, so it may call.
    let sizes = RaiseSizes::new(&[], &[3.0], &[2.3]);
    let config = table(3).with_sizes(&sizes).unwrap().with_all_in(false);
    let tree = PreflopTree::build(&config).unwrap();
    assert_eq!(decision(&tree, &[]), (0, vec![Fold, Call]));
    assert_eq!(decision(&tree, &[Call]), (1, vec![Fold, Call]));
    // The big blind has no raise either and checks.
    assert_eq!(decision(&tree, &[Call, Call]), (2, vec![Check]));
    assert_eq!(
        walk(&tree, &[Call, Call, Check]).kind(),
        &PreflopNodeKind::Flop
    );

    // Calling an all-in is not a limp, also when the all-in is less than
    // a raise of the big blind. Seat 0 has 150 chips, and limping is off.
    let config = table(3).with_stacks(&[150, 10_000, 10_000]).unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    assert_eq!(decision(&tree, &[]), (0, vec![Fold, AllIn(150)]));
    let (seat, actions) = decision(&tree, &[AllIn(150)]);
    assert_eq!((seat, &actions[..2]), (1, &[Fold, Call][..]));
}

#[test]
fn a_call_for_less_and_an_all_in_for_less_count_as_callers() {
    // Seat 1 has 180 chips and calls the open to 250 for less. Seat 2 is
    // sized with one caller: 250 * (3 + 1) = 1,000.
    let config = table(5)
        .with_stacks(&[10_000, 180, 10_000, 10_000, 10_000])
        .unwrap()
        .with_all_in(false);
    let tree = PreflopTree::build(&config).unwrap();
    assert_eq!(
        decision(&tree, &[Raise(250), Call]),
        (2, vec![Fold, Call, Raise(1_000)])
    );
    // A full raise starts the count again: the 4-bet over the raise to
    // 1,000 has no caller, 1,000 * 2.3 = 2,300.
    let line = [Raise(250), Call, Raise(1_000), Fold, Fold];
    assert_eq!(decision(&tree, &line), (0, vec![Fold, Call, Raise(2_300)]));
}

#[test]
fn a_size_counts_the_other_players_once_each() {
    // Two limps of 100, then all-ins to 150 and to 200. Together the
    // all-ins are a full raise of the big blind, so the limpers may raise
    // when the betting comes back. The bet to raise is 200, and an open is
    // 2.5 times the bet plus one bet per caller.
    let config = six_players()
        .with_stacks(&[10_000, 10_000, 150, 200, 10_000, 10_000])
        .unwrap()
        .with_limp(true)
        .with_all_in(false);
    let tree = PreflopTree::build(&config).unwrap();
    // Seat 0 limped before. The other players in the pot are the second
    // limper and the two all-ins: 200 * (2.5 + 3) = 1,100. The seat does
    // not count its own limp.
    let line = [Call, Call, AllIn(150), AllIn(200), Fold, Fold];
    assert_eq!(decision(&tree, &line), (0, vec![Fold, Call, Raise(1_100)]));
    // Seat 0 calls again. For seat 1 it is still one player: 1,100.
    let line = [Call, Call, AllIn(150), AllIn(200), Fold, Fold, Call];
    assert_eq!(decision(&tree, &line), (1, vec![Fold, Call, Raise(1_100)]));
    // With the blinds in the pot too there are five other players, at a
    // table of six: 200 * (2.5 + 5) = 1,500.
    let line = [Call, Call, AllIn(150), AllIn(200), Call, Call, Call];
    assert_eq!(decision(&tree, &line), (1, vec![Fold, Call, Raise(1_500)]));
    // A caller who folds when the betting comes back still counts: the
    // chips of the call are in the pot.
    let line = [Call, Call, AllIn(150), AllIn(200), Call, Call, Fold];
    assert_eq!(decision(&tree, &line), (1, vec![Fold, Call, Raise(1_500)]));
}

#[test]
fn tables_whose_chips_do_not_fit_are_rejected() {
    assert_eq!(
        PreflopConfig::new(2, u32::MAX, 50, 100),
        Err(PreflopError::TooManyChips)
    );
    assert_eq!(
        table(3).with_stacks(&[2_000_000_000, 2_000_000_000, 1_000_000_000]),
        Err(PreflopError::TooManyChips)
    );
    // An ante that no number can add to the blind is more than any stack.
    assert_eq!(
        table(2).with_ante(u32::MAX),
        Err(PreflopError::StackTooSmall(0))
    );
    // The largest table that fits: the pot of a called all-in is exact.
    let config = PreflopConfig::new(2, 2_147_483_647, 50, 100).unwrap();
    let tree = PreflopTree::build(&config).unwrap();
    let showdown = walk(&tree, &[AllIn(2_147_483_647), Call]);
    assert_eq!(showdown.pot(), 4_294_967_294);
    assert!(PreflopError::TooManyChips.to_string().contains("32-bit"));
}
