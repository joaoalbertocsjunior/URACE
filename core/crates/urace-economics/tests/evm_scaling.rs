// EVM 18-decimal round-trip tests (Item 23-E).
//
// UCR uses 8 decimal places (UNIT = 10^8).
// EVM standard tokens use 18 decimal places.
// The gap is bridged by multiplying by 10^10.

use urace_economics::{chain_dust, from_chain_units, to_chain_units, UNIT};

#[test]
fn round_trip() {
    for x in [0u64, 1, 100, 1_000_000, u64::MAX / 10_u64.pow(10)] {
        assert_eq!(
            from_chain_units(to_chain_units(x).unwrap()),
            x,
            "round-trip failed for x={x}"
        );
    }
}

#[test]
fn scale_factor() {
    // 1 base UCR unit = 10^10 EVM units
    assert_eq!(to_chain_units(1).unwrap(), 10_u128.pow(10));
}

#[test]
fn scale_factor_one_ucr() {
    // 1 UCR = UNIT base units; on-chain = UNIT * 10^10
    assert_eq!(
        to_chain_units(UNIT).unwrap(),
        UNIT as u128 * 10_u128.pow(10)
    );
}

#[test]
fn floor_rounding_below_one_unit() {
    // 10^10 - 1 EVM units is less than one full 8-decimal UCR unit → floor to 0
    assert_eq!(from_chain_units(10_u128.pow(10) - 1), 0);
}

#[test]
fn floor_rounding_exactly_one_unit() {
    assert_eq!(from_chain_units(10_u128.pow(10)), 1);
}

#[test]
fn dust_with_remainder() {
    assert_eq!(chain_dust(10_u128.pow(10) + 7), 7);
}

#[test]
fn dust_exact_unit_has_no_dust() {
    assert_eq!(chain_dust(10_u128.pow(10)), 0);
}

#[test]
fn dust_zero() {
    assert_eq!(chain_dust(0), 0);
}

#[test]
fn overflow_handled() {
    // u64::MAX * 10^10 ≈ 1.84e29 — fits in u128::MAX ≈ 3.4e38
    assert!(to_chain_units(u64::MAX).is_ok());
    // Spot-check: u64::MAX * 10^10
    let expected = u64::MAX as u128 * 10_u128.pow(10);
    assert_eq!(to_chain_units(u64::MAX).unwrap(), expected);
}

#[test]
fn round_trip_zero() {
    assert_eq!(from_chain_units(to_chain_units(0).unwrap()), 0);
}

#[test]
fn round_trip_max_safe() {
    // u64::MAX / 10^10 is the largest value that round-trips exactly.
    let x = u64::MAX / 10_u64.pow(10);
    assert_eq!(from_chain_units(to_chain_units(x).unwrap()), x);
}

#[test]
fn from_chain_units_monotone() {
    // from_chain_units must be monotonically non-decreasing.
    let values = [
        0u128,
        1,
        10_u128.pow(10) - 1,
        10_u128.pow(10),
        2 * 10_u128.pow(10),
    ];
    for w in values.windows(2) {
        assert!(
            from_chain_units(w[0]) <= from_chain_units(w[1]),
            "from_chain_units must be monotone: {} > {}",
            w[0],
            w[1]
        );
    }
}
