//! Fixture tests for amounts that sit exactly on a boundary in decimal.
//!
//! A share such as 0.67 has no exact binary form, so its product with a
//! chip count can come out a hair off the number that it equals in
//! decimal. These tests pin that such a product counts as that number.

use reisko_tree::{Action, BetSizes, BetTree, NodeKind, Rake, Street, TreeConfig};

/// A river tree with the given bet sizes and without the extra all-in.
fn river(pot: u32, stack: u32, bets: &[f64]) -> TreeConfig {
    TreeConfig::new(Street::River, pot, stack)
        .with_sizes(&BetSizes::new(bets, &[]))
        .with_all_in(false)
}

/// Returns the actions at the start of a tree, or none if the tree cannot
/// be built or does not start with a decision.
fn root(config: &TreeConfig) -> Vec<Action> {
    let Ok(tree) = BetTree::build(config) else {
        return Vec::new();
    };
    match tree.nodes()[0].kind() {
        NodeKind::Decision { actions, .. } => actions.clone(),
        _ => Vec::new(),
    }
}

#[test]
fn a_bet_of_exactly_the_threshold_is_an_all_in() {
    // A bet of the pot of 1,005 is exactly 67 percent of the stack of
    // 1,500. In binary, 0.67 * 1,500 is a hair above 1,005.
    let config = river(1_005, 1_500, &[1.0]).with_all_in_threshold(0.67);
    assert_eq!(root(&config), [Action::Check, Action::AllIn(1_500)]);
    // The same share with other chips, where the product is exact.
    let config = river(67, 100, &[1.0]).with_all_in_threshold(0.67);
    assert_eq!(root(&config), [Action::Check, Action::AllIn(100)]);
    // 0.75 of a pot of 2,680 is 2,010, exactly 67 percent of 3,000.
    let config = river(2_680, 3_000, &[0.75]).with_all_in_threshold(0.67);
    assert_eq!(root(&config), [Action::Check, Action::AllIn(3_000)]);
    // One chip less is below the threshold.
    let config = river(1_004, 1_500, &[1.0]).with_all_in_threshold(0.67);
    assert_eq!(root(&config), [Action::Check, Action::Bet(1_004)]);
}

#[test]
fn half_a_chip_is_rounded_up() {
    // 0.7 of 45 is 31.5, which in binary is a hair below it.
    assert_eq!(
        root(&river(45, 1_000, &[0.7])),
        [Action::Check, Action::Bet(32)]
    );
    // 0.35 of 30 is 10.5.
    assert_eq!(
        root(&river(30, 1_000, &[0.35])),
        [Action::Check, Action::Bet(11)]
    );
    // 0.1 of 45 is 4.5, which is exact in binary.
    assert_eq!(
        root(&river(45, 1_000, &[0.1])),
        [Action::Check, Action::Bet(5)]
    );
    // Just below and just above half a chip.
    assert_eq!(
        root(&river(44, 1_000, &[0.7])),
        [Action::Check, Action::Bet(31)]
    );
    assert_eq!(
        root(&river(46, 1_000, &[0.7])),
        [Action::Check, Action::Bet(32)]
    );
}

#[test]
fn rake_that_is_a_whole_number_is_not_rounded_down_further() {
    // 7.25 percent of 400 is 29, and 8.75 percent of 720 is 63.
    let rake = Rake::new(0.0725, 1_000, false).unwrap();
    assert_eq!(rake.amount(400, true), 29);
    let rake = Rake::new(0.0875, 1_000, false).unwrap();
    assert_eq!(rake.amount(720, true), 63);
    // A product with a real fraction is still rounded down.
    let rake = Rake::new(0.05, 1_000, false).unwrap();
    assert_eq!((rake.amount(419, true), rake.amount(420, true)), (20, 21));
    let rake = Rake::new(0.0725, 1_000, false).unwrap();
    assert_eq!(rake.amount(399, true), 28);
}

#[test]
fn an_amount_near_a_boundary_is_not_moved_onto_it() {
    // 0.333333 of 3,500,003 is 1,166,666.499999: a millionth of a chip
    // below a half, and rounded down.
    assert_eq!(
        root(&river(3_500_003, 200_000_000, &[0.333_333])),
        [Action::Check, Action::Bet(1_166_666)]
    );
    // A bet of 20,000,012 with a threshold of 0.666667 and 30,000,003
    // behind: the threshold is 20,000,012.000001 chips, a millionth above.
    let config = river(20_000_012, 30_000_003, &[1.0]).with_all_in_threshold(0.666_667);
    assert_eq!(root(&config), [Action::Check, Action::Bet(20_000_012)]);
    // A bet of 1,334,001,336, a thousandth of a chip below the threshold.
    let config = river(166_750_167, 2_000_002_003, &[8.0]).with_all_in_threshold(0.667);
    assert_eq!(root(&config), [Action::Check, Action::Bet(1_334_001_336)]);
    // 3.3333 percent of 40,300,003 is 1,343,319.999999.
    let rake = Rake::new(0.033_333, u32::MAX, false).unwrap();
    assert_eq!(rake.amount(40_300_003, true), 1_343_319);
}
