//! The commands `evaluate`, `range`, `report` and `sample`: the study
//! functions of `reisko-study` on a pack.
//!
//! The numbers and the rules of these commands are those of the library.
//! This module reads the arguments, calls the library and writes the result.

pub(crate) mod evaluate;
pub(crate) mod range;
pub(crate) mod report;
pub(crate) mod sample;

use std::path::Path;

use reisko_cards::{Card, Rank};
use reisko_reader::PackReader;
use reisko_study::{Library, NotCovered, StudyError};
use reisko_tree::Action;
use serde::Serialize;

use crate::error::CliError;
use crate::line::{LineArg, Walked, of_the_line, walk};
use crate::packs::{Move, rejected};

/// Opens a pack for the study functions.
pub(crate) fn open(path: &Path) -> Result<Library, CliError> {
    let reader = PackReader::open(path).map_err(|error| rejected(path, error.to_string()))?;
    Library::new(reader).map_err(|error| failed(path, &error))
}

/// Returns the error of a study function on a pack.
pub(crate) fn failed(path: &Path, error: &StudyError) -> CliError {
    rejected(path, error.to_string())
}

/// Turns the line of an argument into the actions of the flop, by walking
/// the betting tree of the job from the start of the flop.
pub(crate) fn flop_line(
    library: &Library,
    path: &Path,
    line: Option<&LineArg>,
) -> Result<Walked, CliError> {
    let steps = line.map_or(&[][..], |line| &line.0);
    walk(library.job().tree(), Some(0), steps, &of_the_line)
        .map_err(|reason| rejected(path, reason))
}

/// Why a spot or a decision is not covered, as a result states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Reason {
    /// A short name of the reason.
    #[serde(rename = "reason")]
    name: &'static str,
    /// The street of the line, for the reason `line`.
    street: Option<&'static str>,
    /// The place of the action in the line of that street, counted from 0.
    /// It is the number of actions of the line if the line stops too early.
    place: Option<usize>,
    /// The reason as a sentence.
    text: String,
}

impl From<NotCovered> for Reason {
    fn from(reason: NotCovered) -> Reason {
        let (name, place, text) = match reason {
            NotCovered::Flop => (
                "flop",
                None,
                String::from("the pack does not hold the flop"),
            ),
            NotCovered::Line(place) => (
                "line",
                Some(place),
                format!(
                    "the action {} of the line is not an action of the tree there",
                    place + 1
                ),
            ),
            NotCovered::AfterTheFlop => (
                "after_the_flop",
                None,
                String::from(
                    "the line leaves the flop, and the pack holds the decisions of the flop",
                ),
            ),
            NotCovered::Hand => (
                "hand",
                None,
                String::from("the hand is not in the range of the player to act"),
            ),
            NotCovered::Selected => (
                "selected",
                None,
                String::from("the selected action is not an action of the decision"),
            ),
            NotCovered::Unsupported => (
                "unsupported",
                None,
                String::from("the pack holds the decision in an encoding that is not read"),
            ),
            NotCovered::Unreached => (
                "unreached",
                None,
                String::from("no hand of a player comes to the end of the line of the flop"),
            ),
            NotCovered::UnreachedByOnePlayer => (
                "unreached_by_one_player",
                None,
                String::from(
                    "the stored strategy takes the line of the flop with one player and never \
                     with the other, so the pack holds no range of the other player; the \
                     stored strategy below such a line is not learned, so a safe re-solve of \
                     the one player would only hand it back",
                ),
            ),
            NotCovered::Ended => (
                "ended",
                None,
                String::from("the line ends the hand, or goes on where the solve has no decision"),
            ),
            NotCovered::River => (
                "river",
                None,
                String::from("the decision is on the river, and no river card was given"),
            ),
            // The library can name more reasons in a later version.
            _ => ("other", None, String::from("the spot is not covered")),
        };
        Reason {
            name,
            street: place.map(|_| "flop"),
            place,
            text,
        }
    }
}

impl Reason {
    /// Returns the reason `line` for a spot with lines on several streets:
    /// the action at a place of the line of a street is not an action of
    /// the tree. `length` is the number of actions of that line. At that
    /// place the line stops before the card of the next street is dealt.
    pub(crate) fn in_line(street: &'static str, place: usize, length: usize) -> Reason {
        let text = if place < length {
            format!(
                "the action {} of the line of the {street} is not an action of the tree there",
                place + 1
            )
        } else {
            let next = if street == "flop" { "turn" } else { "river" };
            format!("the line of the {street} does not lead to the {next}")
        };
        Reason {
            name: "line",
            street: Some(street),
            place: Some(place.min(length)),
            text,
        }
    }

    /// Writes the reason as a line of text.
    pub(crate) fn line(&self) -> String {
        format!("not covered: {}\n", self.text)
    }
}

/// Returns actions as a result names them.
pub(crate) fn moves(actions: &[Action]) -> Vec<Move> {
    actions.iter().map(|action| Move::from(*action)).collect()
}

/// Writes a line of actions as text: `check,bet:50`, or a hyphen for the
/// empty line.
pub(crate) fn line_words(moves: &[Move]) -> String {
    if moves.is_empty() {
        return String::from("-");
    }
    let texts: Vec<String> = moves.iter().map(Move::text).collect();
    texts.join(",")
}

/// Writes the cards of a flop or a hand without separators.
pub(crate) fn cards(cards: &[Card]) -> String {
    cards.iter().map(ToString::to_string).collect()
}

/// A single card of a command-line argument.
pub(crate) fn card(text: &str) -> Result<Card, String> {
    match Card::parse_list(text).map_err(|error| error.to_string())?[..] {
        [card] => Ok(card),
        _ => Err(String::from("expected one card, such as 2h")),
    }
}

/// Parses the size of a big blind in chips: a finite number of at least
/// 1. Chips are whole numbers, so no blind is smaller than one chip.
pub(crate) fn big_blind(text: &str) -> Result<f64, String> {
    match crate::parse::finite(text) {
        Ok(number) if number >= 1.0 => Ok(number),
        _ => Err(String::from("expected a number of chips of at least 1")),
    }
}

/// The lowest and the highest rank of a filter for the high card of a
/// flop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RankRange(pub(crate) Rank, pub(crate) Rank);

/// Parses one rank, such as `K`, or two ranks with a hyphen in either
/// order, such as `T-A`.
pub(crate) fn rank_range(text: &str) -> Result<RankRange, String> {
    let reason = || String::from("expected a rank, such as K, or two ranks, such as T-A");
    let rank = |text: &str| {
        let mut letters = text.trim().chars();
        match (letters.next(), letters.next()) {
            (Some(letter), None) => Rank::from_char(letter.to_ascii_uppercase()),
            _ => None,
        }
    };
    let (first, second) = text.split_once('-').unwrap_or((text, text));
    let (first, second) = (
        rank(first).ok_or_else(reason)?,
        rank(second).ok_or_else(reason)?,
    );
    Ok(RankRange(first.min(second), first.max(second)))
}

/// Pads the cells of a table: the first column to the left, the others to
/// the right, with two spaces between the columns.
pub(crate) fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(String::len)
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut text = String::new();
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(column, (cell, width))| {
                if column == 0 {
                    format!("{cell:<width$}")
                } else {
                    format!("{cell:>width$}")
                }
            })
            .collect();
        text.push_str(cells.join("  ").trim_end());
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_has_a_name_a_place_and_a_sentence() {
        let reason = Reason::from(NotCovered::Line(1));
        assert_eq!(
            (reason.name, reason.street, reason.place),
            ("line", Some("flop"), Some(1))
        );
        assert_eq!(Reason::from(NotCovered::Flop).street, None);
        let reason = Reason::in_line("turn", 0, 2);
        assert_eq!(
            reason.text,
            "the action 1 of the line of the turn is not an action of the tree there"
        );
        let reason = Reason::in_line("flop", 2, 2);
        assert_eq!((reason.street, reason.place), (Some("flop"), Some(2)));
        assert_eq!(
            reason.text,
            "the line of the flop does not lead to the turn"
        );
        let reason = Reason::in_line("turn", 1, 1);
        assert_eq!(
            reason.text,
            "the line of the turn does not lead to the river"
        );
        assert_eq!(
            Reason::from(NotCovered::Line(1)).line(),
            "not covered: the action 2 of the line is not an action of the tree there\n"
        );
        let names: Vec<&str> = [
            NotCovered::Flop,
            NotCovered::AfterTheFlop,
            NotCovered::Hand,
            NotCovered::Selected,
            NotCovered::Unsupported,
            NotCovered::Unreached,
            NotCovered::UnreachedByOnePlayer,
            NotCovered::Ended,
            NotCovered::River,
        ]
        .into_iter()
        .map(|reason| Reason::from(reason).name)
        .collect();
        assert_eq!(
            names,
            [
                "flop",
                "after_the_flop",
                "hand",
                "selected",
                "unsupported",
                "unreached",
                "unreached_by_one_player",
                "ended",
                "river"
            ]
        );
    }

    #[test]
    fn cards_and_ranks_are_parsed() {
        assert_eq!(card("2h").unwrap().to_string(), "2h");
        for text in ["", "2", "2h3h", "xx"] {
            assert!(card(text).is_err(), "{text}");
        }
        assert_eq!(big_blind("2.5").unwrap().to_bits(), 2.5_f64.to_bits());
        assert_eq!(big_blind("1").unwrap().to_bits(), 1.0_f64.to_bits());
        for text in ["0", "-1", "nan", "x", "0.99", "1e-320", "inf", "1e999"] {
            assert!(big_blind(text).is_err(), "{text}");
        }
        assert_eq!(rank_range("K").unwrap(), RankRange(Rank::King, Rank::King));
        assert_eq!(rank_range("t-a").unwrap(), RankRange(Rank::Ten, Rank::Ace));
        assert_eq!(rank_range("A-T").unwrap(), RankRange(Rank::Ten, Rank::Ace));
        for text in ["", "1", "KQ", "K-", "T-A-2"] {
            assert!(rank_range(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_table_is_padded_by_column() {
        let rows = vec![
            vec![String::from("action"), String::from("value")],
            vec![String::from("bet:50"), String::from("1.5")],
            vec![String::from("check"), String::from("-12.25")],
        ];
        assert_eq!(
            table(&rows),
            ["action   value", "bet:50     1.5", "check   -12.25", ""].join("\n")
        );
    }
}
