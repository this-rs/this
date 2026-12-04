# Historical presentations in message bubbles

An entity rendered by `brick: message` can declare the canonical `presentations`
field. Its value is a persisted `this_descriptor::presentation::PresentationDocument`
JSON string (or the equivalent JSON array in a host snapshot).

The shared renderer reads that field through the descriptor's bounded boundary.
It shows plain fallback text and the exact module/version/view identity. Invalid,
future and oversized documents remain inert and readable. A presentation-only
message is not discarded as an empty bubble.

**Reading, streaming and reloading history never fetch a resource, instantiate a
module, run HTML or call an operation.** Snapshot references are not image URLs.
They are not automatically loaded by this renderer.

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
