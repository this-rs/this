//! Protocol tests run without a microphone. The Swift PCM probe runs on macOS and
//! does not exercise AVAudioEngine, permission prompts, echo or device latency.
use serde_json::json;
use this_platform::capability::Capability;
use this_platform::device_bridge::{METHODS, capability_of, complete_args, missing_args};

#[test]
fn stream_commands_require_microphone_capability_and_explicit_session() {
    for method in [
        "microphoneStreamStart",
        "microphoneStreamRead",
        "microphoneStreamStop",
    ] {
        assert!(METHODS.contains(&method));
        assert_eq!(
            capability_of(method, &json!({})),
            Some(Capability::Microphone)
        );
        assert_eq!(missing_args(method, &json!({})), vec!["session"]);
        assert!(missing_args(method, &json!({"session":"capture"})).is_empty());
    }
    assert_eq!(
        complete_args("microphoneStreamStart", &json!({"session":"capture"}), 0.0)["chunk_ms"],
        2000
    );
}

#[cfg(target_os = "macos")]
#[test]
fn bounded_pcm_and_signal_are_exercised_in_swift() {
    use std::{fs, path::Path, process::Command};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("this-microphone-pcm-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("main.swift");
    fs::copy(
        root.join("tests/fixtures/microphone_pcm_probe.swift"),
        &source,
    )
    .unwrap();
    let executable = dir.join("probe");
    let built = Command::new("swiftc")
        .arg(root.join("macos/Sources/microphone_pcm.swift"))
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("swiftc is required on macOS");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new(&executable).output().unwrap();
    let _ = fs::remove_dir_all(dir);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}
