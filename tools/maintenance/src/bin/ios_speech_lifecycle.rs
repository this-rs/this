//! Exercise the production iOS speech lifecycle against deterministic Swift doubles.
//! The macOS-only test also copies real AVFoundation buffers, entirely in memory.
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Error, Result},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

macro_rules! device_file {
    ($path:literal) => {
        include_str!(concat!("../../../../crates/this-device-tauri/", $path))
    };
}
const SPEECH: &str = device_file!("ios/Sources/speech.swift");
const COPY: &str = device_file!("ios/Sources/SpeechAudioCopy.swift");
const DOUBLES: &str = device_file!("tests/ios_speech_lifecycle/doubles.swift");
const SCENARIOS: &str = device_file!("tests/ios_speech_lifecycle/scenarios.swift");
const PCM: &str = device_file!("tests/ios_speech_lifecycle/pcm.swift");
const PCM_TEST: &str = "real_pcm_copy_owns_samples_for_mono_stereo_planar_and_interleaved";

fn section<'a>(source: &'a str, begin: &str, end: &str) -> Result<&'a str> {
    let absent = |marker: &str| Error::other(format!("speech.swift: missing marker {marker:?}"));
    let start = source.find(begin).ok_or_else(|| absent(begin))?;
    let body = &source[start..];
    let len = body.find(end).ok_or_else(|| absent(end))?;
    Ok(&body[..len])
}

fn lifecycle_source() -> Result<String> {
    // AVFoundation imports would shadow the doubles. Keep all other lines intact.
    let copy: String = COPY
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("import "))
        .collect();
    let stream = section(
        SPEECH,
        "final class SpeechAudioFeed {",
        "\nextension ThisDevicePlugin {",
    )?;
    Ok(format!("{DOUBLES}{copy}\n{stream}\n{SCENARIOS}"))
}

fn pcm_source() -> Result<String> {
    let copy = section(
        SPEECH,
        "private func copySpeechBuffer(",
        "\n/// The real-time tap",
    )?;
    Ok(format!(
        "import AVFoundation\nimport Foundation\n{copy}\n{PCM}"
    ))
}

// Each unindented case in the Swift switch is a separate process. Keep a single list.
fn scenarios(source: &str) -> Result<BTreeSet<&str>> {
    let mut names = BTreeSet::new();
    for line in source.lines().filter(|line| line.starts_with("case ")) {
        let name = line
            .strip_prefix("case \"")
            .and_then(|s| s.strip_suffix("\":"))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::other(format!("invalid scenario: {line}")))?;
        if !names.insert(name) {
            return Err(Error::other(format!("duplicate scenario: {name}")));
        }
    }
    if names.is_empty() {
        return Err(Error::other("no Swift scenarios found"));
    }
    Ok(names)
}

fn compile(root: &Path, name: &str, source: &str) -> Result<PathBuf> {
    let swift = root.join("main.swift");
    let binary = root.join(name);
    fs::write(&swift, source)?;
    let status = Command::new("swiftc")
        .args(["-swift-version", "5", "-module-cache-path"])
        .arg(root.join("module-cache"))
        .arg(&swift)
        .arg("-o")
        .arg(&binary)
        .env("TMPDIR", root)
        .status()
        .map_err(|e| Error::other(format!("cannot run swiftc: {e}")))?;
    if !status.success() {
        return Err(Error::other(format!("swiftc failed for {name}: {status}")));
    }
    Ok(binary)
}

fn wait(child: &mut Child, timeout: Duration) -> Result<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if start.elapsed() >= timeout {
            // A callback invoked under the microphone lock can deadlock the test.
            let _ = child.kill();
            child.wait()?;
            return Err(Error::new(
                io::ErrorKind::TimedOut,
                format!("timeout after {timeout:?}"),
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn check(root: &Path, binary: &Path, scenario: Option<&str>) -> Result<()> {
    // A file keeps diagnostics available after a timeout and cannot fill a pipe.
    let log = root.join("output.log");
    let output = fs::File::create(&log)?;
    let mut child = Command::new(binary)
        .args(scenario)
        .current_dir(root)
        .stdout(output.try_clone()?)
        .stderr(output)
        .spawn()?;
    match wait(&mut child, Duration::from_secs(60)) {
        Ok(status) if status.success() => Ok(()),
        result => {
            let reason = match result {
                Ok(status) => status.to_string(),
                Err(error) => error.to_string(),
            };
            let details = fs::read(&log)?;
            Err(Error::other(format!(
                "{reason}\n{}",
                String::from_utf8_lossy(&details)
            )))
        }
    }
}

fn main() -> Result<()> {
    let mut verbose = false;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "-v" | "--verbose" => verbose = true,
            "-h" | "--help" => {
                println!("Usage: ios_speech_lifecycle [-v|--verbose]");
                return Ok(());
            }
            _ => return Err(Error::other(format!("unexpected argument: {arg}"))),
        }
    }
    let tmp = tempfile::Builder::new()
        .prefix("ios-speech-lifecycle-")
        .tempdir()?;
    let root = tmp.path();
    let cases = scenarios(SCENARIOS)?;
    let binary = compile(root, "lifecycle", &lifecycle_source()?)?;
    let mut passed = 0;
    let mut failed = 0;
    let mut record = |name: &str, result: Result<()>| match result {
        Ok(()) => {
            passed += 1;
            if verbose {
                println!("test_{name} ... ok");
            }
        }
        Err(error) => {
            failed += 1;
            eprintln!("test_{name} ... FAILED\n{error}");
        }
    };
    for name in cases {
        record(name, check(root, &binary, Some(name)));
    }
    let mac = cfg!(target_os = "macos");
    if mac {
        let pcm = compile(root, "pcm", &pcm_source()?);
        record(PCM_TEST, pcm.and_then(|binary| check(root, &binary, None)));
    } else {
        println!("test_{PCM_TEST} ... skipped (AVFoundation requires the Apple SDK)");
    }
    println!(
        "{passed} passed, {failed} failed, {} skipped",
        usize::from(!mac)
    );
    if failed != 0 {
        return Err(Error::other("iOS speech lifecycle tests failed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_classes_are_embedded_verbatim_without_device_imports() {
        let swift = lifecycle_source().unwrap();
        let body = section(&swift, "final class SpeechAudioFeed {", SCENARIOS).unwrap();
        assert!(body.contains("final class SpeechStream {"));
        assert!(SPEECH.contains(body));
        assert!(swift.contains("final class SpeechAudioCopy {"));
        assert!(!swift.contains("import AVFoundation"));
        assert!(!swift.contains("extension ThisDevicePlugin {"));
        let pcm = pcm_source().unwrap();
        assert!(pcm.contains("private func copySpeechBuffer("));
        assert!(!pcm.contains("AVAudioEngine"));
    }

    #[test]
    fn missing_or_reversed_markers_are_errors() {
        assert!(section("ab", "missing", "b").is_err());
        assert!(section("ab", "b", "a").is_err());
        assert_eq!(
            section("before: begin body end after", "begin", "end").unwrap(),
            "begin body "
        );
    }

    #[test]
    fn all_scenarios_are_discovered_exactly_once() {
        let cases = scenarios(SCENARIOS).unwrap();
        assert_eq!(cases.len(), 36);
        assert!(cases.contains("a_listener_never_holds_the_microphone"));
        assert!(scenarios("").is_err());
        assert!(scenarios("case wrong").is_err());
        assert!(scenarios("case \"x\":\ncase \"x\":").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_and_reaps_the_process() {
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        assert_eq!(
            wait(&mut child, Duration::ZERO).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(!child.try_wait().unwrap().unwrap().success());
    }
}
