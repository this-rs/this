// Continuous macOS microphone capture, with polled measurements and borrowed WAV snapshots.
// Echo cancellation by Apple voice processing when it works (see `aec`). On request (`reconnaissance` at start), the same tap also feeds a continuous,
// on-device speech recognizer (`MacContinuousSpeech`): one request per utterance, punctuated,
// with per-word confidence and alternatives, delivered through the same reads.
import AVFoundation
import Foundation

enum MacMicrophoneStream {
    private static let capture = Capture()
    static var isRunning: Bool { capture.engine != nil } // main queue only

    static func start(_ args: [String: Any]) -> String { onMainSync { capture.start(args) } }
    static func read(_ args: [String: Any]) -> String { onMainSync { capture.read(args) } }
    static func stop(_ args: [String: Any]) -> String { onMainSync { capture.stop(args) } }
    static func conclude(_ args: [String: Any]) -> String { onMainSync { capture.conclude(args) } }

    private final class Capture {
        var engine: AVAudioEngine?
        private var speech: MacContinuousSpeech?
        private var speechRefusal: String?
        private var session = ""
        private var pcm: MicrophonePCM?
        private var directory: URL?
        private var borrowed: URL?
        private var timer: Timer?
        private var observer: NSObjectProtocol?
        private var renewed = ProcessInfo.processInfo.systemUptime
        private var reason: String?
        private var rate: Double = 0
        /// `voice_processing` when the system echo canceller is really on, `none` otherwise.
        private var aec = "none"
        /// Set for the life of the process when voice processing delivered nothing (no frame,
        /// or digital silence) within `voiceProcessingProbe` seconds: later captures open the
        /// raw microphone instead of a dead one.
        private static var voiceProcessingFailed = false
        private static let voiceProcessingProbe: TimeInterval = 2.0
        private var openedAt = ProcessInfo.processInfo.systemUptime
        private var heard = false
        private var chunkFrames = 0
        private var chunkSequence: UInt64 = 0
        private var frameSequence: UInt64 = 0

        func start(_ args: [String: Any]) -> String {
            guard let token = args["session"] as? String,
                  !token.isEmpty, token.utf8.count <= 64,
                  token.utf8.allSatisfy({ (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 45 || $0 == 95 }),
                  let chunkMs = args["chunk_ms"] as? Int, (500...6000).contains(chunkMs) else {
                return errorReply(code: "invalid_argument")
            }
            guard engine == nil && !MacCameraMic.microphoneIsRecording else { return errorReply(code: "unavailable") }
            guard token != session else { return errorReply(code: "session_mismatch") }
            cleanupArtifacts()
            guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else {
                return errorReply(code: "not_authorized")
            }
            let nextEngine = AVAudioEngine()
            let input = nextEngine.inputNode
            // Echo cancellation (Apple voice processing): what the loudspeaker plays is removed
            // from the captured signal by an adaptive filter, while the person's voice passes.
            // A plain phase inversion of the played signal cannot do this: the room delays,
            // filters and reverberates it. Requested by default; `annuler_echo: false` opts out.
            // Whether it is really on is reported in every reply (`aec`), never assumed.
            aec = "none"
            if ((args["annuler_echo"] as? Bool) ?? true) && !Capture.voiceProcessingFailed {
                do {
                    try input.setVoiceProcessingEnabled(true)
                    if input.isVoiceProcessingEnabled { aec = "voice_processing" }
                } catch {
                    aec = "none"
                }
                if aec != "none", #available(macOS 14.0, *) {
                    // Do not lower the other apps (nor the page that speaks) while listening.
                    input.voiceProcessingOtherAudioDuckingConfiguration =
                        AVAudioVoiceProcessingOtherAudioDuckingConfiguration(
                            enableAdvancedDucking: false, duckingLevel: .min)
                }
            }
            func acceptable(_ f: AVAudioFormat) -> Bool {
                f.commonFormat == .pcmFormatFloat32 && !f.isInterleaved
                    && (8000...192000).contains(f.sampleRate)
                    && f.channelCount > 0 && f.channelCount <= 8
            }
            var format = input.outputFormat(forBus: 0)
            if aec != "none" && !acceptable(format) {
                // Voice processing may expose a layout this capture does not read: fall back
                // to the raw microphone rather than refusing to listen.
                try? input.setVoiceProcessingEnabled(false)
                aec = "none"
                format = input.outputFormat(forBus: 0)
            }
            guard acceptable(format) else {
                return errorReply(code: "unsupported")
            }
            let nextPCM = MicrophonePCM(capacity: Int(format.sampleRate * 12))
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("this-audio-\(UUID().uuidString)", isDirectory: true)
            do {
                try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false,
                    attributes: [.posixPermissions: 0o700])
            } catch { return errorReply(code: "internal") }
            session = token; rate = format.sampleRate
            chunkFrames = Int(rate * Double(chunkMs) / 1000)
            chunkSequence = 0; frameSequence = 0; reason = nil
            pcm = nextPCM; directory = dir; engine = nextEngine
            // Recognition is optional and never blocks the capture: a refusal is reported in
            // every reply (`reconnaissance_refus`) while levels and WAV snapshots keep flowing.
            var nextSpeech: MacContinuousSpeech?
            speechRefusal = nil
            if let wanted = args["reconnaissance"] as? [String: Any] {
                let locale = wanted["locale"] as? String
                    ?? Locale.preferredLanguages.first ?? "fr-FR"
                let vocabulaire = wanted["vocabulaire"] as? [String] ?? []
                let (opened, refusal) = MacContinuousSpeech.ouvrir(locale: locale, vocabulaire: vocabulaire)
                nextSpeech = opened
                speechRefusal = refusal
            }
            speech = nextSpeech
            // The recognizer is given ONE channel: a multi-channel buffer (voice processing
            // exposes several on some Macs) is accepted by SFSpeech without error and never
            // recognized. Same down-mix as the PCM below.
            let mono = format.channelCount == 1 ? nil
                : AVAudioFormat(standardFormatWithSampleRate: format.sampleRate, channels: 1)
            input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, time in
                guard let channels = buffer.floatChannelData else { return }
                let channelCount = Int(buffer.format.channelCount)
                if let speech = nextSpeech {
                    if let mono = mono,
                       let down = AVAudioPCMBuffer(pcmFormat: mono, frameCapacity: buffer.frameLength),
                       let out = down.floatChannelData?[0] {
                        down.frameLength = buffer.frameLength
                        let scale = 1 / Float(channelCount)
                        for i in 0..<Int(buffer.frameLength) {
                            var sum: Float = 0
                            for channel in 0..<channelCount { sum += channels[channel][i] }
                            out[i] = sum * scale
                        }
                        speech.append(down)
                    } else {
                        speech.append(buffer)
                    }
                }
                nextPCM.append(frameCount: Int(buffer.frameLength), sampleTime: time.isSampleTimeValid ? time.sampleTime : nil) { i in
                    var sum: Float = 0
                    for channel in 0..<channelCount { sum += channels[channel][i] }
                    return sum / Float(channelCount)
                }
            }
            do {
                nextEngine.prepare()
                try nextEngine.start()
            } catch {
                shutdown("unavailable")
                return errorReply(code: "unavailable")
            }
            renewed = ProcessInfo.processInfo.systemUptime
            openedAt = renewed; heard = false
            let leaseTimer = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in
                guard let self = self else { return }
                if self.pcm?.overloaded == true { self.shutdown("overloaded") }
                else if self.pcm?.discontinuous == true { self.shutdown("discontinuous") }
                else if ProcessInfo.processInfo.systemUptime - self.renewed >= 3 { self.shutdown("expired") }
            }
            timer = leaseTimer
            RunLoop.main.add(leaseTimer, forMode: .common)
            observer = NotificationCenter.default.addObserver(
                forName: .AVAudioEngineConfigurationChange, object: nextEngine, queue: .main
            ) { [weak self, weak nextEngine] _ in
                guard let self = self, let nextEngine = nextEngine, self.engine === nextEngine else { return }
                self.shutdown("unavailable")
            }
            return reply(signal: nil, audio: nil)
        }

        func read(_ args: [String: Any]) -> String {
            guard matches(args) else { return errorReply(code: "session_mismatch") }
            let now = ProcessInfo.processInfo.systemUptime
            if let failure = activeFailure(at: now) { return errorReply(code: failure) }
            guard let pcm = pcm else { return errorReply(code: "unavailable") }
            // Only a successful poll renews the lease, using the same clock reading as the guard.
            renewed = now
            releaseBorrowed()
            let snapshot = pcm.take(frames: chunkFrames)
            frameSequence = snapshot.captured
            var audio: [String: Any]?
            if let chunk = snapshot.chunk, let dir = directory {
                chunkSequence += 1
                let url = dir.appendingPathComponent("\(chunkSequence).wav")
                let data = MicrophonePCM.wav(chunk, rate: UInt32(rate.rounded()))
                do {
                    try data.write(to: url, options: .atomic)
                    try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
                } catch { shutdown("internal"); return errorReply(code: "internal") }
                borrowed = url
                audio = ["path": url.path, "bytes": data.count, "sequence": chunkSequence,
                         "debut_ms": UInt64(Double(snapshot.start) * 1000 / rate),
                         "duration_ms": UInt64(Double(chunk.count) * 1000 / rate)]
            }
            let signal = MicrophonePCM.signal(snapshot.recent, rate: rate, captured: snapshot.captured)
            if aec == "voice_processing" && !heard {
                if let rms = signal?["rms"] as? Double, rms > 0 {
                    heard = true
                } else if ProcessInfo.processInfo.systemUptime - openedAt >= Capture.voiceProcessingProbe {
                    // Voice processing opened but delivers no frame or only zeros: a dead
                    // microphone. Refuse as `unavailable` so the caller reopens — raw, this time.
                    Capture.voiceProcessingFailed = true
                    shutdown("unavailable")
                    return errorReply(code: "unavailable")
                }
            }
            return reply(signal: signal, audio: audio)
        }

        func stop(_ args: [String: Any]) -> String {
            guard matches(args) else { return errorReply(code: "session_mismatch") }
            if let reason = reason { return errorReply(code: reason) }
            // A successful stop already returned the final loan. A duplicate neither delivers
            // another chunk nor deletes the file the host may still be copying.
            guard engine != nil else { return reply(signal: nil, audio: nil) }
            if let failure = activeFailure(at: ProcessInfo.processInfo.systemUptime) {
                return errorReply(code: failure)
            }
            engine?.stop()
            engine?.inputNode.removeTap(onBus: 0)
            engine = nil
            releaseBorrowed()
            let audio = drainRemainder()
            // Read before shutdown closes the recognizer: finals already delivered are returned.
            let recognized = speech?.lire()
            shutdown(nil, keepFiles: audio != nil)
            return reply(signal: nil, audio: audio, recognized: recognized)
        }

        /// Close the current utterance of the continuous recognizer and open the next one on the
        /// same tap. Its final arrives asynchronously and is returned by a later read.
        func conclude(_ args: [String: Any]) -> String {
            guard matches(args) else { return errorReply(code: "session_mismatch") }
            if let failure = activeFailure(at: ProcessInfo.processInfo.systemUptime) {
                return errorReply(code: failure)
            }
            // Concluding an utterance is not a poll and does not give the microphone more time.
            speech?.conclure()
            return reply(signal: nil, audio: nil)
        }

        /// The timer can be delayed by a busy main queue. Every operation must observe the
        /// same deadline and refuse an invalid ring before using it or returning its tail.
        private func activeFailure(at now: TimeInterval) -> String? {
            if let reason = reason { return reason }
            guard let pcm = pcm, engine != nil else { return "unavailable" }
            let failure: String?
            if pcm.overloaded { failure = "overloaded" }
            else if pcm.discontinuous { failure = "discontinuous" }
            else if now - renewed >= 3 { failure = "expired" }
            else { failure = nil }
            if let failure = failure { shutdown(failure) }
            return failure
        }

        private func drainRemainder() -> [String: Any]? {
            guard let pcm = pcm, let directory = directory else { return nil }
            let snapshot = pcm.takeRemaining()
            guard let chunk = snapshot.chunk else { return nil }
            frameSequence = snapshot.captured
            chunkSequence += 1
            let url = directory.appendingPathComponent("\(chunkSequence).wav")
            let data = MicrophonePCM.wav(chunk, rate: UInt32(rate.rounded()))
            do {
                try data.write(to: url, options: .atomic)
                try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
            } catch {
                return nil
            }
            borrowed = url
            return ["path": url.path, "bytes": data.count, "sequence": chunkSequence,
                    "debut_ms": UInt64(Double(snapshot.start) * 1000 / rate),
                    "duration_ms": UInt64(Double(chunk.count) * 1000 / rate)]
        }

        private func matches(_ args: [String: Any]) -> Bool {
            !session.isEmpty && (args["session"] as? String) == session
        }

        private func reply(signal: [String: Any]?, audio: [String: Any]?,
                           recognized: [[String: Any]]? = nil) -> String {
            var answer: [String: Any] = ["kind": "audio_stream", "session": session,
                "sequence": frameSequence, "running": engine != nil,
                "sample_rate": UInt32(rate.rounded()), "aec": aec]
            if let signal = signal { answer["signal"] = signal } else { answer["signal"] = NSNull() }
            if let audio = audio { answer["audio"] = audio } else { answer["audio"] = NSNull() }
            // Absent from the wire when empty: a capture without recognition answers as before.
            let entries = recognized ?? speech?.lire() ?? []
            if !entries.isEmpty { answer["reconnaissance"] = entries }
            if let refusal = speechRefusal { answer["reconnaissance_refus"] = refusal }
            return encodeDictJson(answer)
        }

        private func releaseBorrowed() {
            if let borrowed = borrowed { try? FileManager.default.removeItem(at: borrowed) }
            borrowed = nil
        }

        private func cleanupArtifacts() {
            releaseBorrowed()
            if let directory = directory { try? FileManager.default.removeItem(at: directory) }
            directory = nil
        }

        private func shutdown(_ failure: String?, keepFiles: Bool = false) {
            timer?.invalidate(); timer = nil
            speech?.fermer(); speech = nil
            if let observer = observer { NotificationCenter.default.removeObserver(observer) }
            observer = nil
            if let engine = engine {
                engine.stop()
                engine.inputNode.removeTap(onBus: 0)
            }
            engine = nil
            pcm?.clear(); pcm = nil
            if !keepFiles { cleanupArtifacts() }
            reason = failure
        }
    }
}
