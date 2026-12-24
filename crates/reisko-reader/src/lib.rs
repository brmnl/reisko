//! Lookups in strategy packs of the Reisko GTO Solver.
//!
//! A pack is a file with the flop decisions of one situation, written by
//! `reisko-store`. This crate opens a pack and answers one question at a
//! time: how does a hand play at a decision on a flop, and what are its
//! actions worth? It is for applications that serve stored strategies and
//! do not need the solver.
//!
//! - [`PackReader::open`] checks the header, the index and the manifest of
//!   a pack and keeps the index in memory.
//! - [`PackReader::frequencies`] and [`PackReader::values`] look up one hand
//!   at one decision. They take the actual cards and map their suits to the
//!   canonical flop of the pack.
//! - [`PackReader::turn_values`] looks up what a hand is worth at the start
//!   of the turn after a line of the flop, for both players. A safe
//!   re-solve of the turn needs these values, and a pack holds them only if
//!   its job asked for them.
//! - A lookup reads one block from the file with a positioned read. A
//!   reader can be shared by any number of threads.
//! - A flop or a decision that the pack does not hold gives
//!   [`Lookup::NotCovered`]. The reader never returns a neighbor.
//!
//! The numbers in a pack are quantized. A decoded frequency or value is
//! within the error that `reisko_store::Precision` states for the block.
//!
//! This crate reads files and does nothing else: no network, no clock, no
//! randomness and no global state. It has no `unsafe` code.
//!
//! # Examples
//!
//! ```no_run
//! use reisko_cards::Card;
//! use reisko_reader::{Lookup, PackReader};
//!
//! let reader = PackReader::open("button-vs-big-blind.pack")?;
//! println!("solved with {}", reader.manifest().info().solver_version());
//!
//! // The first decision on the flop, for one hand.
//! let flop = Card::parse_list("Ks 7h 2d")?;
//! let hand = Card::parse_list("Ah Qh")?;
//! match reader.frequencies([flop[0], flop[1], flop[2]], 0, [hand[0], hand[1]])? {
//!     Lookup::Found(frequencies) => println!("{frequencies:?}"),
//!     Lookup::NotCovered => println!("the pack does not hold this decision"),
//!     Lookup::Unsupported => println!("the pack is newer than this reader"),
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod reader;
mod source;

pub use reader::{HandPlace, Lookup, PackReader, ReaderError};
