//! Parsed CLI parameters — port of `RunnerParams`
//! (isma-solver/cli `RunnerParams.kt`).
//!
//! The CLI is invoked with `--name value` pairs and boolean flags. Required
//! options: `--model`, `--start`, `--end`, `--step`, `--method`. Optional:
//! `--accuracy`, `--accuracy-enabled`, `--stability-enabled`, `--gamma`,
//! `--low-border`.
//!
//! The parse order and the error messages mirror the JVM exactly (they are
//! the observable contract — `SimulationRunnerCli.fail` prints them):
//!
//! 1. the scan, in argument order: a non-`--` argument → `Unexpected
//!    argument: <arg>`; an unknown option → `Unknown option: <arg>`; a value
//!    option without a following argument → `Missing value for <arg>` (the
//!    JVM consumes the next argument unconditionally — even `--start` as a
//!    value, `RunnerParams.kt:49-51`);
//! 2. the required check, in the JVM set order (`model`, `start`, `end`,
//!    `step`, `method`) → `Missing required option --<name>`;
//! 3. `--step` numeric, then positive → `Option --step must be positive`;
//! 4. the remaining numerics in construction order (`start`, `end`,
//!    `accuracy`, `gamma`, `low-border`).
//!
//! Numeric parse failures carry the JVM `NumberFormatException` text
//! (`For input string: "<value>"`) — the message the JVM `fail()` would print.
//!
//! Deviation (exotic inputs only): Rust's `f64` parser accepts `inf`/`NaN`
//! forms case-insensitively and underscores as digit separators, while Java's
//! `Double.parseDouble` accepts `f`/`d` suffixes and surrounding whitespace.
//! Ordinary decimal inputs behave identically.

use simulation_api::IntegrationParams;

/// Value options (`RunnerParams.kt:24-26`).
const VALUE_OPTIONS: [&str; 8] = [
    "model",
    "start",
    "end",
    "step",
    "method",
    "accuracy",
    "gamma",
    "low-border",
];

/// Boolean flags (`RunnerParams.kt:27`).
const FLAG_OPTIONS: [&str; 2] = ["accuracy-enabled", "stability-enabled"];

/// Required options in the JVM's check order — `setOf` preserves insertion
/// order, and the missing-required scan iterates it (`RunnerParams.kt:28,56-58`).
const REQUIRED: [&str; 5] = ["model", "start", "end", "step", "method"];

/// Parsed command-line parameters for the simulation runner CLI — port of the
/// Kotlin `RunnerParams` data class.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerParams {
    /// Model artifact path (`--model`).
    pub model: String,
    /// Simulation start time (`--start`).
    pub start: f64,
    /// Simulation end time (`--end`).
    pub end: f64,
    /// Initial integration step (`--step`, positive).
    pub step: f64,
    /// Integration method name (`--method`).
    pub method: String,
    /// Target accuracy (`--accuracy`, default 0.0).
    pub accuracy: f64,
    /// Accuracy control enabled (`--accuracy-enabled`).
    pub accuracy_enabled: bool,
    /// Stability control enabled (`--stability-enabled`).
    pub stability_enabled: bool,
    /// Event-detection gamma (`--gamma`; reserved — the methods' event search
    /// is bisection, so this is accepted but unused, a known gap ported from
    /// the JVM runner).
    pub gamma: Option<f64>,
    /// Event-detection step lower bound (`--low-border`).
    pub low_border: Option<f64>,
}

impl RunnerParams {
    /// Parses [args] into a [RunnerParams] — port of `RunnerParams.parse`.
    ///
    /// `Err` carries the message the JVM `fail()` would print (see the module
    /// docs for the order).
    pub fn parse(args: &[String]) -> Result<Self, String> {
        // The JVM collects into a LinkedHashMap/LinkedHashSet: a repeated
        // option keeps the last value (map overwrite), insertion order for
        // the required scan.
        let mut values: Vec<(&str, &str)> = Vec::new();
        let mut flags: Vec<&str> = Vec::new();

        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            let Some(name) = arg.strip_prefix("--") else {
                return Err(format!("Unexpected argument: {arg}"));
            };
            if FLAG_OPTIONS.contains(&name) {
                flags.push(name);
            } else if VALUE_OPTIONS.contains(&name) {
                let Some(value) = args.get(index + 1) else {
                    return Err(format!("Missing value for {arg}"));
                };
                values.push((name, value));
                index += 1;
            } else {
                return Err(format!("Unknown option: {arg}"));
            }
            index += 1;
        }

        for required in REQUIRED {
            if value_of(&values, required).is_none() {
                return Err(format!("Missing required option --{required}"));
            }
        }

        // `require(values.getValue("step").toDouble() > 0.0)` (RunnerParams.kt:59):
        // the numeric parse error surfaces before the positivity check. NaN
        // fails `> 0.0` in both languages.
        let step = parse_double(value_of(&values, "step").unwrap())?;
        if step.is_nan() || step <= 0.0 {
            return Err("Option --step must be positive".to_owned());
        }

        // Construction order of the Kotlin data class (RunnerParams.kt:61-72):
        // start, end, then the optional numerics.
        let start = parse_double(value_of(&values, "start").unwrap())?;
        let end = parse_double(value_of(&values, "end").unwrap())?;
        let accuracy = match value_of(&values, "accuracy") {
            Some(value) => parse_double(value)?,
            None => 0.0,
        };
        let gamma = match value_of(&values, "gamma") {
            Some(value) => Some(parse_double(value)?),
            None => None,
        };
        let low_border = match value_of(&values, "low-border") {
            Some(value) => Some(parse_double(value)?),
            None => None,
        };

        Ok(Self {
            model: value_of(&values, "model").unwrap().to_owned(),
            start,
            end,
            step,
            method: value_of(&values, "method").unwrap().to_owned(),
            accuracy,
            accuracy_enabled: flags.contains(&"accuracy-enabled"),
            stability_enabled: flags.contains(&"stability-enabled"),
            gamma,
            low_border,
        })
    }

    /// The method-facing parameters — the JVM `RunnerParams.toIntegrationParams()`
    /// (`SimulationRunner.kt:70-79`).
    pub fn integration_params(&self) -> IntegrationParams {
        IntegrationParams {
            t0: self.start,
            t_end: self.end,
            initial_step: self.step,
            accuracy: self.accuracy,
            accuracy_enabled: self.accuracy_enabled,
            stability_enabled: self.stability_enabled,
            event_gamma: self.gamma,
            event_step_low_bound: self.low_border,
        }
    }
}

/// The last value recorded for [name] — the LinkedHashMap overwrite semantics.
fn value_of<'a>(values: &'a [(&'a str, &'a str)], name: &str) -> Option<&'a str> {
    values
        .iter()
        .rev()
        .find(|(option, _)| *option == name)
        .map(|(_, value)| *value)
}

/// `String.toDouble()` — the error text mirrors the JVM
/// `NumberFormatException("For input string: \"…\"")` message.
fn parse_double(value: &str) -> Result<f64, String> {
    value
        .parse()
        .map_err(|_| format!("For input string: \"{value}\""))
}

#[cfg(test)]
mod tests {
    use super::RunnerParams;

    fn args(pairs: &[&str]) -> Vec<String> {
        pairs.iter().map(|s| (*s).to_owned()).collect()
    }

    fn parse(pairs: &[&str]) -> Result<RunnerParams, String> {
        RunnerParams::parse(&args(pairs))
    }

    const MINIMAL: [&str; 10] = [
        "--model", "m.so", "--start", "0", "--end", "1", "--step", "0.1", "--method", "Euler",
    ];

    #[test]
    fn minimal_args_parse_with_jvm_defaults() {
        let params = parse(&MINIMAL).expect("minimal args parse");
        assert_eq!(params.model, "m.so");
        assert_eq!(params.start, 0.0);
        assert_eq!(params.end, 1.0);
        assert_eq!(params.step, 0.1);
        assert_eq!(params.method, "Euler");
        // The RunnerParams defaults (RunnerParams.kt:67-71).
        assert_eq!(params.accuracy, 0.0);
        assert!(!params.accuracy_enabled);
        assert!(!params.stability_enabled);
        assert_eq!(params.gamma, None);
        assert_eq!(params.low_border, None);
    }

    #[test]
    fn all_options_and_flags_parse() {
        let params = parse(&[
            "--model",
            "m.so",
            "--start",
            "-2.5",
            "--end",
            "3",
            "--step",
            "0.01",
            "--method",
            "Radau 5",
            "--accuracy",
            "1e-6",
            "--accuracy-enabled",
            "--stability-enabled",
            "--gamma",
            "0.5",
            "--low-border",
            "1e-9",
        ])
        .expect("full args parse");
        assert_eq!(params.start, -2.5);
        assert_eq!(params.method, "Radau 5");
        assert_eq!(params.accuracy, 1e-6);
        assert!(params.accuracy_enabled);
        assert!(params.stability_enabled);
        assert_eq!(params.gamma, Some(0.5));
        assert_eq!(params.low_border, Some(1e-9));
    }

    #[test]
    fn missing_required_reports_in_jvm_set_order() {
        // The JVM REQUIRED set order: model, start, end, step, method.
        assert_eq!(parse(&[]).unwrap_err(), "Missing required option --model");
        assert_eq!(
            parse(&["--start", "0"]).unwrap_err(),
            "Missing required option --model"
        );
        assert_eq!(
            parse(&["--model", "m"]).unwrap_err(),
            "Missing required option --start"
        );
        assert_eq!(
            parse(&["--model", "m", "--start", "0", "--end", "1"]).unwrap_err(),
            "Missing required option --step"
        );
        assert_eq!(
            parse(&["--model", "m", "--start", "0", "--end", "1", "--step", "1"]).unwrap_err(),
            "Missing required option --method"
        );
    }

    #[test]
    fn unknown_option_and_unexpected_argument() {
        assert_eq!(
            parse(&["--model", "x", "--bogus", "1"]).unwrap_err(),
            "Unknown option: --bogus"
        );
        // `--list-methods` is intercepted by main() before parsing; parse()
        // itself rejects it like any unknown option.
        assert_eq!(
            parse(&["--list-methods"]).unwrap_err(),
            "Unknown option: --list-methods"
        );
        assert_eq!(parse(&["x"]).unwrap_err(), "Unexpected argument: x");
        assert_eq!(
            parse(&["-model"]).unwrap_err(),
            "Unexpected argument: -model"
        );
        // A bare `--` strips to an empty name: unknown, like the JVM.
        assert_eq!(parse(&["--"]).unwrap_err(), "Unknown option: --");
    }

    #[test]
    fn missing_value_for_trailing_option() {
        assert_eq!(
            parse(&["--model", "m", "--start", "0", "--end", "1", "--step", "1", "--method"])
                .unwrap_err(),
            "Missing value for --method"
        );
        assert_eq!(
            parse(&["--model", "m", "--start", "0", "--end", "1", "--step", "0.5", "--gamma"])
                .unwrap_err(),
            "Missing value for --gamma"
        );
    }

    #[test]
    fn value_option_consumes_next_argument_unconditionally() {
        // The JVM checks only `i + 1 < args.size` (RunnerParams.kt:49-50): a
        // `--`-prefixed argument is consumed as the value — `--model` takes
        // `--end` here, leaving `--start` missing.
        assert_eq!(
            parse(&["--model", "--end", "--step", "1", "--method", "Euler"]).unwrap_err(),
            "Missing required option --start"
        );
        // The consumed argument disappears from the parse entirely: a value
        // option can take another option's name as its value.
        let params = parse(&[
            "--model", "--step", "--start", "0", "--end", "1", "--step", "0.5", "--method", "Euler",
        ])
        .expect("consumed option parses");
        assert_eq!(params.model, "--step");
    }

    #[test]
    fn non_positive_step_is_rejected() {
        let with_step = |step: &str| {
            parse(&[
                "--model", "m", "--start", "0", "--end", "1", "--step", step, "--method", "Euler",
            ])
            .unwrap_err()
        };
        assert_eq!(with_step("0"), "Option --step must be positive");
        assert_eq!(with_step("-0.5"), "Option --step must be positive");
        assert_eq!(with_step("NaN"), "Option --step must be positive");
        // A tiny positive step parses (no lower bound in the JVM).
        assert!(parse(&[
            "--model", "m", "--start", "0", "--end", "1", "--step", "1e-300", "--method", "Euler"
        ])
        .is_ok());
    }

    #[test]
    fn numeric_errors_carry_the_jvm_message_and_order() {
        let with = |pairs: &[&str]| parse(pairs).unwrap_err();
        // step is checked first (RunnerParams.kt:59), before start/end.
        assert_eq!(
            with(&[
                "--model", "m", "--start", "abc", "--end", "xyz", "--step", "bad", "--method",
                "Euler"
            ]),
            "For input string: \"bad\""
        );
        assert_eq!(
            with(&[
                "--model", "m", "--start", "abc", "--end", "xyz", "--step", "1", "--method",
                "Euler"
            ]),
            "For input string: \"abc\""
        );
        assert_eq!(
            with(&[
                "--model", "m", "--start", "0", "--end", "xyz", "--step", "1", "--method", "Euler"
            ]),
            "For input string: \"xyz\""
        );
        assert_eq!(
            with(&[
                "--model",
                "m",
                "--start",
                "0",
                "--end",
                "1",
                "--step",
                "1",
                "--method",
                "Euler",
                "--accuracy",
                "nope"
            ]),
            "For input string: \"nope\""
        );
        assert_eq!(
            with(&[
                "--model", "m", "--start", "0", "--end", "1", "--step", "1", "--method", "Euler",
                "--gamma", "nope"
            ]),
            "For input string: \"nope\""
        );
        assert_eq!(
            with(&[
                "--model",
                "m",
                "--start",
                "0",
                "--end",
                "1",
                "--step",
                "1",
                "--method",
                "Euler",
                "--low-border",
                "nope"
            ]),
            "For input string: \"nope\""
        );
    }

    #[test]
    fn repeated_option_keeps_the_last_value() {
        // The JVM LinkedHashMap overwrite (RunnerParams.kt:50).
        let params = parse(&[
            "--model", "first", "--model", "last", "--start", "0", "--end", "1", "--step", "1",
            "--method", "Euler",
        ])
        .expect("repeated option parses");
        assert_eq!(params.model, "last");
    }

    #[test]
    fn integration_params_mapping() {
        let params = parse(&[
            "--model",
            "m",
            "--start",
            "1",
            "--end",
            "2",
            "--step",
            "0.5",
            "--method",
            "Euler",
            "--accuracy",
            "1e-3",
            "--accuracy-enabled",
            "--stability-enabled",
            "--gamma",
            "0.25",
            "--low-border",
            "1e-6",
        ])
        .expect("parse");
        let integration = params.integration_params();
        assert_eq!(integration.t0, 1.0);
        assert_eq!(integration.t_end, 2.0);
        assert_eq!(integration.initial_step, 0.5);
        assert_eq!(integration.accuracy, 1e-3);
        assert!(integration.accuracy_enabled);
        assert!(integration.stability_enabled);
        assert_eq!(integration.event_gamma, Some(0.25));
        assert_eq!(integration.event_step_low_bound, Some(1e-6));
    }
}
