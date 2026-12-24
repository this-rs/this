// Doubles of the device, clock and speech task. The source of MacMicrophoneStream and the
// real MicrophonePCM ring are inserted below by the Rust test. No system microphone is opened.
import Foundation

enum ProcessInfo {
    static let processInfo = Clock()
    final class Clock { var systemUptime: TimeInterval = 10 }
}
func onMainSync<T>(_ f: () -> T) -> T { f() }
func encodeDictJson(_ values: [String: Any]) -> String {
    String(data: try! JSONSerialization.data(withJSONObject: values, options: .sortedKeys), encoding: .utf8)!
}
func errorReply(code: String) -> String { encodeDictJson(["kind": "error", "code": code]) }
enum MacCameraMic { static let microphoneIsRecording = false }
enum Authorization { case authorized }
enum MediaType { case audio }
enum AVCaptureDevice {
    static func authorizationStatus(for type: MediaType) -> Authorization { .authorized }
}
enum PCMFormat { case pcmFormatFloat32 }
struct AVAudioFormat {
    let commonFormat = PCMFormat.pcmFormatFloat32
    let isInterleaved = false
    var sampleRate: Double = 8000
    var channelCount: UInt32 = 1
    init() {}
    init?(standardFormatWithSampleRate rate: Double, channels: UInt32) {
        sampleRate = rate; channelCount = channels
    }
}
final class AVAudioPCMBuffer {
    let format: AVAudioFormat
    let capacity: Int
    var frameLength: UInt32
    var floatChannelData: UnsafeMutablePointer<UnsafeMutablePointer<Float>>?
    init?(pcmFormat: AVAudioFormat, frameCapacity: UInt32) {
        format = pcmFormat; capacity = Int(frameCapacity); frameLength = frameCapacity
        let channels = UnsafeMutablePointer<UnsafeMutablePointer<Float>>.allocate(capacity: Int(format.channelCount))
        for c in 0..<Int(format.channelCount) {
            let data = UnsafeMutablePointer<Float>.allocate(capacity: capacity)
            data.initialize(repeating: 0.25, count: capacity)
            channels.advanced(by: c).initialize(to: data)
        }
        floatChannelData = channels
    }
    deinit {
        guard let channels = floatChannelData else { return }
        for c in 0..<Int(format.channelCount) {
            channels[c].deinitialize(count: capacity); channels[c].deallocate()
        }
        channels.deinitialize(count: Int(format.channelCount)); channels.deallocate()
    }
}
struct AVAudioTime {
    let sampleTime: Int64
    let isSampleTimeValid = true
}
struct AVAudioVoiceProcessingOtherAudioDuckingConfiguration {
    enum Level { case min }
    let enableAdvancedDucking: Bool
    let duckingLevel: Level
}
final class Input {
    var isVoiceProcessingEnabled = false
    var voiceProcessingOtherAudioDuckingConfiguration = AVAudioVoiceProcessingOtherAudioDuckingConfiguration(enableAdvancedDucking: false, duckingLevel: .min)
    var tap: ((AVAudioPCMBuffer, AVAudioTime) -> Void)?
    func setVoiceProcessingEnabled(_ enabled: Bool) throws { isVoiceProcessingEnabled = enabled }
    func outputFormat(forBus bus: Int) -> AVAudioFormat { AVAudioFormat() }
    func installTap(onBus bus: Int, bufferSize: Int, format: AVAudioFormat, block: @escaping (AVAudioPCMBuffer, AVAudioTime) -> Void) { tap = block }
    func removeTap(onBus bus: Int) { tap = nil }
}
final class AVAudioEngine: NSObject {
    static var latest: AVAudioEngine!
    let inputNode = Input()
    override init() { super.init(); AVAudioEngine.latest = self }
    func prepare() {}
    func start() throws {}
    func stop() {}
}
extension Notification.Name {
    static let AVAudioEngineConfigurationChange = Notification.Name("fakeAudioConfigurationChange")
}
final class MacContinuousSpeech {
    static var concluded = 0
    static func ouvrir(locale: String, vocabulaire: [String]) -> (MacContinuousSpeech?, String?) { (MacContinuousSpeech(), nil) }
    func append(_ buffer: AVAudioPCMBuffer) {}
    func lire() -> [[String: Any]] { [] }
    func conclure() { Self.concluded += 1 }
    func fermer() {}
}

let fixtureTemporaryDirectory = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)

// CAPTURE_SOURCE

func decode(_ text: String) -> [String: Any] {
    try! JSONSerialization.jsonObject(with: Data(text.utf8)) as! [String: Any]
}
func require(_ condition: @autoclosure () -> Bool, _ why: String) {
    if !condition() { print("FAIL: \(why)"); exit(1) }
}
let session = ["session": "first"]
func start(_ name: String = "first") {
    let r = decode(MacMicrophoneStream.start(["session": name, "chunk_ms": 500, "annuler_echo": false, "reconnaissance": [String: Any]()]))
    require(r["running"] as? Bool == true, "stream started")
}
func add(_ frames: UInt32, at: Int64) {
    let buffer = AVAudioPCMBuffer(pcmFormat: AVAudioFormat(), frameCapacity: frames)!
    AVAudioEngine.latest.inputNode.tap!(buffer, AVAudioTime(sampleTime: at))
}
func pathOf(_ r: [String: Any]) -> String? { (r["audio"] as? [String: Any])?["path"] as? String }
func expired(_ r: [String: Any]) { require(r["code"] as? String == "expired", "expired reply required: \(r)") }
let clock = ProcessInfo.processInfo
switch CommandLine.arguments[1] {
case "expired_conclusion":
    start()
    clock.systemUptime = 13
    expired(decode(MacMicrophoneStream.conclude(session)))
    require(!MacMicrophoneStream.isRunning, "late conclusion closes capture before timer")
    require(MacContinuousSpeech.concluded == 0, "expired recognition must not conclude")
    expired(decode(MacMicrophoneStream.read(session)))
case "conclusion_is_not_polling":
    start()
    clock.systemUptime = 12.9
    require(decode(MacMicrophoneStream.conclude(session))["running"] as? Bool == true, "live conclusion works")
    require(MacContinuousSpeech.concluded == 1, "one live conclusion")
    clock.systemUptime = 13.01
    expired(decode(MacMicrophoneStream.read(session)))
    require(!MacMicrophoneStream.isRunning, "conclusion alone does not prolong lease")
case "live_read_renews":
    start()
    clock.systemUptime = 12.9
    require(decode(MacMicrophoneStream.read(session))["running"] as? Bool == true, "valid polling")
    clock.systemUptime = 15.8
    require(decode(MacMicrophoneStream.conclude(session))["running"] as? Bool == true, "read really renewed")
    clock.systemUptime = 15.91
    expired(decode(MacMicrophoneStream.read(session)))
case "repeated_stop_keeps_loan":
    start()
    add(240, at: 0)
    let first = decode(MacMicrophoneStream.stop(session))
    require(first["running"] as? Bool == false, "stopped")
    guard let path = pathOf(first) else { fatalError("final WAV missing") }
    let original = try! Data(contentsOf: URL(fileURLWithPath: path))
    require(original.count == 524, "real PCM16 WAV length")
    let second = decode(MacMicrophoneStream.stop(session))
    require(second["running"] as? Bool == false, "second stop is still stopped")
    require(pathOf(second) == nil, "no duplicate final audio event")
    require(second["sequence"] as? Int == first["sequence"] as? Int, "no sequence change on duplicate stop")
    require(FileManager.default.fileExists(atPath: path), "borrow remains readable until next start")
    require(try! Data(contentsOf: URL(fileURLWithPath: path)) == original, "borrow bytes preserved")
    require(decode(MacMicrophoneStream.stop(["session": "other"]))["code"] as? String == "session_mismatch", "stale stop refused")
    require(FileManager.default.fileExists(atPath: path), "stale stop cannot delete loan")
    start("second")
    require(!FileManager.default.fileExists(atPath: path), "next start ends the previous loan")
    require(decode(MacMicrophoneStream.stop(session))["code"] as? String == "session_mismatch", "stale stop cannot end new capture")
    require(MacMicrophoneStream.isRunning, "new capture remains")
    _ = MacMicrophoneStream.stop(["session": "second"])
case "previous_read_loan_ends_on_stop":
    start()
    add(4000, at: 0)
    let read = decode(MacMicrophoneStream.read(session))
    guard let previousPath = pathOf(read) else { fatalError("full chunk missing") }
    require(FileManager.default.fileExists(atPath: previousPath), "read produced a loan")
    add(240, at: 4000)
    let stopped = decode(MacMicrophoneStream.stop(session))
    guard let finalPath = pathOf(stopped) else { fatalError("final chunk missing") }
    require(previousPath != finalPath, "separate final loan")
    require(!FileManager.default.fileExists(atPath: previousPath), "previous read loan ended at stop")
    require(FileManager.default.fileExists(atPath: finalPath), "valid final loan")
    _ = MacMicrophoneStream.stop(session)
    require(FileManager.default.fileExists(atPath: finalPath), "duplicate stop preserves only final loan")
case "expired_stop_does_not_drain":
    start()
    add(240, at: 0)
    clock.systemUptime = 13
    let first = decode(MacMicrophoneStream.stop(session))
    expired(first)
    require(pathOf(first) == nil, "a late stop cannot leak pending PCM")
    require(!MacMicrophoneStream.isRunning, "late stop closes capture")
    expired(decode(MacMicrophoneStream.stop(session)))
    expired(decode(MacMicrophoneStream.read(session)))
case "expired_failure_survives_stop":
    start()
    clock.systemUptime = 13
    expired(decode(MacMicrophoneStream.read(session)))
    expired(decode(MacMicrophoneStream.stop(session)))
    expired(decode(MacMicrophoneStream.conclude(session)))
    require(!MacMicrophoneStream.isRunning, "terminal error not erased by stop")
case "bad_pcm_cannot_conclude":
    start()
    add(240, at: 0)
    add(240, at: 241)
    let r = decode(MacMicrophoneStream.conclude(session))
    require(r["code"] as? String == "discontinuous", "hole refuses conclusion")
    require(!MacMicrophoneStream.isRunning && MacContinuousSpeech.concluded == 0, "no recognition on discontinuity")
case "bad_pcm_cannot_stop_with_tail":
    start()
    add(240, at: 0)
    add(9000, at: 240)
    let r = decode(MacMicrophoneStream.stop(session))
    require(r["code"] as? String == "overloaded", "overflow refuses final chunk")
    require(pathOf(r) == nil && !MacMicrophoneStream.isRunning, "no overflow tail")
    require(decode(MacMicrophoneStream.stop(session))["code"] as? String == "overloaded", "failure retained")
case "stale_command_does_not_change_live_lease":
    start()
    clock.systemUptime = 12
    require(decode(MacMicrophoneStream.conclude(["session":"old"]))["code"] as? String == "session_mismatch", "old conclusion refused")
    require(MacContinuousSpeech.concluded == 0 && MacMicrophoneStream.isRunning, "stale conclusion has no effect")
    clock.systemUptime = 13
    expired(decode(MacMicrophoneStream.read(session)))
default: fatalError("unknown scenario")
}
print("PASS: \(CommandLine.arguments[1])")
