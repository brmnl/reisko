//! Small games with known solutions.
//!
//! They serve as examples of the [`Game`](crate::Game) trait and as
//! references that the solver is validated against.

mod kuhn;

pub use kuhn::{KuhnPoker, KuhnState};
