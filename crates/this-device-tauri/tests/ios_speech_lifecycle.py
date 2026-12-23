#!/usr/bin/env python3
"""Compile the production SpeechStream against deterministic, microphone-free Swift doubles.

No framework source is rewritten: the complete class is extracted verbatim. The doubles
exercise its lifecycle and delayed callbacks, not Apple's recognition quality or audio routing.
Run: python3 crates/this-device-tauri/tests/ios_speech_lifecycle.py
"""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parents[1] / "ios/Sources/speech.swift"
AUDIO_COPY = SOURCE.with_name("SpeechAudioCopy.swift")
STUBS = r'''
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
'''
TESTS = r'''
func expect(_ condition: @autoclosure () -> Bool, _ why: String) {
  guard condition() else { fputs("FAIL: \(why)\n", stderr); exit(1) }
}
let stream = SpeechStream.shared
var watches: [() -> Void] = []
stream.watchLater = { watches.append($0) }
let channel = Channel()
var starts: [JsonObject] = []
var stops = 0
func start(_ channel: Channel = channel, audio: Channel? = nil) {
  stream.start(locale: "fr-FR", channel: channel, audio: audio) { starts.append($0) }
}
/// Ten milliseconds of microphone whose samples all carry `level`, in thousandths.
func speak(_ level: Int, frames: Int = 480, through tap: ((AVAudioPCMBuffer, Int) -> Void)? = nil) {
  let buffer = AVAudioPCMBuffer(level, frames: UInt32(frames))
  buffer.floatChannelData = [[Float](repeating: Float(level) / 1000, count: frames)]
  (tap ?? AVAudioEngine.latest.inputNode.audio!)(buffer, 0)
}
func number(_ message: JsonObject, _ key: String) -> Int { message[key] as? Int ?? -1 }
/// The samples of one slice, back from the wire.
func samples(_ message: JsonObject) -> [Int] {
  guard let text = message["pcm"] as? String, let data = Data(base64Encoded: text) else { return [] }
  return stride(from: 0, to: data.count - 1, by: 2).map {
    Int(Int16(bitPattern: UInt16(data[$0]) | UInt16(data[$0 + 1]) << 8))
  }
}
func level(_ thousandths: Int) -> Int { Int((Float(thousandths) / 1000 * 32_767).rounded()) }
let scenario = CommandLine.arguments[1]
switch scenario {
case "words_before_main_cleanup":
  DispatchQueue.deferMain = true
  start()
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  AVAudioEngine.latest.emit(101)
  DispatchQueue.drainMain()
  start()
  AVAudioEngine.latest.emit(102)
  expect(SFSpeechRecognizer.tasks.last!.request.words == [101, 102],
         "a final callback must detach before delayed main cleanup, not lose its next syllable")
case "old_callback_cannot_detach_new_request":
  DispatchQueue.deferMain = true
  start()
  let old = SFSpeechRecognizer.tasks.last!
  old.emit("Premier", final: true)
  AVAudioEngine.latest.emit(101)
  DispatchQueue.drainMain()
  start()
  let fresh = SFSpeechRecognizer.tasks.last!
  old.fail()
  AVAudioEngine.latest.emit(102)
  expect(fresh.request.words == [101, 102], "late old callback must not detach the new request")
  DispatchQueue.drainMain()
  expect(!fresh.cancelled && AVAudioEngine.latest.running, "queued old error cannot close the resumed capture")
case "words_during_rearm":
  start()
  let old = SFSpeechRecognizer.tasks.last!
  old.emit("Premier", final: true)
  AVAudioEngine.latest.emit(101)
  AVAudioEngine.latest.emit(102)
  start()
  let fresh = SFSpeechRecognizer.tasks.last!
  AVAudioEngine.latest.emit(103)
  expect(fresh.request.words == [101, 102, 103],
         "first audio buffers between final and rearm must reach the new recognition task in order")
  expect(AVAudioEngine.latest.inputNode.installs == 1, "capture tap stays installed across natural rearm")
case "stop_during_gap":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  AVAudioEngine.latest.emit(99)
  stream.stop { _ in stops += 1 }
  expect(!AVAudioEngine.latest.running && !AVAudioEngine.latest.inputNode.tap,
         "explicit stop between tasks closes the real capture immediately")
  expect(stops == 1, "gap stop answers once")
  start()
  AVAudioEngine.latest.emit(100)
  expect(SFSpeechRecognizer.tasks.last!.request.words == [100], "stopped session PCM never enters a new capture")
case "gap_timer":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  DispatchQueue.delayed[0]()
  expect(!AVAudioEngine.latest.running && !AVAudioEngine.latest.inputNode.tap,
         "no rearm means no unbounded orphan microphone")
case "old_gap_timer":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  start()
  DispatchQueue.delayed[0]()
  expect(AVAudioEngine.latest.running && AVAudioEngine.latest.inputNode.tap,
         "timer from the old gap cannot close the resumed capture")
case "bounded_gap_pcm":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  for word in 1...3 { AVAudioEngine.latest.emit(word, frames: 48000) }
  start()
  expect(SFSpeechRecognizer.tasks.last!.request.words == [2, 3], "pending PCM is bounded to two seconds")
case "empty_gap_pcm":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  for _ in 1...1000 { AVAudioEngine.latest.emit(0, frames: 0) }
  AVAudioEngine.latest.emit(1)
  start()
  expect(SFSpeechRecognizer.tasks.last!.request.words == [1], "zero-length PCM cannot build an unbounded pending list")
case "gap_buffer_is_copied":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  let pcm = AVAudioPCMBuffer(7)
  AVAudioEngine.latest.inputNode.audio?(pcm, 0)
  pcm.word = 9
  start()
  expect(SFSpeechRecognizer.tasks.last!.request.words == [7], "engine buffer reuse must not overwrite pending PCM")
case "stop_timeout_final":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Derniers mots", final: false)
  stream.stop { _ in stops += 1 }
  DispatchQueue.delayed[0]()
  expect(channel.messages.last?["final"] as? Bool == true, "stop timeout must finalise the last recognised words")
  expect(channel.messages.last?["texte"] as? String == "Derniers mots", "stop timeout keeps the last partial")
  expect(stops == 1, "stop timeout completes exactly once")
case "stopped_engine_is_reported_and_closed":
  start()
  AVAudioEngine.latest.running = false
  watches[0]()
  expect(channel.messages.last?["final"] as? Bool == true, "a stopped engine must end the capture, not stay mute")
  expect(channel.messages.last?["cause"] as? String == "moteur_arrete", "the cause is named")
  expect(!AVAudioEngine.latest.inputNode.tap, "the dead capture is removed")
  start()
  expect(AVAudioEngine.latest.running, "the capture can be reopened")
case "digital_silence_is_reported_after_three_seconds":
  var now = 100.0
  stream.feed.clock = { now }
  start()
  let zeros = AVAudioPCMBuffer(1)
  zeros.floatChannelData = [[Float](repeating: 0, count: 480)]
  now = 102.0
  AVAudioEngine.latest.inputNode.audio?(zeros, 0)
  watches[0]()
  expect(channel.messages.isEmpty, "two seconds of silence is not yet a dead capture")
  now = 104.0
  AVAudioEngine.latest.inputNode.audio?(zeros, 0)
  watches[1]()
  expect(channel.messages.last?["cause"] as? String == "capture_muette", "exact zeros are not a microphone")
case "room_noise_keeps_the_capture":
  var now = 100.0
  stream.feed.clock = { now }
  start()
  let noise = AVAudioPCMBuffer(1)
  noise.floatChannelData = [[Float](repeating: 0.0001, count: 480)]
  now = 110.0
  AVAudioEngine.latest.inputNode.audio?(noise, 0)
  watches[0]()
  expect(channel.messages.isEmpty && AVAudioEngine.latest.running, "a quiet room is not a dead capture")
  expect(watches.count == 2, "the watch continues")
case "natural_final":
  start()
  SFSpeechRecognizer.tasks.last!.emit("Bonjour", final: true)
  expect(AVAudioEngine.latest.running, "natural final keeps capture during the bounded rearm gap")
  expect(AVAudioEngine.latest.inputNode.tap, "natural final must retain the capture tap")
  start()
  expect(AVAudioEngine.latest.inputNode.duplicateInstalls == 0, "restart cannot install two taps")
case "error":
  start()
  SFSpeechRecognizer.tasks.last!.fail()
  expect(AVAudioEngine.latest.running, "recognition failure keeps capture only during bounded recovery")
  stream.stop { _ in stops += 1 }
  expect(!AVAudioEngine.latest.running && !AVAudioEngine.latest.inputNode.tap,
         "explicit failure cleanup stops the engine and removes its tap")
case "start_failure":
  AVAudioEngine.failNextStart = true
  start()
  expect(!AVAudioEngine.latest.inputNode.tap, "failed engine start must remove the installed tap")
  expect(starts.count == 1, "start failure answers exactly once")
  AVAudioEngine.latest.failStart = false
  start()
  expect(AVAudioEngine.latest.inputNode.duplicateInstalls == 0,
         "retry after start failure cannot install two taps")
case "old_callback":
  start()
  let old = SFSpeechRecognizer.tasks.last!
  stream.stop { _ in stops += 1 }
  old.emit("Premier", final: true)
  start()
  let current = SFSpeechRecognizer.tasks.last!
  old.fail()
  expect(!current.cancelled, "a callback from a cancelled task cannot cancel the new task")
  expect(AVAudioEngine.latest.running, "a late old callback cannot stop the new engine")
case "old_timer":
  start()
  stream.stop { _ in stops += 1 }
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  start()
  let current = SFSpeechRecognizer.tasks.last!
  stream.stop { _ in stops += 1 }
  expect(stops == 1, "second stop is waiting for its own final")
  DispatchQueue.delayed[0]()
  expect(stops == 1, "an old stop timer cannot acknowledge a new stop")
  expect(!current.cancelled, "an old stop timer cannot cancel the current task")
  DispatchQueue.delayed[1]()
  expect(stops == 2, "current stop timer completes current stop")
case "permission_cancel":
  AVCaptureDevice.permission = .notDetermined
  start()
  stream.stop { _ in stops += 1 }
  AVCaptureDevice.permission = .authorized
  AVCaptureDevice.requests[0](true)
  expect(!AVAudioEngine.latest.running, "permission granted after stop cannot open the microphone")
  expect(starts.count == 1, "cancelled start must answer exactly once")
  start()
  expect(AVAudioEngine.latest.running, "a new explicit start still works")
case "speech_permission_cancel":
  SFSpeechRecognizer.permission = .notDetermined
  start()
  stream.stop { _ in stops += 1 }
  SFSpeechRecognizer.permission = .authorized
  SFSpeechRecognizer.requests[0](.authorized)
  expect(!AVAudioEngine.latest.running, "late speech grant cannot reopen a stopped microphone")
  expect(starts.count == 1, "cancelled speech authorization answers start once")
case "old_permission":
  AVCaptureDevice.permission = .notDetermined
  start()
  stream.stop { _ in stops += 1 }
  let fresh = Channel()
  start(fresh)
  AVCaptureDevice.permission = .authorized
  AVCaptureDevice.requests[0](true)
  expect(!AVAudioEngine.latest.running, "old grant cannot start the new pending session")
  AVCaptureDevice.requests[1](true)
  expect(AVAudioEngine.latest.running, "only the new grant opens the new session")
  SFSpeechRecognizer.tasks.last!.emit("Nouveau", final: false)
  expect(fresh.messages.count == 1 && channel.messages.isEmpty, "new words use only the new channel")
case "duplicate_start":
  AVCaptureDevice.permission = .notDetermined
  start()
  start()
  expect(AVCaptureDevice.requests.count == 1, "pending opening is reserved before prompting")
  expect(starts.count == 1, "duplicate start is refused immediately")
  AVCaptureDevice.permission = .authorized
  AVCaptureDevice.requests[0](true)
  expect(starts.count == 2, "the original start still answers once")
case "duplicate_stop":
  start()
  stream.stop { _ in stops += 1 }
  stream.stop { _ in stops += 1 }
  expect(stops == 0, "both stops wait for the same final cleanup")
  SFSpeechRecognizer.tasks.last!.emit("Bonjour", final: true)
  expect(stops == 2, "both stops complete once")
  expect(AVAudioEngine.latest.inputNode.removes == 1, "duplicate stop removes only its tap")
case "idempotent_stop":
  start()
  stream.stop { _ in stops += 1 }
  SFSpeechRecognizer.tasks.last!.emit("Bonjour", final: true)
  expect(AVAudioEngine.latest.inputNode.removes == 1, "tap removal is idempotent")
  expect(stops == 1, "stop answers exactly once")
  DispatchQueue.delayed[0]()
  expect(stops == 1, "timer after completed stop does not answer again")
case "audio_is_copied_only_when_asked":
  start()
  for step in 1...30 { speak(step) }
  expect(channel.messages.isEmpty, "no listener: no slice, on any channel")
  expect(SFSpeechRecognizer.tasks.last!.request.words == Array(1...30), "recognition is untouched")
case "host_hears_the_same_samples_in_order":
  let audio = Channel()
  start(audio: audio)
  for step in 1...24 { speak(step) }
  expect(audio.messages.isEmpty, "a slice is a quarter of a second, not less")
  for step in 25...50 { speak(step) }
  expect(audio.messages.count == 2, "two quarters of a second, two slices")
  expect(audio.messages.map { number($0, "debut") } == [0, 12_000], "positions follow one another")
  expect(audio.messages.allSatisfy { number($0, "taux") == 48_000 && number($0, "capture") == 1 },
         "rate and capture are named on every slice")
  expect(audio.messages.flatMap(samples) == (1...50).flatMap { [Int](repeating: level($0), count: 480) },
         "exactly what the microphone gave, once, in order")
  expect(SFSpeechRecognizer.tasks.last!.request.words == Array(1...50), "the recognizer heard it all too")
  expect(channel.messages.isEmpty, "audio never lands on the text channel")
case "audio_has_no_hole_across_rearm":
  let first = Channel(), second = Channel()
  start(audio: first)
  for step in 1...10 { speak(step) }
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  for step in 11...15 { speak(step) }
  start(audio: second)
  for step in 16...50 { speak(step) }
  expect(first.messages.isEmpty, "what was held goes to the listener of the new task")
  expect(second.messages.map { number($0, "debut") } == [0, 12_000], "same capture, same positions")
  expect(second.messages.flatMap(samples) == (1...50).flatMap { [Int](repeating: level($0), count: 480) },
         "the words said between two tasks are in the copy, once")
case "a_task_without_listener_ends_the_copy":
  let audio = Channel()
  start(audio: audio)
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  start()
  for step in 1...50 { speak(step) }
  expect(audio.messages.isEmpty, "consent withdrawn at the next opening: nothing more leaves")
case "consent_gap_does_not_restart_position":
  let first = Channel(), second = Channel()
  start(audio: first)
  for step in 1...25 { speak(step) }
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  start()
  for step in 26...50 { speak(step) }
  SFSpeechRecognizer.tasks.last!.emit("Sans copie", final: true)
  start(audio: second)
  for step in 51...75 { speak(step) }
  expect(first.messages.count == 1, "withdrawal keeps old channel silent")
  expect(second.messages.count == 1, "one slice after renewed consent")
  expect(number(second.messages[0], "capture") == 1, "one physical capture")
  expect(number(second.messages[0], "debut") == 24_000, "positions preserve the intentional privacy gap")
  expect(samples(second.messages[0]) == (51...75).flatMap { [Int](repeating: level($0), count: 480) },
         "samples recorded without consent do not reappear")
case "unreadable_buffer_has_an_explicit_gap":
  let audio = Channel()
  start(audio: audio)
  for step in 1...10 { speak(step) }
  let unreadable = AVAudioPCMBuffer(0, frames: 480)
  AVAudioEngine.latest.inputNode.audio!(unreadable, 0)
  for step in 12...36 { speak(step) }
  expect(audio.messages.count == 1, "one readable slice after unreadable buffer")
  expect(number(audio.messages[0], "debut") == 5_280, "discard the partial, never close a hole silently")
  expect(samples(audio.messages[0]) == (12...36).flatMap { [Int](repeating: level($0), count: 480) },
         "only contiguous readable samples belong to the slice")
case "rate_change_does_not_relabel_samples":
  let audio = Channel()
  start(audio: audio)
  for step in 1...10 { speak(step) }
  for step in 11...35 {
    let buffer = AVAudioPCMBuffer(step, frames: 240)
    buffer.format.sampleRate = 24_000
    buffer.floatChannelData = [[Float](repeating: Float(step) / 1000, count: 240)]
    AVAudioEngine.latest.inputNode.audio!(buffer, 0)
  }
  expect(audio.messages.count == 1, "one slice at the new rate")
  expect(number(audio.messages[0], "debut") == 4_800 && number(audio.messages[0], "taux") == 24_000,
         "position and rate describe the new samples")
  expect(samples(audio.messages[0]) == (11...35).flatMap { [Int](repeating: level($0), count: 240) },
         "never mix samples from distinct rates")
case "a_reopened_engine_is_another_capture":
  let audio = Channel()
  start(audio: audio)
  for step in 1...25 { speak(step) }
  let oldTap = AVAudioEngine.latest.inputNode.audio!
  stream.stop { _ in stops += 1 }
  for step in 1...50 { speak(step, through: oldTap) }
  expect(audio.messages.count == 1, "nothing is heard after a stop, even from a late buffer")
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  start(audio: audio)
  for step in 1...25 { speak(step) }
  expect(audio.messages.map { number($0, "capture") } == [1, 2], "a new engine is a new capture")
  expect(audio.messages.map { number($0, "debut") } == [0, 0], "its positions start again")
case "old_tap_cannot_enter_new_capture":
  let first = Channel(), second = Channel()
  start(audio: first)
  let oldTap = AVAudioEngine.latest.inputNode.audio!
  stream.stop { _ in stops += 1 }
  SFSpeechRecognizer.tasks.last!.emit("Premier", final: true)
  start(audio: second)
  for step in 1...25 { speak(step, through: oldTap) }
  expect(second.messages.isEmpty, "a delayed old tap cannot send to a new listener")
  expect(SFSpeechRecognizer.tasks.last!.request.words.isEmpty, "new recognition ignores the old tap")
  for step in 26...50 { speak(step) }
  expect(second.messages.count == 1 && number(second.messages[0], "debut") == 0,
         "new positions count only its own frames")
case "a_listener_never_holds_the_microphone":
  // The listener asks for the feed's lock: delivered under it, this would never return.
  var heard = 0
  start()
  stream.feed.listen(capture: 9) { _ in _ = stream.feed.silentFor(); heard += 1 }
  for step in 1...25 { speak(step) }
  expect(heard == 1, "the slice is delivered outside the lock")
case "impossible_samples_stay_in_range":
  let audio = Channel()
  start(audio: audio)
  let buffer = AVAudioPCMBuffer(1, frames: 12_000)
  buffer.floatChannelData = [[2, -2, .nan, .infinity, 0] + [Float](repeating: 0, count: 11_995)]
  AVAudioEngine.latest.inputNode.audio!(buffer, 0)
  expect(Array(samples(audio.messages[0]).prefix(5)) == [32_767, -32_767, 0, 0, 0],
         "clipped, and never a crash on a sample that is not a number")
  let unreadable = AVAudioPCMBuffer(2, frames: 12_000)
  AVAudioEngine.latest.inputNode.audio!(unreadable, 0)
  expect(audio.messages.count == 1, "a format without float samples is not invented")
case "shared_audio_session":
  start()
  stream.stop { _ in stops += 1 }
  SFSpeechRecognizer.tasks.last!.emit("Bonjour", final: true)
  expect(AVAudioSession.shared.deactivations == 0,
         "microphone stop must not deactivate the shared session used by TTS")
default: fatalError("unknown scenario")
}
print("PASS: \(scenario)")
'''

class LifecycleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        source = SOURCE.read_text()
        begin = source.index("final class SpeechAudioFeed {")
        end = source.index("\nextension ThisDevicePlugin {", begin)
        cls.tmp = tempfile.TemporaryDirectory(prefix="ios-speech-lifecycle-")
        root = Path(cls.tmp.name)
        swift = root / "main.swift"
        # The copy has its own file, without Tauri; its imports would hide the doubles.
        copy = "\n".join(line for line in AUDIO_COPY.read_text().splitlines()
                         if not line.startswith("import "))
        swift.write_text(STUBS + copy + "\n" + source[begin:end] + TESTS)
        cls.binary = root / "test"
        compiled = subprocess.run(["swiftc", "-swift-version", "5", "-module-cache-path", str(root / "module-cache"),
                                   str(swift), "-o", str(cls.binary)],
                                  capture_output=True, text=True)
        if compiled.returncode:
            raise AssertionError(compiled.stderr)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def run_scenario(self, name):
        result = subprocess.run([str(self.binary), name], capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr + result.stdout)

    @unittest.skipUnless(sys.platform == "darwin", "AVFoundation memory-copy test requires Apple SDK")
    def test_real_pcm_copy_owns_samples_for_mono_stereo_planar_and_interleaved(self):
        source = SOURCE.read_text()
        begin = source.index("private func copySpeechBuffer(")
        end = source.index("\n/// The real-time tap", begin)
        # Actual AVFoundation buffers, no engine/microphone/recognizer/device involved.
        test = r'''
for channels: AVAudioChannelCount in [1, 2] {
  for interleaved in [false, true] {
    let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48000,
                               channels: channels, interleaved: interleaved)!
    let original = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 1024)!
    original.frameLength = 1024
    let inputs = UnsafeMutableAudioBufferListPointer(original.mutableAudioBufferList)
    for (index, buffer) in inputs.enumerated() {
      memset(buffer.mData!, 17 + Int32(index), Int(buffer.mDataByteSize))
    }
    guard let copied = copySpeechBuffer(original) else { fatalError("valid PCM refused") }
    let outputs = UnsafeMutableAudioBufferListPointer(copied.mutableAudioBufferList)
    precondition(copied.frameLength == original.frameLength && inputs.count == outputs.count)
    for index in 0..<inputs.count {
      let input = inputs[index], output = outputs[index]
      precondition(input.mData != output.mData, "copy must own independent sample storage")
      precondition(memcmp(input.mData!, output.mData!, Int(input.mDataByteSize)) == 0)
      memset(input.mData!, 0, Int(input.mDataByteSize))
      precondition(memcmp(input.mData!, output.mData!, Int(input.mDataByteSize)) != 0,
                   "tap reuse must not overwrite saved PCM")
    }
  }
}
'''
        with tempfile.TemporaryDirectory(prefix="speech-pcm-memory-") as temporary:
            root = Path(temporary)
            swift = root / "main.swift"
            swift.write_text("import AVFoundation\nimport Foundation\n" + source[begin:end] + test)
            binary = root / "test"
            compiled = subprocess.run(["swiftc", "-swift-version", "5", "-module-cache-path",
                                       str(root / "module-cache"), str(swift), "-o", str(binary)],
                                      capture_output=True, text=True)
            self.assertEqual(compiled.returncode, 0, compiled.stderr)
            result = subprocess.run([str(binary)], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr + result.stdout)

for scenario in ["words_before_main_cleanup", "old_callback_cannot_detach_new_request",
                 "words_during_rearm", "stop_during_gap", "gap_timer", "old_gap_timer",
                 "bounded_gap_pcm", "empty_gap_pcm", "gap_buffer_is_copied", "stop_timeout_final",
                 "natural_final", "error", "start_failure", "old_callback", "old_timer",
                 "permission_cancel", "speech_permission_cancel", "old_permission", "duplicate_start",
                 "duplicate_stop", "idempotent_stop", "shared_audio_session",
                 "stopped_engine_is_reported_and_closed",
                 "digital_silence_is_reported_after_three_seconds", "room_noise_keeps_the_capture",
                 "audio_is_copied_only_when_asked", "host_hears_the_same_samples_in_order",
                 "audio_has_no_hole_across_rearm", "a_task_without_listener_ends_the_copy",
                 "consent_gap_does_not_restart_position", "unreadable_buffer_has_an_explicit_gap",
                 "rate_change_does_not_relabel_samples",
                 "a_reopened_engine_is_another_capture", "old_tap_cannot_enter_new_capture",
                 "a_listener_never_holds_the_microphone",
                 "impossible_samples_stay_in_range"]:
    setattr(LifecycleTests, "test_" + scenario,
            lambda self, scenario=scenario: self.run_scenario(scenario))

if __name__ == "__main__":
    unittest.main(verbosity=2)
