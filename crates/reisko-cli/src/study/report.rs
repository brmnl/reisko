//! The command `report`: a decision across the flops of a pack.

use reisko_cards::Rank;
use reisko_study::{FlopType, Report, Reported, SuitPattern, Totals};
use reisko_tree::NodeId;
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::ReportArgs;
use crate::error::CliError;
use crate::packs::{Move, line, player_name};
use crate::study::{Reason, cards, failed, flop_line, line_words, moves, open, table};
use crate::work::shown;

/// The result of `report`.
#[derive(Debug, Serialize)]
pub(crate) struct ReportOutput {
    schema: u32,
    kind: &'static str,
    pack: String,
    line: Vec<Move>,
    covered: bool,
    /// `None` for a decision that is covered.
    not_covered: Option<Reason>,
    /// `None` for a decision that is not covered.
    report: Option<View>,
}

/// The report of a decision.
#[derive(Debug, Serialize)]
struct View {
    node: NodeId,
    player: &'static str,
    pot: u32,
    actions: Vec<Move>,
    total: Sums,
    by_type: Vec<TypeRow>,
    /// `None` unless the flops were asked for.
    flops: Option<Vec<FlopRow>>,
}

/// The frequencies and the mean value over a set of flops.
#[derive(Debug, Serialize)]
struct Sums {
    /// The number of flops of the pack in the set.
    flops: usize,
    /// The number of actual flops that they stand for.
    stands_for: u64,
    weight: f64,
    /// `None` if no hand has a weight.
    frequencies: Option<Vec<f64>>,
    mean_value: Option<f64>,
}

/// The flops that share one property.
#[derive(Debug, Serialize)]
struct TypeRow {
    /// `paired`, `suits`, `connected` or `high_card`.
    feature: &'static str,
    value: String,
    #[serde(flatten)]
    sums: Sums,
}

/// One flop of the pack.
#[derive(Debug, Serialize)]
struct FlopRow {
    flop: String,
    paired: bool,
    suits: &'static str,
    connected: bool,
    high_card: String,
    #[serde(flatten)]
    sums: Sums,
}

/// Returns the name of a suit pattern.
const fn suits_name(suits: SuitPattern) -> &'static str {
    match suits {
        SuitPattern::Rainbow => "rainbow",
        SuitPattern::TwoTone => "two_tone",
        SuitPattern::Monotone => "monotone",
    }
}

/// Returns sums of the library as the result writes them.
fn sums(totals: &Totals, flops: usize, stands_for: u64) -> Sums {
    let frequencies = (0..totals.taken().len())
        .map(|action| totals.frequency(action))
        .collect();
    Sums {
        flops,
        stands_for,
        weight: totals.weight(),
        frequencies,
        mean_value: totals.mean_value(),
    }
}

/// Returns the sums over the flops of a report whose type a condition
/// accepts.
fn over(report: &Report, accepts: &dyn Fn(&FlopType) -> bool) -> Sums {
    let lines = report
        .flops()
        .iter()
        .filter(|line| accepts(&line.flop_type()));
    let (flops, stands_for) = lines.fold((0, 0), |(flops, stands_for), line| {
        (flops + 1, stands_for + u64::from(line.stands_for()))
    });
    sums(&report.over(accepts), flops, stands_for)
}

/// Reports a decision across the flops of a pack.
pub(crate) fn report(args: &ReportArgs) -> Result<ReportOutput, CliError> {
    let library = open(&args.pack)?;
    let walked = flop_line(&library, &args.pack, args.line.as_ref())?;
    let reported = library
        .report(&walked.actions)
        .map_err(|error| failed(&args.pack, &error))?;
    let (report, not_covered) = match reported {
        Reported::Covered(found) => (Some(view(&found, args.flops)), None),
        Reported::NotCovered(reason) => (None, Some(Reason::from(reason))),
    };
    Ok(ReportOutput {
        schema: SCHEMA,
        kind: "decision_report",
        pack: shown(&args.pack),
        line: moves(&walked.actions),
        covered: report.is_some(),
        not_covered,
        report,
    })
}

/// Returns a report of the library as the result writes it.
fn view(found: &Report, with_flops: bool) -> View {
    let yes_no = |yes: bool| String::from(if yes { "yes" } else { "no" });
    let mut by_type = Vec::new();
    let mut add = |feature: &'static str, value: String, accepts: &dyn Fn(&FlopType) -> bool| {
        let sums = over(found, accepts);
        // A property that no flop of the pack has is left out.
        if sums.flops > 0 {
            by_type.push(TypeRow {
                feature,
                value,
                sums,
            });
        }
    };
    for paired in [true, false] {
        add("paired", yes_no(paired), &|flop| flop.is_paired() == paired);
    }
    for suits in [
        SuitPattern::Rainbow,
        SuitPattern::TwoTone,
        SuitPattern::Monotone,
    ] {
        add("suits", suits_name(suits).to_owned(), &|flop| {
            flop.suits() == suits
        });
    }
    for connected in [true, false] {
        add("connected", yes_no(connected), &|flop| {
            flop.is_connected() == connected
        });
    }
    for rank in Rank::ALL.into_iter().rev() {
        add("high_card", rank.to_string(), &|flop| {
            flop.high_card() == rank
        });
    }
    let flops = with_flops.then(|| {
        found
            .flops()
            .iter()
            .map(|line| {
                let flop_type = line.flop_type();
                FlopRow {
                    flop: cards(&line.flop()),
                    paired: flop_type.is_paired(),
                    suits: suits_name(flop_type.suits()),
                    connected: flop_type.is_connected(),
                    high_card: flop_type.high_card().to_string(),
                    sums: sums(line.totals(), 1, u64::from(line.stands_for())),
                }
            })
            .collect()
    });
    View {
        node: found.node(),
        player: player_name(found.player()),
        pot: found.pot(),
        actions: moves(found.actions()),
        total: over(found, &|_| true),
        by_type,
        flops,
    }
}

impl ReportOutput {
    /// Writes the result as text.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("pack: {}", self.pack));
        line(&mut text, format_args!("line {}", line_words(&self.line)));
        if let Some(reason) = &self.not_covered {
            text.push_str(&reason.line());
        }
        if let Some(view) = &self.report {
            view.write(&mut text);
        }
        text
    }
}

impl View {
    fn write(&self, text: &mut String) {
        line(
            text,
            format_args!("node {}: {} acts, pot {}", self.node, self.player, self.pot),
        );
        line(
            text,
            format_args!("frequencies of the actions and the mean value in chips"),
        );
        let cells = |name: String, sums: &Sums| {
            let mut cells = vec![name, sums.flops.to_string(), sums.stands_for.to_string()];
            match &sums.frequencies {
                Some(frequencies) => {
                    cells.extend(
                        frequencies
                            .iter()
                            .map(|frequency| format!("{frequency:.4}")),
                    );
                }
                None => cells.extend(self.actions.iter().map(|_| String::from("-"))),
            }
            cells.push(
                sums.mean_value
                    .map_or_else(|| String::from("-"), |value| format!("{value:.3}")),
            );
            cells
        };
        let mut head = vec![
            String::from("flops"),
            String::from("in pack"),
            String::from("stand for"),
        ];
        head.extend(self.actions.iter().map(Move::text));
        head.push(String::from("value"));
        let mut rows = vec![head, cells(String::from("all"), &self.total)];
        for row in &self.by_type {
            rows.push(cells(format!("{} {}", row.feature, row.value), &row.sums));
        }
        if let Some(flops) = &self.flops {
            for row in flops {
                rows.push(cells(row.flop.clone(), &row.sums));
            }
        }
        text.push_str(&table(&rows));
    }
}
