//! The Independent Chip Model in the Malmuth-Harville form.

/// The largest number of players in an ICM calculation.
pub const MAX_PLAYERS: usize = 9;

/// The factor applied to the stacks of a set of players when their sum is too
/// large for an `f64`.
///
/// It is a power of two, so the scaling is exact, and `MAX_PLAYERS` times the
/// factor is below one, so the sum of the scaled stacks is finite.
const DOWNSCALE: f64 = 1.0 / 16.0;

/// The error returned when an ICM calculation cannot be run.
///
/// Players and payouts are identified by their index in the input, starting
/// at 0.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IcmError {
    /// The number of players is not between 2 and [`MAX_PLAYERS`].
    #[error("ICM needs 2 to {MAX_PLAYERS} players, got {0}")]
    PlayerCount(usize),
    /// A stack is negative or not a finite number.
    #[error("the stack of player {0} is negative or not finite")]
    InvalidStack(usize),
    /// A payout is negative or not a finite number.
    #[error("payout {0} is negative or not finite")]
    InvalidPayout(usize),
    /// Every stack is 0, so there are no chips in play.
    #[error("no player has chips")]
    NoChips,
}

/// Computes the prize equity of each player with the Independent Chip Model
/// (ICM).
///
/// `stacks` holds the chips of 2 to [`MAX_PLAYERS`] players, in any unit.
/// `payouts` holds the prize for each place, starting with first place. The
/// result has one value per player, in the order of `stacks` and in the unit
/// of the payouts.
///
/// # Model
///
/// This is the Malmuth-Harville form of ICM:
///
/// - The chance that a player finishes first is the player's stack divided by
///   the sum of all stacks.
/// - For each lower place, the players already placed are removed. The chance
///   that a player takes the place is the player's stack divided by the sum
///   of the stacks of the players that are left.
/// - The equity of a player is the sum over all places of the chance to
///   finish in that place times its payout.
///
/// Only the ratios between the stacks matter. Multiplying every stack by the
/// same positive factor leaves the result unchanged, up to rounding.
///
/// # Empty stacks
///
/// A player with a stack of 0 never finishes ahead of a player with chips.
/// The players with a stack of 0 take the places below all players with
/// chips and share the payouts of those places equally.
///
/// # Payouts
///
/// A place without a payout pays 0, so `payouts` may be shorter than
/// `stacks` and may be empty. Payouts beyond the number of players are
/// checked like the others but are never paid. The payouts may be given in
/// any order of size.
///
/// The equities sum to the sum of the payouts for the first `stacks.len()`
/// places, up to rounding. Each equity is finite and lies between 0 and the
/// largest of these payouts.
///
/// # Method and cost
///
/// The result is exact up to floating-point rounding. A dynamic program
/// visits the sets of players that can hold the top places and tracks the
/// probability of each set. A set of placed players fixes the chances for
/// the next place, whatever the order inside the set. With `n` players with
/// chips and `k` paid places, the program expands the sets of fewer than `k`
/// players, at most `2^n`, and does at most `n` steps for each. For nine
/// players that is at most 512 sets and 4,608 steps. The working memory is a
/// table of `2^n` probabilities.
///
/// # Errors
///
/// Returns an [`IcmError`] if the number of players is not between 2 and
/// [`MAX_PLAYERS`], if a stack or a payout is negative or not a finite
/// number, or if every stack is 0.
///
/// # Examples
///
/// ```
/// use reisko_pushfold::icm;
///
/// // Three players, and only the winner is paid.
/// let equities = icm(&[4.0, 2.0, 2.0], &[100.0])?;
/// assert_eq!(equities, [50.0, 25.0, 25.0]);
///
/// // The third player has no chips and takes third place.
/// let equities = icm(&[3.0, 1.0, 0.0], &[60.0, 30.0, 10.0])?;
/// assert_eq!(equities, [52.5, 37.5, 10.0]);
/// # Ok::<(), reisko_pushfold::IcmError>(())
/// ```
///
/// # References
///
/// - D. A. Harville, "Assigning Probabilities to the Outcomes of Multi-Entry
///   Competitions", Journal of the American Statistical Association 68 (342),
///   1973, pages 312-316.
/// - M. Malmuth, "Gambling Theory and Other Topics", Two Plus Two Publishing,
///   1987.
pub fn icm(stacks: &[f64], payouts: &[f64]) -> Result<Vec<f64>, IcmError> {
    let players = stacks.len();
    if !(2..=MAX_PLAYERS).contains(&players) {
        return Err(IcmError::PlayerCount(players));
    }
    if let Some(player) = stacks.iter().position(|&stack| !is_amount(stack)) {
        return Err(IcmError::InvalidStack(player));
    }
    if let Some(place) = payouts.iter().position(|&payout| !is_amount(payout)) {
        return Err(IcmError::InvalidPayout(place));
    }

    // The players with chips, in input order, and the number of the others.
    let mut seats = [0; MAX_PLAYERS];
    let mut chips = [0.0; MAX_PLAYERS];
    let mut holders = 0;
    let mut empty = 0.0;
    for (seat, &stack) in stacks.iter().enumerate() {
        if stack > 0.0 {
            seats[holders] = seat;
            chips[holders] = stack;
            holders += 1;
        } else {
            empty += 1.0;
        }
    }
    if holders == 0 {
        return Err(IcmError::NoChips);
    }

    // Places beyond the number of players are never paid. The players with
    // chips take the upper places, and the others share the lower places.
    let payouts = &payouts[..payouts.len().min(players)];
    let (upper, lower) = payouts.split_at(payouts.len().min(holders));

    // An equity is a weighted mean of payouts, so it cannot exceed the
    // largest payout. Rounding can push a computed value slightly above it,
    // and beyond the range of an `f64` for the largest payouts. The cap
    // removes both effects.
    let largest = payouts.iter().copied().fold(0.0, f64::max);

    // Without empty stacks there are no lower places, and the sum is 0.
    let shared = lower.iter().map(|&payout| payout / empty).sum::<f64>();
    let mut equities = vec![shared.min(largest); players];
    let (seats, chips) = (&seats[..holders], &chips[..holders]);
    for (&seat, equity) in seats.iter().zip(place_players(chips, upper)) {
        equities[seat] = equity.min(largest);
    }
    Ok(equities)
}

/// Returns whether a stack or a payout is valid: finite and not negative.
fn is_amount(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

/// Returns the equities of players who all have chips, for the places they
/// compete for.
///
/// `chips` holds one positive stack per player and `payouts` at most one
/// payout per player. The first `chips.len()` entries of the result are
/// filled.
fn place_players(chips: &[f64], payouts: &[f64]) -> [f64; MAX_PLAYERS] {
    let mut equities = [0.0; MAX_PLAYERS];
    // `reach[placed]` is the probability that the players in the bit set
    // `placed` take the first places, in any order. A set is visited after
    // all of its subsets, because removing a player lowers its number.
    let mut reach = vec![0.0; 1 << chips.len()];
    reach[0] = 1.0;
    for placed in 0..reach.len() {
        // The next place to award. Sets that fill all paid places are final.
        let Some(&payout) = payouts.get(placed.count_ones() as usize) else {
            continue;
        };
        let waiting = || {
            chips
                .iter()
                .enumerate()
                .filter(move |(player, _)| placed & (1 << player) == 0)
        };
        let mut scale = 1.0;
        let mut total: f64 = waiting().map(|(_, &stack)| stack).sum();
        if total.is_infinite() {
            scale = DOWNSCALE;
            total = waiting().map(|(_, &stack)| stack * scale).sum();
        }
        for (player, &stack) in waiting() {
            let probability = reach[placed] * (stack * scale / total);
            reach[placed | (1 << player)] += probability;
            equities[player] += probability * payout;
        }
    }
    equities
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asserts that two lists of equities agree up to rounding.
    fn assert_close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?} vs {expected:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= 1e-9, "{actual:?} vs {expected:?}");
        }
    }

    #[test]
    fn two_players() {
        // The first player wins with 3 / 4 and is second with 1 / 4.
        //   first:  3/4 * 70 + 1/4 * 30 = 52.5 + 7.5 = 60
        //   second: 1/4 * 70 + 3/4 * 30 = 17.5 + 22.5 = 40
        let equities = icm(&[3.0, 1.0], &[70.0, 30.0]).unwrap();
        assert_close(&equities, &[60.0, 40.0]);
    }

    #[test]
    fn three_players_with_unequal_stacks() {
        // Stacks A = 50, B = 30, C = 20. The chances for first place are
        // 1/2, 3/10 and 1/5.
        //
        // The chance of each finishing order, first to third:
        //   A B C: 1/2  * 30/50 = 3/10
        //   A C B: 1/2  * 20/50 = 1/5
        //   B A C: 3/10 * 50/70 = 3/14
        //   B C A: 3/10 * 20/70 = 3/35
        //   C A B: 1/5  * 50/80 = 1/8
        //   C B A: 1/5  * 30/80 = 3/40
        //
        // Chances per place:
        //   A: first 1/2,  second 3/14 + 1/8 = 19/56, third 3/35 + 3/40 = 9/56
        //   B: first 3/10, second 3/10 + 3/40 = 3/8,  third 1/5 + 1/8 = 13/40
        //   C: first 1/5,  second 1/5 + 3/35 = 2/7,   third 3/10 + 3/14 = 18/35
        //
        // Equities with payouts 50, 30, 20:
        //   A: 25 + 19/56 * 30 + 9/56 * 20 = 25 + 750/56 = 1075/28
        //   B: 15 + 3/8 * 30 + 13/40 * 20 = 15 + 11.25 + 6.5 = 32.75
        //   C: 10 + 2/7 * 30 + 18/35 * 20 = 10 + 60/7 + 72/7 = 202/7
        // The sum is 1075/28 + 917/28 + 808/28 = 2800/28 = 100.
        let equities = icm(&[50.0, 30.0, 20.0], &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[1075.0 / 28.0, 32.75, 202.0 / 7.0]);
    }

    #[test]
    fn equal_stacks_share_the_prize_pool() {
        // Every finishing order is equally likely, so each of the four
        // players gets (50 + 30 + 20 + 0) / 4 = 25.
        let equities = icm(&[25.0; 4], &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[25.0; 4]);

        // Nine players and nine payouts that sum to 45: 45 / 9 = 5 each.
        let payouts = [9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
        let equities = icm(&[1500.0; 9], &payouts).unwrap();
        assert_close(&equities, &[5.0; 9]);
    }

    #[test]
    fn winner_take_all_is_the_share_of_chips() {
        // Only first place is paid, and the chances for it are 50, 30 and 20
        // out of 100.
        let equities = icm(&[50.0, 30.0, 20.0], &[100.0]).unwrap();
        assert_close(&equities, &[50.0, 30.0, 20.0]);
    }

    #[test]
    fn a_zero_stack_takes_the_last_place() {
        // C has no chips and is third. A and B play for the first two places
        // with chances 3/5 and 2/5.
        //   A: 3/5 * 50 + 2/5 * 30 = 30 + 12 = 42
        //   B: 2/5 * 50 + 3/5 * 30 = 20 + 18 = 38
        //   C: 20
        let equities = icm(&[60.0, 40.0, 0.0], &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[42.0, 38.0, 20.0]);

        // The position of the zero stack in the input does not matter, and a
        // negative zero is a zero stack.
        let equities = icm(&[-0.0, 60.0, 40.0], &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[20.0, 42.0, 38.0]);
    }

    #[test]
    fn zero_stacks_share_the_places_that_are_left() {
        // The only player with chips is first. The other two share second
        // and third place: (30 + 20) / 2 = 25.
        let equities = icm(&[0.0, 10.0, 0.0], &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[25.0, 50.0, 25.0]);

        // Four players and three payouts. A and B have chips with chances
        // 3/4 and 1/4. The other two share third and fourth place, and
        // fourth place pays nothing: (10 + 0) / 2 = 5.
        //   A: 3/4 * 60 + 1/4 * 30 = 45 + 7.5 = 52.5
        //   B: 1/4 * 60 + 3/4 * 30 = 15 + 22.5 = 37.5
        let equities = icm(&[3.0, 0.0, 1.0, 0.0], &[60.0, 30.0, 10.0]).unwrap();
        assert_close(&equities, &[52.5, 5.0, 37.5, 5.0]);

        // With one payout the zero stacks get nothing.
        let equities = icm(&[0.0, 10.0, 0.0], &[50.0]).unwrap();
        assert_close(&equities, &[0.0, 50.0, 0.0]);
    }

    #[test]
    fn fewer_payouts_than_players() {
        // Stacks 50, 30, 20 with the chances per place derived in
        // `three_players_with_unequal_stacks`. Third place pays nothing.
        //   A: 1/2  * 70 + 19/56 * 30 = 35 + 285/28 = 1265/28
        //   B: 3/10 * 70 + 3/8   * 30 = 21 + 11.25 = 32.25
        //   C: 1/5  * 70 + 2/7   * 30 = 14 + 60/7 = 158/7
        // The sum is 1265/28 + 903/28 + 632/28 = 2800/28 = 100.
        let equities = icm(&[50.0, 30.0, 20.0], &[70.0, 30.0]).unwrap();
        assert_close(&equities, &[1265.0 / 28.0, 32.25, 158.0 / 7.0]);
    }

    #[test]
    fn no_payouts_give_no_equity() {
        let equities = icm(&[50.0, 30.0, 20.0], &[]).unwrap();
        assert_close(&equities, &[0.0, 0.0, 0.0]);
    }

    #[test]
    fn payouts_beyond_the_number_of_players_are_ignored() {
        // Same as `two_players`: there is no third place to pay.
        let equities = icm(&[3.0, 1.0], &[70.0, 30.0, 99.0, 5.0]).unwrap();
        assert_close(&equities, &[60.0, 40.0]);

        // The extra payout is not shared by the zero stack either.
        let equities = icm(&[1.0, 0.0], &[70.0, 30.0, 99.0]).unwrap();
        assert_close(&equities, &[70.0, 30.0]);
    }

    #[test]
    fn payouts_need_not_decrease() {
        // The first player is first with 3/4 and second with 1/4.
        //   first:  3/4 * 30 + 1/4 * 70 = 22.5 + 17.5 = 40
        //   second: 1/4 * 30 + 3/4 * 70 = 7.5 + 52.5 = 60
        let equities = icm(&[3.0, 1.0], &[30.0, 70.0]).unwrap();
        assert_close(&equities, &[40.0, 60.0]);
    }

    #[test]
    fn stacks_near_the_largest_float_do_not_overflow() {
        // The sum of the stacks is not a finite `f64`. The stacks are in the
        // ratio 5 : 3 : 2, as in `three_players_with_unequal_stacks`.
        let stacks = [1.5e308, 0.9e308, 0.6e308];
        let equities = icm(&stacks, &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[1075.0 / 28.0, 32.75, 202.0 / 7.0]);

        let equities = icm(&[f64::MAX; 4], &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[25.0; 4]);
    }

    #[test]
    fn the_smallest_stacks_keep_their_ratio() {
        // Two stacks of the smallest positive `f64` are equal stacks.
        let tiny = f64::from_bits(1);
        let equities = icm(&[tiny, tiny], &[70.0, 30.0]).unwrap();
        assert_close(&equities, &[50.0, 50.0]);

        // A tiny stack is still ahead of a zero stack: second place for
        // sure, and first place with a chance that rounds to 0.
        let equities = icm(&[1e300, 1e-300, 0.0], &[50.0, 30.0, 20.0]).unwrap();
        assert_close(&equities, &[50.0, 30.0, 20.0]);
    }

    #[test]
    fn the_largest_payouts_give_finite_equities() {
        // Every place pays the same, so every equity is that payout.
        let equities = icm(&[5.0, 3.0, 2.0], &[f64::MAX; 3]).unwrap();
        for equity in equities {
            assert!(equity.is_finite());
            assert!((equity / f64::MAX - 1.0).abs() <= 1e-12, "{equity}");
        }

        // The zero stacks share two places that both pay the largest float.
        let equities = icm(&[1.0, 0.0, 0.0], &[0.0, f64::MAX, f64::MAX]).unwrap();
        assert_eq!(equities, [0.0, f64::MAX, f64::MAX]);
    }

    #[test]
    fn the_number_of_players_is_checked() {
        assert_eq!(icm(&[], &[1.0]), Err(IcmError::PlayerCount(0)));
        assert_eq!(icm(&[1.0], &[1.0]), Err(IcmError::PlayerCount(1)));
        assert_eq!(icm(&[1.0; 10], &[1.0]), Err(IcmError::PlayerCount(10)));
        assert!(icm(&[1.0; 2], &[1.0]).is_ok());
        assert!(icm(&[1.0; MAX_PLAYERS], &[1.0]).is_ok());
    }

    #[test]
    fn invalid_stacks_are_rejected() {
        for bad in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                icm(&[1.0, 2.0, bad], &[1.0]),
                Err(IcmError::InvalidStack(2)),
                "{bad}"
            );
        }
        // The first invalid stack is reported.
        assert_eq!(
            icm(&[1.0, -2.0, f64::NAN], &[1.0]),
            Err(IcmError::InvalidStack(1))
        );
    }

    #[test]
    fn invalid_payouts_are_rejected() {
        for bad in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                icm(&[1.0, 2.0], &[3.0, bad]),
                Err(IcmError::InvalidPayout(1)),
                "{bad}"
            );
        }
        // A payout beyond the number of players is checked as well.
        assert_eq!(
            icm(&[1.0, 2.0], &[3.0, 2.0, 1.0, -1.0]),
            Err(IcmError::InvalidPayout(3))
        );
    }

    #[test]
    fn stacks_without_chips_are_rejected() {
        assert_eq!(icm(&[0.0, 0.0], &[1.0]), Err(IcmError::NoChips));
        assert_eq!(icm(&[0.0; 9], &[]), Err(IcmError::NoChips));
    }

    #[test]
    fn errors_have_messages() {
        assert_eq!(
            IcmError::PlayerCount(10).to_string(),
            "ICM needs 2 to 9 players, got 10"
        );
        assert_eq!(
            IcmError::InvalidStack(3).to_string(),
            "the stack of player 3 is negative or not finite"
        );
        assert_eq!(
            IcmError::InvalidPayout(0).to_string(),
            "payout 0 is negative or not finite"
        );
        assert_eq!(IcmError::NoChips.to_string(), "no player has chips");
    }
}
