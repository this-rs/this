// What the recognizer hears, handed to the host that asked for it.
//
// Same tap, same samples: no second microphone, and nothing is written to disk. The host names a
// channel when it opens the recognition stream; without one, nothing here runs.
//
// This file does not import Tauri, on purpose: the CI type-checks such files against the iOS SDK.

import AVFoundation
import Foundation

/// Slices one physical capture into 16-bit mono PCM for the host.
///
/// Positions count frames since the capture opened, including periods with no audio listener.
/// Ordinary recognition rearm leaves no hole. Withheld or unreadable samples and incomplete
/// slices discarded on a rate change leave a gap rather than a false continuation. A reopened
/// engine is another capture, numbered by the caller, whose positions start again at zero.
///
/// Not thread-safe on its own: `SpeechAudioFeed` calls it under its lock.
final class SpeechAudioCopy {
  struct Slice {
    let capture: Int
    /// Samples per second, as the microphone gives them.
    let rate: Int
    /// Position of the first sample since the capture opened.
    let start: Int
    /// Little-endian 16-bit samples, in base64.
    let pcm: String
  }

  /// Four slices a second: short enough for the host to cut on a silence, long enough to be cheap.
  private static let sliceSeconds = 0.25

  let capture: Int
  private var send: (Slice) -> Void
  private var pending: [Int16] = []
  private var sent = 0
  private var pendingRate: Double?

  init(capture: Int, send: @escaping (Slice) -> Void) {
    self.capture = capture
    self.send = send
  }

  /// The next slices go to another listener. Samples already held are neither lost nor repeated.
  func redirect(to send: @escaping (Slice) -> Void) {
    self.send = send
  }

  /// Keeps the first channel of the buffer. Once a slice is full, returns its delivery instead of
  /// making it: the caller runs it after releasing its lock.
  func append(_ buffer: AVAudioPCMBuffer, debut: Int) -> (() -> Void)? {
    let rate = buffer.format.sampleRate
    guard let channels = buffer.floatChannelData, rate >= 8_000, rate <= 192_000 else {
      pending.removeAll(keepingCapacity: true)
      pendingRate = nil
      return nil
    }
    // Never bridge a hole or mix sampling rates inside one slice. A consumer sees the
    // real next position and rate, not a slice relabelled with the new rate.
    if pending.isEmpty || pendingRate != rate || sent + pending.count != debut {
      pending.removeAll(keepingCapacity: true)
      sent = debut
      pendingRate = rate
    }
    let samples = channels[0]
    let step = buffer.stride
    for index in 0..<Int(buffer.frameLength) {
      let value = samples[index * step]
      let bounded = value.isFinite ? min(1, max(-1, value)) : 0
      pending.append(Int16((bounded * 32_767).rounded()).littleEndian)
    }
    guard Double(pending.count) >= rate * SpeechAudioCopy.sliceSeconds else { return nil }
    let slice = Slice(
      capture: capture, rate: Int(rate.rounded()), start: sent,
      pcm: pending.withUnsafeBufferPointer { Data(buffer: $0) }.base64EncodedString())
    sent += pending.count
    pending.removeAll(keepingCapacity: true)
    let send = self.send
    return { send(slice) }
  }
}
