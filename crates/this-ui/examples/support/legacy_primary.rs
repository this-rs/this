//! Shared native-rendered fixture: real ViewBody plus the public legacy Btn class API.
//! No copied renderer, application tokens, network, storage or action execution.
use leptos::prelude::*;
use serde_json::json;
use this_descriptor::ModuleDescriptor;
use this_ui::design::Btn;
use this_ui::views::{Feed, Intent, Snapshot, ViewBody};

pub struct Theme {
    pub name: &'static str,
    pub tokens: &'static str,
    pub fill: &'static str,
    pub ink: &'static str,
    pub focus: &'static str,
}

// Deliberately keep the focus accent different from semantic primary colors.
// First four cases protect the old contract, including hosts with no accent at all.
pub const THEMES: &[Theme] = &[
    Theme {
        name: "default-light",
        tokens: "",
        fill: "#4f46e5",
        ink: "#ffffff",
        focus: "#2563eb",
    },
    Theme {
        name: "default-dark",
        tokens: "--vw-bg:#16181d;--vw-card:#202126;--vw-ink:#f4f4f5",
        fill: "#4f46e5",
        ink: "#ffffff",
        focus: "#2563eb",
    },
    Theme {
        name: "legacy-light",
        tokens: "--vw-accent:#4338ca",
        fill: "#4338ca",
        ink: "#ffffff",
        focus: "#4338ca",
    },
    Theme {
        name: "legacy-dark",
        tokens: "--vw-bg:#16181d;--vw-card:#202126;--vw-ink:#f4f4f5;--vw-accent:#5b21b6",
        fill: "#5b21b6",
        ink: "#ffffff",
        focus: "#5b21b6",
    },
    Theme {
        name: "neutral-light",
        tokens: "--vw-accent:#4338ca;--vw-accent-plein:#16181d;--vw-sur-accent:#ffffff",
        fill: "#16181d",
        ink: "#ffffff",
        focus: "#4338ca",
    },
    Theme {
        name: "neutral-dark",
        tokens: "--vw-bg:#16181d;--vw-card:#202126;--vw-ink:#f4f4f5;--vw-accent:#a5b4fc;--vw-accent-plein:#f4f4f5;--vw-sur-accent:#16181d",
        fill: "#f4f4f5",
        ink: "#16181d",
        focus: "#a5b4fc",
    },
    Theme {
        name: "custom-light",
        tokens: "--vw-accent:#4338ca;--vw-accent-plein:#d4ff55;--vw-sur-accent:#16181d",
        fill: "#d4ff55",
        ink: "#16181d",
        focus: "#4338ca",
    },
    Theme {
        name: "custom-dark",
        tokens: "--vw-bg:#16181d;--vw-card:#202126;--vw-ink:#f4f4f5;--vw-accent:#a5b4fc;--vw-accent-plein:#155e75;--vw-sur-accent:#ffffff",
        fill: "#155e75",
        ink: "#ffffff",
        focus: "#a5b4fc",
    },
    Theme {
        name: "fill-only",
        tokens: "--vw-accent-plein:#155e75",
        fill: "#155e75",
        ink: "#ffffff",
        focus: "#2563eb",
    },
    Theme {
        name: "ink-only",
        tokens: "--vw-sur-accent:#f4f4f5",
        fill: "#4f46e5",
        ink: "#f4f4f5",
        focus: "#2563eb",
    },
];

pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::from_json(&json!({
        "name":"primary_probe", "version":"1.0.0",
        "entities":[{"name":"record", "fields":[{"name":"state", "ty":"string"}]}],
        "actions":[{"kind":"update", "name":"save", "entity":"record", "fields":["state"]}],
        "views":[{"name":"record_actions", "surface":"main", "title":"Real module view",
            "look":{"accent":"info"},
            "root":{"type":"stack", "children":[
                {"type":"leaf", "brick":{"type":"button", "entity":"record", "action":"save", "label":"Module action"}},
                {"type":"leaf", "brick":{"type":"button", "entity":"record", "action":"save", "label":"Missing row",
                    "filter":{"cmp":{"field":"state", "op":"eq", "value":"absent"}}}}
            ]}}]
    }).to_string()).expect("synthetic module descriptor")
}

pub fn surface(theme: &Theme) -> String {
    let _ = any_spawner::Executor::init_futures_executor();
    Owner::new().with(|| {
        let descriptor = descriptor();
        let view = descriptor.views[0].clone();
        let data = RwSignal::new(Snapshot::new().with("record", Feed::Ready(vec![
            json!({"id":"one", "state":"ready"})
        ])));
        view! {
            <section class="vw-surface" data-theme=theme.name style=theme.tokens
                data-fill=theme.fill data-ink=theme.ink data-focus=theme.focus>
                <h2>{theme.name}</h2>
                // The module really renders here, with its own declared accent and disabled state.
                <ViewBody descriptor=descriptor view=view data=data on_intent=Callback::new(|_: Intent| {}) />
                // ViewBody does NOT emit --primary. These are the existing public host classes,
                // not buttons injected into/reclassified inside the module for a test.
                <div>
                    <button class=Btn::Primary.class() data-control="primary">"Host primary"</button>
                    <button class=Btn::Primary.class() data-control="disabled" disabled>"Disabled primary"</button>
                    <button class=Btn::Secondary.class() data-control="secondary">"Secondary"</button>
                    <button class=Btn::Danger.class() data-control="danger">"Danger"</button>
                </div>
            </section>
        }.to_html()
    })
}

pub fn document() -> String {
    let body: String = THEMES.iter().map(surface).collect();
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
        <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
        <title>Legacy primary semantic contract</title><style>{}\
        body{{margin:16px;font:14px/1.5 sans-serif}}\
        [data-theme]{{padding:16px;margin-block:16px}}</style><body>{body}</body></html>",
        this_ui::views::CSS
    )
}
