import Foundation

typealias JsonObject = [String: Any]
final class Channel {
  var messages: [JsonObject] = []
  func send(_ payload: JsonObject) { messages.append(payload) }
}
struct FakeQueue {
  func async(execute work: @escaping () -> Void) {
    if DispatchQueue.deferMain { DispatchQueue.mainPending.append(work) } else { work() }
  }
  func asyncAfter(deadline: FakeDeadline, execute work: @escaping () -> Void) {
    DispatchQueue.delayed.append(work)
  }
}
struct FakeDeadline {
  static func now() -> Self { Self() }
  static func + (left: Self, right: Double) -> Self { left }
}
enum DispatchQueue {
  static let main = FakeQueue()
  static var delayed: [() -> Void] = []
  static var deferMain = false
  static var mainPending: [() -> Void] = []
  static func drainMain() {
    while !mainPending.isEmpty { mainPending.removeFirst()() }
  }
}
enum Authorization { case authorized, notDetermined, denied, restricted }
enum AVMediaType { case audio }
enum AVCaptureDevice {
  static var permission = Authorization.authorized
  static var requests: [(Bool) -> Void] = []
  static func authorizationStatus(for type: AVMediaType) -> Authorization { permission }
  static func requestAccess(for type: AVMediaType, completionHandler: @escaping (Bool) -> Void) {
    requests.append(completionHandler)
  }
}
struct AudioFormat { var sampleRate: Double = 48000; let channelCount: UInt32 = 1 }
final class AVAudioPCMBuffer {
  var word: Int
  var format = AudioFormat()
  let frameLength: UInt32
  let stride = 1
  /// `nil` : format non lisible, tenu pour vivant. Sinon, les échantillons du micro doublé.
  var floatChannelData: [[Float]]?
  init(_ word: Int, frames: UInt32 = 480) { self.word = word; self.frameLength = frames }
}
func copySpeechBuffer(_ buffer: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
  let copy = AVAudioPCMBuffer(buffer.word, frames: buffer.frameLength)
  copy.format = buffer.format
  return copy
}
final class AudioNode {
  var tap = false
  var installs = 0
  var removes = 0
  var duplicateInstalls = 0
  var audio: ((AVAudioPCMBuffer, Int) -> Void)?
  func outputFormat(forBus bus: Int) -> AudioFormat { AudioFormat() }
  func inputFormat(forBus bus: Int) -> AudioFormat { AudioFormat() }
  func installTap(onBus bus: Int, bufferSize: Int, format: AudioFormat,
                  block: @escaping (AVAudioPCMBuffer, Int) -> Void) {
    if tap { duplicateInstalls += 1 }
    tap = true
    installs += 1
    audio = block
  }
  func removeTap(onBus bus: Int) { tap = false; removes += 1 }
}
enum Failure: Error { case recognition, engine }
final class AVAudioEngine {
  static var latest: AVAudioEngine!
  let inputNode = AudioNode()
  var running = false
  var isRunning: Bool { running }
  var failStart = false
  /// The stream recreates its engine at each fresh opening: a failure aimed at "the next
  /// start" must survive that recreation.
  static var failNextStart = false
  init() { Self.latest = self }
  func prepare() {}
  func start() throws {
    if failStart || Self.failNextStart { Self.failNextStart = false; throw Failure.engine }
    running = true
  }
  func stop() { running = false }
  func emit(_ word: Int, frames: UInt32 = 480) {
    if running { inputNode.audio?(AVAudioPCMBuffer(word, frames: frames), 0) }
  }
}
final class AVAudioSession {
  enum Category { case playAndRecord }
  enum Mode { case `default` }
  struct Options: OptionSet {
    let rawValue: Int
    static let defaultToSpeaker = Options(rawValue: 1)
    static let notifyOthersOnDeactivation = Options(rawValue: 2)
    static let mixWithOthers = Options(rawValue: 4)
    static let allowBluetoothA2DP = Options(rawValue: 8)
  }
  static let shared = AVAudioSession()
  var deactivations = 0
  static func sharedInstance() -> AVAudioSession { shared }
  func setCategory(_ category: Category, mode: Mode, options: Options) throws {}
  func setActive(_ active: Bool, options: Options = []) throws {
    if !active { deactivations += 1 }
  }
}
final class SFSpeechAudioBufferRecognitionRequest {
  var requiresOnDeviceRecognition = false
  var shouldReportPartialResults = false
  var ended = false
  var words: [Int] = []
  func append(_ buffer: AVAudioPCMBuffer) { words.append(buffer.word) }
  func endAudio() { ended = true }
}
struct Transcription { let formattedString: String }
struct SFSpeechRecognitionResult {
  let bestTranscription: Transcription
  let isFinal: Bool
}
final class SFSpeechRecognitionTask {
  var request: SFSpeechAudioBufferRecognitionRequest!
  let callback: (SFSpeechRecognitionResult?, Error?) -> Void
  var cancelled = false
  init(_ callback: @escaping (SFSpeechRecognitionResult?, Error?) -> Void) {
    self.callback = callback
  }
  func cancel() { cancelled = true }
  func emit(_ text: String, final: Bool) {
    callback(SFSpeechRecognitionResult(bestTranscription: Transcription(formattedString: text),
                                      isFinal: final), nil)
  }
  func fail() { callback(nil, Failure.recognition) }
}
final class SFSpeechRecognizer {
  static var tasks: [SFSpeechRecognitionTask] = []
  static var permission = Authorization.authorized
  static var requests: [(Authorization) -> Void] = []
  var isAvailable = true
  static func authorizationStatus() -> Authorization { permission }
  static func requestAuthorization(_ done: @escaping (Authorization) -> Void) { requests.append(done) }
  func recognitionTask(with request: SFSpeechAudioBufferRecognitionRequest,
                       resultHandler: @escaping (SFSpeechRecognitionResult?, Error?) -> Void)
    -> SFSpeechRecognitionTask {
    let task = SFSpeechRecognitionTask(resultHandler)
    task.request = request
    Self.tasks.append(task)
    return task
  }
}
func onDeviceRecognizer(for asked: String?) -> SFSpeechRecognizer? { SFSpeechRecognizer() }
func speechRequestedLocale(_ asked: String?) -> String { "fr-FR" }
func onDeviceSpeechLocales() -> [String] { ["fr-FR"] }
