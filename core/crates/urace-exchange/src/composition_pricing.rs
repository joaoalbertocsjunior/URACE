//! Compositional borrow pricing — mild discount that compounds with composition depth.
//!
//! When a borrower requests a composed feature (depth > 0), the price is a fraction
//! of what they would pay borrowing all constituent primitives separately.
//! Discount = 0.90^(depth−1) — 10% per additional composition layer, compounding.
//!
//! Floor: price cannot fall below `floor_units` (single primitive ceiling) so deep
//! compositions still earn enough to sustain all dep-node equity holders.

/// Composition discount factor per depth level (0.90 = 10% per layer).
pub const COMPOSITION_DISCOUNT: f64 = 0.90;

/// Compute the borrow price for a composed feature.
///
/// `primitive_prices` — borrow ceiling price for each constituent primitive atom.
/// `depth`            — composition depth (0 = primitive, 1 = one layer up, etc.).
/// `floor_units`      — minimum price regardless of discount (single primitive ceiling).
///
/// Returns `sum(primitive_prices) × COMPOSITION_DISCOUNT^(depth−1)`, bounded below by `floor_units`.
pub fn composed_borrow_price(primitive_prices: &[u64], depth: usize, floor_units: u64) -> u64 {
    if primitive_prices.is_empty() {
        return floor_units;
    }
    let sum: u64 = primitive_prices.iter().sum();
    if depth == 0 {
        return sum.max(floor_units);
    }
    let discount = COMPOSITION_DISCOUNT.powi((depth - 1) as i32);
    let discounted = (sum as f64 * discount).round() as u64;
    discounted.max(floor_units)
}

/// Discount factor at a given depth (0.90^depth).
pub fn discount_factor(depth: usize) -> f64 {
    COMPOSITION_DISCOUNT.powi(depth as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_zero_no_discount() {
        // primitive: sum returned as-is
        assert_eq!(composed_borrow_price(&[100], 0, 1), 100);
    }

    #[test]
    fn depth_one_no_discount_applied() {
        // depth=1 means composed of 2 primitives, discount = 0.90^0 = 1.0
        assert_eq!(composed_borrow_price(&[100, 100], 1, 1), 200);
    }

    #[test]
    fn depth_two_one_discount() {
        // depth=2: discount = 0.90^1 = 0.90; sum=300 → 270
        assert_eq!(composed_borrow_price(&[100, 100, 100], 2, 1), 270);
    }

    #[test]
    fn depth_three_two_discounts() {
        // depth=3: discount = 0.90^2 = 0.81; sum=400 → 324
        assert_eq!(composed_borrow_price(&[100, 100, 100, 100], 3, 1), 324);
    }

    #[test]
    fn floor_applied_when_discount_too_aggressive() {
        // Very deep composition of tiny amounts — floor kicks in
        let prices = vec![1u64; 10];
        let result = composed_borrow_price(&prices, 20, 5);
        assert!(result >= 5, "floor must hold: got {result}");
    }

    #[test]
    fn empty_primitives_returns_floor() {
        assert_eq!(composed_borrow_price(&[], 3, 10), 10);
    }

    #[test]
    fn discount_factor_depth_zero_is_one() {
        assert!((discount_factor(0) - 1.0).abs() < 1e-10);
    }

    #[test]
    fn discount_factor_compounding() {
        assert!((discount_factor(1) - 0.90).abs() < 1e-10);
        assert!((discount_factor(2) - 0.81).abs() < 1e-6);
    }
}
