# Continuous microphone capture (macOS)

`listen::microphone_stream_start(app, session, chunk_ms)` opens one AVAudioEngine
tap after the host has obtained the microphone permission. `session` is a fresh
ASCII generation token (1–64 letters, digits, `_`, `-`); `chunk_ms` is 500–6000.
The four `microphoneStream*` methods map to `Capability::Microphone`, so module
requests still pass the existing consent gate. Starting never prompts implicitly.

`microphone_stream_read(app, session)` returns measured input at the time of the
read, plus at most one PCM16 mono WAV drained without restarting the engine:

```json
{
  "kind": "audio_stream", "session": "fresh-token", "sequence": 96000,
  "running": true, "sample_rate": 48000, "aec": "none",
  "signal": {"debut_ms": 1978, "duree_ms": 21, "rms": 0.0,
             "bandes": [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]},
  "audio": {"path": "/temporary/private/1.wav", "bytes": 192044,
            "sequence": 1, "debut_ms": 0, "duration_ms": 2000}
}
```

`bandes` contains **24 numeric amplitudes**, each within 0..1.
They are Goertzel measurements at logarithmic centres
from 80 Hz to min(8 kHz, 0.45 × sample rate), Hann-windowed over at most 1024
real samples. They are neither animation nor calibrated decibels. RMS uses the
same PCM window. `signal`/`audio` are null when no window/snapshot is available.
`sequence` is a captured-frame counter. All times are sample positions relative
to the start of this session; WAV sequence numbers increase separately.

## Continuous recognition of the same capture (optional)

`listen::microphone_stream_start_avec_reconnaissance(app, session, chunk_ms, locale,
vocabulaire)` opens the same capture and feeds the same tap into an on-device
`SFSpeechAudioBufferRecognitionRequest`: **one request per utterance**, not per WAV
snapshot. The engine hears the whole phrase, adds punctuation (`addsPunctuation`),
uses `vocabulaire` as `contextualStrings` (at most 100 forms) and reports every word
with its confidence, offsets and alternatives. Snapshots, levels and recognition come
from the same samples; no second engine is opened.

Every read then carries the unread finals in order, then the latest partial of the
current utterance (absent when empty):

```json
"reconnaissance": [
  {"enonce": 1, "texte": "Bonjour Alya.", "finale": true, "segments": [
    {"texte": "Bonjour", "confiance": 0.93, "debut_ms": 120, "duree_ms": 410, "alternatives": []},
    {"texte": "Alya", "confiance": 0.41, "debut_ms": 560, "duree_ms": 380, "alternatives": ["Alia"]}]},
  {"enonce": 2, "texte": "on parle d'obrain", "finale": false, "segments": [...]}
]
```

- `listen::microphone_stream_conclude(app, session)` ends the current utterance
  (`endAudio`) and opens the next one on the same tap, with no gap. The concluded
  utterance's final arrives in a later read. **Conclude before stop**: what was
  neither concluded nor read is lost at stop.
- `confiance` is filled by the engine on final results only (0 on a partial).
  Word offsets are relative to the start of their utterance.
- An utterance the engine ends without a result (typically: concluded with no
  speech) is a final with empty text and `refus` (`domain`, `code`, `description`,
  verbatim from the system).
- On-device only (`requiresOnDeviceRecognition`), no server fallback. If recognition
  cannot open (`not_authorized`, `unsupported`), the capture still runs and every
  reply says why in `reconnaissance_refus`.

## Ownership and bounds

- Read at least once every three seconds. A native timer removes the tap,
  stops the engine and deletes its temporary directory when the lease expires.
- The ring retains at most twelve seconds. Overflow is a named failure, never
  silent overwrite. The tap does no file I/O, FFT or asynchronous job creation.
- A gap in valid AVAudioTime sample positions stops capture with `discontinuous`.
- A returned WAV is **borrowed until the next read, stop or lease expiry**.
  Copy it before calling again. Host consumers bound and clean their own copies.
- `microphone_stream_stop` discards buffered input and all native borrowed WAVs.
  It is idempotent for the current session; a stale token cannot stop a later one.
- The legacy AVAudioRecorder and this stream exclude one another.
- A device configuration change stops capture with `unavailable`.

This is continuous capture with sampled measurements, file snapshots and, on
request, continuous recognition. It is not a speech-to-speech API.

## Echo cancellation

The capture asks for the system echo canceller (Apple voice processing) when it
opens. Every reply says what is really on, never what was asked: `aec` is
`voice_processing` when the canceller is enabled on this capture, `none` otherwise.

- The capture opens the raw microphone, and says `none`, when voice processing
  cannot be enabled or exposes a sample layout this capture does not read.
- If voice processing is on but delivers no frame, or only digital silence, for
  two seconds, the read returns `unavailable` and the capture stops. The caller
  reopens with a fresh session token; from then on this process opens the raw
  microphone, and says `none`.
- `annuler_echo: false` in the arguments of the bridge method opts out. The
  `listen::` functions do not pass it: through them the canceller is always asked for.

With `none`, microphone energy alone is insufficient to decide whether the person
interrupted the assistant or the mic heard its speaker. With `voice_processing`,
residual echo is still possible: no residual level and no latency is guaranteed,
and none has been measured on a device (see the validation gate below).

`listen::transcribe_file_bounded` provides an explicit macOS recognition deadline;
the existing file-duration limit remains separate. It cancels the recognition
task before returning on timeout and resolves callback/deadline races once.

The new capture primitive returns `unsupported` on iOS and Linux. It does not
replace iOS `speech_stream_start`; no second iOS microphone is opened.

## iOS: hearing what the recognizer hears

`listen::speech_stream_start_avec_audio(app, locale, on_partial, on_audio)` opens the same
iOS recognition stream and also hands its audio to the host, as `SpeechAudio` slices of a
quarter of a second: 16-bit mono PCM at the microphone's rate, first channel only.

- **One capture.** The samples come from the tap that feeds the recognizer, after it. No second
  microphone, no file on disk, and recognition never waits for the host.
- **Off unless asked.** `speech_stream_start` sends no `audio` channel, and nothing is copied.
  Each opening names its listener or none, so a withdrawn consent holds from the next one.
- **No hole between two recognition tasks.** On one capture, positions (`debut`) follow one
  another across tasks, including what is said while the next one opens. A reopened audio engine
  is another `capture`, whose positions start again at zero.
- **At a stop**, less than a quarter of a second may be missing, and nothing is delivered after.
- `on_audio` runs on the microphone's thread: store the slice and return.

What the host does with this audio is the host's consent to obtain. The bridge only moves it from
the native side to the host's own process.

To check the iOS lifecycle from the repository root, install Rust and `swiftc` and run

```sh
cargo run --locked --manifest-path tools/maintenance/Cargo.toml --bin ios_speech_lifecycle -- -v
```

The runner compiles the production classes with the Swift doubles in
`tests/ios_speech_lifecycle/`. It runs each of the 36 scenarios in its own process,
covering sample order, positions, rearm, stop and consent withdrawal. On macOS an
additional in-memory test uses AVFoundation to verify that both planar and interleaved
mono and stereo buffers own independent copies. These checks never open a microphone
or request permission. CI also type-checks `SpeechAudioCopy.swift` against the iOS SDK.
The cost on a real iPhone and the formats delivered by stereo or USB inputs still
require device tests.

## Device validation gate (not executed in a Linux checkout)

Build the real macOS Swift bridge, run the PCM probe and test on a microphone:

1. Refuse microphone permission: no tap, file or signal; explicit refusal.
2. With permission, poll at 100 ms through three WAV boundaries while speaking.
   Frame and WAV positions must remain ordered, with no gaps caused by ASR.
3. Delay the consumer past three seconds: mic indicator turns off, temp directory
   disappears, read returns `expired`. Resume requires a fresh session token.
4. Stop during ASR: native capture stops immediately; the host's current copied
   file remains readable until ASR finishes/cancels, then all copies disappear.
5. Start/stop/restart rapidly; issue an old read/stop. The new session remains live.
6. Route change/unplug and queue overload: visible error, no silently discarded
   audio presented as a complete utterance; no remaining mic/tap/files.
7. Speak over speaker playback and over headphones. Record false interruptions
   and latency separately, with the `aec` value of the replies; this implementation
   guarantees neither a residual echo level nor a latency.
8. Measure tap contention while `take` copies the largest permitted snapshot
   (192 kHz / 6 s) under its lock. This scheduling cost has not been measured here.
9. With recognition: speak 10 s without pause, then conclude. One final arrives,
   punctuated, with no capital letter mid-sentence; snapshots keep flowing meanwhile.
10. Conclude with no speech: a final with empty text and `refus` arrives; the next
    utterance still recognizes speech.
