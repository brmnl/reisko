//! The command `range`: the range of the player who acts at a decision.

use reisko_study::{Group, HandCategory, Made, PairKind, RangeView, StraightDraw, Viewed};
use reisko_tree::NodeId;
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::RangeArgs;
use crate::error::CliError;
use crate::packs::{Move, line, player_name};
use crate::study::{Reason, cards, failed, flop_line, line_words, moves, open, table};
use crate::work::shown;

/// The result of `range`.
#[derive(Debug, Serialize)]
pub(crate) struct RangeOutput {
    schema: u32,
    kind: &'static str,
    pack: String,
    flop: String,
    line: Vec<Move>,
    covered: bool,
    /// `None` for a decision that is covered.
    not_covered: Option<Reason>,
    /// `None` for a decision that is not covered.
    range: Option<View>,
}

/// The range at a decision.
#[derive(Debug, Serialize)]
struct View {
    node: NodeId,
    player: &'static str,
    pot: u32,
    actions: Vec<Move>,
    /// The sum of the weights of the hands at the decision.
    weight: f64,
    summary: Vec<SummaryRow>,
    classes: Vec<ClassRow>,
    /// `None` unless the hands were asked for.
    hands: Option<Vec<HandRow>>,
}

/// How the range takes an action.
#[derive(Debug, Serialize)]
struct SummaryRow {
    action: &'static str,
    amount: Option<u32>,
    frequency: f64,
    /// The shares of the three groups among the hands that take the action.
    made: f64,
    draw: f64,
    nothing: f64,
}

/// A hand class of the range.
#[derive(Debug, Serialize)]
struct ClassRow {
    class: String,
    hands: usize,
    weight: f64,
    frequencies: Vec<f64>,
    values: Vec<f64>,
}

/// A hand of the range.
#[derive(Debug, Serialize)]
struct HandRow {
    hand: String,
    weight: f64,
    group: &'static str,
    made: &'static str,
    flush_draw: bool,
    straight_draw: Option<&'static str>,
    frequencies: Vec<f64>,
    values: Vec<f64>,
}

/// Returns the name of a group.
const fn group_name(group: Group) -> &'static str {
    match group {
        Group::Made => "made",
        Group::Draw => "draw",
        Group::Nothing => "nothing",
    }
}

/// Returns the name of what a hand has made.
const fn made_name(made: Made) -> &'static str {
    match made {
        Made::Nothing => "nothing",
        Made::Pair(PairKind::Low) => "low_pair",
        Made::Pair(PairKind::Middle) => "middle_pair",
        Made::Pair(PairKind::Top) => "top_pair",
        Made::Pair(PairKind::Over) => "overpair",
        Made::TwoPair => "two_pair",
        Made::ThreeOfAKind => "three_of_a_kind",
        Made::Straight => "straight",
        Made::Flush => "flush",
        Made::FullHouse => "full_house",
        Made::FourOfAKind => "four_of_a_kind",
        Made::StraightFlush => "straight_flush",
    }
}

/// Returns the name of the draw to a straight of a hand.
fn straight_draw_name(category: HandCategory) -> Option<&'static str> {
    category.straight_draw().map(|draw| match draw {
        StraightDraw::Gutshot => "gutshot",
        StraightDraw::OpenEnded => "open_ended",
    })
}

/// Shows the range of the player who acts at a decision of a flop.
pub(crate) fn range(args: &RangeArgs) -> Result<RangeOutput, CliError> {
    let library = open(&args.pack)?;
    let walked = flop_line(&library, &args.pack, args.line.as_ref())?;
    let viewed = library
        .range_view(args.flop.0, &walked.actions)
        .map_err(|error| failed(&args.pack, &error))?;
    let (range, not_covered) = match viewed {
        Viewed::Covered(found) => (Some(view(&found, args.hands)), None),
        Viewed::NotCovered(reason) => (None, Some(Reason::from(reason))),
    };
    Ok(RangeOutput {
        schema: SCHEMA,
        kind: "range",
        pack: shown(&args.pack),
        flop: cards(&args.flop.0),
        line: moves(&walked.actions),
        covered: range.is_some(),
        not_covered,
        range,
    })
}

/// Returns a range view of the library as the result writes it.
fn view(found: &RangeView, with_hands: bool) -> View {
    let summary = found
        .summary()
        .iter()
        .map(|row| {
            let Move { action, amount } = Move::from(row.action());
            SummaryRow {
                action,
                amount,
                frequency: row.frequency(),
                made: row.share(Group::Made),
                draw: row.share(Group::Draw),
                nothing: row.share(Group::Nothing),
            }
        })
        .collect();
    let classes = found
        .classes()
        .iter()
        .map(|row| ClassRow {
            class: row.class().to_string(),
            hands: row.hands(),
            weight: row.weight(),
            frequencies: row.frequencies().to_vec(),
            values: row.values().to_vec(),
        })
        .collect();
    let hands = with_hands.then(|| {
        found
            .hands()
            .iter()
            .map(|row| HandRow {
                hand: cards(&row.hand()),
                weight: row.weight(),
                group: group_name(row.category().group()),
                made: made_name(row.category().made()),
                flush_draw: row.category().flush_draw(),
                straight_draw: straight_draw_name(row.category()),
                frequencies: row.frequencies().to_vec(),
                values: row.values().to_vec(),
            })
            .collect()
    });
    View {
        node: found.node(),
        player: player_name(found.player()),
        pot: found.pot(),
        actions: moves(found.actions()),
        weight: found.weight(),
        summary,
        classes,
        hands,
    }
}

impl RangeOutput {
    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("pack: {}", self.pack));
        line(
            &mut text,
            format_args!("flop {}, line {}", self.flop, line_words(&self.line)),
        );
        if let Some(reason) = &self.not_covered {
            text.push_str(&reason.line());
        }
        if let Some(view) = &self.range {
            view.write(&mut text);
        }
        text
    }
}

impl View {
    fn write(&self, text: &mut String) {
        line(
            text,
            format_args!(
                "node {}: {} acts, pot {}, weight of the range {:.3}",
                self.node, self.player, self.pot, self.weight
            ),
        );
        let names: Vec<String> = self.actions.iter().map(Move::text).collect();

        line(text, format_args!("how the range takes each action"));
        let mut rows = vec![
            ["action", "frequency", "made", "draw", "nothing"]
                .map(String::from)
                .to_vec(),
        ];
        for (row, name) in self.summary.iter().zip(&names) {
            rows.push(vec![
                name.clone(),
                format!("{:.4}", row.frequency),
                format!("{:.4}", row.made),
                format!("{:.4}", row.draw),
                format!("{:.4}", row.nothing),
            ]);
        }
        text.push_str(&table(&rows));

        // The frequencies of the actions, then their values in chips.
        let numbers = |frequencies: &[f64], values: &[f64]| {
            let mut cells: Vec<String> = frequencies
                .iter()
                .map(|frequency| format!("{frequency:.4}"))
                .collect();
            cells.push(String::from("|"));
            cells.extend(values.iter().map(|value| format!("{value:.3}")));
            cells
        };
        let heads = || {
            let mut cells = names.clone();
            cells.push(String::from("|"));
            cells.extend(names.iter().cloned());
            cells
        };
        line(
            text,
            format_args!("by hand class: frequencies of the actions | values in chips"),
        );
        let mut rows = vec![["class", "hands", "weight"].map(String::from).to_vec()];
        rows[0].extend(heads());
        for row in &self.classes {
            let mut cells = vec![
                row.class.clone(),
                row.hands.to_string(),
                format!("{:.3}", row.weight),
            ];
            cells.extend(numbers(&row.frequencies, &row.values));
            rows.push(cells);
        }
        text.push_str(&table(&rows));

        if let Some(hands) = &self.hands {
            line(
                text,
                format_args!("by hand: frequencies of the actions | values in chips"),
            );
            let mut rows = vec![
                ["hand", "weight", "group", "made", "draws"]
                    .map(String::from)
                    .to_vec(),
            ];
            rows[0].extend(heads());
            for row in hands {
                let draws = match (row.flush_draw, row.straight_draw) {
                    (true, Some(draw)) => format!("flush+{draw}"),
                    (true, None) => String::from("flush"),
                    (false, Some(draw)) => draw.to_owned(),
                    (false, None) => String::from("-"),
                };
                let mut cells = vec![
                    row.hand.clone(),
                    format!("{:.3}", row.weight),
                    row.group.to_owned(),
                    row.made.to_owned(),
                    draws,
                ];
                cells.extend(numbers(&row.frequencies, &row.values));
                rows.push(cells);
            }
            text.push_str(&table(&rows));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_have_names() {
        let flop = ["Ks", "7d", "4c"].map(|card| card.parse().unwrap());
        let category = |hand: [&str; 2]| {
            HandCategory::on_flop(flop, hand.map(|card| card.parse().unwrap())).unwrap()
        };
        let top = category(["Ah", "Kd"]);
        assert_eq!(
            (made_name(top.made()), group_name(top.group())),
            ("top_pair", "made")
        );
        assert_eq!(straight_draw_name(top), None);
        let draw = category(["6h", "5h"]);
        assert_eq!(
            (made_name(draw.made()), group_name(draw.group())),
            ("nothing", "draw")
        );
        assert_eq!(straight_draw_name(draw), Some("open_ended"));
        assert_eq!(made_name(category(["Ah", "Ad"]).made()), "overpair");
        assert_eq!(group_name(category(["Qh", "Jd"]).group()), "nothing");
    }
}
