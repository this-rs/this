// Bounded PCM storage and signal measurements, independent of AVFoundation.
import Foundation

final class MicrophonePCM {
    private let lock = NSLock()
    private var samples: [Float]
    private var head = 0
    private var count = 0
    private var captured: UInt64 = 0
    private var consumed: UInt64 = 0
    private var active = true
    private var overflow = false
    private var discontinuity = false
    private var nextSampleTime: Int64?

    init(capacity: Int) { samples = Array(repeating: 0, count: capacity) }

    // Called by the audio tap. No dispatch, file I/O, FFT or growing allocation here.
    // A full ring refuses the complete buffer; it never silently overwrites speech.
    func append(frameCount: Int, sampleTime: Int64? = nil, sample: (Int) -> Float) {
        lock.lock()
        defer { lock.unlock() }
        guard active && !overflow && !discontinuity else { return }
        if let position = sampleTime {
            if let expected = nextSampleTime, position != expected {
                discontinuity = true
                return
            }
            nextSampleTime = position + Int64(frameCount)
        }
        guard frameCount > 0 && frameCount <= 8192 && frameCount <= samples.count - count else {
            overflow = true
            return
        }
        for i in 0..<frameCount {
            let value = sample(i)
            samples[(head + count + i) % samples.count] = value.isFinite ? min(1, max(-1, value)) : 0
        }
        count += frameCount
        captured += UInt64(frameCount)
    }

    var overloaded: Bool {
        lock.lock(); defer { lock.unlock() }
        return overflow
    }

    var discontinuous: Bool {
        lock.lock(); defer { lock.unlock() }
        return discontinuity
    }

    struct Snapshot {
        let captured: UInt64
        let start: UInt64
        let recent: [Float]
        let chunk: [Float]?
    }

    func take(frames: Int) -> Snapshot {
        lock.lock(); defer { lock.unlock() }
        return takeLocked(frames: frames, allowPartial: false)
    }

    func takeRemaining() -> Snapshot {
        lock.lock(); defer { lock.unlock() }
        return takeLocked(frames: count, allowPartial: true)
    }

    private func takeLocked(frames: Int, allowPartial: Bool) -> Snapshot {
        guard !samples.isEmpty && frames > 0 else {
            return Snapshot(captured: captured, start: consumed, recent: [], chunk: nil)
        }
        let n = min(1024, Int(min(captured, UInt64(samples.count))))
        let end = (head + count) % samples.count
        let recent = (0..<n).map { samples[(end - n + $0 + samples.count) % samples.count] }
        let start = consumed
        var chunk: [Float]?
        let amount = allowPartial ? min(count, frames) : frames
        if count >= amount && (allowPartial || count >= frames) {
            chunk = (0..<amount).map { samples[(head + $0) % samples.count] }
            head = (head + amount) % samples.count
            count -= amount
            consumed += UInt64(amount)
        }
        return Snapshot(captured: captured, start: start, recent: recent, chunk: chunk)
    }

    func clear() {
        lock.lock(); defer { lock.unlock() }
        active = false
        samples.removeAll(keepingCapacity: false)
        head = 0; count = 0
    }

    static func signal(_ values: [Float], rate: Double, captured: UInt64) -> [String: Any]? {
        guard !values.isEmpty else { return nil }
        let n = values.count
        let rms = sqrt(values.reduce(0.0) { $0 + Double($1 * $1) } / Double(n))
        let upper = min(8000.0, rate * 0.45)
        let bands: [Double] = (0..<24).map { band in
            let frequency = 80.0 * pow(upper / 80.0, Double(band) / 23.0)
            let coefficient = 2 * cos(2 * Double.pi * frequency / rate)
            var previous = 0.0, before = 0.0
            for i in 0..<n {
                let window = 0.5 - 0.5 * cos(2 * Double.pi * Double(i) / Double(max(1, n - 1)))
                let next = Double(values[i]) * window + coefficient * previous - before
                before = previous; previous = next
            }
            let power = max(0, previous * previous + before * before - coefficient * previous * before)
            return min(1, 4 * sqrt(power) / Double(n))
        }
        return ["debut_ms": UInt64(Double(captured - UInt64(n)) * 1000 / rate),
                "duree_ms": UInt64(Double(n) * 1000 / rate), "rms": rms, "bandes": bands]
    }

    // RIFF/WAVE PCM16 mono. Sample positions and file duration use the same sample rate.
    static func wav(_ values: [Float], rate: UInt32) -> Data {
        var data = Data()
        func u16(_ value: UInt16) { var le = value.littleEndian; withUnsafeBytes(of: &le) { data.append(contentsOf: $0) } }
        func u32(_ value: UInt32) { var le = value.littleEndian; withUnsafeBytes(of: &le) { data.append(contentsOf: $0) } }
        data.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(values.count * 2 + 36))
        data.append(contentsOf: Array("WAVEfmt ".utf8)); u32(16); u16(1); u16(1)
        u32(rate); u32(rate * 2); u16(2); u16(16)
        data.append(contentsOf: Array("data".utf8)); u32(UInt32(values.count * 2))
        for value in values { u16(UInt16(bitPattern: Int16((min(1, max(-1, value)) * 32767).rounded()))) }
        return data
    }
}
