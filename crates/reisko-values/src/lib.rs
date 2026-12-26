//! Position values for the Reisko GTO Solver.
//!
//! A solver stops at an edge and needs to know what the position beyond it
//! is worth: the preflop solver when a flop is reached, and solves that do
//! not go to the end of the hand. [`PositionValues`] is the one interface
//! that answers this. A solver depends on the interface only, so the source
//! of the values can change without a change to the solver.
//!
//! An [`Edge`] describes the position: the pot, the stack behind and the
//! range of every player who is left. The answer is an [`EdgeValues`]: the
//! value of every hand class for every player, with a [`ValueKind`] that
//! says whether the values were solved or come from a model.
//!
//! [`EquityModel`] is a deliberately simple implementation. It gives each
//! player the share of the pot that the hand wins at a showdown against the
//! ranges of the others, with a few named adjustments. For two players the
//! share is exact. For three or more players it is sampled with a seed, and
//! the documentation of the model states the sampling error. It is a model,
//! not a solution: it knows nothing of betting after the edge.
//!
//! The crate is pure: it does no I/O and reads no clock. Its only
//! randomness is the seeded sample of the model, so the same edge and
//! settings give the same values on every machine and on every thread. Its
//! only state that outlives a call is a table of boards for the sample,
//! which is built when it is first needed and never changes.
//!
//! # Examples
//!
//! ```
//! use reisko_ranges::HandClass;
//! use reisko_values::{Edge, EquityModel, PositionValues, ValueKind, class_index};
//!
//! // Two players reach a flop with a pot of 6 and 97 behind. The first
//! // holds aces or kings, the second holds queens or ace-king suited.
//! let mut first = vec![0.0; HandClass::COUNT];
//! let mut second = vec![0.0; HandClass::COUNT];
//! let class = |text: &str| -> Result<usize, reisko_ranges::ParseHandClassError> {
//!     Ok(class_index(text.parse()?))
//! };
//! first[class("AA")?] = 1.0;
//! first[class("KK")?] = 1.0;
//! second[class("QQ")?] = 1.0;
//! second[class("AKs")?] = 1.0;
//!
//! let edge = Edge::new(6.0, 97.0, &[&first, &second])?;
//! let values = EquityModel::new().values(&edge)?;
//! assert_eq!(values.kind(), ValueKind::Model);
//!
//! // Aces are worth more than half the pot against this range.
//! let aces = values.player(0).ok_or("the first player")?[class("AA")?];
//! assert!(aces > 3.0 && aces < 6.0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod edge;
mod model;
mod sampled;

pub use edge::{Edge, EdgeValues, PositionValues, ValueError, ValueKind, class_index};
pub use model::EquityModel;
