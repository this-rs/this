//! Localhost-only browser regression fixture. Synthetic rows, real production message
//! renderer, keyed list, scroll listeners and host-managed pages. No network/storage API.

fn main() {}

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::cell::RefCell;

    use leptos::prelude::*;
    use serde_json::{Value, json};
    use this_descriptor::views::{Brick, Node, Surface, ViewDesc};
    use this_descriptor::{FilterExpr, FilterOp, ModuleDescriptor};
    use this_ui::views::{Feed, History, Intent, MessageTarget, Snapshot, ViewBody};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    #[derive(Clone, Copy)]
    struct Fixture {
        data: RwSignal<Snapshot>,
        requests: RwSignal<usize>,
        fail_next: RwSignal<bool>,
        slow_next: RwSignal<bool>,
        epoch: RwSignal<usize>,
        mounted: RwSignal<bool>,
    }

    thread_local! {
        static FIXTURE: RefCell<Option<Fixture>> = const { RefCell::new(None) };
    }

    fn rows(scope: &str, from: usize, to: usize) -> Vec<Value> {
        (from..to).map(|id| json!({
            "id": format!("{scope}-{id:03}"), "conversation": scope,
            "contenu": format!("Synthetic message {id}.\n\nA stable row for the history viewport regression."),
            "role": "assistant", "etat": "fini", "ordinal": id,
        })).collect()
    }

    fn snapshot(scope: &str, from: usize, to: usize) -> Snapshot {
        Snapshot::new()
            .with("message", Feed::Ready(rows(scope, from, to)))
            .with_context("conversation", json!(scope))
            .with_history(
                "message",
                History {
                    has_more: from > 0,
                    ..Default::default()
                },
            )
    }

    fn uuid(id: usize) -> String {
        format!("00000000-0000-4000-8000-{id:012x}")
    }

    fn target_snapshot(from: usize, to: usize) -> Snapshot {
        let rows = (from..to).map(|id| json!({
            "id": uuid(id), "conversation": "target",
            "contenu": "Identical **Markdown** 🦀 — only the UUID distinguishes these messages.",
            "role": "assistant", "etat": "fini", "ordinal": id,
        })).collect();
        Snapshot::new()
            .with("message", Feed::Ready(rows))
            .with_context("conversation", json!("target"))
            .with_history(
                "message",
                History {
                    has_more: from > 0,
                    ..Default::default()
                },
            )
    }

    fn state(fixture: Fixture) -> String {
        fixture.data.with_untracked(|data| {
            json!({
                "requests": fixture.requests.get_untracked(),
                "loaded": data.rows("message").map_or(0, <[Value]>::len),
                "scope": data.context.get("conversation"),
                "loading": data.history["message"].loading,
                "has_more": data.history["message"].has_more,
                "error": data.history["message"].error,
            })
            .to_string()
        })
    }

    #[wasm_bindgen]
    pub fn fixture_state() -> String {
        FIXTURE.with(|fixture| fixture.borrow().map(state).unwrap_or_default())
    }

    #[wasm_bindgen]
    pub fn fixture_command(command: &str) -> String {
        FIXTURE.with(|slot| {
            let Some(fixture) = *slot.borrow() else {
                return String::new();
            };
            match command {
                "target-fixture" | "target-page" => {
                    fixture.epoch.update(|epoch| *epoch += 1);
                    fixture.data.set(if command == "target-page" {
                        target_snapshot(4_960, 5_080)
                    } else {
                        target_snapshot(0, 400)
                    });
                }
                "clear-target" => fixture.data.update(|data| {
                    *data = std::mem::take(data).without_message_target("message");
                }),
                _ if command.starts_with("target:") => fixture.data.update(|data| {
                    if let Ok(id) = command["target:".len()..].parse::<usize>() {
                        let request_id = data
                            .message_target("message")
                            .ok()
                            .flatten()
                            .map_or(1, |target| target.request_id().saturating_add(1));
                        *data = std::mem::take(data).with_message_target(
                            "message",
                            MessageTarget::new(uuid(id), request_id).unwrap(),
                        );
                    }
                }),
                "reset" | "scope" | "short" | "three-pages" | "four-hundred" => {
                    fixture.epoch.update(|epoch| *epoch += 1);
                    let (scope, from, to) = match command {
                        "scope" => ("second", 80, 120),
                        "short" => ("short", 3, 4),
                        "three-pages" => ("first", 80, 200),
                        "four-hundred" => ("large", 0, 400),
                        _ => ("first", 80, 120),
                    };
                    fixture.data.set(snapshot(scope, from, to));
                    fixture.fail_next.set(false);
                    fixture.slow_next.set(false);
                }
                "fail-next" => fixture.fail_next.set(true),
                "slow-next" => fixture.slow_next.set(true),
                "force-error" | "force-loading" => fixture.data.update(|data| {
                    let history = data.history.get_mut("message").expect("fixture history");
                    history.error =
                        (command == "force-error").then(|| "Synthetic older-page error".into());
                    history.loading = command == "force-loading";
                }),
                "append" => fixture.data.update(|data| {
                    let scope = data.context["conversation"]
                        .as_str()
                        .unwrap_or("first")
                        .to_owned();
                    if let Some(Feed::Ready(loaded)) = data.feeds.get_mut("message") {
                        let next = loaded
                            .last()
                            .and_then(|row| row["ordinal"].as_u64())
                            .unwrap_or(0) as usize
                            + 1;
                        loaded.extend(rows(&scope, next, next + 1));
                    }
                }),
                "bulk-append" => fixture.data.update(|data| {
                    let scope = data.context["conversation"]
                        .as_str()
                        .unwrap_or("first")
                        .to_owned();
                    if let Some(Feed::Ready(loaded)) = data.feeds.get_mut("message") {
                        let next = loaded
                            .last()
                            .and_then(|row| row["ordinal"].as_u64())
                            .unwrap_or(0) as usize
                            + 1;
                        loaded.extend(rows(&scope, next, next + 2_000));
                    }
                }),
                "empty-loading" | "empty-error" => {
                    fixture.epoch.update(|epoch| *epoch += 1);
                    fixture.data.set(
                        snapshot("empty", 0, 0).with_history(
                            "message",
                            History {
                                loading: command == "empty-loading",
                                error: (command == "empty-error")
                                    .then(|| "Synthetic first-page error".into()),
                                ..Default::default()
                            },
                        ),
                    );
                }
                "unmount" => fixture.mounted.set(false),
                _ if command.starts_with("remove:") => fixture.data.update(|data| {
                    let id = &command["remove:".len()..];
                    if let Some(Feed::Ready(loaded)) = data.feeds.get_mut("message") {
                        loaded.retain(|row| row["id"].as_str() != Some(id));
                    }
                }),
                _ => {}
            }
            state(fixture)
        })
    }

    fn older(fixture: Fixture) {
        let current = fixture.data.get_untracked();
        let history = &current.history["message"];
        if history.loading || (!history.has_more && history.error.is_none()) {
            return;
        }
        fixture.requests.update(|requests| *requests += 1);
        let epoch = fixture.epoch.get_untracked();
        let scope = current.context["conversation"]
            .as_str()
            .unwrap_or("first")
            .to_owned();
        let first = current
            .rows("message")
            .and_then(|rows| rows.first())
            .and_then(|row| row["ordinal"].as_u64())
            .unwrap_or(40) as usize;
        let failed = fixture.fail_next.get_untracked();
        fixture.fail_next.set(false);
        let slow = fixture.slow_next.get_untracked();
        fixture.slow_next.set(false);
        fixture.data.update(|data| {
            if let Some(history) = data.history.get_mut("message") {
                history.loading = true;
                history.error = None;
            }
        });
        let completion = Closure::once_into_js(move || {
            if fixture.epoch.get_untracked() != epoch {
                return;
            }
            fixture.data.update(|data| {
                if failed {
                    if let Some(history) = data.history.get_mut("message") {
                        history.loading = false;
                        history.error = Some("Synthetic older-page error".into());
                    }
                } else {
                    let from = first.saturating_sub(40);
                    if let Some(Feed::Ready(loaded)) = data.feeds.get_mut("message") {
                        let mut older = rows(&scope, from, first);
                        older.append(loaded);
                        *loaded = older;
                    }
                    data.history.insert(
                        "message".into(),
                        History {
                            has_more: from > 0,
                            ..Default::default()
                        },
                    );
                }
            });
        });
        let _ = web_sys::window()
            .expect("browser window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                completion.unchecked_ref(),
                if slow { 600 } else { 40 },
            );
    }

    #[wasm_bindgen(start)]
    pub fn start() {
        std::panic::set_hook(Box::new(|panic| {
            web_sys::console::error_1(&panic.to_string().into());
        }));
        let descriptor = ModuleDescriptor::from_json(
            r#"{
            "name":"history-fixture","version":"1.0.0","entities":[{"name":"message","fields":[
                {"name":"contenu","ty":"text"},{"name":"role","ty":"text"},
                {"name":"etat","ty":"text"},{"name":"conversation","ty":"text"}
            ]}]}
        "#,
        )
        .expect("synthetic descriptor");
        let view = ViewDesc {
            name: "thread".into(),
            surface: Surface::Chat,
            root: Node::Leaf {
                brick: Box::new(Brick::Message {
                    entity: "message".into(),
                    markdown: true,
                    page_size: Some(40),
                    representation: None,
                    filter: Some(FilterExpr::Cmp {
                        field: "conversation".into(),
                        op: FilterOp::Eq,
                        value: json!({"$context":"conversation"}),
                    }),
                }),
            },
            ..serde_json::from_value(json!({"name":"thread","surface":"chat","root":{
                "type":"leaf","brick":{"type":"message","entity":"message"}
            }}))
            .expect("default synthetic view")
        };
        leptos::mount::mount_to_body(move || {
            let fixture = Fixture {
                data: RwSignal::new(snapshot("first", 80, 120)),
                requests: RwSignal::new(0),
                fail_next: RwSignal::new(false),
                slow_next: RwSignal::new(false),
                epoch: RwSignal::new(0),
                mounted: RwSignal::new(true),
            };
            FIXTURE.with(|slot| *slot.borrow_mut() = Some(fixture));
            let on_intent = Callback::new(move |intent| {
                if matches!(intent, Intent::Older { .. }) {
                    older(fixture);
                }
            });
            view! {
                <style>{this_ui::views::CSS}</style>
                <style>"html,body{margin:0;padding:0} #history-viewport{height:320px;width:480px;overflow:auto;overflow-anchor:none;} .vw-thread-row{min-height:100px;}"</style>
                <main id="history-viewport">
                    <Show when=move || fixture.mounted.get() fallback=|| ()>
                        <ViewBody descriptor=descriptor.clone() view=view.clone() surface=Surface::Chat data=fixture.data on_intent=on_intent />
                    </Show>
                    <div id="history-footer" style="height:100px"></div>
                </main>
            }
        });
    }
}
