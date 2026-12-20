//! `double` literal rendering for the emitted source.
//!
//! The JVM backend bakes numeric literals with Java's `Double.toString`
//! format (shortest round-trip decimal, `.0` on integral values, `E`
//! scientific notation outside `[1e-3, 1e7)`). That format is *also* valid
//! Rust float-literal syntax — `60.0`, `1.0E-4`, `6.103515625E11` all parse
//! as `f64` in Rust, and both languages' renderings are the uniquely
//! round-tripping decimal of the same `f64`, so the values are bit-identical
//! across the two backends. The formatting is therefore ported unchanged
//! from `lisma-backend-jvm` (its `double` module) rather than re-derived;
//! only the special values need Rust-specific spellings
//! ([`rust_literal`]: `NaN`/`Infinity` have no literal syntax in either
//! language's `f64` grammar — Rust spells them `f64::NAN`,
//! `f64::INFINITY`, `f64::NEG_INFINITY`).

/// Renders `value` the way Java's `Double.toString` does.
///
/// Every finite result is a valid Rust float literal that parses back to the
/// exact same `f64`. `NaN` renders as `NaN` and the infinities as
/// `Infinity`/`-Infinity` (Java's raw `Double.toString` output — not Rust
/// literals); use [`rust_literal`] for the emitter's literal forms.
pub fn java_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .to_owned();
    }
    if value == 0.0 {
        // Java distinguishes the sign of zero: "-0.0"; Rust parses `-0.0`
        // as the negation of `0.0` — the same `f64`, bit-identical.
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .to_owned();
    }

    // Rust's `{:e}` yields the shortest round-trip digits in scientific form
    // ("d[.ddd]e<exp>"), the same digit sequence Java's Double.toString uses
    // (both produce the uniquely-round-tripping decimal). Re-format per Java
    // rules: value = digits x 10^exp with exactly one digit before the point.
    let scientific = format!("{:e}", value);
    let (sign, scientific) = match scientific.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", scientific.as_str()),
    };
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("lower-exp always has 'e'");
    let exponent: i32 = exponent.parse().expect("lower-exp exponent is an integer");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let digits = digits.as_str();

    if (-3..=6).contains(&exponent) {
        // Plain notation.
        let mut out = String::from(sign);
        if exponent >= 0 {
            let int_len = (exponent + 1) as usize;
            out.push_str(&digits[..digits.len().min(int_len)]);
            for _ in digits.len()..int_len {
                out.push('0');
            }
            out.push('.');
            if digits.len() > int_len {
                out.push_str(&digits[int_len..]);
            } else {
                out.push('0');
            }
        } else {
            out.push_str("0.");
            for _ in 0..(-exponent - 1) {
                out.push('0');
            }
            out.push_str(digits);
        }
        out
    } else {
        // Scientific notation: d[.ddd]E<exp>, at least one fractional digit.
        // Rust accepts the uppercase `E` exponent.
        let mut out = String::from(sign);
        out.push_str(&digits[..1]);
        out.push('.');
        if digits.len() > 1 {
            out.push_str(&digits[1..]);
        } else {
            out.push('0');
        }
        out.push('E');
        out.push_str(&exponent.to_string());
        out
    }
}

/// The emitter's literal form: like [`java_to_string`], but the values
/// without a literal syntax use the `f64::*` constants (`NaN` and the
/// infinities have no literal form in Rust).
pub fn rust_literal(value: f64) -> String {
    if value.is_nan() {
        "f64::NAN".to_owned()
    } else if value == f64::INFINITY {
        "f64::INFINITY".to_owned()
    } else if value == f64::NEG_INFINITY {
        "f64::NEG_INFINITY".to_owned()
    } else {
        java_to_string(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integral_values_carry_dot_zero() {
        assert_eq!(java_to_string(60.0), "60.0");
        assert_eq!(java_to_string(1.0), "1.0");
        assert_eq!(java_to_string(100.0), "100.0");
        assert_eq!(java_to_string(9_999_999.0), "9999999.0");
        assert_eq!(java_to_string(-100.0), "-100.0");
    }

    #[test]
    fn zeros_keep_their_sign() {
        assert_eq!(java_to_string(0.0), "0.0");
        assert_eq!(java_to_string(-0.0), "-0.0");
    }

    #[test]
    fn scientific_notation_thresholds() {
        // Plain notation for [1e-3, 1e7); scientific outside.
        assert_eq!(java_to_string(1e-3), "0.001");
        assert_eq!(java_to_string(1e-4), "1.0E-4");
        assert_eq!(java_to_string(1e6), "1000000.0");
        assert_eq!(java_to_string(1e7), "1.0E7");
        assert_eq!(java_to_string(6.103515625e11), "6.103515625E11");
        assert_eq!(java_to_string(1.85e-4), "1.85E-4");
    }

    #[test]
    fn shortest_round_trip_digits() {
        assert_eq!(java_to_string(0.1), "0.1");
        assert_eq!(java_to_string(9.80665), "9.80665");
        assert_eq!(java_to_string(0.0011), "0.0011");
        assert_eq!(java_to_string(0.1 * 0.2), "0.020000000000000004");
        assert_eq!(java_to_string(1.0 / 3.0), "0.3333333333333333");
        assert_eq!(java_to_string(-0.001), "-0.001");
    }

    #[test]
    fn subnormals_and_extremes() {
        assert_eq!(java_to_string(f64::from_bits(1)), "5.0E-324");
        assert_eq!(java_to_string(f64::MAX), "1.7976931348623157E308");
        assert_eq!(java_to_string(f64::MIN_POSITIVE), "2.2250738585072014E-308");
    }

    #[test]
    fn literal_forms_for_special_values() {
        assert_eq!(rust_literal(f64::NAN), "f64::NAN");
        assert_eq!(rust_literal(f64::INFINITY), "f64::INFINITY");
        assert_eq!(rust_literal(f64::NEG_INFINITY), "f64::NEG_INFINITY");
        assert_eq!(rust_literal(-0.0), "-0.0");
        assert_eq!(rust_literal(60.0), "60.0");
    }

    /// Every rendered literal must parse back to the exact same `f64`
    /// (the round-trip contract that makes the rendering behavior-neutral).
    #[test]
    fn rendered_literals_round_trip() {
        let values = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.1,
            1e-3,
            1e-4,
            1e6,
            1e7,
            1e-300,
            1e300,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            f64::MAX,
            0.1 * 0.2,
            std::f64::consts::PI,
            std::f64::consts::E,
            9.80665,
            1.0 / 3.0,
            6.103515625e11,
            781250.0,
            1.11111e-4,
            2.2250738585072014e-308,
        ];
        for value in values {
            let rendered = java_to_string(value);
            let parsed: f64 = rendered
                .parse()
                .unwrap_or_else(|e| panic!("'{rendered}' does not parse: {e}"));
            assert_eq!(
                parsed.to_bits(),
                value.to_bits(),
                "round-trip mismatch for {value:?} via '{rendered}'"
            );
        }
    }
}
