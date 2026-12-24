//! The strategy player of the Reisko GTO Solver.
//!
//! A [`Player`] chooses actions for a seat from a stored solution: at a
//! decision of a flop it draws an action with the frequencies that the
//! stored strategy has for the hand of the seat. A [`Profile`] changes the
//! frequencies in a documented way, for opponents with a recognizable
//! style.
//!
//! The player is for training and study tools. It connects to nothing: it
//! takes a spot and returns an action.
//!
//! # Randomness
//!
//! A choice depends on the seed of the player, on the number of the deal
//! and on the place in the line of actions, and on nothing else. The same
//! input gives the same action on every machine, and the player keeps no
//! state between calls.
//!
//! # Sizes outside the tree
//!
//! A bet or a raise in the line that the tree does not have is mapped to
//! one of the two sizes of the tree around it, at random with the
//! probabilities of the pseudo-harmonic mapping. See
//! [`pseudo_harmonic`](reisko_study::pseudo_harmonic). The draw belongs to
//! the place of the action in the line, so the mapping of an action stays
//! the same when the line grows.
//!
//! # What is covered
//!
//! - Before the flop: a decision of a solved preflop tree, with
//!   [`Player::act_preflop`].
//! - The flop: the decisions that a pack holds, with [`Player::act`].
//! - The turn and the river: a live solve of the study crate, with
//!   [`Player::act_later`]. [`Choice::reference_kind`] states whether the
//!   solve was a safe re-solve or a solve from the ranges.
//!
//! Elsewhere the result is [`Played::NotCovered`], with the reason of the
//! study functions.
//!
//! # Without a stored solution
//!
//! After the flop, a pot with three or more players has no solved
//! reference. [`Player::act_by_rules`] chooses an action there by a few
//! documented rules: the strength of the hand against random hands, the
//! price of a call, and the profile. Its result has a type of its own,
//! [`RuleChoice`], so that an application cannot take it for a solved
//! strategy.
//!
//! # Examples
//!
//! ```no_run
//! use reisko_player::{Played, Player, Profile};
//! use reisko_reader::PackReader;
//! use reisko_study::Library;
//! use reisko_tree::Action;
//!
//! let library = Library::new(PackReader::open("button-vs-big-blind.pack")?)?;
//! let flop = ["Ks".parse()?, "7d".parse()?, "4c".parse()?];
//! let hand = ["Ah".parse()?, "Kd".parse()?];
//!
//! // A tight player on the button, after a check of the big blind.
//! let player = Player::new(7).with_profile(Profile::tight());
//! let deal = 1;
//! if let Played::Chosen(choice) = player.act(&library, flop, hand, &[Action::Check], deal)? {
//!     println!("the player chooses {:?}", choice.action());
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod player;
mod profile;
mod rules;

pub use player::{Choice, Mapped, Played, Player, PreflopChoice};
pub use profile::{Profile, ProfileError};
pub use rules::{RuleAction, RuleChoice, RuleError, RuleSpot};
