//! A live foreign view lent by the host, with no dependency on a scene renderer.

use leptos::prelude::*;

/// The exact host-scoped reference from a validated inline scene block.
/// No scene document, local path, URL or renderer state is carried here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneReference {
    pub scene: String,
    pub alt: String,
    pub title: Option<String>,
}

/// Supplied by the host through Leptos context to lend an inline live view.
///
/// The callback is invoked only at render time (including SSR), never while decoding a
/// document. It is separate from [`super::PresentationHost`], whose explicit activation
/// and authorization semantics are unchanged. Without this context, a scene shows only
/// its plain-text fallback; with it, that fallback remains the accessible name.
///
/// A chat bubble may be rebuilt at any time, including as its row changes or leaves and
/// re-enters the history viewport. The host MUST keep the live view's identity outside
/// the returned view (for example a persistent DOM node it re-attaches). The framework
/// guarantees only that it passes the same `scene` id, not callback-once, retained DOM,
/// view identity or scene persistence. The host decides whether to lend the view for
/// that id under its current policy, including when rendering on the server.
#[derive(Clone, Copy)]
pub struct SceneHost {
    pub(super) render: Callback<SceneReference, AnyView>,
}

impl SceneHost {
    pub fn new(render: Callback<SceneReference, AnyView>) -> Self {
        Self { render }
    }
}
