//! The static registry — the ten names in the exact order the JVM
//! `--list-methods` emits (lexicographic: `IntegrationMethodsLibrary`
//! returns `methods.keys.sorted()`, lib-utils `IntegrationMethodsLibrary.kt:11`,
//! printed by cli `SimulationRunnerCli.kt:64`), every factory producing a
//! working method, and the feature sets matching the JVM declarations.

use super::*;

/// The frozen ten-name list in the JVM emission order (the task doc's
/// acceptance criterion: byte-matches the JVM runner's `--list-methods`
/// output; the live diff happens in Task 09's gate).
const JVM_METHOD_NAMES: [&str; 10] = [
    "Euler",
    "Implicit Euler",
    "MK 2-2",
    "Radau 5",
    "Runge-Kutta 2",
    "Runge-Kutta 2-3",
    "Runge-Kutta 3",
    "Runge-Kutta 3-1",
    "Runge-Kutta-Fehlberg",
    "Runge-Kutta-Merson",
];

#[test]
fn registry_lists_the_ten_names_in_jvm_order() {
    let names: Vec<&str> = method_names().collect();
    assert_eq!(names, JVM_METHOD_NAMES);
}

#[test]
fn registry_creates_a_working_method_for_every_name() {
    for name in JVM_METHOD_NAMES {
        let mut method = create_method(name).unwrap_or_else(|| panic!("registry: {name}"));
        assert_eq!(method.name(), name, "factory name mismatch for {name}");
        // One fixed step of y' = y over [0, 0.25]: every method advances to
        // a finite state strictly between 1 and 1.5 (R(0.25) ∈ (1, 4/3]
        // across the family).
        let mut model = TestModel::new(vec![1.0]);
        let params = IntegrationParams::new(0.0, 0.25, 0.25);
        method.integrate(&mut model, &params);
        let y = &model.points().last().expect("a result point").1;
        assert!(
            y[0].is_finite() && (1.0..1.5).contains(&y[0]),
            "{name}: expected a working step, got y(0.25) = {}",
            y[0]
        );
    }
}

#[test]
fn registry_rejects_unknown_names() {
    // The JVM throws IllegalArgumentException("Unknown integration method:
    // $name"); the Rust counterpart is None (the caller formats the message).
    assert!(create_method("Runge-Kutta 4").is_none());
    assert!(create_method("").is_none());
    assert!(create_method("euler").is_none(), "names are case-sensitive");
}

#[test]
fn registry_feature_sets_match_the_jvm_declarations() {
    // The JVM declarations: the RkMethod family derives them from the
    // tableau (accuracy when an embedded error estimate exists, stability
    // when a bound exists, events always); the implicit family declares
    // {ACCURACY_CONTROL, EVENT_DETECTION} explicitly; rk23 overrides
    // hasAccuracyControl.
    let expected: [(&str, MethodFeatures); 10] = [
        (
            "Euler",
            MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Implicit Euler",
            MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "MK 2-2",
            MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Radau 5",
            MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Runge-Kutta 2",
            MethodFeatures::ACCURACY_CONTROL
                .union(MethodFeatures::STABILITY_CONTROL)
                .union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Runge-Kutta 2-3",
            MethodFeatures::ACCURACY_CONTROL
                .union(MethodFeatures::STABILITY_CONTROL)
                .union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Runge-Kutta 3",
            MethodFeatures::ACCURACY_CONTROL
                .union(MethodFeatures::STABILITY_CONTROL)
                .union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Runge-Kutta 3-1",
            MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Runge-Kutta-Fehlberg",
            MethodFeatures::ACCURACY_CONTROL
                .union(MethodFeatures::STABILITY_CONTROL)
                .union(MethodFeatures::EVENT_DETECTION),
        ),
        (
            "Runge-Kutta-Merson",
            MethodFeatures::ACCURACY_CONTROL
                .union(MethodFeatures::STABILITY_CONTROL)
                .union(MethodFeatures::EVENT_DETECTION),
        ),
    ];
    for (name, features) in expected {
        let method = create_method(name).expect("registered");
        assert_eq!(
            method.features(),
            features,
            "{name}: feature set mismatch (got {}, expected {})",
            method.features().bits(),
            features.bits()
        );
    }
}
