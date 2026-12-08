//! Historical message presentations are inert. Only an explicit click may ask the host
//! to open an exact module view, after its current resource and authorization checks.

use std::{future::Future, io::Write, pin::Pin};

use leptos::prelude::*;
use serde_json::Value;

use super::style::class;
use this_descriptor::presentation::{
    HistoricalPresentation, InlinePresentation, MAX_PRESENTATION_DOCUMENT_BYTES, PresentationBlock,
    PresentationDocument, UNSUPPORTED_PRESENTATION_FALLBACK,
};

pub type OpenFuture = Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// Supplied by the host, never by a stored document. The callback must revalidate the
/// exact revision, current grants and resource integrity before opening. It is not called
/// while reading history, mounting the card, or receiving a streaming fragment.
#[derive(Clone, Copy)]
pub struct PresentationHost {
    open: Callback<HistoricalPresentation, OpenFuture>,
}

impl PresentationHost {
    pub fn new(open: Callback<HistoricalPresentation, OpenFuture>) -> Self {
        Self { open }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistoricalCard {
    pub fallback: String,
    pub reference: Option<Box<HistoricalPresentation>>,
    /// Data drawn by the host's fixed renderers ([`super::inline`]): figures and tables at
    /// once, a page only after an explicit click.
    pub inline: Option<Box<InlinePresentation>>,
}

fn unsupported() -> HistoricalCard {
    HistoricalCard {
        fallback: UNSUPPORTED_PRESENTATION_FALLBACK.to_owned(),
        reference: None,
        inline: None,
    }
}

// Host snapshots may contain an already constructed Value, not parsed JSON. Bound its
// shape before calling the recursive serializer, as well as bounding the emitted bytes.
fn bounded_shape(value: &Value) -> bool {
    let mut pending = vec![(value, 0usize)];
    let mut visited = 0usize;
    while let Some((value, depth)) = pending.pop() {
        visited += 1;
        if depth > 64 || visited > MAX_PRESENTATION_DOCUMENT_BYTES / 4 {
            return false;
        }
        match value {
            Value::Array(values) => {
                if values.len() + pending.len() > MAX_PRESENTATION_DOCUMENT_BYTES / 4 {
                    return false;
                }
                pending.extend(values.iter().map(|value| (value, depth + 1)));
            }
            Value::Object(values) => {
                if values.len() + pending.len() > MAX_PRESENTATION_DOCUMENT_BYTES / 4 {
                    return false;
                }
                pending.extend(values.values().map(|value| (value, depth + 1)));
            }
            _ => {}
        }
    }
    true
}

/// Read a string field or a typed JSON array through the descriptor's bounded boundary.
/// Invalid and future documents contribute text only, never raw JSON, HTML or authority.
pub fn cards(value: Option<&Value>) -> Vec<HistoricalCard> {
    let json = match value {
        None | Some(Value::Null) => return Vec::new(),
        Some(Value::String(json)) => {
            if json.len() > MAX_PRESENTATION_DOCUMENT_BYTES {
                return vec![unsupported()];
            }
            json.clone()
        }
        Some(value @ Value::Array(_)) => {
            if !bounded_shape(value) {
                return vec![unsupported()];
            }
            struct Bounded(Vec<u8>);
            impl Write for Bounded {
                fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                    if bytes.len() > MAX_PRESENTATION_DOCUMENT_BYTES - self.0.len() {
                        return Err(std::io::Error::other("presentation.document_too_large"));
                    }
                    self.0.extend_from_slice(bytes);
                    Ok(bytes.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let mut out = Bounded(Vec::new());
            if serde_json::to_writer(&mut out, value).is_err() {
                return vec![unsupported()];
            }
            // serde_json always writes valid UTF-8.
            String::from_utf8(out.0).expect("JSON is UTF-8")
        }
        Some(_) => return vec![unsupported()],
    };
    match PresentationDocument::from_persisted(json).blocks() {
        Ok(blocks) => blocks
            .into_iter()
            .map(|block| {
                let fallback = block.fallback().to_owned();
                let (reference, inline) = match block {
                    PresentationBlock::ModuleView(reference) => (Some(reference), None),
                    PresentationBlock::Inline(inline) => (None, Some(inline)),
                    PresentationBlock::Unknown { .. } => (None, None),
                };
                HistoricalCard {
                    fallback,
                    reference,
                    inline,
                }
            })
            .collect(),
        Err(_) => vec![unsupported()],
    }
}

/// Pure text cards: no HTML, image, iframe, resource read or runtime mount on replay.
pub fn render(cards: Vec<HistoricalCard>) -> AnyView {
    let host = use_context::<PresentationHost>();
    cards.into_iter().map(|card| {
        if let Some(inline) = card.inline {
            return super::inline::render(*inline);
        }
        let identity = card.reference.as_ref().map(|r| {
            format!("{} · {} · {}", r.module.name, r.module.version, r.module.view)
        });
        let busy = RwSignal::new(false);
        let result = RwSignal::new(None::<String>);
        let owner = Owner::current();
        let open = host.zip(card.reference).map(|(host, reference)| {
            view! {
                <button type="button" class=format!("{} {}", class::BUTTON, class::PRESENTATION_OPEN)
                    disabled=move || busy.get()
                    on:click=move |_| {
                        if busy.get_untracked() { return; }
                        let Some(owner) = owner.as_ref() else { return; };
                        busy.set(true);
                        result.set(None);
                        let future = host.open.run((*reference).clone());
                        owner.with(|| leptos::task::spawn_local_scoped_with_cancellation(async move {
                            let answer = future.await;
                            busy.try_set(false);
                            result.try_set(Some(match answer {
                                Ok(()) => "Vue ouverte".to_owned(),
                                Err(reason) => format!("Ouverture refusée : {reason}"),
                            }));
                        }));
                    }>
                    {move || if busy.get() { "Vérification…" } else { "Ouvrir la vue" }}
                </button>
            }.into_any()
        });
        view! {
            <section class=class::PRESENTATION aria-label="Présentation historique">
                <p class=class::PRESENTATION_KIND>"Présentation historique · non exécutée"</p>
                {identity.map(|identity| view! { <p class=class::PRESENTATION_IDENTITY>{identity}</p> })}
                <p class=class::PRESENTATION_FALLBACK>{card.fallback}</p>
                {open}
                <p class=class::PRESENTATION_RESULT role="status">{move || result.get()}</p>
            </section>
        }.into_any()
    }).collect_view().into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reference() -> Value {
        json!({"type":"module_view","format":1,"id":"card-1","mode":"historical",
            "module":{"name":"counter","version":"1.0.0","view":"main"},
            "fallback":"<script>not executable</script>"})
    }

    #[test]
    fn exact_identity_and_plain_fallback_survive_string_and_array_fields() {
        let array = json!([reference()]);
        let expected = cards(Some(&array));
        assert_eq!(expected.len(), 1);
        assert!(expected[0].reference.is_some());
        assert_eq!(expected[0].fallback, "<script>not executable</script>");
        assert_eq!(cards(Some(&Value::String(array.to_string()))), expected);
    }

    #[test]
    fn future_or_injected_blocks_have_no_openable_reference() {
        let mut future = reference();
        future["format"] = json!(2);
        let mut injected = reference();
        injected["permissions"] = json!(["filesystem"]);
        let mut latest = reference();
        latest["module"]["version"] = json!("latest");
        for value in [future, injected, latest] {
            let got = cards(Some(&json!([value])));
            assert_eq!(got.len(), 1);
            assert!(got[0].reference.is_none());
        }
    }

    #[test]
    fn missing_empty_damaged_and_oversized_documents_fail_closed() {
        assert!(cards(None).is_empty());
        assert!(cards(Some(&Value::Null)).is_empty());
        assert!(cards(Some(&json!([]))).is_empty());
        assert!(cards(Some(&json!(""))).is_empty());
        for value in [
            json!("[not-json"),
            json!({"html":"<img src=x>"}),
            json!("x".repeat(MAX_PRESENTATION_DOCUMENT_BYTES + 1)),
            json!([{"fallback":"x".repeat(MAX_PRESENTATION_DOCUMENT_BYTES + 1)}]),
        ] {
            assert_eq!(cards(Some(&value)), vec![unsupported()]);
        }
    }

    #[test]
    fn duplicate_ids_are_not_openable() {
        assert_eq!(
            cards(Some(&json!([reference(), reference()]))),
            vec![unsupported()]
        );
    }

    #[test]
    fn deeply_constructed_host_values_are_refused_before_recursive_serialization() {
        let mut value = json!("text");
        for _ in 0..256 {
            value = json!([value]);
        }
        assert_eq!(cards(Some(&value)), vec![unsupported()]);
    }

    #[test]
    fn cleaning_up_the_card_owner_cancels_pending_host_continuation() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let _ = any_spawner::Executor::init_futures_executor();
        let owner = Owner::new();
        let started = Arc::new(AtomicUsize::new(0));
        let completed = Arc::new(AtomicUsize::new(0));
        let (send, receive) = futures::channel::oneshot::channel::<()>();
        let began = started.clone();
        let ended = completed.clone();
        owner.with(|| {
            leptos::task::spawn_local_scoped_with_cancellation(async move {
                began.fetch_add(1, Ordering::SeqCst);
                let _ = receive.await;
                ended.fetch_add(1, Ordering::SeqCst);
            })
        });
        any_spawner::Executor::poll_local();
        assert_eq!(started.load(Ordering::SeqCst), 1);
        owner.cleanup();
        let _ = send.send(());
        any_spawner::Executor::poll_local();
        assert_eq!(completed.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn rendering_history_escapes_text_and_does_not_call_the_host() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let owner = Owner::new();
        owner.with(|| {
            let calls = Arc::new(AtomicUsize::new(0));
            let observed = calls.clone();
            provide_context(PresentationHost::new(Callback::new(
                move |_| -> OpenFuture {
                    observed.fetch_add(1, Ordering::SeqCst);
                    Box::pin(async { Ok(()) })
                },
            )));
            let html = render(cards(Some(&json!([reference()])))).to_html();
            assert!(html.contains("&lt;script&gt;not executable&lt;/script&gt;"));
            assert!(html.contains("counter"));
            assert!(html.contains("1.0.0"));
            assert!(html.contains("Ouvrir la vue"));
            assert!(!html.contains("<iframe"));
            assert!(!html.contains("<script>"));
            assert_eq!(calls.load(Ordering::SeqCst), 0);
        });
    }
}
