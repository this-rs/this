//! History viewport mechanics, independent of any host or persistence API.
//!
//! An older page is requested only after an upward input gesture. Merely mounting a
//! short conversation, finishing a request or receiving an error never drains history.
//! Existing message elements are the anchors: after a prepend, their viewport offset is
//! restored rather than guessing the height of the newly inserted markdown.

use leptos::prelude::*;

/// Keep the first visible message when new messages arrive at the bottom. Only an
/// explicit page request moves that boundary towards older messages.
pub(super) fn local_start(
    ids: &[String],
    previous_first: Option<&str>,
    page_size: usize,
    additional_pages: usize,
) -> usize {
    if page_size == 0 {
        return 0;
    }
    let start = previous_first
        .and_then(|first| ids.iter().position(|id| id == first))
        .unwrap_or_else(|| ids.len().saturating_sub(page_size));
    start.saturating_sub(page_size.saturating_mul(additional_pages))
}

pub(super) fn visible_start(
    ids: &[String],
    previous_first: Option<&str>,
    page_size: usize,
    additional_pages: usize,
    host_paged: bool,
) -> usize {
    if host_paged {
        0
    } else {
        local_start(ids, previous_first, page_size, additional_pages)
    }
}

/// An existing first row has moved down the list: this is a prepend, not an append or
/// an unrelated conversation. A scoped caller resets before comparing different feeds.
pub(super) fn prepended(previous: &[String], next: &[String]) -> bool {
    previous.first().is_some_and(|first| {
        next.iter()
            .position(|id| id == first)
            .is_some_and(|i| i > 0)
    })
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
struct AutoLoad {
    allowed: bool,
    armed: bool,
    pending: bool,
    saw_loading: bool,
}

#[cfg(any(target_arch = "wasm32", test))]
impl AutoLoad {
    fn update(&mut self, has_more: bool, loading: bool, failed: bool) {
        self.allowed = has_more && !loading && !failed;
        if loading {
            self.saw_loading = true;
            self.armed = false;
        } else if self.saw_loading || failed || !has_more {
            self.pending = false;
            self.saw_loading = false;
            self.armed = false;
        }
    }

    fn gesture(&mut self, upwards: bool) {
        // A gesture made while a page is loading must not queue another page behind it.
        self.armed = upwards && self.allowed && !self.pending;
    }

    fn request(&mut self, near_top: bool) -> bool {
        if self.armed && self.allowed && !self.pending && near_top {
            self.armed = false;
            self.pending = true;
            true
        } else {
            false
        }
    }
}

/// Local DOM storage keeps browser handles and listeners out of Send/Sync closures.
#[derive(Clone, Copy)]
pub(super) struct Dom {
    #[cfg(target_arch = "wasm32")]
    state: StoredValue<browser::State, LocalStorage>,
}

impl Dom {
    pub(super) fn mount(node: NodeRef<leptos::html::Div>, request: Callback<()>) -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            let state = StoredValue::new_local(browser::State::default());
            Effect::new(move |_| {
                if let Some(root) = node.get() {
                    browser::install(state, root.unchecked_ref(), request);
                }
            });
            on_cleanup(move || {
                let _ = state.try_update_value(|state| state.browser.take());
            });
            Self { state }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (node, request);
            Self {}
        }
    }

    pub(super) fn update(self, has_more: bool, loading: bool, failed: bool) {
        #[cfg(target_arch = "wasm32")]
        self.state
            .update_value(|state| state.gate.update(has_more, loading, failed));
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (has_more, loading, failed);
    }

    /// Called while deriving the next ids, BEFORE the keyed renderer changes the DOM.
    pub(super) fn before_change(self, reset: bool, prepend: bool) {
        #[cfg(target_arch = "wasm32")]
        self.state.update_value(|state| {
            if reset {
                state.gate = AutoLoad::default();
            } else if prepend {
                state.gate.pending = false;
                state.gate.armed = false;
            }
            if let Some(browser) = state.browser.as_mut() {
                if reset {
                    browser.anchor = None;
                } else if prepend {
                    browser.capture();
                }
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (reset, prepend);
    }

    /// Effects run after the keyed list; one animation frame also lets layout settle.
    pub(super) fn restore(self) {
        #[cfg(target_arch = "wasm32")]
        if self.state.with_value(|state| {
            state
                .browser
                .as_ref()
                .is_some_and(|browser| browser.anchor.is_some())
        }) {
            request_animation_frame(move || {
                let _ = self.state.try_update_value(|state| {
                    if let Some(browser) = state.browser.as_mut() {
                        browser.restore();
                    }
                });
            });
        }
    }
}

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::*;
    use wasm_bindgen::closure::Closure;
    use web_sys::{Element, Event, EventTarget, KeyboardEvent, TouchEvent, WheelEvent};

    const TOP_PX: i32 = 160;

    #[derive(Default)]
    pub(super) struct State {
        pub gate: AutoLoad,
        pub browser: Option<Browser>,
    }

    pub(super) struct Anchor {
        element: Element,
        top: f64,
    }

    struct Listener {
        target: EventTarget,
        kind: &'static str,
        callback: Closure<dyn FnMut(Event)>,
    }

    pub(super) struct Browser {
        root: Element,
        scroll: Element,
        pub anchor: Option<Anchor>,
        touch_y: Option<i32>,
        listeners: Vec<Listener>,
    }

    impl Drop for Browser {
        fn drop(&mut self) {
            for listener in &self.listeners {
                let _ = listener.target.remove_event_listener_with_callback(
                    listener.kind,
                    listener.callback.as_ref().unchecked_ref(),
                );
            }
            // Closures are dropped only AFTER every listener is removed.
        }
    }

    /// An overflow container is still the right ancestor when a short first page does
    /// not yet overflow. The page's scrolling element is the final fallback.
    fn scroll_parent(root: &Element) -> Option<Element> {
        let window = web_sys::window()?;
        let mut parent = root.parent_element();
        while let Some(element) = parent {
            let overflow = window
                .get_computed_style(&element)
                .ok()
                .flatten()
                .and_then(|style| style.get_property_value("overflow-y").ok())
                .unwrap_or_default();
            if matches!(overflow.as_str(), "auto" | "scroll" | "overlay") {
                return Some(element);
            }
            parent = element.parent_element();
        }
        window.document()?.scrolling_element()
    }

    impl Browser {
        fn viewport_top(&self) -> f64 {
            // getBoundingClientRect() of <html> follows document scrolling; its viewport
            // is the window instead, whose top remains zero.
            if web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.scrolling_element())
                .is_some_and(|element| element == self.scroll)
            {
                0.0
            } else {
                self.scroll.get_bounding_client_rect().top()
            }
        }

        fn near_top(&self) -> bool {
            let rect = self.root.get_bounding_client_rect();
            self.root.is_connected()
                && rect.height() > 0.0
                && rect.top() <= self.viewport_top() + f64::from(TOP_PX)
                && rect.bottom() > self.viewport_top()
                && self.scroll.scroll_top() <= TOP_PX
        }

        pub fn capture(&mut self) {
            let Ok(rows) = self.root.query_selector_all("[data-vw-message-id]") else {
                return;
            };
            let top = self.viewport_top();
            self.anchor = (0..rows.length())
                .filter_map(|index| rows.item(index)?.dyn_into::<Element>().ok())
                .find(|row| row.get_bounding_client_rect().bottom() > top)
                .map(|element| Anchor {
                    top: element.get_bounding_client_rect().top(),
                    element,
                });
        }

        pub fn restore(&mut self) {
            if let Some(anchor) = self.anchor.take() {
                if !anchor.element.is_connected() || !self.root.contains(Some(&anchor.element)) {
                    return;
                }
                // Native scroll anchoring may already have done some/all of the work.
                // Measuring the actual offset avoids applying that correction twice.
                let delta = anchor.element.get_bounding_client_rect().top() - anchor.top;
                if delta.abs() >= 0.5 {
                    self.scroll.set_scroll_top(
                        self.scroll
                            .scroll_top()
                            .saturating_add(delta.round() as i32),
                    );
                }
            }
        }

        fn event(&mut self, gate: &mut AutoLoad, kind: &str, event: &Event) -> bool {
            if !self.root.is_connected() || self.root.get_bounding_client_rect().height() <= 0.0 {
                gate.gesture(false);
                return false;
            }
            match kind {
                "wheel" => {
                    if let Some(wheel) = event.dyn_ref::<WheelEvent>() {
                        gate.gesture(wheel.delta_y() < 0.0);
                    }
                }
                "touchstart" => {
                    self.touch_y = event
                        .dyn_ref::<TouchEvent>()
                        .and_then(|touch| touch.touches().item(0))
                        .map(|touch| touch.client_y());
                    return false;
                }
                "touchmove" => {
                    let y = event
                        .dyn_ref::<TouchEvent>()
                        .and_then(|touch| touch.touches().item(0))
                        .map(|touch| touch.client_y());
                    if let (Some(before), Some(now)) = (self.touch_y, y) {
                        if (now - before).abs() >= 2 {
                            gate.gesture(now > before);
                        }
                    }
                    self.touch_y = y;
                }
                "keydown" => {
                    let Some(key) = event.dyn_ref::<KeyboardEvent>() else {
                        return false;
                    };
                    if event
                        .target()
                        .and_then(|target| target.dyn_into::<Element>().ok())
                        .is_some_and(|target| {
                            target
                                .closest("input,textarea,select,[contenteditable=true]")
                                .ok()
                                .flatten()
                                .is_some()
                        })
                    {
                        return false;
                    }
                    match key.key().as_str() {
                        "ArrowUp" | "PageUp" | "Home" => gate.gesture(true),
                        " " if key.shift_key() => gate.gesture(true),
                        "ArrowDown" | "PageDown" | "End" | " " => gate.gesture(false),
                        _ => return false,
                    }
                }
                "scroll" => {}
                _ => return false,
            }
            gate.request(self.near_top())
        }
    }

    pub(super) fn install(
        state: StoredValue<State, LocalStorage>,
        root: &Element,
        request: Callback<()>,
    ) {
        if state.with_value(|state| state.browser.is_some()) {
            return;
        }
        let Some(scroll) = scroll_parent(root) else {
            return;
        };
        state.update_value(|state| {
            state.browser = Some(Browser {
                root: root.clone(),
                scroll: scroll.clone(),
                anchor: None,
                touch_y: None,
                listeners: Vec::new(),
            })
        });
        for kind in ["scroll", "wheel", "touchstart", "touchmove", "keydown"] {
            let target: EventTarget = if kind == "keydown" {
                let Some(document) = web_sys::window().and_then(|window| window.document()) else {
                    continue;
                };
                document.unchecked_into()
            } else {
                scroll.clone().unchecked_into()
            };
            let callback = Closure::<dyn FnMut(Event)>::new(move |event| {
                let mut older = false;
                let _ = state.try_update_value(|state| {
                    if let Some(browser) = state.browser.as_mut() {
                        older = browser.event(&mut state.gate, kind, &event);
                    }
                });
                // Do not call the host while the local storage is borrowed: its response
                // can synchronously publish a new snapshot.
                if older {
                    request.run(());
                }
            });
            let options = web_sys::AddEventListenerOptions::new();
            options.set_passive(true);
            if target
                .add_event_listener_with_callback_and_add_event_listener_options(
                    kind,
                    callback.as_ref().unchecked_ref(),
                    &options,
                )
                .is_ok()
            {
                state.update_value(|state| {
                    if let Some(browser) = state.browser.as_mut() {
                        browser.listeners.push(Listener {
                            target,
                            kind,
                            callback,
                        });
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(from: usize, to: usize) -> Vec<String> {
        (from..to).map(|id| id.to_string()).collect()
    }

    #[test]
    fn local_pages_expand_without_evicting_a_message_on_append() {
        assert_eq!(local_start(&ids(0, 100), None, 40, 0), 60);
        assert_eq!(local_start(&ids(0, 101), Some("60"), 40, 0), 60);
        assert_eq!(local_start(&ids(0, 101), Some("60"), 40, 1), 20);
        assert_eq!(local_start(&ids(0, 101), Some("20"), 40, 1), 0);
        assert_eq!(local_start(&ids(0, 101), None, 0, 0), 0);
    }

    #[test]
    fn a_host_paged_history_never_gets_a_second_local_window() {
        let loaded = ids(0, 80);
        assert_eq!(visible_start(&loaded, None, 40, 0, true), 0);
        assert_eq!(visible_start(&loaded, Some("40"), 40, 0, true), 0);
        assert_eq!(visible_start(&loaded, None, 40, 0, false), 40);
        // A new resolved scope supplies no previous first id and starts at one page,
        // regardless of the previous conversation's expanded window.
        assert_eq!(visible_start(&ids(200, 300), None, 40, 0, false), 60);
    }

    #[test]
    fn only_a_prepend_moves_an_existing_first_message() {
        assert!(prepended(&ids(40, 80), &ids(0, 80)));
        assert!(!prepended(&ids(40, 80), &ids(40, 81)));
        assert!(!prepended(&ids(40, 80), &ids(100, 140)));
        assert!(!prepended(&[], &ids(0, 40)));
    }

    #[test]
    fn short_page_mount_and_completion_never_drain_history() {
        let mut gate = AutoLoad::default();
        gate.update(true, false, false);
        assert!(!gate.request(true), "mount is not a gesture");
        gate.gesture(true);
        assert!(gate.request(true));
        assert!(!gate.request(true), "one request per gesture");
        gate.update(true, true, false);
        gate.gesture(true);
        gate.update(true, false, false);
        assert!(!gate.request(true), "completion cannot queue another page");
        gate.gesture(true);
        assert!(gate.request(true));
    }

    #[test]
    fn errors_and_exhaustion_require_an_explicit_retry_or_new_state() {
        let mut gate = AutoLoad::default();
        gate.update(true, false, true);
        gate.gesture(true);
        assert!(!gate.request(true), "an error never auto-retries");
        gate.update(false, false, false);
        gate.gesture(true);
        assert!(!gate.request(true), "exhausted history stays exhausted");
        gate.update(true, false, false);
        gate.gesture(false);
        assert!(
            !gate.request(true),
            "downward scrolling does not load old rows"
        );
        gate.gesture(true);
        assert!(
            !gate.request(false),
            "wait until the real scroll viewport is near its top"
        );
        assert!(gate.request(true));
    }
}
