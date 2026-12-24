//! A game whose information sets hold a deep state and a shallow one.
//!
//! The best response of such a game cannot be computed by a function that
//! calls itself along the tree: the call for an information set has to wait
//! for the deep state while it starts again from the shallow one. The test
//! runs on a small stack to show that no computation nests with the shape
//! of the tree.

use reisko_cfr::{Discount, Game, GameTree, Limits, Player, Solver, StateKind};

/// A comb. Each tooth is a chance state with two outcomes. One leads through
/// `delay` chance states with a single outcome to a decision of the first
/// player, where the first action wins 1 and the second loses 1. The other
/// leads straight to a decision in the same information set, where the first
/// action goes on to the next tooth and the second ends the game with 0.
struct Comb {
    teeth: usize,
    delay: usize,
}

#[derive(Clone, Copy)]
enum Place {
    Tooth(usize),
    Delay(usize, usize),
    Deep(usize),
    Shallow(usize),
    End(f64),
}

impl Game for Comb {
    type State = Place;

    fn initial_state(&self) -> Place {
        Place::Tooth(0)
    }

    fn kind(&self, state: &Place) -> StateKind {
        match *state {
            Place::Tooth(tooth) if tooth == self.teeth => StateKind::Terminal { utility: 0.0 },
            Place::Tooth(_) => StateKind::Chance {
                probabilities: vec![0.5, 0.5],
            },
            Place::Delay(..) => StateKind::Chance {
                probabilities: vec![1.0],
            },
            Place::Deep(tooth) | Place::Shallow(tooth) => StateKind::Decision {
                player: Player::First,
                actions: 2,
                info_set: tooth.to_string(),
            },
            Place::End(utility) => StateKind::Terminal { utility },
        }
    }

    fn next_state(&self, state: &Place, index: usize) -> Place {
        match (*state, index) {
            (Place::Tooth(tooth), 0) => Place::Delay(tooth, self.delay),
            (Place::Tooth(tooth), _) => Place::Shallow(tooth),
            (Place::Delay(tooth, 1), _) => Place::Deep(tooth),
            (Place::Delay(tooth, left), _) => Place::Delay(tooth, left - 1),
            (Place::Deep(_), 0) => Place::End(1.0),
            (Place::Deep(_), _) => Place::End(-1.0),
            (Place::Shallow(tooth), 0) => Place::Tooth(tooth + 1),
            (Place::Shallow(_) | Place::End(_), _) => Place::End(0.0),
        }
    }
}

/// Builds the comb and returns the best response values of both players
/// against the uniform strategy, its exploitability, and the exploitability
/// after three iterations of the solver.
fn measure() -> Result<[f64; 4], reisko_cfr::CfrError> {
    let game = Comb {
        teeth: 249,
        delay: 497,
    };
    let tree = GameTree::build(&game, Limits::new())?;
    assert_eq!(tree.node_count(), 249 * 503 + 1);
    assert_eq!(tree.info_set_count(), 249);
    let uniform = tree.uniform_strategy();
    let first = tree.best_response_value(&uniform, Player::First)?;
    let second = tree.best_response_value(&uniform, Player::Second)?;
    let exploitability = tree.exploitability(&uniform)?;
    let mut solver = Solver::new(tree, Discount::dcfr());
    solver.run(3);
    Ok([first, second, exploitability, solver.exploitability()])
}

#[test]
fn a_best_response_does_not_nest_with_the_shape_of_the_tree() {
    // A stack of 256 KiB. A function that called itself once per state on
    // the way would need far more: the tree is 995 moves deep, and the
    // information sets would nest about 124,000 calls.
    let worker = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(measure)
        .unwrap();
    let [first, second, exploitability, solved] = worker.join().unwrap().unwrap();

    // The first player always takes the first action: a tooth is reached
    // with half the probability of the one before, and its deep state wins
    // 1 half of the time. The sum is 1 less 2 to the power of -249.
    assert!((first - 1.0).abs() < 1e-12, "{first}");
    // Against the uniform strategy the game is worth 0, and the second
    // player has no decision.
    assert!(second.abs() < 1e-12, "{second}");
    assert!((exploitability - 0.5).abs() < 1e-12, "{exploitability}");
    // Three iterations of the solver move toward the first action.
    assert!((0.0..0.4).contains(&solved), "{solved}");
}
