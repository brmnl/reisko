//! Shared helpers for the integration tests.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

/// A deliberately simple reference for ICM used as a test oracle.
///
/// It is slow, because it lists every finishing order, and it shares no code
/// with the function under test.
pub(crate) mod naive {
    /// Returns the ICM equity of each player by listing every finishing
    /// order with its probability.
    pub(crate) fn icm(stacks: &[f64], payouts: &[f64]) -> Vec<f64> {
        let mut equities = vec![0.0; stacks.len()];
        let mut order = Vec::new();
        visit(stacks, payouts, &mut order, 1.0, &mut equities);
        equities
    }

    /// Extends the finishing order `order`, which has the given probability,
    /// by every player that is left. A complete order pays each player.
    fn visit(
        stacks: &[f64],
        payouts: &[f64],
        order: &mut Vec<usize>,
        probability: f64,
        equities: &mut [f64],
    ) {
        let waiting: Vec<usize> = (0..stacks.len())
            .filter(|player| !order.contains(player))
            .collect();
        if waiting.is_empty() {
            for (place, &player) in order.iter().enumerate() {
                equities[player] += probability * payouts.get(place).copied().unwrap_or(0.0);
            }
            return;
        }
        let total: f64 = waiting.iter().map(|&player| stacks[player]).sum();
        let count = f64::from(u8::try_from(waiting.len()).unwrap_or(u8::MAX));
        for &player in &waiting {
            // Players without chips are equally likely to take the next
            // place once no player with chips is left.
            let chance = if total > 0.0 {
                stacks[player] / total
            } else {
                1.0 / count
            };
            if chance > 0.0 {
                order.push(player);
                visit(stacks, payouts, order, probability * chance, equities);
                order.pop();
            }
        }
    }
}
