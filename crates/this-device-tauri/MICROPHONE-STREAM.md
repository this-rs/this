# Continuous microphone capture (macOS)

`listen::microphone_stream_start(app, session, chunk_ms)` opens one AVAudioEngine
tap after the host has obtained the microphone permission. `session` is a fresh
ASCII generation token (1–64 letters, digits, `_`, `-`); `chunk_ms` is 500–6000.
The three `microphoneStream*` methods map to `Capability::Microphone`, so module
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

This is continuous capture with sampled measurements and file snapshots. It is
not a speech-to-speech API and does not provide acoustic echo cancellation.
`aec:"none"` is part of the response: microphone energy alone is insufficient to
decide whether the person interrupted the assistant or the mic heard its speaker.
`listen::transcribe_file_bounded` provides an explicit macOS recognition deadline;
the existing file-duration limit remains separate. It cancels the recognition
task before returning on timeout and resolves callback/deadline races once.

The new capture primitive returns `unsupported` on iOS and Linux. It does not
replace iOS `speech_stream_start`; no second iOS microphone is opened.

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
   and latency separately; this implementation makes no AEC or latency guarantee.
8. Measure tap contention while `take` copies the largest permitted snapshot
   (192 kHz / 6 s) under its lock. This scheduling cost has not been measured here.
