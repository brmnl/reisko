//! Small games with known solutions.
//!
//! They serve as examples of the [`Game`](crate::Game) trait and as
//! references that the solver is validated against.

mod half_street;
mod kuhn;
mod leduc;

pub use half_street::{HalfStreet, HalfStreetState};
pub use kuhn::{KuhnPoker, KuhnState};
pub use leduc::{LeducHoldem, LeducState};
