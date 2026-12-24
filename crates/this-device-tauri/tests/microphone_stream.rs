//! Protocol tests run without a microphone. The Swift PCM probe runs on macOS and
//! does not exercise AVAudioEngine, permission prompts, echo or device latency.
use serde_json::json;
use this_device_tauri::families::camera_mic::{MicrophoneAec, MicrophoneStreamReply};
use this_platform::capability::Capability;
use this_platform::device_bridge::{METHODS, capability_of, complete_args, missing_args};

#[test]
fn stream_commands_require_microphone_capability_and_explicit_session() {
    for method in [
        "microphoneStreamStart",
        "microphoneStreamRead",
        "microphoneStreamStop",
        "microphoneStreamConclude",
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

#[test]
fn stop_reply_can_carry_the_final_partial_pcm_chunk() {
    let reply: MicrophoneStreamReply = serde_json::from_value(json!({
        "kind": "audio_stream",
        "session": "capture-123",
        "sequence": 96_000,
        "running": false,
        "sample_rate": 48_000,
        "aec": "none",
        "signal": null,
        "audio": {
            "path": "/tmp/final.wav",
            "bytes": 4_844,
            "sequence": 2,
            "debut_ms": 2_000,
            "duration_ms": 50
        }
    }))
    .unwrap();
    match reply {
        MicrophoneStreamReply::AudioStream {
            running: false,
            audio: Some(chunk),
            ..
        } => {
            assert_eq!(chunk.sequence, 2);
            assert_eq!(chunk.debut_ms, 2_000);
            assert_eq!(chunk.duration_ms, 50);
        }
        _ => panic!("stop should return the final short audio chunk"),
    }
}

#[cfg(target_os = "macos")]
#[test]
fn the_reply_says_whether_echo_cancellation_is_really_on() {
    for (fil, attendu) in [
        ("none", MicrophoneAec::None),
        ("voice_processing", MicrophoneAec::VoiceProcessing),
    ] {
        let reply: MicrophoneStreamReply = serde_json::from_value(json!({
            "kind": "audio_stream", "session": "s", "sequence": 0, "running": true,
            "sample_rate": 48_000, "aec": fil, "signal": null, "audio": null
        }))
        .unwrap();
        match reply {
            MicrophoneStreamReply::AudioStream { aec, .. } => assert_eq!(aec, attendu),
            autre => panic!("{autre:?}"),
        }
    }
}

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

#[test]
fn continuous_capture_lease_and_final_loan_are_exercised_in_swift() {
    use std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };
    struct TestDir(PathBuf);
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "this-microphone-lifecycle-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir(&path).unwrap();
    let dir = TestDir(path);
    // The device API and monotonic clock are doubled, but the Capture implementation, ring
    // and WAV encoder are the ones shipped. Redirect only its temporary-file root so the test
    // cannot leave synthetic WAVs in the real capture directory.
    let capture = fs::read_to_string(root.join("macos/Sources/microphone_stream.swift")).unwrap();
    assert_eq!(capture.matches("import AVFoundation\n").count(), 1);
    assert_eq!(
        capture
            .matches("FileManager.default.temporaryDirectory")
            .count(),
        1
    );
    let capture = capture.replace("import AVFoundation\n", "").replace(
        "FileManager.default.temporaryDirectory",
        "fixtureTemporaryDirectory",
    );
    let pcm = fs::read_to_string(root.join("macos/Sources/microphone_pcm.swift")).unwrap();
    let fixture =
        fs::read_to_string(root.join("tests/fixtures/microphone_stream_lifecycle.swift")).unwrap();
    assert_eq!(fixture.matches("// CAPTURE_SOURCE").count(), 1);
    let source = dir.0.join("main.swift");
    fs::write(
        &source,
        fixture.replace("// CAPTURE_SOURCE", &format!("{pcm}\n{capture}")),
    )
    .unwrap();
    let executable = dir.0.join("probe");
    let built = Command::new("swiftc")
        .args(["-swift-version", "5"])
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("swiftc is required for the microphone fixture");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    for scenario in [
        "expired_conclusion",
        "conclusion_is_not_polling",
        "live_read_renews",
        "repeated_stop_keeps_loan",
        "previous_read_loan_ends_on_stop",
        "expired_stop_does_not_drain",
        "expired_failure_survives_stop",
        "bad_pcm_cannot_conclude",
        "bad_pcm_cannot_stop_with_tail",
        "stale_command_does_not_change_live_lease",
    ] {
        let scratch = dir.0.join(scenario);
        fs::create_dir(&scratch).unwrap();
        let run = Command::new(&executable)
            .arg(scenario)
            .arg(scratch)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{scenario}: {}\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }
}
