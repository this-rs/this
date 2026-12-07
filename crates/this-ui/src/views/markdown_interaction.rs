//! Optional native HTTP(S) opening, only after a validated Markdown link gesture.
//!
//! The pure Markdown renderer has no host capability. A browser needs nothing more than
//! its normal anchors; an embedding WebView may provide this callback to open an external
//! browser. The callback is captured at mount time, never looked up from model content.

use leptos::prelude::*;

/// A host's external-browser opener, NOT a tool dispatcher or arbitrary JavaScript bridge.
/// Supply with `provide_context`; the view captures the optional host while mounting.
#[derive(Clone, Copy)]
pub struct MarkdownLinkHost {
    pub open: Callback<String>,
}

/// A user gesture eligible for native opening. Pure so the policy is testable without DOM.
#[cfg(any(target_arch = "wasm32", test))]
fn native_gesture(trusted: bool, button: i16, modified: bool, prevented: bool) -> bool {
    trusted && button == 0 && !modified && !prevented
}

#[cfg(any(target_arch = "wasm32", test))]
fn external_destination(href: &str) -> Option<String> {
    super::markdown::safe_url(href).and_then(|(url, external)| external.then_some(url))
}

/// Attach with Leptos `on:click:undelegated` to a Markdown message-body container;
/// capture `host` with `use_context` while creating the view. The listener itself delegates
/// to its descendant links/buttons. Tachys' global delegation does not simulate
/// `currentTarget`, which the containment check needs. Copy is handled first. Fragment
/// navigation and browser behavior without a host are left alone. No opening at render.
pub fn markdown_click(host: Option<MarkdownLinkHost>, event: web_sys::MouseEvent) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;

        // A WebView opener is a native capability: a synthetic click must neither
        // dispatch it nor fall through to WebView navigation in host mode.
        if !event.is_trusted() {
            if host.is_some() {
                event.prevent_default();
            }
            return;
        }
        super::copie::copy_code_block(event.clone());
        if !native_gesture(
            event.is_trusted(),
            event.button(),
            event.ctrl_key() || event.meta_key() || event.alt_key() || event.shift_key(),
            event.default_prevented(),
        ) {
            return;
        }
        let Some(target) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let Some(anchor) = target.closest("a[href]").ok().flatten() else {
            return;
        };
        let Some(root) = event
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        if !root.contains(Some(&anchor)) {
            return;
        }
        let Some(href) = anchor.get_attribute("href") else {
            return;
        };
        // Check the RAW attribute, not the DOM href property (which resolves relative
        // URLs). Revalidation means a mutated DOM never supplies a native command URL.
        let Some((_, external)) = super::markdown::safe_url(&href) else {
            event.prevent_default();
            return;
        };
        if !external {
            return;
        }
        if let (Some(host), Some(url)) = (host, external_destination(&href)) {
            event.prevent_default();
            event.stop_propagation();
            host.open.run(url);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (host, event);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_trusted_unmodified_primary_click_may_call_a_native_opener() {
        assert!(native_gesture(true, 0, false, false));
        assert!(!native_gesture(false, 0, false, false));
        assert!(!native_gesture(true, 1, false, false));
        assert!(!native_gesture(true, 2, false, false));
        assert!(!native_gesture(true, 0, true, false));
        assert!(!native_gesture(true, 0, false, true));
    }

    #[test]
    fn native_opening_revalidates_the_href_and_never_opens_fragments() {
        assert_eq!(
            external_destination("HTTPS://example.test/a?x=1&y=2"),
            Some("https://example.test/a?x=1&y=2".into())
        );
        for href in [
            "#section",
            "javascript:alert(1)",
            "data:text/html,x",
            "file:///x",
            "command:run",
            "//example.test",
            "/relative",
            "https://example.test/%0dX",
        ] {
            assert!(external_destination(href).is_none(), "{href}");
        }
    }
}
