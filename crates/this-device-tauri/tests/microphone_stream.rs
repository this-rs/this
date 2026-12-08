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
