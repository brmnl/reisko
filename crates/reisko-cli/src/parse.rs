//! Parsers for the values of command-line arguments.
//!
//! Each parser returns the reason as text when a value is rejected. The
//! command line adds the name of the argument and the rejected value.

use reisko_cards::Card;
use reisko_ranges::HandRange;
use reisko_tree::Street;

/// Parses a finite number. Minus zero, as `-0` gives it, is zero: no
/// result writes a number with a sign that says nothing.
pub(crate) fn finite(text: &str) -> Result<f64, String> {
    match text.trim().parse::<f64>() {
        // The sum of minus zero and zero is zero, and every other number
        // stays as it is.
        Ok(number) if number.is_finite() => Ok(number + 0.0),
        _ => Err(String::from("expected a finite number")),
    }
}

/// Parses a target exploitability: a finite number that is not negative.
pub(crate) fn target(text: &str) -> Result<f64, String> {
    match finite(text) {
        Ok(number) if number >= 0.0 => Ok(number),
        _ => Err(String::from("expected a number of at least 0")),
    }
}

/// The board of a postflop spot and the street that its length stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Board {
    /// The board cards in the order given.
    pub(crate) cards: Vec<Card>,
    /// The flop for three cards, the turn for four and the river for five.
    pub(crate) street: Street,
}

/// Parses a board of three, four or five different cards.
pub(crate) fn board(text: &str) -> Result<Board, String> {
    let cards = Card::parse_list(text).map_err(|error| error.to_string())?;
    let street = match cards.len() {
        3 => Street::Flop,
        4 => Street::Turn,
        5 => Street::River,
        count => {
            return Err(format!(
                "a board has 3 cards for a flop, 4 for a turn or 5 for a river, got {count}"
            ));
        }
    };
    let mut seen = 0u64;
    for card in &cards {
        if seen & card.mask() != 0 {
            return Err(format!("the card {card} is on the board twice"));
        }
        seen |= card.mask();
    }
    Ok(Board { cards, street })
}

/// A flop of three different cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FlopArg(pub(crate) [Card; 3]);

/// Parses a flop, such as `Ks7d4c`.
pub(crate) fn flop(text: &str) -> Result<FlopArg, String> {
    let cards = Card::parse_list(text).map_err(|error| error.to_string())?;
    let &[first, second, third] = cards.as_slice() else {
        return Err(String::from("a flop has three cards, such as Ks7d4c"));
    };
    if first == second || first == third || second == third {
        return Err(String::from("a flop has three different cards"));
    }
    Ok(FlopArg([first, second, third]))
}

/// A hand of two different cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HandArg(pub(crate) [Card; 2]);

/// Parses a hand, such as `AhQh`.
pub(crate) fn hand(text: &str) -> Result<HandArg, String> {
    let cards = Card::parse_list(text).map_err(|error| error.to_string())?;
    let &[first, second] = cards.as_slice() else {
        return Err(String::from("a hand has two cards, such as AhQh"));
    };
    if first == second {
        return Err(String::from("a hand has two different cards"));
    }
    Ok(HandArg([first, second]))
}

/// A range as it was written on the command line, with its hands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RangeArg {
    /// The notation as given.
    pub(crate) notation: String,
    /// The hands and weights that the notation stands for.
    pub(crate) range: HandRange,
}

/// Parses a range in range notation.
pub(crate) fn range(text: &str) -> Result<RangeArg, String> {
    let range: HandRange = text.parse().map_err(|error| format!("{error}"))?;
    Ok(RangeArg {
        notation: text.to_owned(),
        range,
    })
}

/// A low and a high number of iterations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IterationRange(pub(crate) [u64; 2]);

/// Parses two numbers of iterations separated by a comma, such as
/// `190,370`: at least 1, and the first not above the second.
pub(crate) fn iterations(text: &str) -> Result<IterationRange, String> {
    let reason = || String::from("expected two numbers of at least 1 as LOW,HIGH, such as 190,370");
    let (low, high) = text.split_once(',').ok_or_else(reason)?;
    let low: u64 = low.trim().parse().map_err(|_| reason())?;
    let high: u64 = high.trim().parse().map_err(|_| reason())?;
    if low == 0 || low > high {
        return Err(reason());
    }
    Ok(IterationRange([low, high]))
}

/// A list of bet or raise sizes as shares of the pot. It can be empty.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SizeList(pub(crate) Vec<f64>);

/// Parses a list of sizes separated by commas, such as `0.33,0.75`. The
/// word `none` stands for the empty list.
pub(crate) fn sizes(text: &str) -> Result<SizeList, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("none") {
        return Ok(SizeList(Vec::new()));
    }
    text.split(',')
        .map(|piece| match finite(piece) {
            Ok(size) if size > 0.0 => Ok(size),
            _ => Err(String::from(
                "expected sizes above 0 as shares of the pot, separated by commas, or `none`",
            )),
        })
        .collect::<Result<Vec<f64>, String>>()
        .map(SizeList)
}

/// Parses a number of bytes with an optional unit: `B`, `kB`, `MB` and `GB`
/// count in powers of 1,000, and `KiB`, `MiB` and `GiB` in powers of 1,024.
/// The units are accepted in either case.
pub(crate) fn memory(text: &str) -> Result<u64, String> {
    let reason =
        || String::from("expected a number of bytes with an optional unit, such as 512MiB or 2GB");
    let text = text.trim();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (number, unit) = text.split_at(digits);
    let number: u64 = number.parse().map_err(|_| reason())?;
    let factor: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "kb" => 1_000,
        "mb" => 1_000_000,
        "gb" => 1_000_000_000,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        _ => return Err(reason()),
    };
    number
        .checked_mul(factor)
        .ok_or_else(|| String::from("the number of bytes is too large"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_numbers_are_accepted_and_others_rejected() {
        assert_eq!(finite("0.5").unwrap().to_bits(), 0.5_f64.to_bits());
        assert_eq!(finite(" 10 ").unwrap().to_bits(), 10.0_f64.to_bits());
        assert_eq!(finite("-2").unwrap().to_bits(), (-2.0_f64).to_bits());
        // Minus zero is zero.
        for text in ["-0", "-0.0", "-0e5", "0", "+0"] {
            assert_eq!(finite(text).unwrap().to_bits(), 0.0_f64.to_bits(), "{text}");
        }
        assert_eq!(
            finite("-1e-300").unwrap().to_bits(),
            (-1e-300_f64).to_bits()
        );
        for text in ["", "x", "nan", "inf", "-inf", "1e999", "1,5"] {
            assert!(finite(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_target_is_not_negative() {
        assert_eq!(target("0").unwrap().to_bits(), 0.0_f64.to_bits());
        assert_eq!(target("0.003").unwrap().to_bits(), 0.003_f64.to_bits());
        for text in ["-0.1", "nan", "inf", "", "pot"] {
            assert!(target(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_length_of_a_board_gives_the_street() {
        assert_eq!(board("Ks 7d 4c").unwrap().street, Street::Flop);
        assert_eq!(board("Ks7d4c3h").unwrap().street, Street::Turn);
        let river = board("Ks,7d,4c,3h,2s").unwrap();
        assert_eq!(river.street, Street::River);
        assert_eq!(river.cards, Card::parse_list("Ks 7d 4c 3h 2s").unwrap());
    }

    #[test]
    fn invalid_boards_are_rejected() {
        for text in [
            "",
            "Ks",
            "Ks 7d",
            "Ks 7d 4c 3h 2s 2d",
            "Ks 7d 4x",
            "Ks 7d 4",
        ] {
            assert!(board(text).is_err(), "{text}");
        }
        let error = board("Ks 7d Ks").unwrap_err();
        assert!(error.contains("twice"), "{error}");
        let error = board("Ks 7d").unwrap_err();
        assert!(error.contains("got 2"), "{error}");
    }

    #[test]
    fn flops_and_hands_have_different_cards() {
        let cards = Card::parse_list("Ks 7d 4c").unwrap();
        assert_eq!(flop("Ks7d4c"), Ok(FlopArg([cards[0], cards[1], cards[2]])));
        assert_eq!(
            flop(" Ks 7d, 4c "),
            Ok(FlopArg([cards[0], cards[1], cards[2]]))
        );
        for text in ["", "Ks7d", "Ks7d4c3h", "Ks7dKs", "Ks7d4x"] {
            assert!(flop(text).is_err(), "{text}");
        }
        assert_eq!(hand("Ks7d"), Ok(HandArg([cards[0], cards[1]])));
        for text in ["", "Ks", "Ks7d4c", "KsKs", "Kx7d"] {
            assert!(hand(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_range_keeps_its_notation() {
        let parsed = range("QQ+, AKs").unwrap();
        assert_eq!(parsed.notation, "QQ+, AKs");
        assert_eq!(parsed.range.len(), 18 + 4);
        assert!(range("QQ+, AKx").is_err());
        assert!(range("").is_err());
    }

    #[test]
    fn iterations_are_a_low_and_a_high_number() {
        assert_eq!(iterations("190,370"), Ok(IterationRange([190, 370])));
        assert_eq!(iterations(" 5 , 5 "), Ok(IterationRange([5, 5])));
        for text in ["", "190", "0,5", "370,190", "1,2,3", "a,b", "-1,5", "1.5,2"] {
            assert!(iterations(text).is_err(), "{text}");
        }
    }

    #[test]
    fn sizes_are_lists_of_positive_numbers() {
        assert_eq!(sizes("0.33,0.75").unwrap(), SizeList(vec![0.33, 0.75]));
        assert_eq!(sizes(" 1 ").unwrap(), SizeList(vec![1.0]));
        assert_eq!(sizes("none").unwrap(), SizeList(Vec::new()));
        assert_eq!(sizes("None").unwrap(), SizeList(Vec::new()));
        for text in ["", "0", "-1", "0.5,", "0.5,,1", "half", "nan", "inf"] {
            assert!(sizes(text).is_err(), "{text}");
        }
    }

    #[test]
    fn memory_sizes_have_optional_units() {
        assert_eq!(memory("0"), Ok(0));
        assert_eq!(memory("1500"), Ok(1_500));
        assert_eq!(memory("1500B"), Ok(1_500));
        assert_eq!(memory("2kB"), Ok(2_000));
        assert_eq!(memory("3MB"), Ok(3_000_000));
        assert_eq!(memory("4GB"), Ok(4_000_000_000));
        assert_eq!(memory("2KiB"), Ok(2_048));
        assert_eq!(memory("512MiB"), Ok(512 << 20));
        assert_eq!(memory("1GiB"), Ok(1 << 30));
        assert_eq!(memory(" 1 gib "), Ok(1 << 30));
    }

    #[test]
    fn invalid_memory_sizes_are_rejected() {
        for text in ["", "GiB", "-1", "1.5GiB", "1TB", "1 G", "ten"] {
            assert!(memory(text).is_err(), "{text}");
        }
        let error = memory("99999999999999999999").unwrap_err();
        assert!(error.contains("expected"), "{error}");
        let error = memory("18446744073709551615GiB").unwrap_err();
        assert!(error.contains("too large"), "{error}");
    }
}
