// Speech recognition on macOS (SFSpeechRecognizer, macOS 10.15+).
//
// Transcribes one audio file, on device, for a bounded duration.
// Privacy: `requiresOnDeviceRecognition = true` — the audio never leaves the machine.
// When the recognizer cannot run on device for the requested locale, the answer is `unsupported`.
//
// Requires NSSpeechRecognitionUsageDescription in Info.plist.

import AVFoundation
import Foundation
import Speech

/// Longest file accepted, in seconds. Kept in step with `SPEECH_SECONDS_MAX` in
/// `src/families/face_speech.rs`.
private let speechSecondsCeiling = 60
/// How long a recognition may run before the call is answered as `timeout`.
private let speechTimeoutSeconds: Double = 120

/// A recognition result and its deadline race through one latch. No late callback
/// rewrites a result already returned to Rust, and no delayed timer retains a finished task.
private final class FileSpeechCompletion {
    private let lock = NSLock()
    private let semaphore = DispatchSemaphore(value: 0)
    private var result: String?
    func finish(_ value: String) {
        lock.lock()
        guard result == nil else { lock.unlock(); return }
        result = value
        lock.unlock()
        semaphore.signal()
    }
    func wait(_ timeout: Double) -> Bool {
        semaphore.wait(timeout: .now() + timeout) == .success
    }
    func answer() -> String {
        lock.lock(); defer { lock.unlock() }
        return result ?? errorReply(code: "internal")
    }
}

enum MacSpeech {

    // MARK: - State

    /// The speech permission in the contract's words.
    static func currentState() -> String {
        return authName(SFSpeechRecognizer.authorizationStatus())
    }

    private static func authName(_ status: SFSpeechRecognizerAuthorizationStatus) -> String {
        switch status {
        case .authorized:          return Etat.granted.fil
        case .denied:              return Etat.denied.fil
        case .restricted:          return Etat.restricted.fil
        case .notDetermined:       return Etat.prompt.fil
        @unknown default:          return Etat.unknown.fil
        }
    }

    // MARK: - Dispatch entry points

    /// `speechStatus` — the speech permission, read without prompting.
    /// Returns `{"kind":"speech_status","state":...}` with the shared `Etat` vocabulary.
    static func status() -> String {
        return encodeDictJson([
            "kind": "speech_status",
            "state": authName(SFSpeechRecognizer.authorizationStatus()),
        ])
    }

    /// `speechRequest` — ask the person for speech recognition permission.
    /// Returns the resulting state.
    static func request() -> String {
        return blockingCall(timeout: 30) { done in
            SFSpeechRecognizer.requestAuthorization { status in
                done(encodeDictJson([
                    "kind": "speech_status",
                    "state": authName(status),
                ]))
            }
        }
    }

    /// `speechTranscribeFile` — transcribe one audio file, on device.
    /// Args: `{"path": "/...", "locale": "en-US", "max_seconds": 60}`.
    /// Returns `{"kind":"speech_transcript","text":"..."}` or
    /// `{"kind":"speech_refused","code":"unsupported"|"not_authorized"|"too_long"|...}`.
    static func transcribeFile(_ args: [String: Any]) -> String {
        guard let path = args["path"] as? String else {
            return speechRefusal("unreadable")
        }
        let locale = args["locale"] as? String ?? "en-US"
        let maxSecondsRaw = args["max_seconds"] as? Int ?? speechSecondsCeiling
        let maxSeconds = min(max(maxSecondsRaw, 1), speechSecondsCeiling)

        // The file must be inside the app container.
        guard isInsideAppContainer(path) else {
            return speechRefusal("unreadable")
        }

        guard SFSpeechRecognizer.authorizationStatus() == .authorized else {
            return speechRefusal("not_authorized")
        }

        guard
            let recognizer = SFSpeechRecognizer(locale: Locale(identifier: locale)),
            recognizer.supportsOnDeviceRecognition
        else {
            return speechRefusal("unsupported")
        }
        guard recognizer.isAvailable else {
            return speechRefusal("unavailable")
        }

        let url = URL(fileURLWithPath: path)
        guard let file = try? AVAudioFile(forReading: url) else {
            return speechRefusal("unreadable")
        }
        let seconds = Double(file.length) / file.processingFormat.sampleRate
        guard seconds <= Double(maxSeconds) else {
            return speechRefusal("too_long")
        }

        // Run the recognition synchronously with a semaphore.
        let request = SFSpeechURLRecognitionRequest(url: url)
        request.requiresOnDeviceRecognition = true
        request.shouldReportPartialResults = false
        // Continuous capture consumers must keep their processing queue bounded. This is
        // a recognition deadline, distinct from max_seconds (the file's duration).
        let timeout = min(speechTimeoutSeconds, max(0.5, Double((args["timeout_ms"] as? Int) ?? 120000) / 1000))
        let completion = FileSpeechCompletion()
        let task = recognizer.recognitionTask(with: request) { result, error in
                if error != nil {
                    completion.finish(speechRefusal("unavailable"))
                    return
                }
                guard let result = result, result.isFinal else { return }
                completion.finish(encodeDictJson([
                    "kind": "speech_transcript",
                    "text": result.bestTranscription.formattedString,
                ]))
        }
        if !completion.wait(timeout) {
            completion.finish(speechRefusal("timeout"))
            task.cancel()
        }
        return completion.answer()
    }

    // MARK: - Helpers

    private static func speechRefusal(_ code: String) -> String {
        return encodeDictJson(["kind": "speech_refused", "code": code])
    }

    /// True when the path lies inside the app's own container.
    private static func isInsideAppContainer(_ path: String) -> Bool {
        let resolved = URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL.path
        let home = URL(fileURLWithPath: NSHomeDirectory()).resolvingSymlinksInPath().path
        return resolved.hasPrefix(home + "/")
    }
}
