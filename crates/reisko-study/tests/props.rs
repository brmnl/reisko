//! Property tests of the evaluation of a decision on random spots.

mod common;

use common::shared;
use proptest::prelude::*;
use reisko_reader::PackReader;
use reisko_study::{Evaluated, Library, OffTree, Spot};
use reisko_tree::Action;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn an_evaluation_is_consistent(
        flop in 0usize..2,
        decision in 0usize..14,
        hand in 0usize..64,
        selected in 0usize..4,
        bet in 1u32..600,
        big_blind in 1u32..50,
    ) {
        let fail = |error: &dyn std::fmt::Display| TestCaseError::fail(error.to_string());
        let written = shared("props").map_err(|error| fail(&error))?;
        let reader = PackReader::open(&written.path).map_err(|error| fail(&error))?;
        let library = Library::new(reader).map_err(|error| fail(&error))?;
        let job = library.job();
        let point = &library.decisions()[decision];
        let hands: Vec<_> = job.range(point.player()).iter().map(|(hand, _)| hand).collect();
        let hand = hands[hand % hands.len()];
        let flop = job.flops()[flop];
        let selected = point.actions()[selected % point.actions().len()];
        let spot = Spot::new(flop, hand)
            .after(point.line())
            .selecting(selected)
            .with_big_blind(f64::from(big_blind));
        let evaluated = library.evaluate(&spot);
        // A hand that holds a card of the flop is an error.
        if hand.iter().any(|card| flop.contains(card)) {
            prop_assert!(evaluated.is_err());
            return Ok(());
        }
        let Ok(Evaluated::Covered(evaluation)) = evaluated else {
            return Err(TestCaseError::fail("a hand of the range is covered"));
        };
        let actions = evaluation.actions();
        prop_assert_eq!(actions.len(), point.actions().len());
        let total: f64 = actions.iter().map(reisko_study::ActionResult::frequency).sum();
        prop_assert!((total - 1.0).abs() < 1e-9);
        prop_assert!(actions.iter().all(|action| (0.0..=1.0).contains(&action.frequency())));
        // No action is worth more than the best one.
        let best = actions[evaluation.best()].value();
        prop_assert!(actions.iter().all(|action| action.value() <= best));
        // The value of the hand lies between the worst and the best action.
        let worst = actions.iter().map(reisko_study::ActionResult::value).fold(f64::INFINITY, f64::min);
        prop_assert!(evaluation.value() <= best + 1e-9 && evaluation.value() >= worst - 1e-9);
        // The loss of the selected action in its three units.
        let found = evaluation.selected().ok_or_else(|| TestCaseError::fail("a selected action"))?;
        let loss = found.loss();
        prop_assert!((loss.chips() - (best - actions[found.index()].value())).abs() < 1e-12);
        prop_assert!(loss.chips() >= 0.0);
        let in_big_blinds = loss.big_blinds().unwrap_or(f64::NAN);
        prop_assert!((in_big_blinds * f64::from(big_blind) - loss.chips()).abs() < 1e-9);
        prop_assert!((loss.pot_share() * f64::from(point.pot()) - loss.chips()).abs() < 1e-9);
        // The same spot gives the same result.
        prop_assert_eq!(library.evaluate(&spot).ok(), Some(Evaluated::Covered(evaluation.clone())));

        // A bet or a raise of any legal size is translated to an action of
        // the tree with a size, if the tree has one here, and the numbers
        // do not change. Facing a bet, the size is a raise above the call.
        let sized = |action: &Action| matches!(action, Action::Bet(_) | Action::Raise(_) | Action::AllIn(_));
        let played = if point.to_call() == 0 {
            Action::Bet(bet)
        } else {
            Action::Raise(point.to_call() + bet)
        };
        let translated = spot.clone().selecting(played).with_off_tree(OffTree::Translate);
        // A size that cannot be played here is never translated.
        let illegal = if point.to_call() == 0 {
            Action::Raise(bet)
        } else {
            Action::Bet(bet)
        };
        let refused = spot.clone().selecting(illegal).with_off_tree(OffTree::Translate);
        prop_assert!(matches!(library.evaluate(&refused), Ok(Evaluated::NotCovered(_))));
        match library.evaluate(&translated) {
            Ok(Evaluated::Covered(other)) => {
                prop_assert_eq!(other.actions(), evaluation.actions());
                let index = other.selected().map(|selected| selected.index());
                prop_assert!(index.is_some_and(|index| sized(&point.actions()[index])));
            }
            Ok(Evaluated::NotCovered(_)) => {
                prop_assert!(!point.actions().iter().any(sized));
            }
            Err(error) => return Err(fail(&error)),
        }
    }
}
