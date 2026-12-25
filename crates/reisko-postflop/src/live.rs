use std::fmt;

use reisko_cards::Card;
use reisko_tree::{Action, Position};

use crate::SolveOptions;

/// The identity of a live solve: everything that decides its result.
///
/// A live solve re-solves the game below a node of a stored solution. Its
/// result depends only on the stored data, the place in the game, the player
/// it is for and the stopping rules. Two solves with the same key give the
/// same result on every machine, so an application can keep results under
/// the key and reuse them.
///
/// The key has a text form, which [`fmt::Display`] writes. The form is
/// stable: it is part of what applications store. Its last part states
/// when the exploitability is checked: `predicted` for the predicted checks
/// of the default options, or the number of iterations of a fixed interval.
///
/// A solve that was stopped by the caller, for example by a time limit,
/// depends on when it was stopped. Keep such a result only together with
/// the number of iterations it ran.
///
/// # Examples
///
/// ```
/// use reisko_cards::Card;
/// use reisko_postflop::{LiveKey, SolveOptions};
/// use reisko_tree::{Action, Position};
///
/// let key = LiveKey::new(
///     "btn-vs-bb-100bb@3f9a",
///     &Card::parse_list("Ks 7d 4c 2s")?,
///     &[Action::Check, Action::Bet(75), Action::Call],
///     Position::InPosition,
///     &SolveOptions::new().with_target(0.005).with_max_iterations(200),
/// );
/// assert_eq!(
///     key.to_string(),
///     "v1;btn-vs-bb-100bb@3f9a;Ks7d4c2s;check/bet 75/call;IP;0.005;200;predicted",
/// );
/// # Ok::<(), reisko_cards::ParseCardError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LiveKey(String);

impl LiveKey {
    /// Creates the key of a live solve.
    ///
    /// - `library` names the stored data and its version, for example the
    ///   name of a pack with the hash of its content. A semicolon in it is
    ///   replaced by a comma. The key holds nothing else about how the
    ///   solve is set up. An application that varies the bet sizes of the
    ///   solve, the storage mode, the discount or the use of suit symmetry
    ///   puts them into this name, or two different results share a key.
    /// - `board` holds all board cards at the start of the solve, in the
    ///   order they were dealt.
    /// - `line` holds the actions from the start of the stored solution to
    ///   the start of the solve.
    /// - `player` is the player the solve is for.
    /// - `options` are the stopping rules.
    #[must_use]
    pub fn new(
        library: &str,
        board: &[Card],
        line: &[Action],
        player: Position,
        options: &SolveOptions,
    ) -> LiveKey {
        let board: String = board.iter().map(ToString::to_string).collect();
        let line: Vec<String> = line.iter().map(ToString::to_string).collect();
        // The two schedules of the checks can end a solve at different
        // iterations, so they have different keys.
        let checks = if options.predicts_checks() {
            "predicted".to_owned()
        } else {
            options.check_interval().to_string()
        };
        LiveKey(format!(
            "v1;{};{board};{};{player};{};{};{checks}",
            library.replace(';', ","),
            line.join("/"),
            options.target(),
            options.max_iterations(),
        ))
    }

    /// Returns the text form of the key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LiveKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
