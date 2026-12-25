use super::*;

#[test]
fn parse_kelvin_celsius_covers_kelvin_tenth_kelvin_boundaries_and_anomalies() {
    let valid_cases = [
        (283.15, 10.0),    // exact lower bound in K
        (318.15, 45.0),    // typical warm CPU in K
        (398.15, 125.0),   // exact upper bound in K
        (2831.5, 10.0),    // exact lower bound in 0.1K
        (3231.5, 50.0),    // typical 0.1K ACPI High Precision Temperature
        (3981.5, 125.0),   // exact upper bound in 0.1K
    ];
    for (raw, expected) in valid_cases {
        let parsed = parse_kelvin_celsius(raw).unwrap_or_else(|| panic!("expected Some for {raw}"));
        assert!(
            (parsed - expected).abs() < 0.05,
            "raw={raw} parsed={parsed} expected={expected}"
        );
    }

    let invalid_cases = [
        0.0,
        -100.0,
        -273.15,
        273.15,           // 0 C (< 10 C)
        283.0,            // 9.85 C (< 10 C)
        398.5,            // 125.35 C (> 125 C)
        500.0,            // 226.85 C (> 125 C)
        2000.0,           // 1726.85 C (> 125 C)
        2000.1,           // 0.1K path -> -73.14 C (< 10 C)
        2830.0,           // 9.85 C (< 10 C)
        3985.0,           // 125.35 C (> 125 C)
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN,
        f64::MAX,
    ];
    for raw in invalid_cases {
        assert_eq!(parse_kelvin_celsius(raw), None, "expected None for {raw:?}");
    }
}

#[test]
fn select_primary_temperature_enforces_precedence_and_filters_outliers() {
    struct Case {
        name: &'static str,
        acpi: Option<f32>,
        gpu: Option<f32>,
        storage: Option<f32>,
        expected: Option<(ThermalSource, f32)>,
    }

    let cases = [
        Case {
            name: "reliable acpi beats gpu and storage",
            acpi: Some(54.0),
            gpu: Some(48.0),
            storage: Some(39.0),
            expected: Some((ThermalSource::Acpi, 54.0)),
        },
        Case {
            name: "boundary reliable acpi 20.0C wins",
            acpi: Some(20.0),
            gpu: Some(60.0),
            storage: Some(40.0),
            expected: Some((ThermalSource::Acpi, 20.0)),
        },
        Case {
            name: "low static acpi stub overridden by gpu",
            acpi: Some(16.85),
            gpu: Some(50.0),
            storage: Some(38.0),
            expected: Some((ThermalSource::Gpu, 50.0)),
        },
        Case {
            name: "low static acpi stub overridden by storage when gpu absent",
            acpi: Some(16.85),
            gpu: None,
            storage: Some(38.0),
            expected: Some((ThermalSource::Storage, 38.0)),
        },
        Case {
            name: "low acpi used as final fallback when no gpu or storage",
            acpi: Some(16.85),
            gpu: None,
            storage: None,
            expected: Some((ThermalSource::Acpi, 16.85)),
        },
        Case {
            name: "nan and inf sensors are discarded in favor of valid storage",
            acpi: Some(f32::NAN),
            gpu: Some(f32::INFINITY),
            storage: Some(41.0),
            expected: Some((ThermalSource::Storage, 41.0)),
        },
        Case {
            name: "negative and over-range readings are all rejected",
            acpi: Some(-5.0),
            gpu: Some(126.0),
            storage: Some(9.9),
            expected: None,
        },
        Case {
            name: "neg-infinity and none yield none",
            acpi: Some(f32::NEG_INFINITY),
            gpu: None,
            storage: None,
            expected: None,
        },
        Case {
            name: "all none yields none",
            acpi: None,
            gpu: None,
            storage: None,
            expected: None,
        },
    ];

    for case in cases {
        let got = select_primary_temperature(case.acpi, case.gpu, case.storage);
        let expected = case.expected.map(|(source, celsius)| ThermalReading { celsius, source });
        assert_eq!(got, expected, "case={}", case.name);
    }
}

#[test]
fn live_system_thermal_probe_caches_within_rate_limit_and_never_panics() {
    let mut probe = SystemThermalProbe::new();
    let first = probe.sample();
    if let Some(reading) = first {
        assert!((MIN_VALID_TEMP_C..=MAX_VALID_TEMP_C).contains(&reading.celsius));
    }
    // Immediate second call hits rate-limit cache and returns identical reading.
    let second = probe.sample();
    assert_eq!(first, second);
}
