//! The lossy number conversions signal and scoring code needs, in one place: each says what it
//! loses, so call sites need no lint exemption of their own.

/// A count or a rate as `f32`: exact up to 2^24, rounded above.
#[allow(clippy::cast_precision_loss)]
pub const fn float(n: usize) -> f32 {
    n as f32
}

/// An `f64` result in the `f32` that samples and gains use.
#[allow(clippy::cast_possible_truncation)]
pub const fn narrow(v: f64) -> f32 {
    v as f32
}

/// The nearest whole number; saturates at `i32`'s ends, and NaN is 0.
#[allow(clippy::cast_possible_truncation)]
pub fn whole(v: f64) -> i32 {
    v.round() as i32
}

/// The whole part as an index; negative and NaN are 0.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const fn index(v: f64) -> usize {
    v as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_odd_values_have_a_defined_answer() {
        assert_eq!((whole(-9.5), whole(f64::NAN), whole(1e300)), (-10, 0, i32::MAX));
        assert_eq!((index(2.9), index(-1.0), index(f64::NAN)), (2, 0, 0));
    }
}
