//! Tests of the rules that the player follows where no stored solution
//! covers a decision: pots with three or more players after the flop.

use reisko_cards::Card;
use reisko_eval::{EquityOptions, equity};
use reisko_player::{Player, Profile, RuleAction, RuleChoice, RuleError, RuleSpot};

use RuleAction::{AllIn, Bet, Call, Check, Fold, Raise};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn spot(
    board: &str,
    hand: &str,
    players: usize,
    pot: u32,
) -> Result<RuleSpot, Box<dyn std::error::Error>> {
    let board = Card::parse_list(board)?;
    let hand = Card::parse_list(hand)?;
    Ok(RuleSpot::new(&board, [hand[0], hand[1]], players, pot))
}

/// Returns how often a player takes each action of a spot over many deals.
fn counted(
    player: &Player,
    spot: &RuleSpot,
    deals: u64,
) -> Result<(RuleChoice, Vec<f64>), RuleError> {
    let first = player.act_by_rules(spot, 0, 0)?;
    let mut counts = vec![0.0; first.actions().len()];
    for deal in 0..deals {
        counts[player.act_by_rules(spot, deal, 0)?.index()] += 1.0;
    }
    for count in &mut counts {
        *count /= f64::from(u32::try_from(deals).unwrap_or(u32::MAX));
    }
    Ok((first, counts))
}

#[test]
fn the_strength_is_the_showdown_share_against_random_hands() -> TestResult {
    // On the river against two players the deals can be counted: the
    // other four cards are any of the 45 left.
    let river = spot("Ks 7d 4c 2h 9s", "Ah Kd", 3, 300)?;
    let choice = Player::new(1).act_by_rules(&river, 0, 0)?;
    let board = river.board().to_vec();
    let free: Vec<Card> = Card::all()
        .filter(|card| !board.contains(card) && !river.hand().contains(card))
        .collect();
    let mut random = Vec::new();
    for (place, &first) in free.iter().enumerate() {
        for &second in &free[place + 1..] {
            random.push(([first, second], 1.0));
        }
    }
    let exact = equity(
        &[vec![(river.hand(), 1.0)], random.clone(), random],
        &board,
        &[],
        &EquityOptions::new().with_exhaustive_limit(u64::MAX),
    )?;
    let expected = exact.players()[0].equity();
    // 2,000 samples of a share near 0.7: a standard error near 0.01.
    assert!(
        (choice.showdown_share() - expected).abs() < 0.04,
        "{} {expected}",
        choice.showdown_share()
    );
    // The strength follows from the cards: it is the same for every
    // player, deal and place.
    let again = Player::new(99).act_by_rules(&river, 5, 3)?;
    assert_eq!(
        again.showdown_share().to_bits(),
        choice.showdown_share().to_bits()
    );
    // The order of the cards of the board and of the hand does not matter.
    let turned = spot("9s 2h 4c Ks 7d", "Kd Ah", 3, 300)?;
    let other = Player::new(1).act_by_rules(&turned, 0, 0)?;
    assert_eq!(
        other.showdown_share().to_bits(),
        choice.showdown_share().to_bits()
    );
    assert_eq!(other.frequencies(), choice.frequencies());
    // More players leave a smaller share.
    let five = spot("Ks 7d 4c 2h 9s", "Ah Kd", 5, 300)?;
    assert!(Player::new(1).act_by_rules(&five, 0, 0)?.showdown_share() < choice.showdown_share());
    Ok(())
}

#[test]
fn without_a_bet_strong_hands_bet_and_weak_hands_check() -> TestResult {
    let player = Player::new(3);
    // Three kings always bet two thirds of the pot.
    let set = spot("Ks 7d 4c", "Kh Kd", 3, 300)?;
    let (choice, counts) = counted(&player, &set, 200)?;
    assert_eq!(choice.actions(), [Check, Bet(200)]);
    assert_eq!(choice.rule(), [0.0, 1.0]);
    assert_eq!(counts, [0.0, 1.0]);
    // A middling hand always checks: a small pair is near the average hand
    // and below the strength of a bet for value.
    let middle = spot("Ks 7d 4c", "5h 5d", 3, 300)?;
    let (choice, counts) = counted(&player, &middle, 200)?;
    let relative = choice.showdown_share() * 3.0;
    assert!((0.8..1.2).contains(&relative), "{relative}");
    assert_eq!(choice.rule(), [1.0, 0.0]);
    assert_eq!(counts, [1.0, 0.0]);
    // A hand that has made nothing and is weak bluffs 15 percent of the
    // time: 600 deals, three standard deviations are 0.044.
    let air = spot("Ks 7d 4c", "3h 2h", 3, 300)?;
    let (choice, counts) = counted(&player, &air, 600)?;
    assert!(choice.showdown_share() * 3.0 < 0.8);
    assert_eq!(choice.rule(), [0.85, 0.15]);
    assert!((counts[1] - 0.15).abs() < 0.045, "{counts:?}");
    // Between the two strengths a hand bets part of the time, as often as
    // the rule says: a pair of eights under the king.
    let top = spot("Ks 7d 4c", "8h 8d", 3, 300)?;
    let (choice, counts) = counted(&player, &top, 600)?;
    let relative = choice.showdown_share() * 3.0;
    let bets = ((relative - 1.2) / 0.6).clamp(0.0, 1.0);
    assert!(bets > 0.2 && bets < 0.8, "{bets}");
    assert!((choice.rule()[1] - bets).abs() < 1e-12);
    assert!((counts[1] - bets).abs() < 0.07, "{counts:?} {bets}");
    Ok(())
}

#[test]
fn facing_a_bet_the_price_decides() -> TestResult {
    let player = Player::new(4);
    // A bet of 200 into 300: 200 to call in a pot of 500, and 700 after
    // the call. The price is 2/7.
    let facing = |hand: &str| spot("Ks 7d 4c", hand, 3, 500).map(|spot| spot.with_call(200));
    // Three kings count 0.75 times a share above 0.9: far above the price
    // plus 0.4, so they always raise, by two thirds of 700 on top of the
    // call.
    let (choice, counts) = counted(&player, &facing("Kh Kd")?, 100)?;
    assert_eq!(choice.actions(), [Fold, Call, Raise(200 + 467)]);
    assert_eq!(counts, [0.0, 0.0, 1.0]);
    // Seven high has a share below 0.2 and always folds.
    let (choice, counts) = counted(&player, &facing("3h 2h")?, 100)?;
    assert!(0.75 * choice.showdown_share() < 2.0 / 7.0 - 0.03);
    assert_eq!(counts, [1.0, 0.0, 0.0]);
    // A pair of eights calls: above the price and below a raise.
    let (choice, counts) = counted(&player, &facing("8h 8d")?, 100)?;
    let counted_share = 0.75 * choice.showdown_share();
    assert!(counted_share > 2.0 / 7.0 + 0.03 && counted_share < 2.0 / 7.0 + 0.25);
    assert_eq!(counts, [0.0, 1.0, 0.0]);
    // A smaller bet has a lower price: a hand that folds to a bet of the
    // pot calls a bet of a tenth of it.
    let weak = "Ac Qc";
    let large = spot("Ks 7d 4c", weak, 3, 600)?.with_call(300);
    let small = spot("Ks 7d 4c", weak, 3, 330)?.with_call(30);
    assert_eq!(player.act_by_rules(&large, 0, 0)?.action(), Fold);
    assert_eq!(player.act_by_rules(&small, 0, 0)?.action(), Call);
    // The frequencies sum to one.
    for hand in ["Kh Kd", "3h 2h", "Ah Kd", "7h 6h", "Qh Jh"] {
        let choice = player.act_by_rules(&facing(hand)?, 0, 0)?;
        assert!((choice.rule().iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert!((choice.frequencies().iter().sum::<f64>() - 1.0).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn the_chips_of_the_seat_limit_the_actions() -> TestResult {
    let player = Player::new(5);
    // A bet of two thirds of the pot would need the whole stack.
    let short = spot("Ks 7d 4c", "Kh Kd", 3, 300)?.with_stack(150);
    assert_eq!(
        player.act_by_rules(&short, 0, 0)?.actions(),
        [Check, AllIn(150)]
    );
    let exact = spot("Ks 7d 4c", "Kh Kd", 3, 300)?.with_stack(200);
    assert_eq!(
        player.act_by_rules(&exact, 0, 0)?.actions(),
        [Check, AllIn(200)]
    );
    let more = spot("Ks 7d 4c", "Kh Kd", 3, 300)?.with_stack(201);
    assert_eq!(
        player.act_by_rules(&more, 0, 0)?.actions(),
        [Check, Bet(200)]
    );
    // Without chips the seat checks, or calls for nothing: it never
    // folds a hand that costs nothing to hold.
    let none = spot("Ks 7d 4c", "Kh Kd", 3, 300)?.with_stack(0);
    assert_eq!(player.act_by_rules(&none, 0, 0)?.actions(), [Check]);
    let none = spot("Ks 7d 4c", "3h 2h", 9, 300)?
        .with_call(100)
        .with_stack(0);
    let choice = player.act_by_rules(&none, 0, 0)?;
    assert_eq!((choice.actions(), choice.rule()), (&[Call][..], &[1.0][..]));
    // A raise that needs the rest of the chips is an all-in.
    let raise = spot("Ks 7d 4c", "Kh Kd", 3, 500)?
        .with_call(200)
        .with_stack(600);
    assert_eq!(
        player.act_by_rules(&raise, 0, 0)?.actions(),
        [Fold, Call, AllIn(600)]
    );
    // A seat that cannot cover the call folds or calls with what it has.
    // The price is that of its own chips: 100 to win 600.
    // Second pair against three others counts about 0.25. That is above
    // the price of 1/6 and below 2/7, the price of the full call.
    let covered = spot("Ks 7d 4c", "7h 6h", 4, 500)?
        .with_call(200)
        .with_stack(100);
    let choice = player.act_by_rules(&covered, 0, 0)?;
    assert_eq!(choice.actions(), [Fold, Call]);
    assert_eq!(choice.rule(), [0.0, 1.0]);
    // With chips for the full call the same hand folds most of the time:
    // as often as the rule says for the price of 2/7.
    let full = spot("Ks 7d 4c", "7h 6h", 4, 500)?.with_call(200);
    let full = player.act_by_rules(&full, 0, 0)?;
    let counted = 0.75 * full.showdown_share();
    let continues = ((counted - (2.0 / 7.0 - 0.03)) / 0.06).clamp(0.0, 1.0);
    assert!(continues < 0.5, "{continues}");
    assert!((full.rule()[0] - (1.0 - continues)).abs() < 1e-12);
    Ok(())
}

#[test]
fn a_profile_scales_the_rules() -> TestResult {
    let air = spot("Ks 7d 4c", "3h 2h", 3, 300)?;
    let rule = Player::new(1).act_by_rules(&air, 0, 0)?;
    assert_eq!(rule.frequencies(), rule.rule());
    // A player with fewer bluffs bets a hand that has made nothing 0.4
    // times as often, before the frequencies are scaled to sum to one.
    let honest = Player::new(1).with_profile(Profile::honest());
    let choice = honest.act_by_rules(&air, 0, 0)?;
    assert_eq!(choice.rule(), rule.rule());
    let expected = 0.15 * 0.4 / (0.85 + 0.15 * 0.4);
    assert!((choice.frequencies()[1] - expected).abs() < 1e-12);
    // A player who does not bluff at all never bets it.
    let never = Player::new(1).with_profile(Profile::new(1.0, 1.0, 0.0)?);
    let (choice, counts) = counted(&never, &air, 200)?;
    assert_eq!(choice.frequencies(), [1.0, 0.0]);
    assert_eq!(counts, [1.0, 0.0]);
    // An aggressive player bets it more often, and a made hand as well.
    let aggressive = Player::new(1).with_profile(Profile::aggressive());
    assert!(aggressive.act_by_rules(&air, 0, 0)?.frequencies()[1] > 0.15);
    // A tight player folds more often where the rules mix.
    let mut mixed = None;
    for call in 100..400 {
        let facing = spot("Ks 7d 4c", "7h 6h", 3, 300 + call)?.with_call(call);
        let choice = Player::new(1).act_by_rules(&facing, 0, 0)?;
        if choice.rule()[0] > 0.2 && choice.rule()[0] < 0.8 {
            mixed = Some(facing);
            break;
        }
    }
    let mixed = mixed.ok_or("a bet size at which the hand mixes")?;
    let plain = Player::new(1).act_by_rules(&mixed, 0, 0)?;
    let tight = Player::new(1)
        .with_profile(Profile::tight())
        .act_by_rules(&mixed, 0, 0)?;
    assert!(tight.frequencies()[0] > plain.frequencies()[0]);
    // A profile never adds an action: what the rules never do stays at 0.
    let set = spot("Ks 7d 4c", "Kh Kd", 3, 300)?;
    let loose = Player::new(1).with_profile(Profile::loose());
    assert_eq!(loose.act_by_rules(&set, 0, 0)?.frequencies(), [0.0, 1.0]);
    Ok(())
}

#[test]
fn a_choice_depends_on_the_seed_the_deal_and_the_place() -> TestResult {
    let air = spot("Ks 7d 4c", "3h 2h", 3, 300)?;
    let player = Player::new(11);
    let line = |player: &Player, place: usize| -> Result<Vec<usize>, RuleError> {
        (0..200)
            .map(|deal| Ok(player.act_by_rules(&air, deal, place)?.index()))
            .collect()
    };
    let first = line(&player, 0)?;
    assert_eq!(first, line(&player, 0)?);
    assert_ne!(first, line(&player, 1)?);
    assert_ne!(first, line(&Player::new(12), 0)?);
    Ok(())
}

#[test]
fn spots_that_are_not_valid_are_errors() -> TestResult {
    let player = Player::new(1);
    let rules = |spot: &RuleSpot| player.act_by_rules(spot, 0, 0);
    assert_eq!(
        rules(&spot("Ks 7d", "Ah Kd", 3, 300)?),
        Err(RuleError::Board(2))
    );
    assert_eq!(
        rules(&spot("Ks 7d 4c 2h 9s 3d", "Ah Kd", 3, 300)?),
        Err(RuleError::Board(6))
    );
    for players in [0, 1, 10] {
        assert_eq!(
            rules(&spot("Ks 7d 4c", "Ah Kd", players, 300)?),
            Err(RuleError::Players(players))
        );
    }
    assert_eq!(
        rules(&spot("Ks 7d 4c", "Ah Kd", 3, 0)?),
        Err(RuleError::EmptyPot)
    );
    // The pot holds the bet that is to call.
    assert_eq!(
        rules(&spot("Ks 7d 4c", "Ah Kd", 3, 10)?.with_call(11)),
        Err(RuleError::CallAbovePot)
    );
    assert!(rules(&spot("Ks 7d 4c", "Ah Kd", 3, 10)?.with_call(10)).is_ok());
    // A card twice: in the hand, on the board, and in both.
    for (board, hand) in [
        ("Ks 7d 4c", "Ah Ah"),
        ("Ks 7d Ks", "Ah Kd"),
        ("Ks 7d 4c", "Ks Kd"),
    ] {
        assert_eq!(
            rules(&spot(board, hand, 3, 300)?),
            Err(RuleError::InvalidCards)
        );
    }
    // Two and nine players are accepted.
    for players in [2, 9] {
        assert!(rules(&spot("Ks 7d 4c", "Ah Kd", players, 300)?).is_ok());
    }
    Ok(())
}

mod props {
    use proptest::prelude::*;
    use proptest::sample::subsequence;
    use reisko_cards::Card;
    use reisko_player::{Player, Profile, RuleAction as Action, RuleSpot};

    fn fail(error: &dyn std::fmt::Display) -> TestCaseError {
        TestCaseError::fail(error.to_string())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn a_choice_is_always_a_legal_action_with_frequencies_that_sum_to_one(
            cards in subsequence((0..52u8).collect::<Vec<u8>>(), 7).prop_shuffle(),
            board_cards in 3usize..=5,
            players in 2usize..=9,
            pot in prop_oneof![1u32..=10, 1u32..=5_000, Just(u32::MAX)],
            to_call in prop_oneof![Just(0u32), 1u32..=10, 1u32..=5_000, Just(u32::MAX)],
            stack in prop_oneof![Just(0u32), 1u32..=10, 1u32..=5_000, Just(u32::MAX)],
            factors in (0.0f64..3.0, 0.0f64..3.0, 0.0f64..3.0),
            seed in any::<u64>(),
            deal in any::<u64>(),
            place in any::<usize>(),
        ) {
            let cards: Vec<Card> = cards.iter().filter_map(|id| Card::from_id(*id)).collect();
            prop_assert_eq!(cards.len(), 7);
            // The chips to call are a part of the pot.
            let to_call = to_call.min(pot);
            let spot = RuleSpot::new(&cards[2..2 + board_cards], [cards[0], cards[1]], players, pot)
                .with_call(to_call)
                .with_stack(stack);
            let profile = Profile::new(factors.0, factors.1, factors.2).map_err(|error| fail(&error))?;
            let player = Player::new(seed).with_profile(profile);
            let choice = player.act_by_rules(&spot, deal, place).map_err(|error| fail(&error))?;

            // The same input gives the same choice.
            prop_assert_eq!(&player.act_by_rules(&spot, deal, place).map_err(|error| fail(&error))?, &choice);
            prop_assert!((0.0..=1.0).contains(&choice.showdown_share()));
            for frequencies in [choice.rule(), choice.frequencies()] {
                prop_assert_eq!(frequencies.len(), choice.actions().len());
                prop_assert!(frequencies.iter().all(|frequency| (0.0..=1.0).contains(frequency)));
                prop_assert!((frequencies.iter().sum::<f64>() - 1.0).abs() < 1e-9);
            }
            // The chosen action has a frequency above 0, and a profile adds
            // no action.
            prop_assert!(choice.frequencies()[choice.index()] > 0.0);
            for (rule, played) in choice.rule().iter().zip(choice.frequencies()) {
                prop_assert!(*rule > 0.0 || *played == 0.0);
            }
            // The actions fit the spot and the chips of the seat.
            let facing = to_call > 0;
            for action in choice.actions() {
                match *action {
                    Action::Fold => prop_assert!(facing && stack > 0),
                    Action::Call => prop_assert!(facing),
                    Action::Check => prop_assert!(!facing),
                    Action::Bet(chips) => prop_assert!(!facing && chips >= 1 && chips < stack),
                    Action::Raise(chips) => prop_assert!(facing && chips > to_call && chips < stack),
                    Action::AllIn(chips) => prop_assert!(chips == stack && stack > 0 && (!facing || stack > to_call)),
                }
            }
            let first = match (facing, stack) {
                (false, _) => Action::Check,
                (true, 0) => Action::Call,
                (true, _) => Action::Fold,
            };
            prop_assert_eq!(choice.actions()[0], first);
        }
    }
}
