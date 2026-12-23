//! Main pot and side pots.

/// One layer of a pot: the main pot or a side pot.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Layer {
    /// The chips in the layer.
    pub(crate) amount: f64,
    /// The seats that can win the layer, in rising order.
    pub(crate) takers: Vec<usize>,
}

/// Cuts a pot into layers.
///
/// `paid` holds what every seat put into the pot, and `in_hand` says which
/// seats have not folded. The amounts paid by the seats in the hand cut the
/// pot into layers: the layer up to the smallest amount is the main pot,
/// and each layer above it is a side pot. A layer holds what every seat,
/// folded or not, paid within it. It can be won by the seats in the hand
/// that paid up to its top. The top layer of the largest amount may have a
/// single taker, who gets it back.
///
/// Chips that a folded seat paid above the largest amount of a seat in the
/// hand are in no layer. With the rules of the betting this does not occur.
pub(crate) fn layers(paid: &[f64], in_hand: &[bool]) -> Vec<Layer> {
    let mut tops: Vec<f64> = paid
        .iter()
        .zip(in_hand)
        .filter(|&(_, &kept)| kept)
        .map(|(&amount, _)| amount)
        .collect();
    tops.sort_by(f64::total_cmp);
    tops.dedup();
    let mut layers = Vec::with_capacity(tops.len());
    let mut bottom = 0.0;
    for top in tops {
        let amount: f64 = paid
            .iter()
            .map(|&amount| amount.min(top) - amount.min(bottom))
            .sum();
        let takers: Vec<usize> = (0..paid.len())
            .filter(|&seat| in_hand[seat] && paid[seat] >= top)
            .collect();
        if amount > 0.0 {
            layers.push(Layer { amount, takers });
        }
        bottom = top;
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(amount: f64, takers: &[usize]) -> Layer {
        Layer {
            amount,
            takers: takers.to_vec(),
        }
    }

    #[test]
    fn equal_amounts_give_one_pot_with_the_dead_money() {
        // Two seats with 250 each, and blinds of 50 and 100 that folded.
        let found = layers(&[250.0, 250.0, 50.0, 100.0], &[true, true, false, false]);
        assert_eq!(found, [layer(650.0, &[0, 1])]);
    }

    #[test]
    fn unequal_amounts_give_side_pots() {
        // Seats in the hand paid 400, 700 and 1,000. A folded seat paid 250
        // and another one 500.
        let paid = [400.0, 700.0, 1_000.0, 250.0, 500.0];
        let found = layers(&paid, &[true, true, true, false, false]);
        // Main pot: 3 * 400 + 250 + 400 = 1,850 for all three.
        // Side pot: 2 * 300 + 100 from the folded 500 = 700 for two seats.
        // The last 300 go back to the largest stack.
        assert_eq!(
            found,
            [
                layer(1_850.0, &[0, 1, 2]),
                layer(700.0, &[1, 2]),
                layer(300.0, &[2]),
            ]
        );
        let total: f64 = found.iter().map(|layer| layer.amount).sum();
        assert!((total - paid.iter().sum::<f64>()).abs() < 1e-12);
    }

    #[test]
    fn a_folded_seat_above_an_all_in_pays_into_the_side_pot() {
        // A short stack is all-in for 400. A seat with 1,000 wins the 300
        // that a folded seat paid above the all-in without a contest.
        let found = layers(&[1_000.0, 400.0, 700.0], &[true, true, false]);
        assert_eq!(found, [layer(1_200.0, &[0, 1]), layer(900.0, &[0])]);
    }
}
