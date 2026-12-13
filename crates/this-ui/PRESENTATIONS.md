# Historical presentations in message bubbles

An entity rendered by `brick: message` can declare the canonical `presentations`
field. Its value is a persisted `this_descriptor::presentation::PresentationDocument`
JSON string (or the equivalent JSON array in a host snapshot).

The shared renderer reads that field through the descriptor's bounded boundary.
It shows plain fallback text and the exact module/version/view identity. Invalid,
future and oversized documents remain inert and readable. A presentation-only
message is not discarded as an empty bubble.

**For historical `module_view` cards, reading, streaming and reloading history never
fetch a resource, instantiate a module, run HTML or call an operation.** Snapshot
references are not image URLs. They are not automatically loaded by this renderer.

An app may provide `this_ui::views::PresentationHost` in Leptos context. Only an
explicit activation of the card's “Ouvrir la vue” button calls its `OpenFuture`
callback. The app must recheck the exact revision, enabled state, resource
integrity and its current authorization policy before opening. It must not
substitute `latest`, adopt grants from the document or silently select another
view. Failure is displayed on the card. With no host there is no open button.
Pending host futures are cancelled when the owning view is cleaned up; hosts must
also arbitrate competing openings and revalidate state after each asynchronous read.

The callback opens a separate live surface under the host's normal authority;
this historical card does not claim to mount a shared live instance inline.
Unknown blocks never receive an opening callback. Plain Markdown is not a
presentation command and cannot grant this host capability.

Native tests exercise the field boundary, row projection, text escaping and zero
host calls during historical rendering. They are not a Tauri/iOS permission or
resource-quota qualification.

## Inline presentations (`type: "inline"`)

A block may also carry its data directly, so an agent can answer with a figure
without writing a module. `this_descriptor::presentation::InlinePresentation`
(format 1, `deny_unknown_fields`, bounded: 8 series × 500 points, 20 columns ×
200 rows, 200 nodes / 400 edges, 300 shapes on a canvas up to 2000 px, 48 KiB of
page HTML) has seven kinds:

| kind | drawn by | on replay |
|---|---|---|
| `chart` (bar / line, several series) | `views::inline::svg_chart` | drawn |
| `table` (text or number cells) | a Leptos `<table>` | drawn |
| `graph` (nodes, groups, edges) | `views::inline::svg_graph`, layered when directed and acyclic, otherwise on a circle | drawn |
| `drawing` (rect, circle, ellipse, line, polyline, text) | `views::inline::svg_drawing` | drawn |
| `media` (sha256, media type, alt text) | the host blob store; shared renderer uses plain-text fallback | fallback |
| `scene` (opaque host-scoped id, alt text) | optional `views::SceneHost` | host-lent view, or plain-text fallback |
| `page` (HTML) | `views::html::sandbox_artifact` | **never**: an explicit "Ouvrir la page" click is required |

Charts, graphs and drawings are SVG strings built by the host from typed values.
The agent supplies no markup or attributes. Every text is escaped, and colours
come from a closed list (`Tint`: theme roles plus a fixed palette). As a result,
a figure cannot carry a script, a link or an external reference.

A page is the only kind that carries code. After the click, it is served exactly
like a module page:
- the host CSP is injected (`connect-src 'none'`);
- the link guard is added;
- it goes through the opaque relay;
- it runs in `sandbox="allow-scripts"` without `allow-same-origin`.

The `blob:` URL is revoked when the view is cleaned up. An invalid inline block
falls back to its inert text, like any unknown block.

### Host-lent live scenes

`InlineContent::Scene { scene, alt }` carries no scene JSON. `scene` is strictly
1..=64 bytes from `[a-z0-9._-]`, never a path or URL. `alt` is non-empty plain text,
at most 200 bytes with no control characters (the same bounds as `Media.alt`).
Invalid or extra fields are refused, never guessed; document/block limits still apply.

Provide `this_ui::views::SceneHost::new(Callback<SceneReference, AnyView>)` through
Leptos context. Its callback receives the exact `scene`, `alt` and optional block
`title` **at render time**, including replay and SSR, not when decoding a document.
Without that context, only the escaped plain-text fallback is shown, like Media.
With it, a stable `vw-inline-scene` container wraps the host view with `role="group"`
and the block's fallback as its accessible name, without hiding host controls.
The host retains its own policy.

A bubble can be rebuilt whenever its row changes, or evicted and mounted again by
the history viewport (`views::render::bubble_ligne`). Keep live view identity
**outside** the returned view, e.g. a persistent DOM node the host re-attaches.
Only the same `scene` id is guaranteed: not callback-once, retained DOM or persistence.
No renderer/3D dependency, scene storage, capture or fullscreen behavior is provided.
`PresentationHost` still opens exact historical module views only after a click;
SceneHost neither calls it nor changes its authorization semantics.
