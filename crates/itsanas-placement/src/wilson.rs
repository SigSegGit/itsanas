//! What a count of probes says about a host, at the least: the lower end of
//! the Wilson score interval, in integers.
//!
//! A host answered `seen` of `probes` dials. The share alone overstates a
//! short record: 10 of 10 is not 100 %. Wilson's lower bound at 95 %
//! confidence (z = 1.96) is what the record supports from its first day:
//! 50 of 50 is at least 92.8 %, 400 of 400 at least 99.0 %, and one missed
//! probe in fifty brings it to 89.5 %. No floating point, for the reason the
//! crate gives: two machines reading one count must reach one figure.

use crate::uptime::PerMille;

/// z² for 95 % confidence, in ten-thousandths: 1.96² = 3.8416.
const Z2: u128 = 38_416;
/// The scale `Z2` is written in.
const SCALE: u128 = 10_000;

/// The Wilson lower bound of `seen` answers in `probes` dials, per mille,
/// rounded down; `None` with no probe at all. A `seen` above `probes` is
/// read as `probes`: a count that says more than was asked is not believed.
#[must_use]
pub fn wilson_lower(seen: u32, probes: u32) -> Option<PerMille> {
    if probes == 0 {
        return None;
    }
    let n = u128::from(probes);
    let s = u128::from(seen.min(probes));
    // n · LB = (s + z²/2 − z·√(s(n−s)/n + z²/4)) / (1 + z²/n), times SCALE.
    // The root is rounded up and its inside too, so the bound only errs low.
    let inside = (SCALE * Z2 * s * (n - s)).div_ceil(n) + (Z2 * Z2).div_ceil(4);
    let root = ceil_sqrt(inside);
    let above = (s * SCALE + Z2 / 2).saturating_sub(root);
    let below = n * SCALE + Z2;
    Some(PerMille::try_from(above * 1000 / below).unwrap_or(1000))
}

/// The smallest `r` with `r² ≥ value`.
fn ceil_sqrt(value: u128) -> u128 {
    if value < 2 {
        return value;
    }
    // Newton's method from above, then the last step checked by hand.
    let mut root = value;
    let mut next = u128::midpoint(root, value / root);
    while next < root {
        root = next;
        next = u128::midpoint(root, value / root);
    }
    if root * root < value { root + 1 } else { root }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_perfect_record_is_not_a_hundred_percent() {
        assert_eq!(wilson_lower(0, 0), None, "no probe is no measure");
        assert_eq!(wilson_lower(50, 50), Some(928));
        assert_eq!(wilson_lower(400, 400), Some(990));
        assert_eq!(wilson_lower(49, 50), Some(895));
        assert_eq!(wilson_lower(0, 50), Some(0));
        assert_eq!(wilson_lower(60, 50), wilson_lower(50, 50));
        // Every count up to a few thousand: the bound never exceeds the share,
        // and one more answered probe never lowers it.
        for probes in 1..=300u32 {
            let mut last = 0;
            for seen in 0..=probes {
                let bound = u32::from(wilson_lower(seen, probes).unwrap());
                assert!(bound * probes <= seen * 1000, "{seen}/{probes}: {bound}");
                assert!(bound >= last, "{seen}/{probes}");
                last = bound;
            }
        }
        assert_eq!(ceil_sqrt(17), 5);
        assert_eq!(ceil_sqrt(16), 4);
    }
}
