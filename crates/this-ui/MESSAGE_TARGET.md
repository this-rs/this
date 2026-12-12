# Stable message navigation

`this_ui::views` exports `MessageTarget`, `MessageTargetError` and the pure
`message_target_window` rule. This is additive: `History`, `Snapshot`, `Ctx` and
the existing message/page APIs keep their fields and signatures.

```rust,ignore
let target = MessageTarget::new(message_id, request_id)?;
let snapshot = Snapshot::new()
    .with("message", Feed::Ready(authorised_source_page))
    .with_history("message", History { has_more, loading: false, error: None })
    .with_message_target("message", target);
```

The host verifies conversation membership and current access **before** supplying
the page. The message brick must declare a nonzero `page_size`. The renderer
applies its normal resolved filter, then places at most three pages around the
exact UUID; it never searches prose, a global rank, a title or a folder. A missing
UUID never requests `Older` or selects another message with identical text. A
native host can supply a direct source window and its own cursors without first
loading the rest of the conversation.

Change `request_id` to revisit the same UUID after reading elsewhere. Retain it
for ordinary source/stream updates: a consumed target does not pin the window or
fight subsequent paging. Clear it with `snapshot.without_message_target(entity)`
when leaving search or changing access scope. There is no source mutation.

The reserved context entry `_this_ui_message_targets` is written/read by those
methods; malformed raw context is an explicit error. UUIDs are validated in
hyphenated form and compared to source IDs byte-for-byte, with their original
case. No new UUID is generated.

Every rendered row exposes `data-message-id` (the existing
`data-vw-message-id` remains). The thread exposes `data-message-target-state`:
`none`, `visible`, `outside-window`, `missing`, `unsupported`, `invalid`,
`waiting`, `refused`, `failed` or `unknown`. A successful explicit request focuses
and centres that exact row after the keyed renderer mounts it, without animated
scrolling. Cleared requests and disposed owners cannot focus replacement rows.
Passage/Markdown highlighting remains the host's responsibility.

Tests: `cargo test --manifest-path crates/this-ui/Cargo.toml --lib`; the existing
`scripts/test-history-scroll.mjs` browser regression additionally checks exact
UUIDs among identical Markdown messages, eviction/revisit, missing/deleted IDs,
focus, centring, the three-page cap, direct 120-row source windows and zero
automatic pagination. All data is synthetic and served on localhost only.
