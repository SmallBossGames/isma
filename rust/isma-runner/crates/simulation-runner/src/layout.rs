//! The result-column layout — port of `ResultColumnLayout`
//! (isma-solver/cli `ResultColumnLayout.kt`): the ordered column names of a
//! model's exchange stream, derived from the baked equation codes.
//!
//! The layout is a fixed protocol the orchestrator and the UI both rely on:
//!
//! 1. `TIME` — the integration time.
//! 2. `DE_<i>-<code>` — one per differential equation (state values; the
//!    TIME equation included — the compiler injects `TIME' = 1` as DE 0).
//! 3. `AE_<i>-<code>` — one per algebraic equation (algebraic RHS).
//! 4. `f<i>` — one per differential equation (differential RHS).
//!
//! The row builder ([`ResultColumnLayout.row`](self) in the JVM) lives with
//! the model ([`crate::model::NativeModel::on_result_point`]), which owns the
//! rhs buffer the row reads.

/// The column names for a model's DE/AE codes — port of
/// `ResultColumnLayout.buildNames`.
pub fn column_names(de_codes: &[String], ae_codes: &[String]) -> Vec<String> {
    let de_count = de_codes.len();
    let mut names = Vec::with_capacity(1 + de_count + ae_codes.len() + de_count);
    names.push("TIME".to_owned());
    for (index, code) in de_codes.iter().enumerate() {
        names.push(format!("DE_{index}-{code}"));
    }
    for (index, code) in ae_codes.iter().enumerate() {
        names.push(format!("AE_{index}-{code}"));
    }
    for index in 0..de_count {
        names.push(format!("f{index}"));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::column_names;

    fn owned(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn names_follow_the_frozen_layout() {
        // The fixture artifact's codes: DE [TIME, x], AE [a].
        let names = column_names(&owned(&["TIME", "x"]), &owned(&["a"]));
        assert_eq!(
            names,
            owned(&["TIME", "DE_0-TIME", "DE_1-x", "AE_0-a", "f0", "f1"])
        );
    }

    #[test]
    fn no_algebraic_equations() {
        let names = column_names(&owned(&["TIME", "y"]), &[]);
        assert_eq!(names, owned(&["TIME", "DE_0-TIME", "DE_1-y", "f0", "f1"]));
    }

    #[test]
    fn column_count_matches_the_row_width() {
        // TIME + DE + AE + f = 1 + 2·de + ae (the writer and the model's
        // row buffer agree on this).
        let de = owned(&["TIME", "x", "z"]);
        let ae = owned(&["a", "b"]);
        let names = column_names(&de, &ae);
        assert_eq!(names.len(), 1 + 2 * de.len() + ae.len());
        assert_eq!(names[0], "TIME");
        assert_eq!(names.last().unwrap(), "f2");
    }
}
