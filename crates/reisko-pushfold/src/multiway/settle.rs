//! Side pots: the final stacks after a hand of a push/fold game.

/// Returns the final stack of every seat after a hand.
///
/// `stacks` holds the chips before the hand and `posted` the blind and ante
/// of each seat. `all_in` is the bit set of the seats that moved all-in or
/// called. All other seats folded. `ranks` orders the hands of the seats that
/// are all-in: a lower number is a better hand, and equal numbers tie.
///
/// A seat that is all-in commits its whole stack. A seat that folded commits
/// what it posted. If no seat is all-in, the last seat, the big blind, wins
/// the pot with what it posted.
///
/// The commitments of the seats in the hand cut the pot into layers. The
/// layer up to the smallest commitment is the main pot, and each layer above
/// it is a side pot. A layer holds what every seat, folded or not, committed
/// within it. It goes to the best hand among the seats in the hand that
/// committed at least up to its top, in equal parts if several hands tie.
/// The top layer of the largest stack has only that stack as a taker, so the
/// chips that nobody could call go back to it. Chips that a folded seat
/// committed above every layer go back to that seat.
pub(crate) fn settle(stacks: &[f64], posted: &[f64], all_in: usize, ranks: &[u8]) -> Vec<f64> {
    let seats = stacks.len();
    let is_all_in = |seat: usize| (all_in >> seat) & 1 == 1;
    // The seats that can win chips.
    let in_hand = |seat: usize| {
        if all_in == 0 {
            seat + 1 == seats
        } else {
            is_all_in(seat)
        }
    };
    let committed: Vec<f64> = (0..seats)
        .map(|seat| {
            if is_all_in(seat) {
                stacks[seat]
            } else {
                posted[seat].min(stacks[seat])
            }
        })
        .collect();

    let mut tops: Vec<f64> = (0..seats)
        .filter(|&seat| in_hand(seat))
        .map(|seat| committed[seat])
        .collect();
    tops.sort_by(f64::total_cmp);
    tops.dedup();

    let mut finals: Vec<f64> = stacks
        .iter()
        .zip(&committed)
        .map(|(stack, committed)| stack - committed)
        .collect();
    let mut bottom = 0.0;
    for top in tops {
        let layer: f64 = committed
            .iter()
            .map(|committed| committed.min(top) - committed.min(bottom))
            .sum();
        let takers = || (0..seats).filter(|&seat| in_hand(seat) && committed[seat] >= top);
        let best = takers().map(|seat| ranks[seat]).min();
        let mut winners = 0.0;
        for _ in takers().filter(|&seat| Some(ranks[seat]) == best) {
            winners += 1.0;
        }
        for seat in takers().filter(|&seat| Some(ranks[seat]) == best) {
            finals[seat] += layer / winners;
        }
        bottom = top;
    }
    for (stack, committed) in finals.iter_mut().zip(&committed) {
        *stack += (committed - bottom).max(0.0);
    }
    finals
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    fn assert_close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?} vs {expected:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= 1e-12, "{actual:?} vs {expected:?}");
        }
    }

    /// Stacks of 20 each, blinds of 1 and 2 and an ante of 0.5 for three
    /// seats.
    const POSTED: [f64; 3] = [0.5, 1.5, 2.5];

    #[test]
    fn the_big_blind_wins_when_everyone_folds() {
        // The big blind gets the ante of the first seat and the ante and
        // small blind of the second: 0.5 + 1.5 = 2.
        let finals = settle(&[20.0; 3], &POSTED, 0b000, &[0; 3]);
        assert_close(&finals, &[19.5, 18.5, 22.0]);
    }

    #[test]
    fn an_uncalled_all_in_wins_the_blinds_and_antes() {
        // The first seat wins 1.5 + 2.5 = 4.
        let finals = settle(&[20.0; 3], &POSTED, 0b001, &[0; 3]);
        assert_close(&finals, &[24.0, 18.5, 17.5]);

        // The small blind wins 0.5 + 2.5 = 3.
        let finals = settle(&[20.0; 3], &POSTED, 0b010, &[0; 3]);
        assert_close(&finals, &[19.5, 23.0, 17.5]);
    }

    #[test]
    fn a_showdown_of_two_gives_the_pot_to_the_better_hand() {
        // The first and the last seat are all-in for 20 each. The small
        // blind folded and leaves 1.5 in the pot.
        let finals = settle(&[20.0; 3], &POSTED, 0b101, &[0, 9, 1]);
        assert_close(&finals, &[41.5, 18.5, 0.0]);
        let finals = settle(&[20.0; 3], &POSTED, 0b101, &[1, 9, 0]);
        assert_close(&finals, &[0.0, 18.5, 41.5]);
        // A split pot: each gets half of 41.5.
        let finals = settle(&[20.0; 3], &POSTED, 0b101, &[3, 9, 3]);
        assert_close(&finals, &[20.75, 18.5, 20.75]);
    }

    #[test]
    fn a_larger_stack_keeps_what_the_smaller_stack_cannot_call() {
        // Stacks 30 and 8 are all-in, and the small blind folded 1.5. Only 8
        // of the 30 are at risk.
        let stacks = [30.0, 20.0, 8.0];
        let finals = settle(&stacks, &POSTED, 0b101, &[0, 9, 1]);
        assert_close(&finals, &[39.5, 18.5, 0.0]);
        let finals = settle(&stacks, &POSTED, 0b101, &[1, 9, 0]);
        assert_close(&finals, &[22.0, 18.5, 17.5]);
    }

    #[test]
    fn three_stacks_make_a_main_pot_and_a_side_pot() {
        // Stacks 10, 20 and 30, all of them all-in, nothing else in the pot.
        // Main pot: 3 * 10 = 30. Side pot: 2 * 10 = 20 between the two
        // larger stacks. The last 10 of the largest stack are not called.
        let stacks = [10.0, 20.0, 30.0];
        let posted = [0.0; 3];

        // The smallest stack has the best hand, then the middle stack.
        let finals = settle(&stacks, &posted, 0b111, &[0, 1, 2]);
        assert_close(&finals, &[30.0, 20.0, 10.0]);
        // The largest stack has the best hand and wins both pots.
        let finals = settle(&stacks, &posted, 0b111, &[1, 2, 0]);
        assert_close(&finals, &[0.0, 0.0, 60.0]);
        // The middle stack has the best hand: 30 + 20, and 10 go back.
        let finals = settle(&stacks, &posted, 0b111, &[1, 0, 2]);
        assert_close(&finals, &[0.0, 50.0, 10.0]);
        // The smallest and the largest stack tie for the main pot, and the
        // largest stack wins the side pot: 15, and 15 + 20 + 10.
        let finals = settle(&stacks, &posted, 0b111, &[0, 1, 0]);
        assert_close(&finals, &[15.0, 0.0, 45.0]);
        // All three tie: 10 each from the main pot, then 10 each from the
        // side pot for the two larger stacks.
        let finals = settle(&stacks, &posted, 0b111, &[4, 4, 4]);
        assert_close(&finals, &[10.0, 20.0, 30.0]);
    }

    #[test]
    fn folded_chips_go_into_the_pots_they_reach() {
        // Four seats. The third and fourth are the blinds and fold 1.5 and
        // 2.5. The first two are all-in for 2 and 20.
        //
        // Main pot up to 2: 2 + 2 + 1.5 + 2 = 7.5.
        // Side pot from 2 to 20: 18 from the second seat and 0.5 from the
        // big blind. Only the second seat can win it.
        let stacks = [2.0, 20.0, 20.0, 20.0];
        let posted = [0.5, 0.5, 1.5, 2.5];
        let finals = settle(&stacks, &posted, 0b0011, &[0, 1, 9, 9]);
        assert_close(&finals, &[7.5, 18.5, 18.5, 17.5]);
        let finals = settle(&stacks, &posted, 0b0011, &[1, 0, 9, 9]);
        assert_close(&finals, &[0.0, 26.0, 18.5, 17.5]);
    }

    #[test]
    fn folded_chips_above_every_all_in_go_back() {
        // The only all-in is for 1, less than the big blind of 2.5 with the
        // ante. The big blind loses 1 and gets 1.5 back, and the small blind
        // loses 1 and gets 0.5 back.
        let stacks = [1.0, 20.0, 20.0];
        let finals = settle(&stacks, &POSTED, 0b001, &[0; 3]);
        assert_close(&finals, &[3.0, 19.0, 19.0]);
    }

    proptest! {
        #[test]
        fn every_outcome_conserves_the_chips(
            (stacks, posted, ranks) in (2usize..=9).prop_flat_map(|seats| (
                vec(0.5..200.0, seats),
                vec(0.0..3.0, seats),
                vec(0u8..4, seats),
            )),
            all_in in any::<usize>(),
        ) {
            let seats = stacks.len();
            let all_in = all_in & ((1 << seats) - 1);
            let finals = settle(&stacks, &posted, all_in, &ranks);
            prop_assert_eq!(finals.len(), seats);

            let before: f64 = stacks.iter().sum();
            let after: f64 = finals.iter().sum();
            prop_assert!((before - after).abs() <= 1e-9 * before, "{before} vs {after}");

            let is_all_in = |seat: usize| (all_in >> seat) & 1 == 1;
            let largest_other = |seat: usize| {
                (0..seats)
                    .filter(|&other| other != seat)
                    .map(|other| stacks[other])
                    .fold(0.0, f64::max)
            };
            for seat in 0..seats {
                prop_assert!(finals[seat] >= -1e-9, "{finals:?}");
                if is_all_in(seat) {
                    // A seat cannot lose more than the largest other stack.
                    let floor = stacks[seat] - stacks[seat].min(largest_other(seat));
                    prop_assert!(finals[seat] >= floor - 1e-9, "{finals:?}");
                } else if all_in != 0 || seat + 1 != seats {
                    // A seat that folded wins nothing and loses at most what
                    // it posted.
                    prop_assert!(finals[seat] <= stacks[seat] + 1e-9, "{finals:?}");
                    let floor = stacks[seat] - posted[seat].min(stacks[seat]);
                    prop_assert!(finals[seat] >= floor - 1e-9, "{finals:?}");
                }
            }

            // The best hand among the seats that are all-in never loses
            // chips.
            let best = (0..seats).filter(|&seat| is_all_in(seat)).map(|seat| ranks[seat]).min();
            for seat in (0..seats).filter(|&seat| is_all_in(seat)) {
                if Some(ranks[seat]) == best {
                    prop_assert!(finals[seat] >= stacks[seat] - 1e-9, "{finals:?}");
                }
            }
        }
    }
}
