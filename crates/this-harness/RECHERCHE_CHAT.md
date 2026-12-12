# Pure semantic chat search contracts (PR 1/4)

## Scope and placement — RELU

`this_harness::recherche_chat` is an **additive, opt-in module**. The harness
already owns `Embed`, `EmbeddingModel`, `verifier_espace`, vector validation,
cosine, durable message-reference contracts, serde and SHA-256. A module here
reuses those exact contracts without introducing a crate, dependency, lockfile,
server dependency or second definition of an embedding space. It is not wired
into `Harness`, agent recall, feedback, tool catalogs or the public graph.

The reference framework pin and `origin/main` at checkout were both
`614d9eae04e74fd2f9bd373c3db7a9e8e306ab2d`. Existing public types, methods and
features are unchanged. The UI half is documented in
[`this-ui/MESSAGE_TARGET.md`](../this-ui/MESSAGE_TARGET.md).

RFC: PO note `01d15814-979c-46f4-a6ea-aa9397fe4535`, coordinator decisions
`14d6c6b7-53e6-4e21-bca4-84149f9c30fb`, Atelier project
`a7aecb90-3668-445f-a05a-0e403daeded2` (not a dependency).

## Public contract

- `SourceId`: checked, lowercase hyphenated UUID; equal text never merges IDs.
- `Source::Message { source_id, conversation_id }` or
  `Source::Note { source_id, note_version }`: visible message/current note body.
  Conversations are derived from exact message evidence, not embedded documents.
- `decouper(source, revision, raw, ChunkConfig, &dyn TokenCounter)`: paragraphs
  first, then conservative UTF-8 token-bounded windows. Include special tokens
  in **real tokenizer counts**, with tokenizer truncation disabled. The host
  supplies that pure adapter; this crate does not guess tokens from words/chars.
- Normalization version 1 converts only CRLF/lone CR to LF. No trimming, accent
  folding, lowercasing or Unicode composition. Separators and final bytes are
  covered. Exact overlap may be less than the configured maximum; it never
  crosses a paragraph. A scalar exceeding the budget, tokenizer failure, or
  `max_chunks` overflow rejects the **whole document**, not a silently cut tail.
- `ChunkId`: source identity, canonical store revision, normalized SHA-256,
  complete chunk config/version and ordinal. Changes require new identities.
- `Chunk::resolve(current_revision, current_raw)` checks revision, full normalized
  hash, quoted text and byte boundaries, then returns raw UTF-8 offsets. It
  recomputes CRLF mapping. It does **not** infer HTML/Markdown offsets or search
  for a duplicate excerpt elsewhere; the host can highlight the whole bubble.
- `EmbeddingSpace::from_embed`: reads `Embed::modele()` only, never calls inference.
  Name/dimension/revision equality reuses `verifier_espace`. Weights SHA-256,
  tokenizer SHA-256 and chunk config/version must also be identical. Revision
  absence is refused for search. Digests are attestations supplied by the host;
  this pure module cannot read model files to establish them.
- `StampedVector`, `Candidate`, `classer`: exact cosine reranking of host-selected
  body chunks, validation before scoring, one best chunk per source, one best
  message passage per conversation. Conversation score is **max**, bounded to
  `[-1,1]`, never a sum. Stable identity breaks ties, before per-group limits.
  Contradictory versions/owners/chunks fail closed. There is deliberately **no
  title, folder, summary, lexical score or graph bonus input**.
- `SearchResult`: message/conversation/note type, source and conversation IDs,
  note version, exact evidence chunk ID, passage/UTF-8 offsets, cosine, 1-based
  group rank, source revision and full embedding stamp. Conversation
  `source_id` is the conversation UUID; `chunk_id.source` retains the exact
  message UUID needed for navigation.
- `SearchResponse`: request ID, index generation, independent source coverage,
  `en_cours / partiel / pret / refuse / indisponible`, reason and three groups.
  Unknown total is `None`, not zero. Ready requires complete coverage. Failure
  requires a reason and empty results. Call `validate()` after deserializing;
  public DTO fields allow transport, **not an implicit assertion of validity**.

`classer` receives a candidate list, **not the corpus**: its result limit does
not establish exhaustive index coverage, existence, visibility or freshness.
The host must revalidate access and revision before ranking/opening, and supply
only one current source version. No lexical fallback is implemented.

## Qualification — MESURÉ versus SUPPOSÉ

Tests use synthetic UUIDs, Unicode bodies, deterministic token counters and
synthetic dense vectors. They exercise contracts and algorithms, not semantic
model quality. `tests/recherche_chat.rs` has no model, store, network, download,
Atelier dependency, account, keychain or real-device access.

Exact real tokenizer behavior, local MiniLM FR/EN quality, top-5 quality, HNSW
recall, ACL reconciliation, indexing throughput, latency/RSS/energy and device
behavior are **SUPPOSÉ / not qualified here**. A correct `TokenCounter` and
truthful model/tokenizer digests are adapter obligations, not measurements.

## Not included (PR 2–4)

- PR 2: Atelier native adapters, shared encoder/scheduler, private sidecar index,
  generation/reconciliation/rebuild/purge, scoped UUID page reads, IPC, privacy
  and real model/tokenizer quality gates.
- PR 3: Atelier Mac main search page, groups, cancellation/stale-response guard,
  source opening, passage/bubble highlight, note popup and back-state restore.
- PR 4: iPhone responsive UX, lifecycle/budget handling, accessibility and
  integrated qualification. No physical device is used or claimed by PR 1.
