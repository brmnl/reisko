//! Snapshot tests for the seeded shuffle.
//!
//! A stored seed must replay the same deal in every version. If one of these
//! tests fails, the shuffle algorithm or one of its dependencies changed and
//! old seeds no longer replay. Do not update the snapshots to make the tests
//! pass.

#![cfg(feature = "shuffle")]

use reisko_cards::Deck;

fn shuffled(seed: u64) -> String {
    Deck::shuffled_seeded(seed).codes().join(" ")
}

#[test]
fn seed_42_starts_with_the_pinned_cards() {
    let deck = Deck::shuffled_seeded(42);
    assert_eq!(
        &deck.codes()[..8],
        ["Ac", "Kh", "8h", "Jd", "Ad", "As", "Jh", "5c"]
    );
}

#[test]
fn seed_0() {
    assert_eq!(
        shuffled(0),
        "9s 4h 2s 8h Ah 9h 9c Qh 7h Qs 8s 8d 7c 5c 4c Ac 7d 2c 4d 7s 2d 2h 6s 6d Qc Tc \
         As 5s Kh 3d Th Kc 3h Ts 6c Td Jh 6h 5h 4s Js Qd 3s Jc Jd 5d 8c 3c Kd Ad Ks 9d"
    );
}

#[test]
fn seed_1() {
    assert_eq!(
        shuffled(1),
        "2d Qs Tc 4s 7c 2h 3s 8h 5d 9h 9c 6h Ad Qd 7s 3d 8d 5c 9d Jh Ks 2c Td Ac Ts 3h \
         4c 4d Jc Js 2s As Kh Qc 6c Th 8c 5h 7d 8s 6d Ah Jd 9s 6s 4h 5s Qh 3c Kd 7h Kc"
    );
}

#[test]
fn seed_42() {
    assert_eq!(
        shuffled(42),
        "Ac Kh 8h Jd Ad As Jh 5c Ks 6s 5s Qs 8s 6d 9c 4s Js Tc Ts 6h 2d 9d 2s Qc 3s 7d \
         Jc 2h 8c Ah 4h Kd 6c Qh 3h 4c 7s Kc 2c 8d 4d Th Qd 5d 3d 3c 9h 7h 9s Td 5h 7c"
    );
}

#[test]
fn seed_max() {
    assert_eq!(
        shuffled(u64::MAX),
        "9d 5h 7c Td Ah Qh Jh 6s 3s 5c 7d Js 4h 9s 3h Qs 4s Kh Ad Kd Tc 8s 2d 2c Qd 5d \
         9h 8c Ac 8d 4c Qc Ts 3d Jd 7s 6h 5s Th Ks Kc 8h 7h 2s 6d 2h As 4d 3c 6c Jc 9c"
    );
}
