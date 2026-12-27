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
