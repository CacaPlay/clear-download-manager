use std::env;

fn main() {
    if env::var_os("CARGO_FEATURE_QA_COMPONENT_MANAGER").is_some() {
        if env::var_os("CARGO_FEATURE_GITHUB_UPDATER").is_some() {
            panic!("QA component build rejected: the GitHub updater feature is production-only");
        }
        let speed_demo = env::var_os("CARGO_FEATURE_QA_MEDIA_SPEED_DEMO").is_some();
        if speed_demo {
            println!("cargo:rerun-if-env-changed=CDM_SPEED_DEMO_PUBLIC_KEY");
            let key = env::var("CDM_SPEED_DEMO_PUBLIC_KEY")
                .expect("speed demo requires an ephemeral public key");
            assert!(key.len() == 44, "invalid speed demo public key");
        }
        let expected_identifier = if speed_demo {
            "lat.cacaplay.cleardownloadmanager.qa.speed"
        } else {
            "lat.cacaplay.cleardownloadmanager.qa"
        };
        for (name, expected) in [
            ("CDM_QA_EXPECTED_IDENTIFIER", expected_identifier),
            (
                "CDM_QA_EXPECTED_COMPONENT_ENDPOINT",
                "http://127.0.0.1:49301/component-catalog-v1.json",
            ),
            (
                "CDM_QA_EXPECTED_COMPONENT_KEY_ID",
                "component-catalog-qa-20260927",
            ),
        ] {
            println!("cargo:rerun-if-env-changed={name}");
            let actual = env::var(name).unwrap_or_default();
            if actual != expected {
                panic!("QA component build rejected: {name} must equal its fixed QA value");
            }
        }
    }
    tauri_build::build()
}
