import Foundation

func add(_ pcm: MicrophonePCM, _ values: [Float]) {
    pcm.append(frameCount: values.count) { values[$0] }
}
let pcm = MicrophonePCM(capacity: 6)
add(pcm, [0.1, 0.2, 0.3, 0.4])
let first = pcm.take(frames: 3)
precondition(first.chunk == [0.1, 0.2, 0.3] && first.start == 0 && first.captured == 4)
add(pcm, [0.5, 0.6, 0.7])
let second = pcm.take(frames: 3)
precondition(second.chunk == [0.4, 0.5, 0.6] && second.start == 3 && second.captured == 7)
let lastFull = pcm.take(frames: 1)
precondition(lastFull.chunk == [0.7])
add(pcm, [0.8, 0.9])
let final = pcm.takeRemaining()
precondition(final.chunk == [0.8, 0.9] && final.start == 7 && final.captured == 9)
precondition(pcm.takeRemaining().chunk == nil)
let full = MicrophonePCM(capacity: 4)
add(full, [0.1, 0.2, 0.3]); add(full, [0.4, 0.5])
precondition(full.overloaded)
precondition(full.take(frames: 3).chunk == [0.1, 0.2, 0.3])
full.clear(); add(full, [1])
precondition(full.take(frames: 1).chunk == nil)
let gap = MicrophonePCM(capacity: 8)
gap.append(frameCount: 2, sampleTime: 100) { _ in 0.1 }
gap.append(frameCount: 2, sampleTime: 104) { _ in 0.2 }
precondition(gap.discontinuous && gap.take(frames: 2).chunk == [0.1, 0.1])

let rate = 48000.0
let frequency = 80 * pow(8000.0 / 80, 12.0 / 23)
let sine = (0..<1024).map { Float(sin(2 * Double.pi * frequency * Double($0) / rate)) }
let signal = MicrophonePCM.signal(sine, rate: rate, captured: 48000)!
let bands = signal["bandes"] as! [Double]
let peak = bands.enumerated().max { $0.element < $1.element }!.offset
precondition(peak == 12 && bands[12] > 0.8)
precondition((signal["rms"] as! Double) > 0.65)
precondition(signal["debut_ms"] as! UInt64 == 978)
let silence = MicrophonePCM.signal(Array(repeating: 0, count: 1024), rate: rate, captured: 1024)!
precondition((silence["bandes"] as! [Double]).allSatisfy { $0 == 0 })
let wav = MicrophonePCM.wav([-1, 0, 1], rate: 8000)
precondition(wav.count == 50 && Array(wav[0..<4]) == Array("RIFF".utf8))
precondition(Array(wav[44..<50]) == [1, 128, 0, 0, 255, 127])
print("PCM ring order, overload, stop, signal and WAV: ok")
