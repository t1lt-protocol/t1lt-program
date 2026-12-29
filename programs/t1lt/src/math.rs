//! Weighted pool maths in fixed point.
//!
//! `out = Bo * (1 - (Bi / (Bi + in)) ^ (Wi / Wo))` is computed as
//! `Bo * (1 - exp(-(Wi / Wo) * ln((Bi + in) / Bi)))`. Written this way a tiny
//! trade keeps its relative precision. Every step is rounded so that the result
//! is never above the exact value: the pool may keep a base unit, never lose one.

/// floor(ln 2 * 2^122)
const LN2_Q122: u128 = 3685402550398645220905377230689913818;
const LOW: u128 = u64::MAX as u128;
pub const BPS: u128 = 10_000;

/// floor(a * b / 2^128)
pub fn mul_hi(a: u128, b: u128) -> u128 {
    let (a1, a0) = (a >> 64, a & LOW);
    let (b1, b0) = (b >> 64, b & LOW);
    let low = a0 * b0;
    let mid1 = a0 * b1;
    let mid2 = a1 * b0;
    let carry = ((low >> 64) + (mid1 & LOW) + (mid2 & LOW)) >> 64;
    a1 * b1 + (mid1 >> 64) + (mid2 >> 64) + carry
}

/// floor(num * 2^128 / den), for num < den < 2^67.
fn fraction(num: u128, den: u128) -> u128 {
    let mut rem = num;
    let mut out = 0u128;
    for bits in [60u32, 60, 8] {
        let wide = rem << bits;
        out = (out << bits) | (wide / den);
        rem = wide % den;
    }
    out
}

/// ln(a / b) in Q122, rounded down, for a >= b > 0 and a < 2^66.
fn ln_ratio(a: u128, b: u128) -> u128 {
    let mut k = b.leading_zeros() - a.leading_zeros();
    if (b << k) > a {
        k -= 1;
    }
    let scaled = b << k;
    // a / (b * 2^k) is in [1, 2). ln m = 2 atanh((m - 1) / (m + 1)), all terms positive.
    let s = fraction(a - scaled, a + scaled);
    let square = mul_hi(s, s);
    let mut term = s;
    let mut sum = s;
    let mut n = 3u128;
    loop {
        term = mul_hi(term, square);
        if term == 0 {
            break;
        }
        sum += term / n;
        n += 2;
    }
    u128::from(k) * LN2_Q122 + (sum >> 5)
}

/// value * num / den in Q122, rounded down. None from 64 on, where exp(-x) is below any balance.
fn scale(value: u128, num: u128, den: u128) -> Option<u128> {
    let high = (value >> 64) * num;
    let (q1, r1) = (high / den, high % den);
    let q2 = ((r1 << 64) + (value & LOW) * num) / den;
    if q1 > LOW {
        return None;
    }
    (q1 << 64).checked_add(q2)
}

/// 1 - exp(-x) in Q128, never above the exact value. x is in Q122.
fn one_minus_exp(x: u128) -> u128 {
    let n = x / LN2_Q122;
    let rest = x.saturating_sub(n * (LN2_Q122 + 1)) << 6;
    // f * (1 - f/2 * (1 - f/3 * (1 - ...)))
    let mut h = u128::MAX;
    let mut i = 34u128;
    while i >= 2 {
        h = u128::MAX - mul_hi(rest, h) / i;
        i -= 1;
    }
    // 64 units in the last place cover every rounding above.
    let part = mul_hi(rest, h - 64);
    if n == 0 {
        return part;
    }
    let left = ((u128::MAX - part) >> n) + 1;
    u128::MAX - left
}

/// Tokens or collateral out for a net input. Rounded down, always below `balance_out`.
/// Balances are below 2^65, weights below 2^40.
pub fn out_given_in(balance_in: u128, weight_in: u128, balance_out: u128, weight_out: u128, net_in: u64) -> u128 {
    if net_in == 0 || balance_in == 0 || balance_out == 0 {
        return 0;
    }
    let ln = ln_ratio(balance_in + u128::from(net_in), balance_in);
    match scale(ln, weight_in, weight_out) {
        Some(x) => mul_hi(balance_out, one_minus_exp(x)),
        None => balance_out - 1,
    }
}

/// Fee rounded up, so the priced part is rounded down.
pub fn split_fee(amount_in: u64, fee_bps: u16) -> (u64, u64) {
    let fee = (u128::from(amount_in) * u128::from(fee_bps)).div_ceil(BPS) as u64;
    (fee, amount_in - fee)
}

/// Token and collateral weight as exact fractions of `10000 * duration`.
pub fn weights_at(start_bps: u16, end_bps: u16, start_at: i64, end_at: i64, now: i64) -> (u128, u128) {
    let duration = (end_at - start_at) as u128;
    let elapsed = now.clamp(start_at, end_at).abs_diff(start_at) as u128;
    let token = u128::from(start_bps) * (duration - elapsed) + u128::from(end_bps) * elapsed;
    (token, BPS * duration - token)
}

/// floor(a * b / d) with a 256-bit product. None when d is zero or the result does not fit.
pub fn mul_div(a: u128, b: u128, d: u128) -> Option<u128> {
    if d == 0 {
        return None;
    }
    if let Some(product) = a.checked_mul(b) {
        return Some(product / d);
    }
    let mut high = mul_hi(a, b);
    let mut low = a.wrapping_mul(b);
    if high >= d {
        return None;
    }
    for _ in 0..128 {
        let carry = high >> 127;
        high = (high << 1) | (low >> 127);
        low <<= 1;
        if carry == 1 || high >= d {
            high = high.wrapping_sub(d);
            low |= 1;
        }
    }
    Some(low)
}

/// Released part of an allocation, the same rule as `src/engine/vesting/schedule.ts`.
pub fn released(allocation: u64, initial_bps: u16, cliff: u32, vesting: u32, opens_at: i64, now: i64) -> u64 {
    if now < opens_at {
        return 0;
    }
    let elapsed = (now - opens_at) as u128;
    if vesting == 0 || elapsed >= u128::from(vesting) {
        return allocation;
    }
    let initial = (u128::from(allocation) * u128::from(initial_bps) / BPS) as u64;
    if elapsed < u128::from(cliff) {
        return initial;
    }
    initial + (u128::from(allocation - initial) * elapsed / u128::from(vesting)) as u64
}

pub struct Split {
    pub collateral: u64,
    pub tokens: u64,
}

/// What goes to the DEX, the same rule as `computeSettlement` in `src/engine/settlement`.
/// The price is `num / den`, collateral base units per token base unit.
pub fn liquidity_split(real_collateral: u64, liquidity_bps: u16, reserve: u64, num: u128, den: u128) -> Option<Split> {
    let wanted = u128::from(real_collateral) * u128::from(liquidity_bps) / BPS;
    let wanted_tokens = mul_div(wanted, den, num).unwrap_or(u128::MAX);
    if wanted_tokens <= u128::from(reserve) {
        return Some(Split { collateral: wanted as u64, tokens: wanted_tokens as u64 });
    }
    // A short reserve lowers the collateral side, so the opening price still holds.
    let collateral = mul_div(u128::from(reserve), num, den)?;
    Some(Split { collateral: collateral.min(wanted) as u64, tokens: reserve })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mul_div_matches_wide_products() {
        assert_eq!(mul_div(u128::MAX, 7, 7), Some(u128::MAX));
        assert_eq!(mul_div(1 << 100, 1 << 100, 1 << 90), Some(1 << 110));
        assert_eq!(mul_div(u128::MAX, u128::MAX, 1), None);
        assert_eq!(mul_div(u128::MAX, u128::MAX - 1, u128::MAX), Some(u128::MAX - 1));
        assert_eq!(mul_div(5, 5, 0), None);
    }

    #[test]
    fn never_pays_out_the_whole_pool() {
        for out in [2u128, 1_000, u128::from(u64::MAX)] {
            assert!(out_given_in(1, 9_900, out, 100, u64::MAX) < out);
        }
        assert_eq!(out_given_in(1_000, 1, 1_000, 1, 0), 0);
    }

    #[test]
    fn a_round_trip_never_gains() {
        let (bc, bt) = (500_000_000_000u128, 5_000_000_000_000_000u128);
        for (wt, wc) in [(9_000u128, 1_000u128), (5_000, 5_000), (100, 9_900)] {
            for net in [1u64, 999, 1_000_000, 2_500_000_000, 400_000_000_000] {
                let tokens = out_given_in(bc, wc, bt, wt, net);
                if tokens == 0 {
                    continue;
                }
                let back = out_given_in(bt - tokens, wt, bc + u128::from(net), wc, tokens as u64);
                assert!(back <= u128::from(net), "{net} came back as {back}");
            }
        }
    }

    #[test]
    fn vesting_edges() {
        assert_eq!(released(1_000, 2_000, 10, 100, 50, 49), 0);
        assert_eq!(released(1_000, 2_000, 10, 100, 50, 50), 200);
        assert_eq!(released(1_000, 2_000, 10, 100, 50, 59), 200);
        assert_eq!(released(1_000, 2_000, 10, 100, 50, 60), 280);
        assert_eq!(released(1_000, 2_000, 10, 100, 50, 149), 992);
        assert_eq!(released(1_000, 2_000, 10, 100, 50, 150), 1_000);
        assert_eq!(released(7, 0, 0, 0, 50, 50), 7);
    }

    /// Exact values from `scripts/vectors.py`, 80 decimal digits.
    #[test]
    fn matches_the_exact_vectors() {
        let raw = include_str!("../tests/vectors.txt");
        let mut worst = 0f64;
        let mut count = 0;
        for line in raw.lines().filter(|l| !l.starts_with('#')) {
            let v: Vec<u128> = line.split(' ').map(|x| x.parse().unwrap()).collect();
            let got = out_given_in(v[0], v[1], v[2], v[3], v[4] as u64);
            let exact = v[5];
            assert!(got <= exact, "pays more than exact: {line} got {got}");
            let gap = exact - got;
            assert!(gap <= 1 + exact / 1_000_000_000_000, "too low: {line} got {got}");
            if exact > 0 {
                worst = worst.max(gap as f64 / exact as f64 * if gap > 1 { 1.0 } else { 0.0 });
            }
            count += 1;
        }
        assert!(count > 5_000);
        println!("{count} vectors, worst relative gap above one unit: {worst:e}");
    }
}
