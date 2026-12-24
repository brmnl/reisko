//! The command `sample`: spots of a pack, drawn with a seed.

use reisko_study::{SampledSpot, SpotFilter};
use reisko_tree::{NodeId, Position};
use serde::Serialize;

use crate::SCHEMA;
use crate::cli::{PlayerArg, SampleArgs};
use crate::error::CliError;
use crate::line::{of_the_line, text as line_text, walk};
use crate::packs::{Move, line, percent, player_name, rejected};
use crate::study::{cards, failed, moves, open};
use crate::work::shown;

/// The result of `sample`.
#[derive(Debug, Serialize)]
pub(crate) struct SampleOutput {
    schema: u32,
    kind: &'static str,
    pack: String,
    seed: u64,
    /// The number of spots that were asked for.
    count: usize,
    spots: Vec<SpotView>,
}

/// A spot that was drawn.
#[derive(Debug, Serialize)]
struct SpotView {
    flop: String,
    hand: String,
    line: Vec<Move>,
    node: NodeId,
    /// `None` if the tree of the pack has no such decision.
    player: Option<&'static str>,
    /// The gap between the values of the two best actions as a share of
    /// the pot. `None` for a decision with one action.
    gap: Option<f64>,
    /// The spot as arguments of `evaluate`.
    arguments: String,
}

/// Draws spots from a pack.
pub(crate) fn sample(args: &SampleArgs) -> Result<SampleOutput, CliError> {
    let library = open(&args.pack)?;
    let mut filter = SpotFilter::new();
    if let Some(player) = args.position {
        filter = filter.with_position(match player {
            PlayerArg::Oop => Position::OutOfPosition,
            PlayerArg::Ip => Position::InPosition,
        });
    }
    if !args.line.is_empty() {
        let mut lines = Vec::with_capacity(args.line.len());
        for given in &args.line {
            let walked = walk(library.job().tree(), Some(0), &given.0, &of_the_line)
                .map_err(|reason| rejected(&args.pack, reason))?;
            // A line that leads to no decision of the pack would find no
            // spot. That is an error of the arguments, with its reason.
            if let Some(left) = walked.left {
                return Err(rejected(&args.pack, left.reason));
            }
            let decides = library
                .decisions()
                .iter()
                .any(|point| Some(point.node()) == walked.node);
            if !decides {
                let reason = format!(
                    "the line {} leads to no decision of the flop",
                    line_text(&walked.actions)
                );
                return Err(rejected(&args.pack, reason));
            }
            lines.push(walked.actions);
        }
        filter = filter.with_lines(&lines);
    }
    if let Some(paired) = args.paired {
        filter = filter.with_paired(paired);
    }
    if let Some(monotone) = args.monotone {
        filter = filter.with_monotone(monotone);
    }
    if let Some(connected) = args.connected {
        filter = filter.with_connected(connected);
    }
    if let Some(ranks) = args.high_card {
        filter = filter.with_high_card(ranks.0, ranks.1);
    }
    if args.min_gap.is_some() || args.max_gap.is_some() {
        filter = filter.with_gap(
            args.min_gap.unwrap_or(0.0),
            args.max_gap.unwrap_or(f64::INFINITY),
        );
    }
    let count = usize::try_from(args.count).unwrap_or(usize::MAX);
    let spots = library
        .sample(&filter, count, args.seed)
        .map_err(|error| failed(&args.pack, &error))?;
    let view = |sampled: &SampledSpot| {
        let spot = sampled.spot();
        let (flop, hand) = (cards(&spot.flop()), cards(&spot.hand()));
        let mut arguments = format!("--flop {flop} --hand {hand}");
        if !spot.line().is_empty() {
            arguments = format!("{arguments} --line {}", line_text(spot.line()));
        }
        SpotView {
            flop,
            hand,
            line: moves(spot.line()),
            node: sampled.node(),
            player: library
                .decisions()
                .iter()
                .find(|point| point.node() == sampled.node())
                .map(|point| player_name(point.player())),
            gap: sampled.gap(),
            arguments,
        }
    };
    Ok(SampleOutput {
        schema: SCHEMA,
        kind: "sample",
        pack: shown(&args.pack),
        seed: args.seed,
        count,
        spots: spots.iter().map(view).collect(),
    })
}

impl SampleOutput {
    /// Writes the spots as text: one line per spot with the arguments of
    /// `evaluate`, and the gap after a number sign.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        let width = self
            .spots
            .iter()
            .map(|spot| spot.arguments.len())
            .max()
            .unwrap_or(0);
        for spot in &self.spots {
            let gap = spot.gap.map_or_else(
                || String::from("one action"),
                |gap| format!("gap {} of the pot", percent(gap)),
            );
            line(
                &mut text,
                format_args!("{:<width$}  # {gap}", spot.arguments),
            );
        }
        if self.spots.len() < self.count {
            line(
                &mut text,
                format_args!("# {} of {} spots were found", self.spots.len(), self.count),
            );
        }
        text
    }
}
