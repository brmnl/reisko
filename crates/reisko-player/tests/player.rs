//! Tests of the strategy player against a pack that the tests write from a
//! solve.

// The helper of the study crate solves a small job and writes its pack.
#[path = "../../reisko-study/tests/common/mod.rs"]
mod common;

use common::{TestResult, shared};
use proptest::prelude::*;
use reisko_cards::Card;
use reisko_player::{Played, Player, Profile};
use reisko_reader::PackReader;
use reisko_study::{Evaluated, Library, NotCovered, ReferenceKind, Spot, pseudo_harmonic};
use reisko_tree::Action;

use Action::{AllIn, Bet, Call, Check, Fold, Raise};

fn open() -> Result<Library, Box<dyn std::error::Error>> {
    let written = shared("player")?;
    Ok(Library::new(PackReader::open(&written.path)?)?)
}

fn cards<const N: usize>(names: [&str; N]) -> Result<[Card; N], Box<dyn std::error::Error>> {
    let mut cards = [Card::from_id(0).ok_or("a card")?; N];
    for (card, name) in cards.iter_mut().zip(names) {
        *card = name.parse()?;
    }
    Ok(cards)
}

fn king_high() -> Result<[Card; 3], Box<dyn std::error::Error>> {
    cards(["Ks", "7d", "4c"])
}

/// A hand, the line of its decision and its frequencies there.
type Mixed = ([Card; 2], Vec<Action>, Vec<f64>);

/// Returns the hand of a range and the decision with the most mixed
/// strategy: the smallest largest frequency.
fn most_mixed(library: &Library, flop: [Card; 3]) -> Result<Mixed, Box<dyn std::error::Error>> {
    let mut best: Option<Mixed> = None;
    for point in library.decisions() {
        for (hand, _) in library.job().range(point.player()).iter() {
            let spot = Spot::new(flop, hand).after(point.line());
            let Ok(Evaluated::Covered(evaluation)) = library.evaluate(&spot) else {
                continue;
            };
            let frequencies: Vec<f64> = evaluation
                .actions()
                .iter()
                .map(reisko_study::ActionResult::frequency)
                .collect();
            let largest = frequencies.iter().copied().fold(0.0, f64::max);
            let current = best.as_ref().map_or(2.0, |(_, _, found)| {
                found.iter().copied().fold(0.0, f64::max)
            });
            if largest < current {
                best = Some((hand, point.line().to_vec(), frequencies));
            }
        }
    }
    best.ok_or_else(|| "a covered spot".into())
}

#[test]
fn the_player_draws_actions_with_the_stored_frequencies() -> TestResult {
    let library = open()?;
    let flop = king_high()?;
    let (hand, line, frequencies) = most_mixed(&library, flop)?;
    // The spot is mixed: no action is taken more than 90 percent.
    assert!(
        frequencies.iter().all(|frequency| *frequency < 0.9),
        "{frequencies:?}"
    );
    let player = Player::new(11);
    assert_eq!(
        (player.seed(), player.profile()),
        (11, Profile::reference())
    );
    let deals = 4_000u32;
    let mut counts = vec![0u32; frequencies.len()];
    for deal in 0..deals {
        let Played::Chosen(choice) = player.act(&library, flop, hand, &line, u64::from(deal))?
        else {
            return Err("the spot is covered".into());
        };
        // The reference profile draws from the stored frequencies.
        assert_eq!(choice.frequencies(), &frequencies[..]);
        assert_eq!(choice.reference(), &frequencies[..]);
        // A decision of the flop is that of the stored solution.
        assert_eq!(choice.reference_kind(), ReferenceKind::Stored);
        assert_eq!(choice.line(), &line[..]);
        assert_eq!(choice.mapped(), []);
        assert_eq!(choice.action(), choice.actions()[choice.index()]);
        assert!(frequencies[choice.index()] > 0.0);
        counts[choice.index()] += 1;
        // The same deal gives the same action.
        if deal < 20 {
            let again = player.act(&library, flop, hand, &line, u64::from(deal))?;
            assert_eq!(again, Played::Chosen(choice));
        }
    }
    // Every count is within four standard deviations of its mean.
    for (count, frequency) in counts.iter().zip(&frequencies) {
        let mean = f64::from(deals) * frequency;
        let deviation = (f64::from(deals) * frequency * (1.0 - frequency)).sqrt();
        assert!(
            (f64::from(*count) - mean).abs() <= 4.0 * deviation + 1.0,
            "{counts:?} {frequencies:?}"
        );
    }
    // Another seed plays other actions in the same deals.
    let other = Player::new(12);
    let differs = (0..200u64).any(|deal| {
        let first = player.act(&library, flop, hand, &line, deal).ok();
        let second = other.act(&library, flop, hand, &line, deal).ok();
        first != second
    });
    assert!(differs);
    Ok(())
}

#[test]
fn a_size_outside_the_tree_is_mapped_at_random_and_stays_mapped() -> TestResult {
    let library = open()?;
    let flop = king_high()?;
    let queens = cards(["Qh", "Qd"])?;
    let aces = cards(["Ah", "Ad"])?;
    let player = Player::new(5);
    // The tree has bets of 33 and 100 into the pot of 100. A bet of 50
    // becomes the bet of 33 with the probability of the mapping.
    let mapping = pseudo_harmonic(100, &[33, 100, 400], 50).ok_or("sizes")?;
    let expected = mapping.smaller_probability();
    assert!((expected - 0.5 * 1.33 / (0.67 * 1.5)).abs() < 1e-9);
    let deals = 3_000u32;
    let mut smaller = 0u32;
    for deal in 0..deals {
        let deal = u64::from(deal);
        let Played::Chosen(choice) = player.act(&library, flop, queens, &[Bet(50)], deal)? else {
            return Err("the spot is covered".into());
        };
        let [mapped] = choice.mapped() else {
            return Err("one mapped size".into());
        };
        assert_eq!((mapped.place(), mapped.played()), (0, Bet(50)));
        assert!(mapped.used() == Bet(33) || mapped.used() == Bet(100));
        assert_eq!(choice.line(), [mapped.used()]);
        if mapped.used() == Bet(33) {
            smaller += 1;
        }
        // The player in position faces the size of the tree.
        assert_eq!(choice.actions()[0], Fold);
        // When the line grows, the bet stays what it was mapped to. The
        // player out of position bet 50 and is raised all-in.
        if deal < 50 {
            let later = player.act(&library, flop, aces, &[Bet(50), AllIn(400)], deal)?;
            let later = later.chosen().ok_or("the later spot is covered")?;
            assert_eq!(later.line()[0], mapped.used());
            assert_eq!(later.mapped(), [*mapped]);
            assert_eq!(later.actions(), [Fold, Call]);
        }
    }
    let mean = f64::from(deals) * expected;
    let deviation = (f64::from(deals) * expected * (1.0 - expected)).sqrt();
    assert!(
        (f64::from(smaller) - mean).abs() <= 4.0 * deviation,
        "{smaller} of {deals}"
    );

    // Sizes of the tree and sizes outside all sizes are not random: a bet
    // of all chips is the all-in, and a bet above it too.
    for (played, used, count) in [
        (Bet(33), Bet(33), 0),
        (Bet(400), AllIn(400), 0),
        (Bet(900), AllIn(400), 1),
        (Bet(5), Bet(33), 1),
    ] {
        for deal in 0..20 {
            let choice = player.act(&library, flop, queens, &[played], deal)?;
            let choice = choice.chosen().ok_or("the spot is covered")?;
            assert_eq!(choice.line(), [used]);
            assert_eq!(choice.mapped().len(), count);
        }
    }
    // A raise is mapped by the chips it is to: the tree has the raise to
    // 199 and the all-in of 400 after a check and a bet of 33.
    let choice = player.act(&library, flop, queens, &[Check, Bet(33), Raise(150)], 1)?;
    let choice = choice.chosen().ok_or("the spot is covered")?;
    assert_eq!(choice.line(), [Check, Bet(33), Raise(199)]);
    Ok(())
}

#[test]
fn profiles_shift_the_frequencies_as_documented() -> TestResult {
    let library = open()?;
    let flop = king_high()?;
    let mut compared = 0;
    for point in library.decisions() {
        for (hand, _) in library.job().range(point.player()).iter() {
            // A hand with a card of the flop cannot be held.
            if hand.iter().any(|card| flop.contains(card)) {
                continue;
            }
            let line = point.line();
            let Played::Chosen(reference) = Player::new(1).act(&library, flop, hand, line, 3)?
            else {
                continue;
            };
            let share = |frequencies: &[f64], wanted: fn(&Action) -> bool| -> f64 {
                reference
                    .actions()
                    .iter()
                    .zip(frequencies)
                    .filter(|(action, _)| wanted(action))
                    .map(|(_, frequency)| frequency)
                    .sum()
            };
            let folds = |action: &Action| *action == Fold;
            let attacks = |action: &Action| matches!(action, Bet(_) | Raise(_) | AllIn(_));
            let with = |profile: Profile| -> Result<Vec<f64>, Box<dyn std::error::Error>> {
                let played = Player::new(1)
                    .with_profile(profile)
                    .act(&library, flop, hand, line, 3)?;
                let choice = played.chosen().ok_or("the spot is covered")?;
                assert_eq!(choice.reference(), reference.frequencies());
                let total: f64 = choice.frequencies().iter().sum();
                assert!((total - 1.0).abs() < 1e-9);
                // A profile never adds an action.
                for (adjusted, stored) in choice.frequencies().iter().zip(reference.frequencies()) {
                    assert!(*stored > 0.0 || *adjusted == 0.0);
                }
                assert!(choice.frequencies()[choice.index()] > 0.0);
                Ok(choice.frequencies().to_vec())
            };
            let stored = reference.frequencies();
            assert!(share(&with(Profile::tight())?, folds) >= share(stored, folds) - 1e-12);
            assert!(share(&with(Profile::loose())?, folds) <= share(stored, folds) + 1e-12);
            assert!(
                share(&with(Profile::aggressive())?, attacks) >= share(stored, attacks) - 1e-12
            );
            assert!(share(&with(Profile::passive())?, attacks) <= share(stored, attacks) + 1e-12);
            assert!(share(&with(Profile::honest())?, attacks) <= share(stored, attacks) + 1e-12);
            compared += 1;
        }
    }
    assert!(compared > 100, "{compared}");
    Ok(())
}

#[test]
fn spots_outside_the_pack_are_not_covered() -> TestResult {
    let library = open()?;
    let flop = king_high()?;
    let aces = cards(["Ah", "Ad"])?;
    let queens = cards(["Qh", "Qd"])?;
    let player = Player::new(1);
    let reason = |flop: [Card; 3],
                  hand: [Card; 2],
                  line: &[Action]|
     -> Result<NotCovered, Box<dyn std::error::Error>> {
        match player.act(&library, flop, hand, line, 0)? {
            Played::NotCovered(reason) => Ok(reason),
            Played::Chosen(_) => Err("the spot is covered".into()),
        }
    };
    assert_eq!(
        reason(cards(["Qs", "7d", "2c"])?, aces, &[])?,
        NotCovered::Flop
    );
    assert_eq!(reason(flop, queens, &[])?, NotCovered::Hand);
    assert_eq!(reason(flop, aces, &[Call])?, NotCovered::Line(0));
    assert_eq!(
        reason(flop, aces, &[Check, Check])?,
        NotCovered::AfterTheFlop
    );
    assert_eq!(
        reason(flop, aces, &[Bet(33), Fold, Check])?,
        NotCovered::AfterTheFlop
    );
    // A raise where the tree has only a fold and a call.
    assert_eq!(
        reason(flop, aces, &[AllIn(400), Raise(900)])?,
        NotCovered::Line(1)
    );
    assert_eq!(player.act(&library, flop, queens, &[], 0)?.chosen(), None);
    // A hand with a card of the flop is an error.
    assert!(
        player
            .act(&library, flop, cards(["Ks", "Ad"])?, &[], 0)
            .is_err()
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_choice_is_reproducible_and_drawn_from_its_frequencies(
        seed in any::<u64>(),
        deal in any::<u64>(),
        decision in 0usize..14,
        hand in 0usize..64,
        fold in 0.0f64..3.0,
        aggression in 0.0f64..3.0,
        bluff in 0.0f64..3.0,
        bet in 1u32..600,
    ) {
        let fail = |error: &dyn std::fmt::Display| TestCaseError::fail(error.to_string());
        let library = open().map_err(|error| fail(&error))?;
        let flop = library.job().flops()[1];
        let point = &library.decisions()[decision];
        let hands: Vec<_> = library.job().range(point.player()).iter().map(|(hand, _)| hand).collect();
        let hand = hands[hand % hands.len()];
        prop_assume!(!hand.iter().any(|card| flop.contains(card)));
        let profile = Profile::new(fold, aggression, bluff).map_err(|error| fail(&error))?;
        let player = Player::new(seed).with_profile(profile);
        let played = player.act(&library, flop, hand, point.line(), deal).map_err(|error| fail(&error))?;
        let again = player.act(&library, flop, hand, point.line(), deal).map_err(|error| fail(&error))?;
        prop_assert_eq!(&again, &played);
        let Played::Chosen(choice) = played else {
            return Err(TestCaseError::fail("a hand of the range is covered"));
        };
        let total: f64 = choice.frequencies().iter().sum();
        prop_assert!((total - 1.0).abs() < 1e-9);
        prop_assert!(choice.frequencies()[choice.index()] > 0.0);
        prop_assert!(choice.reference()[choice.index()] > 0.0);
        prop_assert_eq!(choice.actions(), point.actions());

        // A bet of any size at the start of the flop is followed by an
        // action of the tree with a size.
        let hands: Vec<_> = library.job().range(reisko_tree::Position::InPosition).iter().map(|(hand, _)| hand).collect();
        let facing = hands[usize::try_from(seed % 64).unwrap_or(0) % hands.len()];
        prop_assume!(!facing.iter().any(|card| flop.contains(card)));
        let played = player.act(&library, flop, facing, &[Bet(bet)], deal).map_err(|error| fail(&error))?;
        let choice = played.chosen().ok_or_else(|| TestCaseError::fail("the bet is followed"))?;
        prop_assert!(matches!(choice.line()[0], Bet(_) | AllIn(_)));
        prop_assert!(choice.mapped().len() <= 1);
    }
}
