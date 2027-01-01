# Admission continuity: compatibility boundary (source qualification only)

This sub-lot repairs shared greeting/question/correction normalization for
the archive worker's actual selector → capsule → stage path and the
classic turn path. Restricted speech frames select the existing archive
frontier only; they do not need to fetch the mentioned facts. Raw trimmed
utterance remains in Episode.input. Archive factual source records preserve
the same full raw utterance as before. No policy granting tools, permissions,
or external effects has changed.

## What must be qualified

The existing Brain continuity workflow must execute native tests with all
features (including the worker entry point), strict Clippy and both WASM
ABI checks on the exact new commit. The tests use a synthetic journal and
host readback fixture, no real external Obrain service or user memory.
They assert the actual worker selector, staging, full-prefix replay,
independently reopened synthetic checkpoint, commit/readback or rollback,
and preservation of the old prefix. A greeting before a known subject
must not misdirect the readback; a reported colon frame is not an
observation; a direct correction keeps the raw source and exact target.
The native source test also requires the classic turn to answer the known
fact with a proved verdict. These tests are not a broad natural-language
benchmark, a multi-candidate interpretation engine, or a deployment proof.
No native qualification has yet been run on this source-only revision.

## Known fail-closed compatibility limit

Record currently carries only seq, previous, body and digest. Its digest
uses the unchanged this-native-cognition/1 constant, so a prior Episode
cannot reliably be distinguished from a new one by the admission grammar
that produced it. The historical verifier still uses the earlier question
heuristic. For example, a punctuation-free conditional inversion
("Si le capteur ancien est rouge alors le relais peut-il agir") is recognized
as a question by the new admission but cannot be replayed as a restricted
episode by that verifier. Both classic and newly staged archive turns must
refuse this case without adding records or moving the head. Punctuated
hypothetical questions that already replay remain allowed. We do not
accept either of two incompatible historical semantics on an unversioned
receipt. The same issue can affect typed-slot replay for punctuation-free
inverted alternatives, which is not repaired here.

A later versioned change must bind the admission/interpretation contract
version to each new Episode or its authenticated generation, include it
in the receipt/digest, replay new episodes with exactly the declared
version and retain exact legacy revalidation only for attested legacy
history. Old hashes must not be rewritten or silently reinterpreted.
Unversioned histories with incompatible prior scope/goal outcomes may
remain migration refusals; preserve their original data and surface the
reason. No active archive migration or production activation is authorized
by this experiment. Broad held-out dialogue gains are still unproven.
