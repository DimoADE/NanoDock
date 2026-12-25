//! Compile-time [`ShellBuildProfile`] descriptor for `nanodock-app` (`Lite` / `Full` / `Custom`).

use nano_shell_core::ShellBuildProfile;

/// Returns the compile-time feature manifest linked into this `nanodock-app` binary.
#[must_use]
pub(crate) fn compiled_shell_profile() -> ShellBuildProfile {
    let features: Vec<&'static str> = vec![
        #[cfg(feature = "feat-archive")]
        "feat-archive",
        #[cfg(feature = "feat-appmgr")]
        "feat-appmgr",
        #[cfg(feature = "feat-capture")]
        "feat-capture",
        #[cfg(feature = "feat-sysmon")]
        "feat-sysmon",
        #[cfg(feature = "feat-search")]
        "feat-search",
        #[cfg(feature = "feat-files")]
        "feat-files",
        #[cfg(feature = "feat-widgets")]
        "feat-widgets",
        #[cfg(feature = "feat-stage-manager")]
        "feat-stage-manager",
        #[cfg(feature = "feat-island")]
        "feat-island",
    ];

    ShellBuildProfile::new(
        env!("CARGO_PKG_VERSION"),
        cfg!(feature = "dev-tooling"),
        features,
    )
}

#[cfg(test)]
mod tests {
    use super::compiled_shell_profile;

    #[test]
    fn compiled_profile_matches_cargo_feature_flags() {
        let profile = compiled_shell_profile();
        assert_eq!(profile.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(profile.dev_tooling, cfg!(feature = "dev-tooling"));
        if cfg!(all(
            feature = "feat-archive",
            feature = "feat-appmgr",
            feature = "feat-capture",
            feature = "feat-sysmon",
            feature = "feat-search",
            feature = "feat-files",
            feature = "feat-widgets",
            feature = "feat-stage-manager",
            feature = "feat-island",
        )) {
            assert!(profile.is_full());
            assert!(profile.summary_line().contains("mode=full"));
        } else if cfg!(not(any(
            feature = "feat-archive",
            feature = "feat-appmgr",
            feature = "feat-capture",
            feature = "feat-sysmon",
            feature = "feat-search",
            feature = "feat-files",
            feature = "feat-widgets",
            feature = "feat-stage-manager",
            feature = "feat-island",
        ))) {
            assert!(profile.is_lite());
            assert!(profile.summary_line().contains("mode=lite"));
        }
    }
}
