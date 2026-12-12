//! Native render coverage for the exact document consumed by the browser probe.
#![cfg(not(target_arch = "wasm32"))]
#[path = "../examples/support/legacy_primary.rs"]
mod fixture;

#[test]
fn legacy_primary_fixture_renders_a_real_module_and_host_controls() {
    use this_descriptor::{CheckProfile, CustomRegistry};
    fixture::descriptor()
        .check(&CustomRegistry::default(), CheckProfile::Compiled)
        .expect("module accepted by the existing descriptor contract");
    for theme in fixture::THEMES {
        let html = fixture::surface(theme);
        for expected in [
            "vw-view vw-accent-info",
            "vw-view-body",
            "title=\"save\"",
            "Module action",
            "Missing row",
            "vw-btn vw-btn--primary",
            "vw-btn vw-btn--secondary",
            "vw-btn vw-btn--danger",
        ] {
            assert!(
                html.contains(expected),
                "{expected} missing for {}",
                theme.name
            );
        }
        assert_eq!(html.matches("vw-btn--primary").count(), 2);
        for (label, disabled) in [("Module action", false), ("Missing row", true)] {
            let tag = html
                .split("<button")
                .skip(1)
                .find(|tag| tag.split("</button>").next().unwrap().contains(label))
                .expect("module button");
            let attributes = tag.split('>').next().unwrap();
            assert!(attributes.contains("class=\"vw-btn\""));
            assert_eq!(attributes.contains("disabled"), disabled);
        }
        assert!(html.contains(theme.tokens));
    }
    let html = fixture::document();
    assert!(html.contains(this_ui::views::CSS));
    assert_eq!(html.matches("data-theme=").count(), fixture::THEMES.len());
}
