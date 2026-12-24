//! Tests of the strategy player before the flop, against solved preflop
//! trees.

use reisko_cards::Card;
use reisko_player::{Player, Profile};
use reisko_preflop::{
    MultiwayOptions, PreflopAction, PreflopConfig, PreflopTree, SolveOptions, solve_heads_up,
    solve_multiway,
};
use reisko_ranges::HandClass;
use reisko_values::{EquityModel, class_index};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Returns a hand of a hand class.
fn hand_of(class: HandClass) -> Result<[Card; 2], Box<dyn std::error::Error>> {
    Ok(*class.combos().first().ok_or("a class has hands")?)
}

#[test]
fn the_player_draws_preflop_actions_with_the_frequencies_of_the_class() -> TestResult {
    // Two players with 20 big blinds.
    let tree = PreflopTree::build(&PreflopConfig::new(2, 2_000, 50, 100)?)?;
    let options = SolveOptions::new().with_target(0.0).with_max_iterations(60);
    let solution = solve_heads_up(&tree, &EquityModel::new(), &options)?;
    let root = solution.decision(0).ok_or("the root is a decision")?;
    assert_eq!(root.actions()[0], PreflopAction::Fold);
    // The class whose strategy at the root is the most mixed.
    let largest = |class: HandClass| {
        (0..root.actions().len())
            .filter_map(|action| root.frequencies(action))
            .map(|frequencies| frequencies[class_index(class)])
            .fold(0.0, f64::max)
    };
    let mixed = HandClass::all()
        .into_iter()
        .min_by(|first, second| largest(*first).total_cmp(&largest(*second)))
        .ok_or("a class")?;
    assert!(largest(mixed) < 0.9, "{mixed}: {}", largest(mixed));
    let frequencies: Vec<f64> = (0..root.actions().len())
        .filter_map(|action| root.frequencies(action))
        .map(|frequencies| frequencies[class_index(mixed)])
        .collect();
    let hand = hand_of(mixed)?;
    let player = Player::new(17);
    let deals = 3_000u32;
    let mut counts = vec![0u32; frequencies.len()];
    for deal in 0..deals {
        let choice = player
            .act_preflop(root, 0, hand, u64::from(deal))
            .ok_or("a hand")?;
        assert_eq!(choice.actions(), root.actions());
        assert_eq!(choice.reference(), &frequencies[..]);
        assert_eq!(choice.frequencies(), &frequencies[..]);
        assert_eq!(choice.action(), root.actions()[choice.index()]);
        counts[choice.index()] += 1;
        if deal < 20 {
            assert_eq!(
                player.act_preflop(root, 0, hand, u64::from(deal)),
                Some(choice)
            );
        }
    }
    for (count, frequency) in counts.iter().zip(&frequencies) {
        let mean = f64::from(deals) * frequency;
        let deviation = (f64::from(deals) * frequency * (1.0 - frequency)).sqrt();
        assert!(
            (f64::from(*count) - mean).abs() <= 4.0 * deviation + 1.0,
            "{counts:?} {frequencies:?}"
        );
    }
    // Every hand of the class plays the same, and another node draws
    // other numbers.
    let other = *mixed.combos().last().ok_or("a class has hands")?;
    assert_eq!(
        player.act_preflop(root, 0, other, 5),
        player.act_preflop(root, 0, hand, 5)
    );
    let differs = (0..200).any(|deal| {
        player.act_preflop(root, 0, hand, deal) != player.act_preflop(root, 1, hand, deal)
    });
    assert!(differs);
    // Any number of a node gives an action.
    assert!(player.act_preflop(root, usize::MAX, hand, 0).is_some());
    // The same card twice is no hand.
    assert_eq!(player.act_preflop(root, 0, [hand[0], hand[0]], 0), None);

    // A tight player folds the class more often, an aggressive one raises
    // it more often.
    let tight = Player::new(17).with_profile(Profile::tight());
    let choice = tight.act_preflop(root, 0, hand, 0).ok_or("a hand")?;
    assert!(choice.frequencies()[0] > frequencies[0]);
    assert_eq!(choice.reference(), &frequencies[..]);
    let aggressive = Player::new(17).with_profile(Profile::aggressive());
    let choice = aggressive.act_preflop(root, 0, hand, 0).ok_or("a hand")?;
    let raises = |values: &[f64]| -> f64 {
        root.actions()
            .iter()
            .zip(values)
            .filter(|(action, _)| action.is_raise())
            .map(|(_, value)| value)
            .sum()
    };
    assert!(raises(choice.frequencies()) > raises(&frequencies));
    let total: f64 = choice.frequencies().iter().sum();
    assert!((total - 1.0).abs() < 1e-12);
    Ok(())
}

#[test]
fn the_player_plays_a_decision_of_a_multiway_tree() -> TestResult {
    // Three players with 15 big blinds on a small sample of deals.
    let tree = PreflopTree::build(&PreflopConfig::new(3, 1_500, 50, 100)?)?;
    let options = MultiwayOptions::new()
        .with_deals(1_500)
        .with_target(0.0)
        .with_max_iterations(30);
    let solution = solve_multiway(&tree, &EquityModel::new(), &options)?;
    let root = solution.decision(0).ok_or("the root is a decision")?;
    let player = Player::new(2);
    // Aces never fold. Every action that is chosen has a frequency.
    let aces = hand_of("AA".parse()?)?;
    let worst = hand_of("72o".parse()?)?;
    for deal in 0..50 {
        let choice = player.act_preflop(root, 0, aces, deal).ok_or("a hand")?;
        assert_ne!(choice.action(), PreflopAction::Fold);
        let choice = player.act_preflop(root, 0, worst, deal).ok_or("a hand")?;
        assert!(choice.frequencies()[choice.index()] > 0.0);
        assert_eq!(choice.actions().len(), root.actions().len());
    }
    Ok(())
}
