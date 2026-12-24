//! # Drawing a view: containers, bricks, and the four states of a missing row
//!
//! [`render_view`] takes a [`ViewDesc`] and produces the interface. Nothing else: no fetch,
//! no storage, no global state. What it needs, the host passes in a [`Ctx`]; what it wants
//! done, it emits as an [`Intent`].
//!
//! Three rules are visible in the code below:
//!
//! - **No `unwrap`, no panic, no empty screen.** A brick whose variant or whose arguments
//!   the renderer cannot honour draws a [`fallback`] that names what is missing. A reading
//!   that is not rows draws its own tile (loading, empty, failed, refused).
//! - **The frame is the surface's business.** A brick does not know whether it sits in a
//!   sidebar or in the header; only the wrapper differs ([`placement::frame`]).
//! - **A label always exists.** The contract carries no label for an action or a field, so
//!   [`placement::humanise`] turns an identifier into something readable and the raw name
//!   stays in `title` and `data-*` for the host's diagnostics.

use std::sync::atomic::{AtomicUsize, Ordering};

use leptos::prelude::*;
use serde_json::Value;
use this_descriptor::views::{
    Action, ArgKind, Brick, Click, Column, ColumnSource, DeviceCapability, FormField, Grant, Input,
    Node, ProgramArg, RelationMode, Run, SettingsSection, Signal as IndicatorSignal, Surface, Tab,
    Tone, ViewDesc,
};
use this_descriptor::{Context, FilterExpr, ModuleDescriptor, SortSpec};
use wasm_bindgen::JsCast;

use crate::design::{self, Tone as DesignTone};
use crate::model::Kind as FieldKind;
use crate::views::chart;
use crate::views::copie;
use crate::views::data::{self, Feed, History, Reading, Snapshot};
use crate::views::image;
use crate::views::intent::{FieldValue, Intent, LinkOp, SecretValue, Values};
use crate::views::markdown;
use crate::views::placement;
use crate::views::state::{self, ViewState};
use crate::views::style::{self, class};
use crate::views::text;

/// Everything a brick needs, and nothing that would let it act on its own.
#[derive(Clone, Copy)]
pub struct Ctx {
    /// The module, for the field types and the declared actions.
    pub module: StoredValue<ModuleDescriptor>,
    /// What the host knows right now.
    pub data: Signal<Snapshot>,
    /// Where an intention goes.
    pub on_intent: Callback<Intent>,
    /// Where the view is drawn.
    pub surface: Surface,
    /// The view being drawn; a `modal`'s close button names it in a `Dismiss`.
    pub view: StoredValue<String>,
}

impl Ctx {
    /// Build a context. The host normally gets one from [`Views`] or [`ViewBody`].
    pub fn new(
        module: StoredValue<ModuleDescriptor>,
        data: Signal<Snapshot>,
        on_intent: Callback<Intent>,
        surface: Surface,
        view: impl Into<String>,
    ) -> Self {
        Self {
            module,
            data,
            on_intent,
            surface,
            view: StoredValue::new(view.into()),
        }
    }

    /// What a button for `action` reads: see [`placement::action_label`].
    fn label_of(&self, action: &str, brick_label: Option<&str>) -> String {
        self.module
            .try_with_value(|module| placement::action_label(module, action, brick_label))
            .unwrap_or_else(|| placement::humanise(action))
    }
}

/// A process-wide counter, so two controls on the same screen never share an `id`.
fn next_id(prefix: &str) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("{prefix}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Partager l'instantané du signal entre les lecteurs. `get` clonerait tous les
/// feeds JSON à chaque lecture, même si le mémo ne retient qu'une seule bulle.
fn memo_lecture<T: PartialEq + Send + Sync + 'static>(
    data: Signal<Snapshot>,
    lire: impl Fn(&Snapshot) -> T + Send + Sync + 'static,
) -> Memo<T> {
    Memo::new(move |_| data.with(&lire))
}

// ---------------------------------------------------------------- entry points

/// Draw one view: its title, its tree, and — when the tree cannot be drawn — one block
/// that says why.
///
/// The tree is built **once** and hidden behind a gate while the data is unusable. That is
/// deliberate: a tab selection, a half-typed form or a chat draft must survive an update of
/// the rows, and rebuilding the tree on every change is exactly how an interface manages to
/// lose what someone was typing.
pub fn render_view(ctx: Ctx, view: &ViewDesc) -> AnyView {
    let title = placement::title(view);
    let heading = placement::shows_title(view).then(|| title.clone());
    let classes = view_classes(view);
    let label = title.clone();
    let root = view.root.clone();
    let gate_root = view.root.clone();
    let state = memo_lecture(ctx.data, move |snapshot| {
        state::view_state(&gate_root, snapshot)
    });
    // The view's own words for "nothing here": the first list's `empty`, when it has one.
    // Without this, a declared `empty` was only shown when the list was the whole view and
    // the feed itself had rows; a filtered-out list said the generic "Rien à afficher."
    let empty_text = placement::first_empty_text(&view.root);
    let tree = render_node(ctx, &root);
    view! {
        <section class=classes aria-label=label>
            {heading.map(|heading| view! { <h2 class=class::VIEW_TITLE>{heading}</h2> })}
            {move || gate_tile(ctx, state.get(), empty_text.as_deref())}
            <div class=class::VIEW_BODY hidden=move || state.get() != ViewState::Ready>
                {tree}
            </div>
        </section>
    }
    .into_any()
}

/// The classes of the view wrapper: the declared look, nothing invented.
fn view_classes(view: &ViewDesc) -> String {
    let look = view.look.unwrap_or_default();
    format!(
        "{} {} {} {}",
        class::VIEW,
        style::accent(look.accent),
        style::layout(look.layout),
        style::transition(look.transition)
    )
}

/// The block a view shows instead of its tree, when it has no tree to show.
fn gate_tile(ctx: Ctx, state: ViewState, empty_text: Option<&str>) -> Option<AnyView> {
    match state {
        ViewState::Ready => None,
        ViewState::Loading => Some(loading_tile()),
        ViewState::Denied { entity, reason } => Some(denied_tile(ctx, &entity, &reason)),
        ViewState::Failed { entity, reason } => Some(failed_tile(ctx, &entity, &reason)),
        ViewState::Missing { entity } => Some(missing_tile(&entity)),
        ViewState::Empty { entity } => Some(empty_tile(
            ctx,
            entity.as_deref().unwrap_or_default(),
            empty_text.unwrap_or(text::NOTHING),
        )),
    }
}

/// Draw one node of the tree.
pub fn render_node(ctx: Ctx, node: &Node) -> AnyView {
    match node {
        Node::Stack { children } => grouped(ctx, children, class::STACK),
        Node::Row { children } => grouped(ctx, children, class::ROW),
        Node::Tabs { tabs } => tabbed(ctx, tabs),
        Node::Drawer { label, children } => drawer(ctx, label, children),
        Node::Modal { title, children } => modal(ctx, title, children),
        Node::Leaf { brick } => render_brick(ctx, brick),
        Node::Html { path, height, data } => super::html::render_html(ctx, path, *height, data),
        Node::When {
            entity,
            filter,
            child,
        } => conditional(ctx, entity, filter, child),
    }
}

/// A `when` node: the child is drawn only while the condition holds, evaluated against the
/// snapshot BEFORE drawing. The verdict is a `Memo` of a bool, so a snapshot that changes
/// without flipping the condition does not rebuild the child (a form keeps its focus).
///
/// False, absent or unreadable data draws nothing — never a button at random. An unreadable
/// condition (failed or refused read, entity the host never provided) is named in the log,
/// once per distinct cause, not on every snapshot.
fn conditional(ctx: Ctx, entity: &str, filter: &FilterExpr, child: &Node) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.clone();
    let child = child.clone();
    let named = StoredValue::new(None::<String>);
    let shown = Memo::new(move |_| {
        let verdict = ctx
            .data
            .with(|snapshot| data::condition(snapshot, &entity, &filter));
        let cause = match &verdict {
            data::Condition::Unreadable(why) => Some(why.clone()),
            _ => None,
        };
        if named.get_value() != cause {
            if let Some(why) = &cause {
                log_refusal(&format!(
                    "when `{entity}` : condition non évaluable, nœud masqué ({why})"
                ));
            }
            named.set_value(cause);
        }
        verdict.holds()
    });
    view! { {move || shown.get().then(|| render_node(ctx, &child))} }.into_any()
}

/// Name a refusal in the host's log: the browser console on the device, stderr elsewhere.
pub(crate) fn log_refusal(message: &str) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::warn_1(&message.into());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("this-ui: {message}");
}

/// A line in the host's log: the browser console on the device, stderr elsewhere.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn log_line(message: &str) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::log_1(&message.into());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("this-ui: {message}");
}

fn grouped(ctx: Ctx, children: &[Node], class_name: &'static str) -> AnyView {
    let items = children
        .iter()
        .map(|child| render_node(ctx, child))
        .collect_view();
    view! { <div class=class_name>{items}</div> }.into_any()
}

fn tabbed(ctx: Ctx, tabs: &[Tab]) -> AnyView {
    if tabs.is_empty() {
        return fallback("`tabs` sans onglet");
    }
    let selected = RwSignal::new(0usize);
    let labels: Vec<String> = tabs.iter().map(|tab| tab.label.clone()).collect();
    let children: Vec<Vec<Node>> = tabs.iter().map(|tab| tab.children.clone()).collect();
    let head_id = next_id("vw-tablist");
    let buttons = labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let tab_id = format!("{head_id}-{index}");
            let panel_id = format!("{head_id}-panel-{index}");
            let label = label.clone();
            view! {
                <button
                    class=class::TAB
                    role="tab"
                    id=tab_id
                    aria-controls=panel_id
                    aria-selected=move || (selected.get() == index).to_string()
                    on:click=move |_| selected.set(index)
                >
                    {label}
                </button>
            }
        })
        .collect_view();
    let panels: Vec<AnyView> = children
        .into_iter()
        .enumerate()
        .map(|(index, nodes)| {
            let tab_id = format!("{head_id}-{index}");
            let panel_id = format!("{head_id}-panel-{index}");
            view! {
                <div
                    class=class::TABPANEL
                    role="tabpanel"
                    id=panel_id
                    aria-labelledby=tab_id
                    hidden=move || (selected.get() != index).then_some("hidden")
                >
                    {nodes.iter().map(|node| render_node(ctx, node)).collect_view()}
                </div>
            }
            .into_any()
        })
        .collect();
    let panels = panels.into_iter().collect_view();
    view! {
        <div class=class::TABS>
            <div class=class::TABLIST role="tablist">{buttons}</div>
            {panels}
        </div>
    }
    .into_any()
}

fn drawer(ctx: Ctx, label: &str, children: &[Node]) -> AnyView {
    let items = children
        .iter()
        .map(|child| render_node(ctx, child))
        .collect_view();
    let summary = label.to_owned();
    view! {
        <details class=class::DRAWER>
            <summary>{summary}</summary>
            <div class=class::DRAWER_BODY>{items}</div>
        </details>
    }
    .into_any()
}

fn modal(ctx: Ctx, title: &str, children: &[Node]) -> AnyView {
    let items = children
        .iter()
        .map(|child| render_node(ctx, child))
        .collect_view();
    let heading = title.to_owned();
    let label = heading.clone();
    // La feuille s'ouvre dessinée ; la refermer (croix, fond, Échap) est un geste LOCAL du
    // rendu — la personne n'est jamais enfermée, même si le module n'a pas prévu de bouton.
    // L'hôte en est averti par `Dismiss`. L'état DÉCLARÉ (ouvert/fermé) vit dans la condition
    // d'un `when` qui enveloppe la feuille, fermée par une action du module.
    let open = RwSignal::new(true);
    let dismiss = move || {
        if let Some(intent) = dismiss_intent(&ctx.view.get_value(), open.get_untracked()) {
            open.set(false);
            ctx.on_intent.run(intent);
        }
    };
    let escape = window_event_listener(leptos::ev::keydown, move |ev: web_sys::KeyboardEvent| {
        if is_escape(&ev.key()) {
            dismiss();
        }
    });
    on_cleanup(move || escape.remove());
    view! {
        <div class=class::MODAL_LAYER hidden=move || (!open.get()).then_some("hidden")>
            <div class=class::MODAL_BACKDROP on:click=move |_| dismiss()></div>
            <section class=class::MODAL role="dialog" aria-modal="true" aria-label=label>
                <div class=class::MODAL_HEAD>
                    <h3>{heading}</h3>
                    <button class=class::ICON_BUTTON aria-label=text::CLOSE title=text::CLOSE
                        on:click=move |_| dismiss()>
                        <span aria-hidden="true">"×"</span>
                    </button>
                </div>
                <div class=class::MODAL_BODY>{items}</div>
            </section>
        </div>
    }
    .into_any()
}

/// L'intention qu'émet un geste de fermeture (croix, fond, Échap) : l'hôte est averti que la
/// feuille a été refermée. Une feuille déjà fermée n'émet rien — un second geste ne réveille
/// pas un `Dismiss` fantôme.
fn dismiss_intent(view: &str, was_open: bool) -> Option<Intent> {
    was_open.then(|| Intent::Dismiss {
        view: view.to_owned(),
    })
}

/// La touche qui referme une feuille : `Escape`. (Le clic sur le fond est un événement DOM
/// posé sur la couche, pas une décision testable sans navigateur ; la décision de la touche,
/// elle, l'est.)
fn is_escape(key: &str) -> bool {
    key == "Escape"
}

// ---------------------------------------------------------------- tiles

fn loading_tile() -> AnyView {
    view! {
        <div class=format!("{} {}", class::STATE, class::LOADING) role="status" aria-busy="true">
            <span>{text::LOADING}</span>
            <span class=class::SKELETON></span>
            <span class=class::SKELETON></span>
        </div>
    }
    .into_any()
}

fn failed_tile(ctx: Ctx, entity: &str, reason: &str) -> AnyView {
    let target = entity.to_owned();
    let message = reason.to_owned();
    view! {
        <div class=format!("{} {}", class::STATE, class::FAILED) role="alert">
            <strong>{message}</strong>
            <button class=class::BUTTON on:click=move |_| {
                ctx.on_intent.run(Intent::Reload { entity: target.clone() });
            }>{text::RETRY}</button>
        </div>
    }
    .into_any()
}

fn denied_tile(ctx: Ctx, entity: &str, reason: &str) -> AnyView {
    let target = entity.to_owned();
    let message = reason.to_owned();
    view! {
        <div class=format!("{} {}", class::STATE, class::DENIED) role="note">
            <strong>{text::DENIED}</strong>
            <span>{message}</span>
            <button class=class::BUTTON on:click=move |_| {
                ctx.on_intent.run(Intent::RequestAccess { entity: target.clone() });
            }>{text::ASK_ACCESS}</button>
        </div>
    }
    .into_any()
}

fn missing_tile(entity: &str) -> AnyView {
    view! {
        <div class=format!("{} {}", class::STATE, class::MISSING) role="note">
            <span>{format!("{} : `{entity}`", text::UNKNOWN_ENTITY)}</span>
        </div>
    }
    .into_any()
}

/// The empty block, with the create action when the module declares one for that entity:
/// an empty screen is the only place where "create the first one" makes sense.
fn empty_tile(ctx: Ctx, entity: &str, message: &str) -> AnyView {
    let message = message.to_owned();
    let create = ctx
        .module
        .try_with_value(|module| {
            module.actions.iter().find_map(|action| match action {
                Action::Create {
                    name,
                    entity: target,
                    ..
                } if target == entity => Some((name.clone(), target.clone(), action.clone())),
                _ => None,
            })
        })
        .flatten();
    let button = create.map(|(name, target, declared)| {
        let label = ctx.label_of(&name, None);
        view! {
            <button class=class::BUTTON title=name.clone()
                disabled=move || declared.resolve_create_context(&ctx.data.get().context).is_err()
                on:click=move |_| {
                    if let Ok(intent) = action_intent(ctx, &name, Some(&target), None, Vec::new()) {
                        ctx.on_intent.run(intent);
                    }
                }>{label}</button>
        }
        .into_any()
    });
    view! {
        <div class=format!("{} {}", class::STATE, class::EMPTY) role="status">
            <span>{message}</span>
            {button}
        </div>
    }
    .into_any()
}

/// A readable fallback: what the renderer could not draw, said in words.
pub(crate) fn fallback_public(what: &str) -> AnyView {
    fallback(what)
}

fn fallback(what: &str) -> AnyView {
    view! {
        <div class=class::UNRENDERED role="note">
            <strong>{text::UNRENDERED}</strong>
            <span>{format!(" : {what}")}</span>
        </div>
    }
    .into_any()
}

/// The tile for any reading that is not rows. The `Rows` arm is unreachable by construction
/// — it returns a fallback instead of panicking, because a renderer never takes the screen
/// hostage for a mistake.
pub(crate) fn tile_for(ctx: Ctx, entity: &str, reading: &Reading<'_>, when_empty: &str) -> AnyView {
    match reading {
        Reading::Loading => loading_tile(),
        Reading::Empty => empty_tile(ctx, entity, when_empty),
        Reading::Failed(reason) => failed_tile(ctx, entity, reason),
        Reading::Denied(reason) => denied_tile(ctx, entity, reason),
        Reading::Unknown => missing_tile(entity),
        Reading::Rows(_) => fallback("lecture inattendue (lignes sur une tuile d'état)"),
    }
}

// ---------------------------------------------------------------- bricks

/// Draw one brick of the tree.
///
/// The last arm catches a variant the contract gained after this renderer was written; it
/// draws a readable fallback instead of breaking the build or the screen.
pub fn render_brick(ctx: Ctx, brick: &Brick) -> AnyView {
    #[allow(unreachable_patterns)]
    match brick {
        Brick::Banner {
            tone,
            text: message,
        } => banner(*tone, message),
        Brick::CapabilityRequest { capability, action } => {
            capability_request(ctx, *capability, action)
        }
        Brick::Settings { sections } => settings(ctx, sections),
        Brick::Secret {
            name,
            label,
            hint,
            cells,
        } => match cells {
            Some(cells) => code_input(ctx, name, label.as_deref(), hint.as_deref(), *cells),
            None => secret_input(ctx, name, label.as_deref(), hint.as_deref()),
        },
        Brick::Composer { .. } => match ComposerSpec::of(brick) {
            Some(spec) => composer(ctx, &spec, composer_slot(&spec)),
            None => fallback(&describe_brick(brick)),
        },
        Brick::Text {
            entity,
            filter,
            field,
        } => value_brick(ctx, entity, filter.as_ref(), field, |value| {
            view! { <p class=class::TEXT>{value}</p> }.into_any()
        }),
        Brick::Caption {
            entity,
            filter,
            field,
        } => caption(ctx, entity, filter.as_ref(), field),
        Brick::Chart {
            entity,
            field,
            kind,
            filter,
            label,
            height,
        } => chart(
            ctx,
            entity,
            filter.as_ref(),
            field,
            kind,
            label.as_deref(),
            *height,
        ),
        Brick::Button {
            entity,
            filter,
            action,
            label,
        } => button(ctx, entity, filter.as_ref(), action, label.as_deref()),
        Brick::Indicator {
            signal,
            entity,
            filter,
            field,
            duration,
        } => indicator(
            ctx,
            *signal,
            entity.as_deref(),
            filter.as_ref(),
            field.as_deref(),
            duration.as_deref(),
        ),
        Brick::List {
            entity,
            filter,
            label,
            subtitle,
            empty,
            sort,
            filterable,
            page_size,
            on_click,
            row_actions,
        } => list(
            ctx,
            entity,
            filter.as_ref(),
            label,
            subtitle.as_deref(),
            empty.as_deref(),
            sort,
            filterable,
            *page_size,
            on_click.as_ref(),
            row_actions,
        ),
        Brick::Card {
            entity,
            filter,
            fields,
        } => card(ctx, entity, filter.as_ref(), fields),
        Brick::Form {
            entity,
            filter,
            fields,
            submit,
        } => form(ctx, entity, filter.as_ref(), fields, submit.as_deref()),
        Brick::Field {
            entity,
            filter,
            field,
            input,
            target,
            label,
        } => field_brick(
            ctx,
            entity,
            filter.as_ref(),
            field,
            *input,
            target.as_deref(),
            label.as_deref(),
        ),
        Brick::Relation {
            entity,
            filter,
            link,
            mode,
        } => relation(ctx, entity, filter.as_ref(), link, *mode),
        Brick::Chat { entity, filter } => chat(ctx, entity, filter.as_ref()),
        Brick::Message {
            entity,
            filter,
            markdown,
            page_size,
            representation,
        } => message(
            ctx,
            entity,
            filter.as_ref(),
            *markdown,
            *page_size,
            representation.as_deref(),
        ),
        Brick::Notice {
            tone,
            entity,
            filter,
            field,
            action,
            label,
        } => notice(
            ctx,
            *tone,
            entity,
            filter.as_ref(),
            field,
            action.as_deref(),
            label.as_deref(),
        ),
        Brick::Question {
            entity,
            filter,
            text,
            options,
            answer,
        } => question_card(
            ctx,
            entity,
            filter.as_ref(),
            text,
            options,
            answer.as_deref(),
        ),
        Brick::ToolStep {
            entity,
            filter,
            field,
        } => tool_step(ctx, entity, filter.as_ref(), field),
        Brick::Queue {
            entity,
            filter,
            label,
            sort,
        } => queue(ctx, entity, filter.as_ref(), label, sort),
        Brick::CodeBlock {
            entity,
            filter,
            field,
            language,
        } => {
            let class_name = match language.as_deref() {
                Some(language) if !language.is_empty() => {
                    format!("language-{}", language.replace(' ', "-"))
                }
                _ => String::new(),
            };
            value_brick(ctx, entity, filter.as_ref(), field, move |value| {
                let class_name = class_name.clone();
                view! {
                    <pre class=class::CODE><code class=class_name>{value}</code></pre>
                }
                .into_any()
            })
        }
        Brick::Result {
            entity,
            filter,
            field,
        } => value_brick(ctx, entity, filter.as_ref(), field, |value| {
            view! { <pre class=class::RESULT>{value}</pre> }.into_any()
        }),
        Brick::Metrics {
            entity,
            filter,
            field,
        } => metrics(ctx, entity, filter.as_ref(), field.as_deref()),
        Brick::Program {
            entity,
            filter,
            args,
            run,
            columns,
        } => program(ctx, entity, filter.as_ref(), args, *run, columns),
        Brick::Image { .. } => image::render_image(ctx, brick),
        other => fallback(&describe_brick(other)),
    }
}

/// The name of a brick the renderer does not know, taken from its debug form.
fn describe_brick(brick: &Brick) -> String {
    let raw = format!("{brick:?}");
    let name = raw
        .split([' ', '{', '('])
        .next()
        .unwrap_or_default()
        .to_owned();
    format!("brique `{name}`")
}

/// A banner needs no data: its tone and its text are declared.
fn banner(tone: Tone, message: &str) -> AnyView {
    let (class_name, role) = match tone {
        Tone::Error => (class::TONE_ERROR, "alert"),
        Tone::Warning => (class::TONE_WARNING, "status"),
        Tone::Success => (class::TONE_SUCCESS, "status"),
        Tone::Info => (class::TONE_INFO, "status"),
    };
    let message = message.to_owned();
    view! {
        <p class=format!("{} {}", class::BANNER, class_name) role=role>{message}</p>
    }
    .into_any()
}

/// The label of a device capability, in words a person reads.
fn capability_label(capability: DeviceCapability) -> &'static str {
    match capability {
        DeviceCapability::Camera => "Caméra",
        DeviceCapability::Microphone => "Microphone",
        DeviceCapability::Location => "Localisation",
        DeviceCapability::Contacts => "Contacts",
        DeviceCapability::Calendar => "Calendrier",
        DeviceCapability::Health => "Santé",
        DeviceCapability::Bluetooth => "Bluetooth",
        DeviceCapability::Gyroscope => "Gyroscope",
        DeviceCapability::MotionActivity => "Activité physique",
        DeviceCapability::Nfc => "NFC",
        DeviceCapability::LocationAlways => "Localisation en arrière-plan",
        DeviceCapability::Speech => "Reconnaissance vocale",
        DeviceCapability::FaceId => "Face ID",
        DeviceCapability::Photos => "Photothèque",
        DeviceCapability::PhotosPick => "Sélecteur de photos",
        DeviceCapability::FilesPick => "Fichiers",
        DeviceCapability::Clipboard => "Presse-papiers",
        DeviceCapability::Share => "Partage",
        DeviceCapability::Notifications => "Notifications",
        DeviceCapability::LiveActivity => "Activité en direct",
        DeviceCapability::LocalNetwork => "Réseau local",
        DeviceCapability::Screen => "Partage d'écran",
        DeviceCapability::DeviceMotion => "Mouvement de l'appareil",
    }
}

fn capability_request(ctx: Ctx, capability: DeviceCapability, action: &str) -> AnyView {
    let label = capability_label(capability).to_owned();
    let allow_action = action.to_owned();
    let deny_action = action.to_owned();
    view! {
        <div class=class::CAPABILITY role="group" aria-label=label.clone()>
            <strong>{label.clone()}</strong>
            <div class=class::CAPABILITY_ACTIONS>
                <button class=class::BUTTON on:click=move |_| {
                    ctx.on_intent.run(Intent::Capability {
                        action: allow_action.clone(),
                        capability,
                        grant: Grant::Allow,
                    });
                }>{text::ALLOW}</button>
                <button class=class::BUTTON on:click=move |_| {
                    ctx.on_intent.run(Intent::Capability {
                        action: deny_action.clone(),
                        capability,
                        grant: Grant::Deny,
                    });
                }>{text::DENY}</button>
            </div>
        </div>
    }
    .into_any()
}

/// La saisie d'un secret : un champ masqué, un bouton, jamais une valeur qui repart vers
/// le module. La personne tape ; à l'envoi, l'intention [`Intent::SecretEntry`] porte le nom
/// et la valeur, le champ se vide, et rien ne reste dans le DOM ni dans un `Debug`.
fn secret_input(ctx: Ctx, name: &str, label: Option<&str>, hint: Option<&str>) -> AnyView {
    let name = name.to_owned();
    let label = label
        .map(str::to_owned)
        .unwrap_or_else(|| placement::humanise(&name));
    let hint = hint.map(str::to_owned);
    let id = next_id("vw-secret");
    let value = RwSignal::new(String::new());
    let submit_name = name.clone();
    view! {
        <div class=class::FIELD>
            <label class=class::LABEL for=id.clone() title=name.clone()>{label}</label>
            <input class=class::INPUT type="password" id=id.clone() autocomplete="off"
                prop:value=move || value.get()
                on:input=move |ev| value.set(event_target_value(&ev)) />
            {hint.map(|hint| view! { <span class=class::HINT>{hint}</span> }.into_any())}
            <button class=class::BUTTON
                disabled=move || value.get().is_empty()
                on:click=move |_| {
                    let secret = value.get_untracked();
                    if secret.is_empty() {
                        return;
                    }
                    ctx.on_intent.run(Intent::SecretEntry {
                        name: submit_name.clone(),
                        value: SecretValue(secret),
                    });
                    value.set(String::new());
                }>
                {text::SEND}
            </button>
        </div>
    }
    .into_any()
}

/// A one-time code typed in cells: ONE real input (numeric keypad, paste, the system's
/// `one-time-code` autofill), transparent over `cells` drawn boxes. The value leaves alone
/// when the last digit is typed — as a secret, never as a row value — then the cells empty.
///
/// Nothing here keeps the code: the signal is cleared on submit, and no intent but
/// [`Intent::SecretEntry`] carries it.
fn code_input(ctx: Ctx, name: &str, label: Option<&str>, hint: Option<&str>, cells: u8) -> AnyView {
    let name = name.to_owned();
    let label = label
        .map(str::to_owned)
        .unwrap_or_else(|| placement::humanise(&name));
    let hint = hint.map(str::to_owned);
    let id = next_id("vw-code");
    let count = usize::from(cells.clamp(1, 12));
    let value = RwSignal::new(String::new());
    let submit_name = name.clone();
    let on_input = move |ev: leptos::ev::Event| {
        let digits = code_digits(&event_target_value(&ev), count);
        if digits.len() == count {
            value.set(String::new());
            // The DOM input too: `prop:value` follows the signal, but a frame later.
            let input = event_target::<web_sys::HtmlInputElement>(&ev);
            input.set_value("");
            ctx.on_intent.run(Intent::SecretEntry {
                name: submit_name.clone(),
                value: SecretValue(digits),
            });
        } else {
            value.set(digits);
        }
    };
    let boxes = (0..count)
        .map(|index| {
            let digit = move || {
                value
                    .get()
                    .chars()
                    .nth(index)
                    .map(String::from)
                    .unwrap_or_default()
            };
            let current = move || value.get().chars().count() == index;
            view! {
                <span class=move || if current() {
                        format!("{} {}", class::OTP_CELL, class::OTP_CELL_CURRENT)
                    } else {
                        class::OTP_CELL.to_owned()
                    }
                    aria-hidden="true">{digit}</span>
            }
        })
        .collect_view();
    view! {
        <div class=class::FIELD>
            <label class=class::LABEL for=id.clone() title=name.clone()>{label}</label>
            <div class=class::OTP>
                {boxes}
                <input class=class::OTP_INPUT id=id.clone() type="text" inputmode="numeric"
                    autocomplete="one-time-code" maxlength=count.to_string()
                    pattern="[0-9]*" spellcheck="false"
                    prop:value=move || value.get()
                    on:input=on_input />
            </div>
            {hint.map(|hint| view! { <span class=class::HINT>{hint}</span> }.into_any())}
        </div>
    }
    .into_any()
}

/// The digits of what was typed or pasted, at most `count` of them.
fn code_digits(typed: &str, count: usize) -> String {
    typed
        .chars()
        .filter(char::is_ascii_digit)
        .take(count)
        .collect()
}

/// The country codes a phone input offers, most frequent first for a French-speaking app.
pub const PHONE_COUNTRY_CODES: &[(&str, &str)] = &[
    ("33", "France"),
    ("32", "Belgique"),
    ("41", "Suisse"),
    ("352", "Luxembourg"),
    ("377", "Monaco"),
    ("1", "États-Unis, Canada"),
    ("44", "Royaume-Uni"),
    ("49", "Allemagne"),
    ("34", "Espagne"),
    ("39", "Italie"),
    ("351", "Portugal"),
    ("31", "Pays-Bas"),
    ("212", "Maroc"),
    ("213", "Algérie"),
    ("216", "Tunisie"),
    ("221", "Sénégal"),
    ("225", "Côte d'Ivoire"),
    ("237", "Cameroun"),
    ("262", "La Réunion, Mayotte"),
    ("590", "Guadeloupe"),
    ("594", "Guyane"),
    ("596", "Martinique"),
    ("687", "Nouvelle-Calédonie"),
    ("689", "Polynésie française"),
];

/// `+33 612345678` → (`33`, `612345678`). A value without `+` keeps the first code.
fn split_phone(value: &str) -> (String, String) {
    let value = value.trim();
    if let Some((code, number)) = value
        .strip_prefix('+')
        .and_then(|rest| rest.split_once(' '))
    {
        return (code.to_owned(), number.trim().to_owned());
    }
    (PHONE_COUNTRY_CODES[0].0.to_owned(), value.to_owned())
}

/// The value a phone input sends.
fn join_phone(code: &str, number: &str) -> String {
    format!("+{code} {}", number.trim())
}

/// A brick that shows one value of one row.
fn value_brick<F>(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    field: &str,
    wrap: F,
) -> AnyView
where
    F: Fn(String) -> AnyView + Send + Sync + 'static,
{
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let field = field.to_owned();
    (move || {
        let snapshot = ctx.data.get();
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let value = rows
                    .rows
                    .first()
                    .copied()
                    .and_then(|row| data::value_of(row, &field));
                wrap(data::display(value))
            }
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    })
    .into_any()
}

/// Une légende : une ligne discrète sous ce qu'elle commente.
///
/// **Une valeur vide ne s'annonce pas**, comme pour l'avis ([`annonce`]). Une légende n'est
/// pas une cellule : elle n'a pas de place à tenir, et « — » posé au-dessus d'un fil (la
/// taille du contexte, vide tant que le fil est court) est un tiret orphelin, pas une
/// information. Une lecture en échec, refusée ou inconnue se dit toujours.
fn caption(ctx: Ctx, entity: &str, filter: Option<&FilterExpr>, field: &str) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let field = field.to_owned();
    (move || {
        let snapshot = ctx.data.get();
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let value = rows
                    .rows
                    .first()
                    .copied()
                    .and_then(|row| data::value_of(row, &field));
                match annonce(value) {
                    Some(texte) => view! { <small class=class::CAPTION>{texte}</small> }.into_any(),
                    None => ().into_any(),
                }
            }
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    })
    .into_any()
}

/// Cette action a-t-elle besoin de la ligne sous le bouton pour avoir un sens ?
///
/// `Update` et `Delete` écrivent une ligne : oui. `Invoke` aussi **quand l'opération vise
/// une entité** — sans son `id`, le module reçoit un appel qu'il ne peut pas situer
/// (mesuré sur l'appareil : un bouton « terminer » posé sur une ligne envoyait `{}`, le
/// module refusait faute d'identifiant, l'interface semblait morte). Une opération de
/// module (`entity` absente) n'a pas besoin de ligne : elle reste active sur une entité vide.
pub(crate) fn action_needs_row(declared: Option<&Action>) -> bool {
    match declared {
        Some(Action::Update { .. }) | Some(Action::Delete { .. }) => true,
        Some(Action::Invoke { entity, .. }) => entity.is_some(),
        _ => false,
    }
}

fn button(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    action: &str,
    brick_label: Option<&str>,
) -> AnyView {
    let label = ctx.label_of(action, brick_label);
    let declared = ctx
        .module
        .try_with_value(|module| module.actions.iter().find(|a| a.name() == action).cloned())
        .flatten();
    let is_delete = matches!(declared, Some(Action::Delete { .. }));
    let needs_row = action_needs_row(declared.as_ref());
    let entity = entity.to_owned();
    let name = action.to_owned();
    let filter_click = filter.cloned();

    if is_delete {
        return confirm_delete(ctx, &entity, filter_click, &name, &label);
    }

    let entity_disabled = entity.clone();
    let filter_disabled = filter_click.clone();
    let disabled = move || {
        let snapshot = ctx.data.get();
        if declared
            .as_ref()
            .is_some_and(|action| action.resolve_create_context(&snapshot.context).is_err())
        {
            return true;
        }
        match snapshot.feeds.get(&entity_disabled) {
            Some(Feed::Denied(_)) => true,
            _ => {
                needs_row
                    && data::target_id(&snapshot, &entity_disabled, filter_disabled.as_ref())
                        .is_none()
            }
        }
    };
    view! {
        <button class=class::BUTTON title=name.clone() disabled=disabled
            on:click=move |_| {
                let snapshot = ctx.data.get();
                let id = if needs_row {
                    data::target_id(&snapshot, &entity, filter_click.as_ref())
                } else {
                    None
                };
                if let Ok(intent) = action_intent(ctx, &name, Some(&entity), id, Vec::new()) {
                    ctx.on_intent.run(intent);
                }
            }>
            {label}
        </button>
    }
    .into_any()
}

/// A destructive action asks once before it goes: a click that deletes without a second
/// beat is a click nobody meant.
fn confirm_delete(
    ctx: Ctx,
    entity: &str,
    filter: Option<FilterExpr>,
    name: &str,
    label: &str,
) -> AnyView {
    let armed = RwSignal::new(false);
    let entity = entity.to_owned();
    let name = name.to_owned();
    let label = label.to_owned();
    let label_idle = label.clone();
    view! {
        <div class=class::CONFIRM>
            <button class=class::BUTTON title=name.clone()
                on:click=move |_| {
                    if armed.get_untracked() {
                        armed.set(false);
                        let snapshot = ctx.data.get();
                        let id = data::target_id(&snapshot, &entity, filter.as_ref());
                        if let Ok(intent) = action_intent(ctx, &name, Some(&entity), id, Vec::new()) {
                            ctx.on_intent.run(intent);
                        }
                    } else {
                        armed.set(true);
                    }
                }>
                {move || if armed.get() { text::CONFIRM.to_owned() } else { label_idle.clone() }}
            </button>
            {move || {
                armed
                    .get()
                    .then(|| {
                        view! {
                            <button class=class::BUTTON on:click=move |_| armed.set(false)>
                                {text::CANCEL}
                            </button>
                        }
                    })
            }}
        </div>
    }
    .into_any()
}

/// Turn an action name into the intent it means, using the module's own declarations.
fn action_intent(
    ctx: Ctx,
    name: &str,
    entity: Option<&str>,
    id: Option<String>,
    values: Values,
) -> Result<Intent, String> {
    let declared = ctx
        .module
        .try_with_value(|module| {
            module
                .actions
                .iter()
                .find(|action| action.name() == name)
                .cloned()
        })
        .flatten();
    intent_with_context(
        declared,
        name,
        entity,
        id,
        values,
        &ctx.data.get_untracked().context,
    )
}

pub(crate) fn intent_with_context(
    declared: Option<Action>,
    name: &str,
    entity: Option<&str>,
    id: Option<String>,
    mut values: Values,
    context: &Context,
) -> Result<Intent, String> {
    if let Some(action) = &declared {
        for (field, value) in action
            .resolve_create_context(context)
            .map_err(|key| format!("Référence du contexte indisponible ({key})"))?
        {
            values.retain(|(name, _)| name != field);
            values.push((field.to_owned(), FieldValue::text(value)));
        }
    }
    Ok(intent_of(declared, name, entity, id, values))
}

/// The intent a declared action means: pure, so it is measured without a reactive owner.
pub(crate) fn intent_of(
    declared: Option<Action>,
    name: &str,
    entity: Option<&str>,
    id: Option<String>,
    values: Values,
) -> Intent {
    #[allow(unreachable_patterns)]
    match declared {
        Some(Action::Create {
            name,
            entity,
            fields,
            ..
        }) => Intent::Create {
            action: name,
            entity,
            fields,
            values,
        },
        Some(Action::Update {
            name,
            entity,
            fields,
            ..
        }) => Intent::Update {
            action: name,
            entity,
            fields,
            id,
            values,
        },
        Some(Action::Delete { name, entity, .. }) => Intent::Delete {
            action: name,
            entity,
            id,
        },
        Some(Action::Navigate {
            name, view, module, ..
        }) => Intent::Navigate {
            view,
            action: Some(name),
            module,
        },
        Some(Action::RequestSecret { name, secret, .. }) => Intent::Secret {
            action: name,
            secret,
        },
        Some(Action::AgentTool {
            name,
            op,
            entity,
            text,
            ..
        }) => Intent::Tool {
            action: name,
            op,
            entity,
            text: text.clone(),
        },
        Some(Action::DeviceCapability {
            name,
            capability,
            grant,
            ..
        }) => Intent::Capability {
            action: name,
            capability,
            grant,
        },
        // Une surface que l'hôte garde : le module l'offre, l'hôte l'ouvre. L'intention
        // porte la surface, pas le nom du module : l'hôte seul sait où elle vit.
        Some(Action::Host { name, surface, .. }) => Intent::Host {
            action: name,
            surface,
        },
        Some(Action::Invoke {
            name,
            operation,
            entity,
            ..
        }) => Intent::Invoke {
            action: name,
            operation,
            entity,
            id,
            values,
        },
        // Action inconnue d'une surface qui n'a pas classé : l'opération retombe sur le
        // nom de l'action, et la ligne (si elle existe) est quand même transmise — c'est
        // ce qui distingue « pas encore branché » de « perdu en route ».
        _ => Intent::Invoke {
            action: name.to_owned(),
            operation: name.to_owned(),
            entity: entity.map(str::to_owned),
            id,
            values,
        },
    }
}

// ---------------------------------------------------------------------------------------
// the composer
// ---------------------------------------------------------------------------------------

/// What a declared `composer` brick offers, read once. The host builds its REAL field from
/// it — this crate draws no keyboard, sends nothing and stops nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComposerSpec {
    /// The field's invitation; `None` = the host's.
    pub placeholder: Option<String>,
    /// The module's actions drawn around the field, in order.
    pub actions: Vec<String>,
    /// Whether the composer accepts attachments (button, drop, paste).
    pub attachments: bool,
}

impl ComposerSpec {
    /// The spec of a `composer` brick; `None` for any other brick.
    pub fn of(brick: &Brick) -> Option<Self> {
        match brick {
            Brick::Composer {
                placeholder,
                actions,
                attachments,
            } => Some(Self {
                placeholder: placeholder.clone(),
                actions: actions.clone(),
                attachments: *attachments,
            }),
            _ => None,
        }
    }

    /// The first composer of a tree, in reading order (tabs included); `None` = the tree
    /// declares none, and the host keeps its own.
    pub fn find(node: &Node) -> Option<Self> {
        match node {
            Node::Leaf { brick } => Self::of(brick),
            Node::Stack { children }
            | Node::Row { children }
            | Node::Drawer { children, .. }
            | Node::Modal { children, .. } => children.iter().find_map(Self::find),
            Node::Tabs { tabs } => tabs
                .iter()
                .flat_map(|tab| tab.children.iter())
                .find_map(Self::find),
            Node::When { child, .. } => Self::find(child),
            Node::Html { .. } => None,
        }
    }
}

/// The tree without its composer leaves, for a host that draws the composer in its own
/// place (under the thread) and the rest of the view in the thread. `None` = nothing is
/// left to draw: the view WAS its composer.
pub fn without_composer(node: &Node) -> Option<Node> {
    let keep =
        |children: &[Node]| -> Vec<Node> { children.iter().filter_map(without_composer).collect() };
    let kept = match node {
        Node::Leaf { brick } if matches!(brick.as_ref(), Brick::Composer { .. }) => return None,
        Node::Leaf { .. } | Node::Html { .. } => return Some(node.clone()),
        Node::Stack { children } => Node::Stack {
            children: keep(children),
        },
        Node::Row { children } => Node::Row {
            children: keep(children),
        },
        Node::Drawer { label, children } => Node::Drawer {
            label: label.clone(),
            children: keep(children),
        },
        Node::Modal { title, children } => Node::Modal {
            title: title.clone(),
            children: keep(children),
        },
        Node::Tabs { tabs } => Node::Tabs {
            tabs: tabs
                .iter()
                .map(|tab| Tab {
                    label: tab.label.clone(),
                    children: keep(&tab.children),
                })
                .collect(),
        },
        Node::When {
            entity,
            filter,
            child,
        } => Node::When {
            entity: entity.clone(),
            filter: filter.clone(),
            child: Box::new(without_composer(child)?),
        },
    };
    let empty = match &kept {
        Node::Stack { children }
        | Node::Row { children }
        | Node::Drawer { children, .. }
        | Node::Modal { children, .. } => children.is_empty(),
        Node::Tabs { tabs } => tabs.iter().all(|tab| tab.children.is_empty()),
        Node::Leaf { .. } | Node::When { .. } | Node::Html { .. } => false,
    };
    (!empty).then_some(kept)
}

/// The intent a composer action emits: the same as a `button`'s, with no row (a composer
/// reads none — the contract refuses the actions that would need one).
pub fn composer_intent(module: &ModuleDescriptor, action: &str) -> Intent {
    let declared = module.actions.iter().find(|a| a.name() == action).cloned();
    intent_of(declared, action, None, None, Vec::new())
}

/// The intent a settings line emits: the one its action means, with no row.
pub fn settings_intent(module: &ModuleDescriptor, action: &str) -> Intent {
    composer_intent(module, action)
}

/// A settings screen: a titled section, then one line per item. A line is a button, so it
/// is 44 px tall and reachable; clicking it emits the intent of its action. The brick never
/// draws a value — a secret's line only asks the host to collect it.
fn settings(ctx: Ctx, sections: &[SettingsSection]) -> AnyView {
    let sections = sections
        .iter()
        .map(|section| {
            let title = section.title.clone();
            let hint = section.hint.clone();
            let items = section
                .items
                .iter()
                .map(|item| {
                    let name = item.action.clone();
                    let label = item.label.clone();
                    let hint = item.hint.clone();
                    view! {
                        <button class=format!("{} {}", class::BUTTON, class::SETTINGS_ITEM)
                            type="button" title=name.clone() data-action=name.clone()
                            on:click=move |_| {
                                let intent = ctx
                                    .module
                                    .try_with_value(|module| settings_intent(module, &name));
                                if let Some(intent) = intent {
                                    ctx.on_intent.run(intent);
                                }
                            }>
                            <span>{label}</span>
                            {hint.map(|h| view! { <span class=class::SETTINGS_HINT>{h}</span> })}
                        </button>
                    }
                })
                .collect_view();
            view! {
                <section class=class::SETTINGS_SECTION>
                    <h3 class=class::SETTINGS_TITLE>{title}</h3>
                    {hint.map(|h| view! { <p class=class::SETTINGS_HINT>{h}</p> })}
                    {items}
                </section>
            }
        })
        .collect_view();
    view! { <div class=class::SETTINGS>{sections}</div> }.into_any()
}

/// The module's actions, as buttons for the host to place around its field. Each click
/// emits the intent the action means — the host runs it by the same path as any view.
pub fn composer_actions(ctx: Ctx, actions: &[String]) -> AnyView {
    let buttons = actions
        .iter()
        .map(|action| {
            let name = action.clone();
            let label = ctx.label_of(action, None);
            view! {
                <button class=class::BUTTON type="button" title=name.clone() data-action=name.clone()
                    on:click=move |_| {
                        let intent = ctx
                            .module
                            .try_with_value(|module| composer_intent(module, &name));
                        if let Some(intent) = intent {
                            ctx.on_intent.run(intent);
                        }
                    }>
                    {label}
                </button>
            }
        })
        .collect_view();
    view! { <div class=class::COMPOSER_ACTIONS>{buttons}</div> }.into_any()
}

/// The composer zone: the host's `field`, and the module's actions beside it. The zone says
/// what was declared in `data-*` so the host's style can follow it.
pub fn composer(ctx: Ctx, spec: &ComposerSpec, field: AnyView) -> AnyView {
    let actions = (!spec.actions.is_empty()).then(|| composer_actions(ctx, &spec.actions));
    view! {
        <div class=class::COMPOSER data-attachments=spec.attachments.to_string()>
            {field}
            {actions}
        </div>
    }
    .into_any()
}

/// What `render_brick` puts where the field goes: an empty slot the host fills, carrying the
/// declared invitation. Never a fake field — a textarea that sends nothing would lie.
fn composer_slot(spec: &ComposerSpec) -> AnyView {
    let placeholder = spec
        .placeholder
        .clone()
        .unwrap_or_else(|| text::COMPOSER.to_owned());
    view! {
        <div class=class::COMPOSER_SLOT data-placeholder=placeholder.clone() aria-label=placeholder></div>
    }
    .into_any()
}

fn indicator(
    ctx: Ctx,
    signal: IndicatorSignal,
    entity: Option<&str>,
    filter: Option<&FilterExpr>,
    field: Option<&str>,
    duration: Option<&str>,
) -> AnyView {
    if signal == IndicatorSignal::Connection {
        return view! {
            <span class=class::INDICATOR aria-live="polite">
                {move || {
                    let online = ctx.data.with(|snapshot| snapshot.online);
                    let text = if online { text::ONLINE } else { text::OFFLINE };
                    view! {
                        <span class=class::DOT aria-hidden="true"></span>
                        <span>{text}</span>
                    }
                }}
            </span>
        }
        .into_any();
    }
    let Some(entity) = entity else {
        return fallback("indicateur sans entité");
    };
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let field = field.map(str::to_owned);
    let duration = duration.map(str::to_owned);
    (move || {
        let snapshot = ctx.data.read();
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let first = rows.rows.first().copied();
                match signal {
                    IndicatorSignal::Badge => {
                        let value = match field.as_deref() {
                            Some(field) => {
                                data::display(first.and_then(|row| data::value_of(row, field)))
                            }
                            None => crate::model::count(rows.total as f64),
                        };
                        design::badge(value, DesignTone::Info)
                    }
                    IndicatorSignal::Counter => {
                        let value = match field.as_deref() {
                            Some(field) => {
                                data::display(first.and_then(|row| data::value_of(row, field)))
                            }
                            None => crate::model::count(rows.total as f64),
                        };
                        view! {
                            <span class=class::INDICATOR><strong>{value}</strong></span>
                        }
                        .into_any()
                    }
                    _ => {
                        let Some((phase, elapsed)) =
                            activity(first, field.as_deref(), duration.as_deref())
                        else {
                            return ().into_any();
                        };
                        view! {
                            <span class=format!("{} {}", class::INDICATOR, class::ACTIVITY)>
                                <span class=class::DOT aria-hidden="true"></span>
                                <span>{phase}</span>
                                {elapsed.map(|value| {
                                    view! { <span class=class::HINT>{value}</span> }.into_any()
                                })}
                            </span>
                        }
                        .into_any()
                    }
                }
            }
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    })
    .into_any()
}

// ---------------------------------------------------------------- descriptor lookups

/// The kind of a field, declared or base (`id`, `created_at`…).
fn field_kind(
    module: StoredValue<ModuleDescriptor>,
    entity: &str,
    field: &str,
) -> Option<FieldKind> {
    module
        .try_with_value(|module| {
            let entity = module.entities.iter().find(|e| e.name == entity)?;
            if let Some(found) = entity.fields.iter().find(|f| f.name == field) {
                return Some(FieldKind::of(&found.ty));
            }
            this_descriptor::base_fields(entity.kind)
                .iter()
                .find(|f| f.name == field)
                .map(|f| FieldKind::of(&f.ty))
        })
        .flatten()
}

/// The field among `preferred` that the entity declares, or nothing.
///
/// Unlike [`display_field`] there is NO fallback: a brick that reads a role, a state or a
/// journal must not read the content because the module named none of them. A fallback is
/// right for the thing that must always show something (the text of a bubble); it is wrong
/// for anything else, where reading the wrong field is worse than reading none.
fn named_field(
    module: StoredValue<ModuleDescriptor>,
    entity: &str,
    preferred: &[&str],
) -> Option<String> {
    module
        .try_with_value(|module| {
            let entity = module.entities.iter().find(|e| e.name == entity)?;
            preferred
                .iter()
                .find(|wanted| entity.fields.iter().any(|f| f.name == **wanted))
                .map(|wanted| (*wanted).to_owned())
        })
        .flatten()
}

/// The field to show as the name of a row: the first preferred name that exists, else the
/// first short text field, else `id`. The contract carries no label, so this is a choice,
/// and it is made in one place.
fn display_field(
    module: StoredValue<ModuleDescriptor>,
    entity: &str,
    preferred: &[&str],
) -> String {
    module
        .try_with_value(|module| {
            let entity = module.entities.iter().find(|e| e.name == entity)?;
            for wanted in preferred {
                if let Some(found) = entity.fields.iter().find(|f| f.name == *wanted) {
                    return Some(found.name.clone());
                }
            }
            entity
                .fields
                .iter()
                .find(|f| {
                    matches!(
                        f.ty,
                        this_descriptor::FieldType::String | this_descriptor::FieldType::Text
                    )
                })
                .map(|f| f.name.clone())
        })
        .flatten()
        .unwrap_or_else(|| "id".to_owned())
}

/// The target of a relation and the field of the target that points back. A declared
/// `Ref` field wins; otherwise the convention `<source>_id` is tried.
fn link_of(
    module: StoredValue<ModuleDescriptor>,
    entity: &str,
    link: &str,
) -> Option<(String, String)> {
    module
        .try_with_value(|module| {
            let declared = module
                .links
                .iter()
                .find(|l| l.link_type == link && l.source == entity)?;
            let target = declared.target.clone();
            let back = module
                .entities
                .iter()
                .find(|e| e.name == target)
                .and_then(|e| {
                    // The field of the target that points back at the source entity.
                    e.fields.iter().find_map(|f| match &f.ty {
                        this_descriptor::FieldType::Ref { entity: points_at }
                            if points_at == entity =>
                        {
                            Some(f.name.clone())
                        }
                        _ => None,
                    })
                })
                .unwrap_or_else(|| format!("{entity}_id"));
            Some((target, back))
        })
        .flatten()
}

/// A row's value as a form value.
fn value_from(row: Option<&Value>, field: &str) -> FieldValue {
    match row.and_then(|row| data::value_of(row, field)) {
        // An empty string is an empty field, not the « — » a read-only cell shows: a
        // control would otherwise open pre-filled with a dash, and submit it.
        None | Some(Value::Null) => FieldValue::Empty,
        Some(Value::String(text)) if text.is_empty() => FieldValue::Empty,
        Some(Value::Bool(flag)) => FieldValue::Flag(*flag),
        Some(value) => FieldValue::Text(data::display(Some(value))),
    }
}

/// A form value as text.
fn text_of(value: &FieldValue) -> String {
    match value {
        FieldValue::Text(text) | FieldValue::File(text) => text.clone(),
        FieldValue::Flag(true) => text::YES.to_owned(),
        FieldValue::Flag(false) => text::NO.to_owned(),
        FieldValue::Empty => String::new(),
    }
}

// ---------------------------------------------------------------- controls

/// The control a field is edited with.
#[derive(Clone, Debug, PartialEq)]
enum Control {
    Text,
    Numeric,
    Multiline,
    File,
    Toggle,
    Choice(Vec<String>),
    Reference(String),
    Date,
    Phone,
    Live,
}

fn control_of_input(input: Input, target: Option<&str>) -> Control {
    #[allow(unreachable_patterns)]
    match input {
        Input::Text => Control::Text,
        Input::Multiline => Control::Multiline,
        Input::File => Control::File,
        Input::Toggle => Control::Toggle,
        Input::Date => Control::Date,
        Input::Phone => Control::Phone,
        Input::Live => Control::Live,
        Input::Reference => match target {
            Some(target) if !target.is_empty() => Control::Reference(target.to_owned()),
            // A reference with no target is a declaration `views::issues` already refuses;
            // drawing a text input keeps the screen usable instead of an empty select.
            _ => Control::Text,
        },
        _ => Control::Text,
    }
}

fn control_of_kind(kind: Option<FieldKind>) -> Control {
    match kind {
        Some(FieldKind::Bool) => Control::Toggle,
        Some(FieldKind::Int | FieldKind::Decimal) => Control::Numeric,
        Some(FieldKind::Enum(variants)) => Control::Choice(variants),
        Some(FieldKind::Ref(target)) => Control::Reference(target),
        Some(FieldKind::Json | FieldKind::List(_)) => Control::Multiline,
        _ => Control::Text,
    }
}

/// One labelled control. Every control carries a `<label for>`, a value and, when the
/// surface asked for it, a commit callback.
#[allow(clippy::too_many_arguments)]
fn control(
    ctx: Ctx,
    id: &str,
    name: &str,
    label: &str,
    kind: Control,
    read_only: bool,
    initial: FieldValue,
    value: RwSignal<FieldValue>,
    commit: Option<Callback<FieldValue>>,
) -> AnyView {
    let id = id.to_owned();
    let label = label.to_owned();
    let name = name.to_owned();
    let set = move |next: FieldValue| {
        value.set(next.clone());
        if let Some(commit) = commit {
            commit.run(next);
        }
    };
    let hint =
        read_only.then(|| view! { <span class=class::HINT>{text::READ_ONLY}</span> }.into_any());
    let body = match kind {
        Control::Text => {
            let text = text_of(&initial);
            view! {
                <input class=class::INPUT type="text" id=id.clone() value=text readonly=read_only
                    on:change=move |ev| set(FieldValue::Text(event_target_value(&ev))) />
            }
            .into_any()
        }
        Control::Numeric => {
            let text = text_of(&initial);
            view! {
                <input class=class::INPUT type="number" step="any" id=id.clone() value=text
                    readonly=read_only
                    on:change=move |ev| set(FieldValue::Text(event_target_value(&ev))) />
            }
            .into_any()
        }
        Control::Date => {
            let text = text_of(&initial);
            view! {
                <input class=class::INPUT type="date" id=id.clone() value=text readonly=read_only
                    on:change=move |ev| set(FieldValue::Text(event_target_value(&ev))) />
            }
            .into_any()
        }
        Control::Live => {
            let text = text_of(&initial);
            let pending = StoredValue::new(None::<TimeoutHandle>);
            let debounce = std::time::Duration::from_millis(u64::from(
                this_descriptor::views::LIVE_INPUT_DEBOUNCE_MS,
            ));
            on_cleanup(move || {
                if let Some(Some(handle)) = pending.try_get_value() {
                    handle.clear();
                }
            });
            view! {
                <input class=class::INPUT type="text" id=id.clone() value=text readonly=read_only
                    autocapitalize="none" autocomplete="off" spellcheck="false"
                    on:input=move |ev| {
                        let typed = event_target_value(&ev);
                        // The view may be gone (the surface moved on): nothing to send.
                        let Some(previous) = pending.try_get_value() else { return };
                        if let Some(handle) = previous {
                            handle.clear();
                        }
                        let handle = set_timeout_with_handle(
                            move || {
                                if pending.try_get_value().is_some() {
                                    set(FieldValue::Text(typed));
                                }
                            },
                            debounce,
                        )
                        .ok();
                        pending.set_value(handle);
                    }
                    on:change=move |ev| {
                        // A `change` can fire as the input is torn down (blur on removal):
                        // after disposal there is no field left to commit.
                        let Some(previous) = pending.try_get_value() else { return };
                        if let Some(handle) = previous {
                            handle.clear();
                        }
                        pending.set_value(None);
                        set(FieldValue::Text(event_target_value(&ev)));
                    } />
            }
            .into_any()
        }
        Control::Phone => {
            let (code, number) = split_phone(&text_of(&initial));
            let code = RwSignal::new(code);
            let number = RwSignal::new(number);
            let send = move || {
                set(FieldValue::Text(join_phone(
                    &code.get_untracked(),
                    &number.get_untracked(),
                )))
            };
            let current = code.get_untracked();
            let options = PHONE_COUNTRY_CODES
                .iter()
                .map(|(value, country)| {
                    let selected = *value == current;
                    view! { <option value=*value selected=selected>{format!("+{value} · {country}")}</option> }
                })
                .collect_view();
            let select_label = format!("{label} : {}", text::COUNTRY_CODE);
            view! {
                <div class=class::PHONE>
                    <select class=class::SELECT aria-label=select_label disabled=read_only
                        on:change=move |ev| {
                            code.set(event_target_value(&ev));
                            if !number.get_untracked().trim().is_empty() {
                                send();
                            }
                        }>
                        {options}
                    </select>
                    <input class=class::INPUT type="tel" id=id.clone() inputmode="tel"
                        autocomplete="tel-national" value=number.get_untracked() readonly=read_only
                        on:change=move |ev| {
                            number.set(event_target_value(&ev));
                            send();
                        } />
                </div>
            }
            .into_any()
        }
        Control::Multiline => {
            let text = text_of(&initial);
            view! {
                <textarea class=class::TEXTAREA id=id.clone() readonly=read_only
                    on:change=move |ev| set(FieldValue::Text(event_target_value(&ev)))>{text}</textarea>
            }
            .into_any()
        }
        Control::File => view! {
            <input class=class::FILE type="file" id=id.clone() disabled=read_only
                on:change=move |ev| {
                    let input = event_target::<web_sys::HtmlInputElement>(&ev);
                    set(FieldValue::File(file_name(&input)));
                } />
        }
        .into_any(),
        Control::Toggle => {
            // A switch row: the label on the left, the switch on the right, the whole row
            // tappable (44 px). A bare checkbox under its label was the system's default,
            // not a design (measured on the Atelier's notifications screen, 11/11/2026).
            let checked = matches!(initial, FieldValue::Flag(true));
            return view! {
                <label class=format!("{} {}", class::FIELD, class::FIELD_TOGGLE) for=id.clone()
                    title=name.clone()>
                    <span class=class::LABEL>{label}</span>
                    <input class=class::TOGGLE type="checkbox" role="switch" id=id.clone()
                        checked=checked disabled=read_only
                        on:change=move |ev| set(FieldValue::Flag(event_target_checked(&ev))) />
                    {hint}
                </label>
            }
            .into_any();
        }
        Control::Choice(variants) => {
            let current = text_of(&initial);
            let options = variants
                .iter()
                .map(|variant| {
                    let selected = *variant == current;
                    view! { <option value=variant.clone() selected=selected>{variant.clone()}</option> }
                })
                .collect_view();
            view! {
                <select class=class::SELECT id=id.clone() disabled=read_only
                    on:change=move |ev| set(FieldValue::Text(event_target_value(&ev)))>
                    {options}
                </select>
            }
            .into_any()
        }
        Control::Reference(target) => {
            let target_options = target.clone();
            let target_field = target.clone();
            (move || {
                let snapshot = ctx.data.get();
                let label_field =
                    display_field(ctx.module, &target_field, &["name", "title", "label"]);
                match snapshot.feeds.get(&target_options) {
                    Some(Feed::Ready(rows)) => rows
                        .iter()
                        .map(|row| {
                            let id = data::display(data::value_of(row, "id"));
                            let text = data::display(data::value_of(row, &label_field));
                            view! { <option value=id>{text}</option> }.into_any()
                        })
                        .collect_view()
                        .into_any(),
                    Some(Feed::Denied(reason)) => view! {
                        <option disabled=true>{format!("{} : {reason}", text::DENIED)}</option>
                    }
                    .into_any(),
                    Some(Feed::Failed(reason)) => view! {
                        <option disabled=true>{format!("{} : {reason}", text::RETRY)}</option>
                    }
                    .into_any(),
                    _ => view! { <option disabled=true>{text::LOADING}</option> }.into_any(),
                }
            })
            .into_any()
        }
    };
    view! {
        <div class=class::FIELD>
            <label class=class::LABEL for=id.clone() title=name.clone()>{label}</label>
            {body}
            {hint}
        </div>
    }
    .into_any()
}

/// The name of the file chosen in a file input, read from the DOM. The bytes never leave
/// the input: the host reads them itself.
fn file_name(input: &web_sys::HtmlInputElement) -> String {
    let files = js_sys::Reflect::get(input, &wasm_bindgen::JsValue::from_str("files")).ok();
    let Some(files) = files else {
        return String::new();
    };
    let first = js_sys::Reflect::get(&files, &wasm_bindgen::JsValue::from_f64(0.0)).ok();
    let Some(first) = first else {
        return String::new();
    };
    js_sys::Reflect::get(&first, &wasm_bindgen::JsValue::from_str("name"))
        .ok()
        .and_then(|name| name.as_string())
        .unwrap_or_default()
}

// ---------------------------------------------------------------- data bricks

#[allow(clippy::too_many_arguments)]
fn list(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    label: &str,
    subtitle: Option<&str>,
    empty: Option<&str>,
    sort: &[SortSpec],
    filterable: &[String],
    page_size: Option<u32>,
    on_click: Option<&Click>,
    row_actions: &[String],
) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let label = label.to_owned();
    let subtitle = subtitle.map(str::to_owned);
    let empty = empty.unwrap_or(text::NOTHING).to_owned();
    let sort: Vec<SortSpec> = sort.to_vec();
    let filterable: Vec<String> = filterable.to_vec();
    let on_click = on_click.cloned();
    let row_actions: Vec<String> = row_actions.to_vec();
    let page = RwSignal::new(0usize);
    let needle = RwSignal::new(String::new());

    let search = (!filterable.is_empty()).then(|| {
        view! {
            <div class=class::LIST_TOOLS>
                <input class=class::SEARCH type="search" placeholder=text::SEARCH
                    aria-label=text::SEARCH
                    on:input=move |ev| {
                        needle.set(event_target_value(&ev));
                        page.set(0);
                    } />
            </div>
        }
        .into_any()
    });

    let items = {
        let entity = entity.clone();
        let filter = filter.clone();
        let label = label.clone();
        let subtitle = subtitle.clone();
        let empty = empty.clone();
        let sort = sort.clone();
        let filterable = filterable.clone();
        let on_click = on_click.clone();
        let row_actions = row_actions.clone();
        move || {
            let snapshot = ctx.data.get();
            let local = data::search(&filterable, &needle.get());
            let combined = data::and(filter.as_ref(), local);
            match data::read(
                &snapshot,
                &entity,
                combined.as_ref(),
                &sort,
                page.get(),
                page_size,
            ) {
                Reading::Rows(rows) => {
                    let rows_view = rows
                        .rows
                        .iter()
                        .map(|row| {
                            let title = data::display(data::value_of(row, &label));
                            let sub = subtitle
                                .as_deref()
                                .map(|field| data::display(data::value_of(row, field)));
                            let sub = sub.map(|sub| {
                                view! { <span class=class::LIST_SUB>{sub}</span> }.into_any()
                            });
                            // Un bouton par action de ligne, chacun visant CETTE ligne. Un
                            // clic dessus n'ouvre pas la ligne : le bouton est un frère du
                            // bouton de `on_click`, pas un enfant.
                            let actions = row_actions
                                .iter()
                                .map(|action| {
                                    let name = action.clone();
                                    let action_label = ctx.label_of(action, None);
                                    let action_entity = entity.clone();
                                    let row_id = data::value_of(row, "id")
                                        .and_then(|id| id.as_str())
                                        .map(str::to_owned);
                                    let disabled = row_id.is_none();
                                    view! {
                                        <button class=class::BUTTON title=name.clone()
                                            disabled=disabled
                                            on:click=move |_| {
                                                if let Ok(intent) = action_intent(
                                                    ctx,
                                                    &name,
                                                    Some(&action_entity),
                                                    row_id.clone(),
                                                    Vec::new(),
                                                ) {
                                                    ctx.on_intent.run(intent);
                                                }
                                            }>
                                            {action_label}
                                        </button>
                                    }
                                    .into_any()
                                })
                                .collect_view();
                            let actions = (!row_actions.is_empty()).then(|| {
                                view! { <span class=class::LIST_ACTIONS>{actions}</span> }
                                    .into_any()
                            });
                            match &on_click {
                                None => view! {
                                    <li class=class::LIST_ROW>
                                        <span class=class::LIST_LABEL>{title}</span>
                                        {sub}
                                        {actions}
                                    </li>
                                }
                                .into_any(),
                                Some(click) => {
                                    let id = data::display(data::value_of(row, "id"));
                                    let intent = click_intent(click, &entity, &id);
                                    view! {
                                        <li class=class::LIST_ROW>
                                            <button class=class::LIST_ROW_CLICK
                                                on:click=move |_| ctx.on_intent.run(intent.clone())>
                                                <span class=class::LIST_LABEL>{title}</span>
                                                {sub}
                                            </button>
                                            {actions}
                                        </li>
                                    }
                                    .into_any()
                                }
                            }
                        })
                        .collect_view();
                    let pager = (rows.pages > 1).then(|| {
                        let info = format!("{} / {}", rows.page + 1, rows.pages);
                        view! {
                            <div class=class::PAGER>
                                <button class=class::BUTTON aria-label=text::PREVIOUS
                                    disabled=move || page.get() == 0
                                    on:click=move |_| page.update(|p| *p = p.saturating_sub(1))>
                                    {text::PREVIOUS}
                                </button>
                                <span class=class::PAGER_INFO>{info}</span>
                                <button class=class::BUTTON aria-label=text::NEXT
                                    disabled=move || page.get() + 1 >= rows.pages
                                    on:click=move |_| page.update(|p| *p += 1)>
                                    {text::NEXT}
                                </button>
                            </div>
                        }
                        .into_any()
                    });
                    view! {
                        <>
                            <ul class=class::LIST>{rows_view}</ul>
                            {pager}
                        </>
                    }
                    .into_any()
                }
                other => tile_for(ctx, &entity, &other, &empty),
            }
        }
    };

    view! {
        <div class=class::LIST>
            {search}
            {items}
        </div>
    }
    .into_any()
}

fn click_intent(click: &Click, entity: &str, id: &str) -> Intent {
    #[allow(unreachable_patterns)]
    match click {
        Click::Select => Intent::Select {
            entity: entity.to_owned(),
            id: id.to_owned(),
        },
        Click::OpenDetail => Intent::Open {
            entity: entity.to_owned(),
            id: id.to_owned(),
        },
        Click::Navigate { view } => Intent::Navigate {
            view: view.clone(),
            action: None,
            module: None,
        },
        _ => Intent::Select {
            entity: entity.to_owned(),
            id: id.to_owned(),
        },
    }
}

fn card(ctx: Ctx, entity: &str, filter: Option<&FilterExpr>, fields: &[String]) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let fields: Vec<String> = fields.to_vec();
    (move || {
        let snapshot = ctx.data.get();
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let row = rows.rows.first().copied();
                let entries = fields
                    .iter()
                    .map(|field| {
                        let label = placement::humanise(field);
                        let value = data::display(row.and_then(|row| data::value_of(row, field)));
                        view! {
                            <div class=class::CARD_ROW>
                                <dt class=class::CARD_KEY>{label}</dt>
                                <dd class=class::CARD_VALUE>{value}</dd>
                            </div>
                        }
                        .into_any()
                    })
                    .collect_view();
                view! { <dl class=class::CARD>{entries}</dl> }.into_any()
            }
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    })
    .into_any()
}

/// Vrai si l'action de soumission du formulaire est une création. Une création part de
/// rien ; une mise à jour pré-remplit depuis la ligne qu'elle édite. C'est l'action qui
/// décide, jamais la présence d'une ligne dans l'instantané.
fn creation_form(ctx: &Ctx, submit: Option<&str>) -> bool {
    let Some(name) = submit else { return false };
    ctx.module
        .try_with_value(|module| {
            module
                .actions
                .iter()
                .any(|action| action.name() == name && matches!(action, Action::Create { .. }))
        })
        .unwrap_or(false)
}

/// La ligne qu'un formulaire édite : aucune pour une création (la ligne n'existe pas
/// encore), la première ligne du filtre pour une mise à jour.
fn edited_row<'a>(
    snapshot: &'a Snapshot,
    entity: &str,
    filter: Option<&FilterExpr>,
    create: bool,
) -> Option<&'a Value> {
    if create {
        None
    } else {
        data::first(snapshot, entity, filter)
    }
}

fn form(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    fields: &[FormField],
    submit: Option<&str>,
) -> AnyView {
    if fields.is_empty() {
        return fallback("`form` sans champ");
    }
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let id_base = next_id("vw-form");
    let snapshot = ctx.data.get_untracked();
    let create = creation_form(&ctx, submit);
    let row = edited_row(&snapshot, &entity, filter.as_ref(), create);
    let mut controls: Vec<(String, RwSignal<FieldValue>)> = Vec::new();
    let nodes: Vec<AnyView> = fields
        .iter()
        .map(|field| {
            let initial = value_from(row, &field.field);
            let signal = RwSignal::new(initial.clone());
            let kind = field_kind(ctx.module, &entity, &field.field);
            let label = field
                .label
                .clone()
                .unwrap_or_else(|| placement::humanise(&field.field));
            controls.push((field.field.clone(), signal));
            control(
                ctx,
                &format!("{id_base}-{}", field.field),
                &field.field,
                &label,
                control_of_kind(kind),
                field.read_only,
                initial,
                signal,
                None,
            )
        })
        .collect();
    let nodes = nodes.into_iter().collect_view();

    // A value typed by the person is never overwritten; a field still empty is filled when
    // the row finally arrives.
    let filler = controls.clone();
    let fill_entity = entity.clone();
    let fill_filter = filter.clone();
    Effect::new(move |_| {
        let snapshot = ctx.data.get();
        let row = edited_row(&snapshot, &fill_entity, fill_filter.as_ref(), create);
        for (name, signal) in &filler {
            if signal.get_untracked() == FieldValue::Empty {
                let value = value_from(row, name);
                if value != FieldValue::Empty {
                    signal.set(value);
                }
            }
        }
    });

    let submit_name = submit.map(str::to_owned);
    let submit_label = submit_name
        .as_deref()
        .map(|name| ctx.label_of(name, None))
        .unwrap_or_default();
    let submit_value = submit_name.clone();
    let submit_error = RwSignal::new(None::<String>);
    let on_submit = {
        let controls = controls.clone();
        let entity = entity.clone();
        let filter = filter.clone();
        move |ev: web_sys::SubmitEvent| {
            ev.prevent_default();
            let Some(name) = submit_value.as_deref() else {
                return;
            };
            let snapshot = ctx.data.get();
            let id = data::target_id(&snapshot, &entity, filter.as_ref());
            let values: Values = controls
                .iter()
                .map(|(field, signal)| (field.clone(), signal.get_untracked()))
                .collect();
            match action_intent(ctx, name, Some(&entity), id, values) {
                Ok(intent) => {
                    submit_error.set(None);
                    ctx.on_intent.run(intent);
                }
                Err(error) => submit_error.set(Some(error)),
            }
        }
    };
    let button = submit_name.map(|_| {
        let label = submit_label.clone();
        view! { <button class=class::BUTTON type="submit">{label}</button> }.into_any()
    });
    view! {
        <form class=class::FORM on:submit=on_submit>
            {nodes}
            {move || submit_error.get().map(|error| view! { <p role="alert">{error}</p> })}
            {button}
        </form>
    }
    .into_any()
}

#[allow(clippy::too_many_arguments)]
fn field_brick(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    field: &str,
    input: Input,
    target: Option<&str>,
    label: Option<&str>,
) -> AnyView {
    let id = next_id("vw-field");
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let snapshot = ctx.data.get_untracked();
    let row = data::first(&snapshot, &entity, filter.as_ref());
    let initial = value_from(row, field);
    let signal = RwSignal::new(initial.clone());
    // The declared label first: a field name cannot carry an apostrophe or an accent.
    let label = label
        .map(str::to_owned)
        .unwrap_or_else(|| placement::humanise(field));
    let commit_entity = entity.clone();
    let commit_filter = filter.clone();
    let commit_field = field.to_owned();
    let commit = Callback::new(move |value: FieldValue| {
        let snapshot = ctx.data.get();
        let id = data::target_id(&snapshot, &commit_entity, commit_filter.as_ref());
        ctx.on_intent.run(Intent::Edit {
            entity: commit_entity.clone(),
            id,
            field: commit_field.clone(),
            value,
        });
    });

    let fill_filter = filter.clone();
    let fill_entity = entity.clone();
    let fill_field = field.to_owned();
    Effect::new(move |_| {
        let snapshot = ctx.data.get();
        if signal.get_untracked() == FieldValue::Empty {
            let value = value_from(
                data::first(&snapshot, &fill_entity, fill_filter.as_ref()),
                &fill_field,
            );
            if value != FieldValue::Empty {
                signal.set(value);
            }
        }
    });

    let element = control(
        ctx,
        &id,
        field,
        &label,
        control_of_input(input, target),
        false,
        initial,
        signal,
        Some(commit),
    );
    // An incomplete declaration is said, not swallowed: `views::issues` refuses it, and a
    // host that skips the check still learns why the control is not what the module meant.
    if input == Input::Reference && target.is_none() {
        return view! {
            <div class=class::FIELD>
                {element}
                <p class=class::HINT>{text::INCOMPLETE_REFERENCE}</p>
            </div>
        }
        .into_any();
    }
    element
}

fn relation(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    link: &str,
    mode: RelationMode,
) -> AnyView {
    let Some((target, back)) = link_of(ctx.module, entity, link) else {
        return fallback(&format!("relation `{link}` non déclarée pour `{entity}`"));
    };
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let chosen = RwSignal::new(String::new());
    let heading = placement::humanise(link);
    let link_name = link.to_owned();
    let target_label = display_field(ctx.module, &target, &["name", "title", "label"]);
    let editing = mode == RelationMode::Edit;

    let body = move || {
        let snapshot = ctx.data.get();
        let target = target.clone();
        let Some(source) = data::target_id(&snapshot, &entity, filter.as_ref()) else {
            return tile_for(ctx, &entity, &Reading::Empty, text::NOTHING);
        };
        match snapshot.feeds.get(&target) {
            Some(Feed::Denied(reason)) => denied_tile(ctx, &target, reason),
            Some(Feed::Failed(reason)) => failed_tile(ctx, &target, reason),
            Some(Feed::Ready(rows)) => {
                let linked: Vec<&Value> = rows
                    .iter()
                    .filter(|row| data::display(data::value_of(row, &back)) == source)
                    .collect();
                let mut items: Vec<AnyView> = linked
                    .iter()
                    .map(|row| {
                        let text = data::display(data::value_of(row, &target_label));
                        let linked_id = data::display(data::value_of(row, "id"));
                        let unlink = editing.then(|| {
                            let entity = entity.clone();
                            let link_name = link_name.clone();
                            let source = source.clone();
                            view! {
                                <button class=class::BUTTON aria-label=text::UNLINK
                                    on:click=move |_| ctx.on_intent.run(Intent::Link {
                                        entity: entity.clone(),
                                        id: Some(source.clone()),
                                        link: link_name.clone(),
                                        target: Some(linked_id.clone()),
                                        op: LinkOp::Remove,
                                    })>
                                    {text::UNLINK}
                                </button>
                            }
                        });
                        view! {
                            <li class=class::RELATION_ITEM>
                                <span>{text}</span>
                                {unlink}
                            </li>
                        }
                        .into_any()
                    })
                    .collect();
                if linked.is_empty() {
                    items.push(view! { <li class=class::HINT>{text::NO_LINK}</li> }.into_any());
                }
                let picker = editing.then(|| {
                    let options_target = target.clone();
                    let options_label = target_label.clone();
                    let pick = link_name.clone();
                    let pick_entity = entity.clone();
                    let pick_source = source.clone();
                    view! {
                        <div class=class::LIST_TOOLS>
                            <select class=class::SELECT aria-label=text::LINK
                                on:change=move |ev| chosen.set(event_target_value(&ev))>
                                {move || {
                                    let snapshot = ctx.data.get();
                                    match snapshot.feeds.get(&options_target) {
                                        Some(Feed::Ready(rows)) => rows
                                            .iter()
                                            .map(|row| {
                                                let id = data::display(data::value_of(row, "id"));
                                                let text = data::display(data::value_of(row, &options_label));
                                                view! { <option value=id>{text}</option> }.into_any()
                                            })
                                            .collect_view()
                                            .into_any(),
                                        _ => view! {
                                            <option disabled=true>{text::LOADING}</option>
                                        }
                                        .into_any(),
                                    }
                                }}
                            </select>
                            <button class=class::BUTTON on:click=move |_| {
                                let target = chosen.get_untracked();
                                if target.is_empty() {
                                    return;
                                }
                                ctx.on_intent.run(Intent::Link {
                                    entity: pick_entity.clone(),
                                    id: Some(pick_source.clone()),
                                    link: pick.clone(),
                                    target: Some(target),
                                    op: LinkOp::Add,
                                });
                            }>{text::LINK}</button>
                        </div>
                    }
                    .into_any()
                });
                view! {
                    <>
                        <ul class=class::LIST>{items}</ul>
                        {picker}
                    </>
                }
                .into_any()
            }
            _ => loading_tile(),
        }
    };

    view! {
        <div class=class::RELATION>
            <strong>{heading}</strong>
            {body}
        </div>
    }
    .into_any()
}

fn chat(ctx: Ctx, entity: &str, filter: Option<&FilterExpr>) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let content = display_field(
        ctx.module,
        &entity,
        &["content", "text", "body", "message", "contenu"],
    );
    let author = display_field(ctx.module, &entity, &["role", "author", "sender", "from"]);
    let draft = RwSignal::new(String::new());
    let send_entity = entity.clone();

    let log = move || {
        let snapshot = ctx.data.get();
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let messages = rows
                    .rows
                    .iter()
                    .map(|row| {
                        let text = data::display(data::value_of(row, &content));
                        let who = data::value_of(row, &author).map(|value| data::display(Some(value)));
                        view! {
                            <li class=class::MESSAGE>
                                {who.map(|who| {
                                    view! { <span class=class::MESSAGE_META>{who}</span> }.into_any()
                                })}
                                <span>{text}</span>
                            </li>
                        }
                        .into_any()
                    })
                    .collect_view();
                view! { <ul class=class::CHAT_LOG>{messages}</ul> }.into_any()
            }
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    };

    view! {
        <div class=class::CHAT>
            {log}
            <div class=class::COMPOSER>
                <textarea class=class::TEXTAREA aria-label=text::COMPOSER
                    placeholder=text::COMPOSER
                    on:input=move |ev| draft.set(event_target_value(&ev))></textarea>
                <button class=class::BUTTON on:click=move |_| {
                    let text = draft.get_untracked();
                    if text.trim().is_empty() {
                        return;
                    }
                    ctx.on_intent.run(Intent::Send {
                        entity: send_entity.clone(),
                        text,
                    });
                    draft.set(String::new());
                }>{text::SEND}</button>
            </div>
        </div>
    }
    .into_any()
}

/// L'état du fil, sans emprunt au `Snapshot` : ce que la fenêtre décide, déjà rangé. Le
/// `Memo` qui le porte ne notifie le fil que quand CET état change — un message qui change
/// en place (son contenu, son journal) garde les mêmes ids et ne reconstruit pas le fil.
#[derive(Clone, Debug, PartialEq)]
enum FilEtat {
    Lignes {
        ids: Vec<String>,
        hidden: usize,
        newer: usize,
    },
    Vide,
    Chargement,
    Echec(String),
    Refuse(String),
    Inconnu,
}

#[derive(Clone, Debug, PartialEq)]
struct FilFenetre {
    scope: String,
    opened: usize,
    older_moves: usize,
    newer_moves: usize,
    start: usize,
    total: usize,
    state: FilEtat,
    history: Option<History>,
    target: Option<super::message_target::MessageTarget>,
    target_applied: Option<super::message_target::MessageTarget>,
    target_error: Option<super::message_target::MessageTargetError>,
    reveal_target: Option<super::message_target::MessageTarget>,
}

impl FilFenetre {
    fn target_state(&self) -> &'static str {
        use super::message_target::MessageTargetError;
        if let Some(error) = self.target_error {
            return match error {
                MessageTargetError::InvalidMessageId | MessageTargetError::MalformedContext => {
                    "invalid"
                }
                MessageTargetError::MissingMessage => "missing",
                MessageTargetError::UnpagedThread => "unsupported",
            };
        }
        let Some(target) = self.target.as_ref() else {
            return "none";
        };
        match self.state {
            FilEtat::Chargement => "waiting",
            FilEtat::Refuse(_) => "refused",
            FilEtat::Echec(_) => "failed",
            FilEtat::Inconnu => "unknown",
            FilEtat::Vide => "missing",
            FilEtat::Lignes { .. } if self.ids().iter().any(|id| id == target.message_id()) => {
                "visible"
            }
            FilEtat::Lignes { .. } => "outside-window",
        }
    }

    fn ids(&self) -> &[String] {
        match &self.state {
            FilEtat::Lignes { ids, .. } => ids,
            _ => &[],
        }
    }

    fn hidden(&self) -> usize {
        match &self.state {
            FilEtat::Lignes { hidden, .. } => *hidden,
            _ => 0,
        }
    }

    fn newer(&self) -> usize {
        match &self.state {
            FilEtat::Lignes { newer, .. } => *newer,
            _ => 0,
        }
    }

    fn loading(&self) -> bool {
        self.history.as_ref().is_some_and(|history| history.loading)
    }

    fn error(&self) -> Option<String> {
        self.history
            .as_ref()
            .and_then(|history| history.error.clone())
    }

    fn has_more(&self) -> bool {
        self.hidden() > 0
            || self
                .history
                .as_ref()
                .is_some_and(|history| history.has_more)
    }

    fn show_older(&self) -> bool {
        !matches!(self.state, FilEtat::Refuse(_) | FilEtat::Inconnu)
            && (self.has_more() || self.loading() || self.error().is_some())
    }

    fn ready(&self) -> bool {
        matches!(self.state, FilEtat::Lignes { .. }) || self.show_older()
    }

    fn can_request(&self) -> bool {
        self.show_older()
            && (self.hidden() > 0
                || (!self.loading() && (self.has_more() || self.error().is_some())))
    }

    fn older_label(&self) -> String {
        if self.hidden() > 0 {
            format!("{} · {} {}", text::OLDER, self.hidden(), text::OLDER_HIDDEN)
        } else if self.loading() {
            text::OLDER_LOADING.to_owned()
        } else if self.error().is_some() {
            text::OLDER_RETRY.to_owned()
        } else if self.history.is_some() {
            text::OLDER.to_owned()
        } else {
            format!("{} · {} {}", text::OLDER, self.hidden(), text::OLDER_HIDDEN)
        }
    }
}

/// Les champs qu'une bulle lit sur sa ligne, résolus UNE fois sur le module puis relus sur
/// chaque ligne sans repasser par le descripteur.
#[derive(Clone, Debug, PartialEq)]
struct ChampsBulle {
    content: String,
    author: Option<String>,
    role: Option<String>,
    state: Option<String>,
    steps: Option<String>,
    /// Le champ qui porte le chemin d'une page du module, sous le texte (`representation`).
    representation: Option<String>,
    /// Canonical bounded historical presentation document, if declared by the entity.
    presentations: Option<String>,
    /// Le champ qui porte l'horodatage d'envoi (`date_time`), s'il est déclaré.
    horodatage: Option<String>,
    /// Le champ qui porte la durée de génération en millisecondes, s'il est déclaré.
    duree: Option<String>,
}

/// Une bulle dessinée pour UNE ligne, mémorisée par son `id` : tant que la ligne ne change
/// pas, le `Memo` rend la même valeur et le rendu de la bulle ne s'exécute pas, même si une
/// AUTRE ligne du fil a changé. C'est la frontière qui rend le fil « par ligne ».
fn bubble_ligne(
    ctx: Ctx,
    entity: String,
    id: String,
    champs: ChampsBulle,
    markdown: bool,
) -> AnyView {
    let ligne = memo_lecture(ctx.data, move |snapshot| {
        ligne_en_bulle(snapshot, &entity, &id, &champs, markdown)
    });
    #[cfg(target_arch = "wasm32")]
    {
        // A streamed answer replaces this one row for every token. Parsing its complete
        // Markdown prefix each time makes the total work grow quadratically. Keep the
        // freshest row, but publish at most once per browser frame; no deltas are lost,
        // and the final row is rendered on the next frame as well.
        //
        // The first version is drawn with the row itself. A row that takes another one's place
        // (a request sent again, a message that just received its durable id) would otherwise
        // leave empty frames where the person was reading.
        let first = ligne.get_untracked();
        let latest = RwSignal::new(first.clone());
        let displayed = RwSignal::new(first);
        let frame_pending = std::rc::Rc::new(std::cell::Cell::new(false));
        // A keyed row can leave the window before its scheduled frame runs. Its signals
        // belong to that row's owner and must never be read after disposal.
        let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        on_cleanup({
            let alive = alive.clone();
            move || alive.store(false, Ordering::SeqCst)
        });
        Effect::new(move |_| {
            latest.set(ligne.get());
            if frame_pending.replace(true) {
                return;
            }
            let latest = latest;
            let displayed = displayed;
            let frame_pending = frame_pending.clone();
            let alive = alive.clone();
            schedule_render_frame(move || {
                frame_pending.set(false);
                if !alive.load(Ordering::SeqCst) {
                    return;
                }
                let fresh = latest.get_untracked();
                if displayed.with_untracked(|shown| *shown != fresh) {
                    displayed.set(fresh);
                }
            });
        });
        view! {
            {move || match displayed.get() {
                Some(row) => bubble(ctx, row),
                None => ().into_any(),
            }}
        }
        .into_any()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        view! {
            {move || match ligne.get() {
                Some(row) => bubble(ctx, row),
                None => ().into_any(),
            }}
        }
        .into_any()
    }
}

#[cfg(target_arch = "wasm32")]
fn schedule_render_frame(callback: impl FnOnce() + 'static) {
    use wasm_bindgen::{JsCast, closure::Closure};

    let Some(window) = web_sys::window() else {
        callback();
        return;
    };
    let callback = Closure::once_into_js(move || callback());
    if window
        .request_animation_frame(callback.unchecked_ref())
        .is_err()
    {
        let _ = callback
            .unchecked_ref::<js_sys::Function>()
            .call0(&wasm_bindgen::JsValue::NULL);
    }
}

/// Une bulle par ligne lue : son auteur, son contenu, et les étapes d'outil que la ligne
/// porte. Filtrée sur une ligne, c'est UN message ; filtrée sur la conversation ouverte
/// (`{"$context": "conversation"}`), c'est le fil, dans l'ordre des lignes.
///
/// Trois décisions y sont prises, et une seule fois pour tous les hôtes :
///
/// - **le contenu est du markdown quand le module le dit** (`markdown: true`) ; sinon c'est
///   du texte, et ce qui est écrit est ce qui se lit ;
/// - **les étapes d'outil sont lues dans un champ de la ligne** (une liste JSON d'objets) :
///   `{"outil": "…", "etat": "fait|en cours|refusé|échec", "resume": "…", "ms": 12}`, plus
///   `{"dit": "…"}` pour une phrase, `{"avis": "…"}` pour un avis et
///   `{"genre": "intervention", "texte": "…"}` pour un ajout pris en compte.
///   Une ligne qui n'en a pas n'en dessine pas : rien n'est inventé ;
/// - **un fil se lit par le bas** : l'hôte qui fournit `Snapshot::history` charge les pages
///   et reçoit `Intent::Older` quand la fenêtre atteint la plus ancienne ligne chargée.
///   `page_size` garde trois pages dans le DOM et fait glisser cette fenêtre dans les deux
///   sens. Sans historique paginé de l'hôte, la fenêtre locale s'élargit en remontant.
fn message(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    markdown: bool,
    page_size: Option<u32>,
    representation: Option<&str>,
) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    // Pas de repli pour un rôle, un état, un auteur : une brique qui lit un rôle ne doit pas
    // lire le contenu parce qu'elle n'a pas trouvé de rôle. `display_field` a un repli, et
    // c'est ce qu'il faut pour un CONTENU (quelque chose plutôt que rien) ; pas pour le reste.
    let champs = ChampsBulle {
        content: display_field(
            ctx.module,
            &entity,
            &["contenu", "content", "text", "body", "message"],
        ),
        author: named_field(
            ctx.module,
            &entity,
            &["auteur", "author", "sender", "from", "nom", "name"],
        ),
        role: named_field(ctx.module, &entity, &["role", "kind", "type"]),
        state: named_field(ctx.module, &entity, &["etat", "state", "status"]),
        steps: named_field(
            ctx.module,
            &entity,
            &["journal", "etapes", "steps", "outils", "tools"],
        ),
        representation: representation.map(str::to_owned),
        presentations: named_field(ctx.module, &entity, &["presentations"]),
        horodatage: named_field(
            ctx.module,
            &entity,
            &[
                "horodatage",
                "horodate",
                "created_at",
                "envoye",
                "timestamp",
            ],
        ),
        duree: named_field(ctx.module, &entity, &["duree", "duration", "duree_ms"]),
    };
    let window = page_size.map(|size| size as usize).unwrap_or(0);
    let opened = RwSignal::new(0usize);
    let older_moves = RwSignal::new(0usize);
    let newer_moves = RwSignal::new(0usize);
    let loaded_older = RwSignal::new(false);
    let request_entity = entity.clone();
    let request = Callback::new(move |()| {
        if loaded_older.get_untracked() {
            older_moves.update(|moves| *moves = moves.saturating_add(1));
            return;
        }
        let history = ctx
            .data
            .with_untracked(|snapshot| snapshot.history.get(&request_entity).cloned());
        if let Some(history) = history {
            if !history.loading && (history.has_more || history.error.is_some()) {
                ctx.on_intent.run(Intent::Older {
                    entity: request_entity.clone(),
                });
            }
        } else {
            opened.update(|pages| *pages = pages.saturating_add(1));
        }
    });
    let request_newer = Callback::new(move |()| {
        newer_moves.update(|moves| *moves = moves.saturating_add(1));
    });
    let root = NodeRef::<leptos::html::Div>::new();
    let dom = super::thread::Dom::mount(root, request, request_newer);

    // The resolved filter is the scope, not the entire context: a title/model change is
    // not a new conversation. Within that scope, appends retain the oldest visible id.
    let entite = entity.clone();
    let fenetre_ouverte = Memo::new(move |previous: Option<&FilFenetre>| {
        let snapshot = ctx.data.read();
        let resolved = snapshot
            .resolve(filter.as_ref())
            .map(|filter| filter.into_owned());
        let scope = serde_json::to_string(&resolved).unwrap_or_default();
        let history = snapshot.history.get(&entite).cloned();
        let pages = opened.get();
        let older = older_moves.get();
        let newer = newer_moves.get();
        let prior = previous.filter(|previous| previous.scope == scope);
        let target_read = snapshot.message_target(&entite);
        let target = target_read.as_ref().ok().and_then(Option::as_ref).cloned();
        let mut target_error = target_read.err();
        let mut target_applied = prior
            .and_then(|previous| previous.target_applied.clone())
            .filter(|applied| target.as_ref() == Some(applied));
        let mut reveal_target = None;
        let following = dom.following();
        let mut start = 0;
        let mut total = 0;
        let state = match data::read(&snapshot, &entite, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let mut seen = std::collections::HashSet::new();
                let all: Vec<String> = rows
                    .rows
                    .iter()
                    .filter_map(|row| data::value_of(row, "id").and_then(Value::as_str))
                    .filter(|id| seen.insert(*id))
                    .map(str::to_owned)
                    .collect();
                total = all.len();
                if history.is_some() && window > 0 {
                    let mut range = super::thread::host_window(
                        &all,
                        prior.map(|previous| super::thread::WindowPrior {
                            ids: previous.ids(),
                            start: previous.start,
                            total: previous.total,
                            at_tail: previous.newer() == 0,
                        }),
                        window,
                        prior.map_or(0, |previous| older.saturating_sub(previous.older_moves)),
                        prior.map_or(0, |previous| newer.saturating_sub(previous.newer_moves)),
                        following,
                        dom.near_top(),
                    );
                    if let Some(target) = target.as_ref() {
                        match super::thread::requested_window(
                            &all,
                            window,
                            target,
                            target_applied.as_ref(),
                        ) {
                            Ok(Some(target_range)) => {
                                range = target_range;
                                target_applied = Some(target.clone());
                                reveal_target = Some(target.clone());
                            }
                            Ok(None) => {}
                            Err(error) => target_error = Some(error),
                        }
                    }
                    start = range.start;
                    let after = total - range.end;
                    let ids = all.into_iter().skip(start).take(range.len()).collect();
                    FilEtat::Lignes {
                        ids,
                        hidden: start,
                        newer: after,
                    }
                } else {
                    if target.is_some() {
                        target_error =
                            Some(super::message_target::MessageTargetError::UnpagedThread);
                    }
                    // A host without a cursor keeps the original expanding local page.
                    start = super::thread::local_start(
                        &all,
                        prior.and_then(|previous| previous.ids().first().map(String::as_str)),
                        window,
                        prior.map_or(0, |previous| pages.saturating_sub(previous.opened)),
                    );
                    let ids = all.into_iter().skip(start).collect();
                    FilEtat::Lignes {
                        ids,
                        hidden: start,
                        newer: 0,
                    }
                }
            }
            Reading::Empty => FilEtat::Vide,
            Reading::Loading => FilEtat::Chargement,
            Reading::Failed(why) => FilEtat::Echec(why.to_owned()),
            Reading::Denied(why) => FilEtat::Refuse(why.to_owned()),
            Reading::Unknown => FilEtat::Inconnu,
        };
        let next = FilFenetre {
            scope,
            opened: pages,
            older_moves: older,
            newer_moves: newer,
            start,
            total,
            state,
            history,
            target,
            target_applied,
            target_error,
            reveal_target,
        };
        if let Some(previous) = previous {
            dom.before_change(
                previous.scope != next.scope || next.reveal_target.is_some(),
                previous.start != next.start || previous.ids().first() != next.ids().first(),
                window > 0
                    && next.reveal_target.is_none()
                    && next.history.is_some()
                    && previous.scope == next.scope
                    && previous.newer() == 0
                    && next.newer() == 0
                    && next.total > previous.total
                    && following,
            );
        }
        next
    });

    Effect::new(move |_| {
        fenetre_ouverte.with(|frame| {
            loaded_older.set(frame.history.is_some() && frame.hidden() > 0);
            dom.update(
                frame.has_more() && frame.ready(),
                frame.hidden() == 0 && frame.loading(),
                frame.hidden() == 0 && frame.error().is_some(),
                frame.newer() > 0,
            )
        });
        dom.restore();
        fenetre_ouverte.with(|frame| dom.target(frame.target.clone(), frame.reveal_target.clone()));
    });
    let bubble_entity = entity.clone();
    let tile = move || {
        let frame = fenetre_ouverte.get();
        if frame.ready() {
            return ().into_any();
        }
        match frame.state {
            FilEtat::Lignes { .. } => ().into_any(),
            FilEtat::Vide => empty_tile(ctx, &entity, text::NOTHING),
            FilEtat::Chargement => loading_tile(),
            FilEtat::Echec(why) => failed_tile(ctx, &entity, &why),
            FilEtat::Refuse(why) => denied_tile(ctx, &entity, &why),
            FilEtat::Inconnu => missing_tile(&entity),
        }
    };
    view! {
        {tile}
        <div class=class::CHAT node_ref=root
            data-message-target-state=move || fenetre_ouverte.with(FilFenetre::target_state)
            hidden=move || !fenetre_ouverte.with(FilFenetre::ready)
            aria-busy=move || fenetre_ouverte.with(|frame| frame.loading().to_string())>
            <div class=class::THREAD_OLDER hidden=move || !fenetre_ouverte.with(FilFenetre::show_older)>
                <button class=class::OLDER
                    disabled=move || !fenetre_ouverte.with(FilFenetre::can_request)
                    on:click=move |_| {
                        if fenetre_ouverte.with_untracked(FilFenetre::can_request) { request.run(()); }
                    }>{move || fenetre_ouverte.with(FilFenetre::older_label)}</button>
                <p class=class::THREAD_ERROR role="status" aria-live="polite"
                    hidden=move || fenetre_ouverte.with(|frame| frame.error().is_none())>
                    {move || fenetre_ouverte.with(FilFenetre::error)}
                </p>
            </div>
            <div class=class::CHAT_LOG>
                <For
                    each=move || fenetre_ouverte.with(|frame| frame.ids().iter()
                        .map(|id| (frame.scope.clone(), id.clone())).collect::<Vec<_>>())
                    key=|(scope, id)| (scope.clone(), id.clone())
                    children=move |(_, id)| {
                        let bubble = bubble_ligne(ctx, bubble_entity.clone(), id.clone(), champs.clone(), markdown);
                        view! { <div class=class::THREAD_ROW data-vw-message-id=id.clone()
                            data-message-id=id tabindex="-1">{bubble}</div> }
                    }
                />
            </div>
            <div class=class::THREAD_OLDER hidden=move || fenetre_ouverte.with(|frame| frame.newer() == 0)>
                <button class=class::OLDER
                    on:click=move |_| {
                        if fenetre_ouverte.with_untracked(|frame| frame.newer() > 0) {
                            request_newer.run(());
                        }
                    }>{text::NEWER}</button>
            </div>
        </div>
    }.into_any()
}

/// Le fil d'une fenêtre : combien de messages restent cachés en haut. Une fenêtre de `0`
/// (ou plus grande que le fil) ne cache rien.
///
/// Pure, et publique, parce que c'est la règle qui compte — élargir la fenêtre ne doit
/// jamais perdre un message déjà affiché — et qu'une règle se mesure sans DOM.
pub fn thread_hidden(total: usize, window: usize) -> usize {
    total.saturating_sub(window)
}

/// Les deux indices d'une fenêtre de fil : `(cachés, dessinés)`. Le fil se lit par le bas :
/// les messages dessinés sont les DERNIERS, et la fenêtre ne fait que grandir vers le haut.
pub fn thread_window(total: usize, window: usize) -> (usize, usize) {
    let hidden = thread_hidden(total, window);
    (hidden, total - hidden)
}

/// Un message prêt à dessiner : ce que la ligne porte, déjà trié. `PartialEq` est ce qui
/// permet au `Memo` d'une bulle de ne pas redessiner quand une AUTRE ligne change.
#[derive(Clone, Debug, PartialEq)]
struct RowView {
    role: String,
    state: String,
    author: Option<String>,
    text: String,
    markdown: bool,
    entries: Vec<StepEntry>,
    /// Le chemin relatif d'une page du module à monter sous le texte, lu dans la ligne.
    representation: Option<String>,
    presentations: Vec<super::presentation::HistoricalCard>,
    /// L'horodatage d'envoi (ISO), lu dans la ligne ; `None` s'il est absent ou blanc.
    horodatage: Option<String>,
    /// La durée de génération, en millisecondes ; `0` quand la ligne n'en porte pas.
    duree_ms: i64,
    debit: Option<(String, String)>,
    /// Le numéro de tour, lu dans le journal ; `None` quand il n'en porte aucun.
    tour: Option<u32>,
    /// Un encart posé par l'hôte sous le texte ([`MESSAGE_ANNEXE_FIELD`]).
    annexe: Option<Annexe>,
    /// Des mentions courtes posées par l'hôte dans le pied ([`MESSAGE_META_FIELD`]).
    meta: Vec<String>,
}

/// Un encart d'hôte, sous le texte d'une bulle : un titre, une précision, des lignes de
/// TEXTE (jamais du markdown, jamais du HTML) et un ton. Il ne porte aucune action : ce
/// qu'on peut faire d'un encart vit chez l'hôte, pas dans une donnée de ligne.
#[derive(Clone, Debug, PartialEq)]
pub struct Annexe {
    pub titre: String,
    pub detail: Option<String>,
    pub lignes: Vec<String>,
    /// `neutre` (défaut), `attention` ou `marque` (une mention seule, sans cadre).
    pub ton: &'static str,
}

/// Bornes de lecture : un encart reste une note de bas de bulle, pas un second message.
const ANNEXE_LIGNES_MAX: usize = 24;
const ANNEXE_TEXTE_MAX: usize = 2_000;
const META_MAX: usize = 6;
const META_TEXTE_MAX: usize = 80;

fn texte_borne(value: Option<&Value>, max: usize) -> Option<String> {
    let texte = value?.as_str()?.trim();
    if texte.is_empty() {
        return None;
    }
    Some(match texte.char_indices().nth(max) {
        Some((fin, _)) => format!("{}…", &texte[..fin]),
        None => texte.to_owned(),
    })
}

/// L'encart d'une ligne : un objet avec au moins un `titre` non blanc. Tout le reste est
/// facultatif ; une forme inattendue ne dessine rien plutôt que de deviner.
pub fn annexe_de(value: Option<&Value>) -> Option<Annexe> {
    let objet = value?.as_object()?;
    let titre = texte_borne(objet.get("titre"), ANNEXE_TEXTE_MAX)?;
    let detail = texte_borne(objet.get("detail"), ANNEXE_TEXTE_MAX);
    let lignes = objet
        .get("lignes")
        .and_then(Value::as_array)
        .map(|lignes| {
            lignes
                .iter()
                .filter_map(|ligne| texte_borne(Some(ligne), ANNEXE_TEXTE_MAX))
                .take(ANNEXE_LIGNES_MAX)
                .collect()
        })
        .unwrap_or_default();
    let ton = match objet.get("ton").and_then(Value::as_str) {
        Some("attention") => "attention",
        Some("marque") => "marque",
        _ => "neutre",
    };
    Some(Annexe {
        titre,
        detail,
        lignes,
        ton,
    })
}

/// Les mentions du pied : une liste de textes courts, bornée.
pub fn meta_de(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| texte_borne(Some(item), META_TEXTE_MAX))
                .take(META_MAX)
                .collect()
        })
        .unwrap_or_default()
}

/// Optional generation rate placed on a message row by the host for display only.
pub const MESSAGE_DEBIT_FIELD: &str = "_message_debit";
/// Optional host insert drawn under a bubble's text: `{titre, detail?, lignes?, ton?}`.
/// Plain text only, display only, no action.
pub const MESSAGE_ANNEXE_FIELD: &str = "_message_annexe";
/// Optional short host mentions drawn in a bubble's foot: `["…", …]`. Display only.
pub const MESSAGE_META_FIELD: &str = "_message_meta";

/// Ce qu'une ligne devient quand on la dessine seule : elle ne lit QUE sa ligne (par `id`),
/// pas le feed. C'est la frontière qui permet à une bulle de changer sans redessiner les
/// autres : le `Memo` qui l'appelle ne rend une valeur nouvelle que si CETTE ligne a changé.
fn ligne_en_bulle(
    snapshot: &Snapshot,
    entity: &str,
    id: &str,
    champs: &ChampsBulle,
    markdown: bool,
) -> Option<RowView> {
    let row = snapshot.row(entity, id)?;
    let text = contenu_de_bulle(data::value_of(row, &champs.content));
    let who = champs
        .author
        .as_deref()
        .and_then(|field| match data::value_of(row, field) {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(value) => Some(data::display(Some(value))),
        });
    let role_value = champs
        .role
        .as_deref()
        .map(|field| data::value_of(row, field))
        .and_then(|value| value.and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    let state_value = champs
        .state
        .as_deref()
        .map(|field| data::value_of(row, field))
        .and_then(|value| value.and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    let journal = champs
        .steps
        .as_deref()
        .and_then(|field| data::value_of(row, field));
    let entries = journal.map(step_entries).unwrap_or_default();
    // Le numéro de tour vit dans le journal (l'Atelier l'écrit sur chaque `dit`) : il n'y a
    // pas de champ `tour` déclaré sur la ligne. Une ligne sans `dit` n'a donc pas de tour.
    let tour = journal.and_then(tour_de_journal);
    // L'horodatage d'envoi : une chaîne non blanche ; absent, nul ou blanc, on n'invente pas.
    let horodatage = champs
        .horodatage
        .as_deref()
        .and_then(|field| data::value_of(row, field))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|iso| !iso.is_empty())
        .map(str::to_owned);
    // La durée de génération : un entier positif. L'Atelier l'écrit en chaîne ; un champ
    // absent, nul, négatif ou illisible ne donne aucune durée.
    let duree_ms = champs
        .duree
        .as_deref()
        .and_then(|field| data::value_of(row, field))
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        })
        .filter(|ms| *ms > 0)
        .unwrap_or(0);
    // Un chemin vide ou blanc ne désigne aucune page : rien à monter.
    let representation = champs
        .representation
        .as_deref()
        .and_then(|field| data::value_of(row, field)?.as_str())
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_owned);
    let presentations = super::presentation::cards(
        champs
            .presentations
            .as_deref()
            .and_then(|field| data::value_of(row, field)),
    );
    let debit = row.get(MESSAGE_DEBIT_FIELD).and_then(|debit| {
        let label = debit.get("label")?.as_str()?.trim();
        let title = debit.get("title")?.as_str()?;
        (!label.is_empty()).then(|| (label.to_owned(), title.to_owned()))
    });
    Some(RowView {
        role: role_value,
        state: state_value,
        author: who,
        text,
        markdown,
        entries,
        representation,
        presentations,
        horodatage,
        duree_ms,
        debit,
        tour,
        annexe: annexe_de(row.get(MESSAGE_ANNEXE_FIELD)),
        meta: meta_de(row.get(MESSAGE_META_FIELD)),
    })
}

/// Le texte d'une bulle, tel que la ligne le porte : un contenu absent, nul ou vide reste
/// VIDE.
///
/// `data::display` rend « — » pour une valeur absente, et c'est juste dans une cellule de
/// table (« je ne sais pas » plutôt qu'un trou). Dans un fil, c'est faux : la bulle d'un tour
/// qui vient de s'ouvrir n'a encore rien reçu, et elle s'affichait comme un tiret seul sous
/// le message de la personne — pendant toute l'attente d'un moteur qui ne répond pas (mesuré
/// dans Chrome : `<p>—</p>`, 120 s durant).
fn contenu_de_bulle(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(texte)) => texte.clone(),
        Some(autre) => data::display(Some(autre)),
    }
}

/// Une bulle a-t-elle quelque chose à montrer ? Ni auteur, ni texte, ni journal : elle ne
/// se dessine pas. Un cadre vide dans un fil ne dit rien, et l'activité d'un tour en cours
/// se lit dans l'indicateur que le module pose sous le fil, pas dans une bulle creuse.
fn bulle_vide(row: &RowView) -> bool {
    row.author.is_none()
        && row.entries.is_empty()
        && row.text.trim().is_empty()
        && row.representation.is_none()
        && row.presentations.is_empty()
        && row.annexe.is_none()
}

/// Une entrée du journal d'une bulle.
#[derive(Clone, Debug, PartialEq)]
pub enum StepEntry {
    /// Un appel d'outil : son nom, son état, son résumé, ses durées.
    Tool {
        name: String,
        state: String,
        resume: String,
        /// Le temps d'EXÉCUTION de l'outil.
        ms: i64,
        /// Le temps que le modèle a mis à ÉCRIRE l'appel (`redaction_ms`), quand l'hôte l'a
        /// mesuré ; zéro sinon. Un appel exécuté en 64 ms a pu mettre 45 s à s'écrire.
        draft_ms: i64,
    },
    /// Ce que le modèle a écrit pendant le tour.
    Said(String),
    /// Un avis posé par l'hôte pendant le tour.
    Noted(String),
    /// La parole utilisateur intégrée à la reprise du tour.
    Intervention(String),
}

/// Les entrées d'un champ de journal : une liste d'objets, ou son texte JSON.
///
/// Un champ vide, un texte qui n'est pas du JSON, un objet sans nom d'outil : rien n'est
/// dessiné. Le rendu d'un journal n'est pas l'endroit où deviner.
pub fn step_entries(value: &Value) -> Vec<StepEntry> {
    let parsed;
    let list = match value {
        Value::Array(items) => items,
        Value::String(raw) if raw.trim_start().starts_with('[') => {
            match serde_json::from_str::<Value>(raw) {
                Ok(Value::Array(items)) => {
                    parsed = items;
                    &parsed
                }
                _ => return Vec::new(),
            }
        }
        _ => return Vec::new(),
    };
    list.iter()
        .filter_map(|event| {
            // Deux écritures pour la même chose, et les deux se lisent : la forme `genre` de
            // l'Atelier (`{"genre":"dit","texte":"…"}`) et la forme courte (`{"dit":"…"}`),
            // qui est celle qu'un module écrira naturellement.
            match event.get("genre").and_then(Value::as_str) {
                Some("dit") => {
                    return field_text(event, &["texte", "text", "dit"]).map(StepEntry::Said);
                }
                Some("avis") => {
                    return field_text(event, &["texte", "text", "avis"]).map(StepEntry::Noted);
                }
                Some("intervention") => {
                    return field_text(event, &["texte"]).map(StepEntry::Intervention);
                }
                _ => {}
            }
            if let Some(said) = field_text(event, &["dit"]) {
                return Some(StepEntry::Said(said));
            }
            if let Some(note) = field_text(event, &["avis"]) {
                return Some(StepEntry::Noted(note));
            }
            let name = field_text(event, &["outil", "tool", "name", "nom"])?;
            let vrai = |cle: &str| event.get(cle) == Some(&Value::Bool(true));
            let state = if vrai("en_redaction") {
                text::STEP_DRAFTING.to_owned()
            } else if vrai("en_cours") {
                "en cours".to_owned()
            } else if vrai("refus") {
                "refusé".to_owned()
            } else if vrai("echec") {
                "échec".to_owned()
            } else if vrai("sans_effet") {
                "sans effet".to_owned()
            } else {
                field_text(event, &["etat", "state", "status"]).unwrap_or_else(|| "fait".into())
            };
            Some(StepEntry::Tool {
                name,
                state,
                resume: field_text(event, &["resume", "result", "resultat", "detail"])
                    .unwrap_or_default(),
                ms: event.get("ms").and_then(Value::as_i64).unwrap_or(0),
                draft_ms: event
                    .get("redaction_ms")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0),
            })
        })
        .collect()
}

/// Le premier de `names` dont la valeur est une chaîne non vide.
fn field_text(value: &Value, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        value
            .get(*name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    })
}

/// Le numéro de tour d'un journal : le plus grand `tour` porté par une phrase (`dit`).
/// L'Atelier l'écrit sur chaque `dit` (à partir de 1) ; il n'y a PAS de champ `tour` déclaré
/// sur la ligne du message. `None` quand le journal n'en porte aucun — on ne l'invente pas.
fn tour_de_journal(value: &Value) -> Option<u32> {
    let list = match value {
        Value::Array(items) => items,
        Value::String(raw) if raw.trim_start().starts_with('[') => {
            return serde_json::from_str::<Value>(raw)
                .ok()
                .and_then(|parsed| tour_de_journal(&parsed));
        }
        _ => return None,
    };
    list.iter()
        .filter(|event| {
            event.get("genre").and_then(Value::as_str) == Some("dit") || event.get("dit").is_some()
        })
        .filter_map(|event| event.get("tour").and_then(Value::as_u64))
        .map(|tour| tour as u32)
        .max()
}

/// The classes of one bubble, from its role and its state. A module message is neither the
/// person nor the agent; a message still being written is not a finished answer; a refused
/// one says so.
fn bubble_class(role: &str, state: &str) -> String {
    let mut classes = vec![class::MESSAGE];
    match role {
        "utilisateur" | "user" | "personne" => classes.push(class::MESSAGE_USER),
        "module" => classes.push(class::MESSAGE_MODULE),
        _ => {}
    }
    if state == "en_cours" || state == "running" || state == "live" {
        classes.push(class::MESSAGE_LIVE);
    }
    classes.join(" ")
}

/// La classe du CADRE d'une ligne du fil : le cadre et son pied tiennent ensemble. Le
/// message de la personne se borne à 92 %, à droite ; les autres occupent toute la largeur.
fn bubble_wrap_class(role: &str) -> String {
    let mut classes = vec![class::MESSAGE_WRAP];
    if matches!(role, "utilisateur" | "user" | "personne") {
        classes.push(class::MESSAGE_WRAP_USER);
    }
    classes.join(" ")
}

/// La prose d'une bulle, hors étapes : `None` quand le journal porte déjà le texte.
///
/// Le journal d'une bulle range, dans l'ordre, ce que le modèle a dit (`dit`) et les
/// appels d'outil. Quand il contient au moins une phrase, le champ `contenu` en est la
/// copie fondue : le rendre en plus ferait apparaître le texte deux fois, et les outils
/// seraient groupés après tout le texte au lieu de s'intercaler entre les phrases.
fn prose_de_bulle(texte: &str, entrees: &[StepEntry]) -> Option<String> {
    let le_journal_porte_le_texte = entrees.iter().any(|e| matches!(e, StepEntry::Said(_)));
    if le_journal_porte_le_texte || texte.trim().is_empty() {
        None
    } else {
        Some(texte.to_string())
    }
}

/// Une durée courte, lisible d'un coup d'œil : « 12 ms », « 1,2 s », « 45 s ».
fn duree_lisible(ms: i64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 10_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{} s", ms / 1000)
    }
}

/// Le nombre de jours écoulés depuis l'époque pour une date civile (algorithme
/// `civil_from_days` de Howard Hinnant, inverse de celui de l'hôte). Sert à lire un
/// horodatage ISO sans dépendance d'horloge, donc mesurable sur l'hôte.
fn jours_depuis_civil(annee: i64, mois: i64, jour: i64) -> i64 {
    let annee = if mois <= 2 { annee - 1 } else { annee };
    let ere = annee.div_euclid(400);
    let aoe = annee.rem_euclid(400);
    let mois_decal = if mois > 2 { mois - 3 } else { mois + 9 };
    let jours_du_mois = (153 * mois_decal + 2) / 5 + jour - 1;
    let jours_de_l_annee = aoe * 365 + aoe / 4 - aoe / 100 + jours_du_mois;
    jours_de_l_annee + ere * 146_097 - 719_468
}

/// Millisecondes depuis l'époque pour un horodatage `YYYY-MM-DDTHH:MM:SS[.sss]Z` — la forme
/// que l'hôte écrit. `None` quand la chaîne n'a pas cette forme ou porte un champ hors
/// bornes : on ne devine pas une heure.
fn horodatage_ms(iso: &str) -> Option<f64> {
    let (date, temps) = iso.split_once('T')?;
    let d: Vec<i64> = date
        .split('-')
        .map(|part| part.parse::<i64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if d.len() != 3 {
        return None;
    }
    let (annee, mois, jour) = (d[0], d[1], d[2]);
    if !(1..=12).contains(&mois) || !(1..=31).contains(&jour) {
        return None;
    }
    let temps = temps.strip_suffix('Z').unwrap_or(temps);
    let mut morceaux = temps.splitn(2, '.');
    let horloge = morceaux.next().unwrap_or_default();
    let fraction = morceaux.next();
    let c: Vec<i64> = horloge
        .split(':')
        .map(|part| part.parse::<i64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if c.len() != 3 {
        return None;
    }
    let (heure, minute, seconde) = (c[0], c[1], c[2]);
    if !(0..=23).contains(&heure) || !(0..=59).contains(&minute) || !(0..=59).contains(&seconde) {
        return None;
    }
    let millis = match fraction {
        Some(chiffres) if !chiffres.is_empty() => {
            // Trois chiffres au plus : une fraction plus longue se tronque à la milliseconde.
            let chiffres: String = chiffres
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .take(3)
                .collect();
            let mut millis = if chiffres.is_empty() {
                0
            } else {
                chiffres.parse::<i64>().ok()?
            };
            for _ in chiffres.len()..3 {
                millis *= 10;
            }
            millis
        }
        _ => 0,
    };
    let jours_ms = jours_depuis_civil(annee, mois, jour) as f64 * 86_400_000.0;
    let jour_ms = heure as f64 * 3_600_000.0
        + minute as f64 * 60_000.0
        + seconde as f64 * 1000.0
        + millis as f64;
    Some(jours_ms + jour_ms)
}

/// La date-heure absolue d'un horodatage ISO, pour l'infobulle : `2026-12-02 00:49`. C'est
/// la partie `AAAA-MM-JJ HH:MM` de la chaîne, pas un calcul de calendrier.
fn horodatage_absolu(iso: &str) -> String {
    let mut base: String = iso.chars().take(16).collect();
    if let Some(pos) = base.find('T') {
        base.replace_range(pos..pos + 1, " ");
    }
    base
}

/// Le libellé relatif d'un horodatage, à `now_ms` : « à l'instant » sous une minute,
/// « il y a N min » sous une heure, « il y a N h » sous un jour, puis la date-heure absolue.
/// Pure : « maintenant » est un paramètre, et un horodatage illisible ne dit rien.
fn heure_relative(horodatage: &str, now_ms: f64) -> String {
    let Some(envoye) = horodatage_ms(horodatage) else {
        return String::new();
    };
    let secondes = ((now_ms - envoye).max(0.0) / 1000.0) as i64;
    if secondes < 60 {
        text::MOMENT_AGO.to_owned()
    } else if secondes < 3_600 {
        format!("{} {} {}", text::AGO, secondes / 60, text::MINUTES)
    } else if secondes < 86_400 {
        format!("{} {} {}", text::AGO, secondes / 3_600, text::HOURS)
    } else {
        horodatage_absolu(horodatage)
    }
}

/// Ce qu'une bulle dessine, entrée par entrée. Les textes gardent leur place et les
/// appels d'outil CONSECUTIFS se replient en UN groupe. L'ordre chronologique du journal
/// est conservé : une phrase entre deux outils coupe le groupe.
#[derive(Clone, Debug, PartialEq)]
enum Segment {
    Said(String),
    Noted(String),
    Intervention(String),
    Tools(Vec<StepEntry>),
}

/// Découpe les entrées d'une bulle en segments : les outils qui se suivent forment un
/// groupe, une phrase ou un avis reste à sa place.
fn segmente(entries: &[StepEntry]) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut outils: Vec<StepEntry> = Vec::new();
    for entry in entries {
        if matches!(entry, StepEntry::Tool { .. }) {
            outils.push(entry.clone());
            continue;
        }
        if !outils.is_empty() {
            segments.push(Segment::Tools(std::mem::take(&mut outils)));
        }
        segments.push(match entry {
            StepEntry::Said(texte) => Segment::Said(texte.clone()),
            StepEntry::Noted(texte) => Segment::Noted(texte.clone()),
            StepEntry::Intervention(texte) => Segment::Intervention(texte.clone()),
            StepEntry::Tool { .. } => unreachable!("déjà filtré"),
        });
    }
    if !outils.is_empty() {
        segments.push(Segment::Tools(outils));
    }
    segments
}

/// L'issue d'une étape d'outil, lue de l'état qu'elle écrit — en français (le journal de
/// l'Atelier : « fait », « en cours », « refusé », « échec ») comme en anglais.
///
/// C'est elle qui décide de ce qui se VOIT : la pastille, la couleur, le mot. Avant, seuls
/// les mots anglais étaient reconnus et tout état français tombait dans « neutre » : un
/// outil refusé avait la même pastille grise qu'un outil réussi (mesuré dans Chrome :
/// `badge muted` sur « fait », « refusé », « échec » et « en cours »).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// L'outil a rendu son résultat.
    Done,
    /// Le modèle ÉCRIT encore l'appel : l'outil n'a pas commencé.
    Drafting,
    /// L'outil tourne : aucun résultat reçu.
    Running,
    /// L'outil a échoué.
    Failed,
    /// L'outil a été refusé (garde, validation, consentement).
    Refused,
    /// L'outil attend son tour.
    Waiting,
    /// L'outil a rendu, sans rien changer.
    NoEffect,
    /// La personne a arrêté l'outil avant sa réponse. Ce n'est ni une réussite ni une erreur.
    Stopped,
    /// Un état que le rendu ne connaît pas : il s'écrit tel quel, sans couleur.
    Other,
}

impl StepKind {
    /// L'issue d'un état écrit.
    pub fn of(state: &str) -> Self {
        match state.trim().to_lowercase().as_str() {
            "fait" | "ok" | "done" | "success" | "succeeded" | "completed" | "terminé"
            | "termine" => Self::Done,
            "en rédaction" | "en redaction" | "en_redaction" | "drafting" | "writing" => {
                Self::Drafting
            }
            "en cours" | "en_cours" | "running" | "in_progress" | "active" => Self::Running,
            "échec" | "echec" | "erreur" | "error" | "failed" | "failure" => Self::Failed,
            "refusé" | "refuse" | "refus" | "refused" | "denied" => Self::Refused,
            "en attente" | "en_attente" | "waiting" | "pending" | "queued" => Self::Waiting,
            "sans effet" | "sans_effet" | "unchanged" => Self::NoEffect,
            "arrêté" | "arrete" | "annulé" | "annule" | "stopped" | "cancelled" | "canceled" => {
                Self::Stopped
            }
            _ => Self::Other,
        }
    }

    /// La valeur de l'attribut `data-etat` : ce que la feuille de style lit.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Done => "fait",
            Self::Drafting => "redaction",
            Self::Running => "en-cours",
            Self::Failed => "echec",
            Self::Refused => "refuse",
            Self::Waiting => "attente",
            Self::NoEffect => "sans-effet",
            Self::Stopped => "arrete",
            Self::Other => "autre",
        }
    }

    /// Une étape qui n'a pas abouti : échec ou refus.
    fn en_erreur(self) -> bool {
        matches!(self, Self::Failed | Self::Refused)
    }

    /// Une étape sans résultat encore : l'appel s'écrit, ou l'outil tourne.
    fn ouverte(self) -> bool {
        matches!(self, Self::Drafting | Self::Running)
    }
}

/// Les issues des outils d'un groupe, dans l'ordre.
fn issues(tools: &[StepEntry]) -> Vec<StepKind> {
    tools
        .iter()
        .filter_map(|entry| match entry {
            StepEntry::Tool { state, .. } => Some(StepKind::of(state)),
            _ => None,
        })
        .collect()
}

/// L'issue d'un GROUPE : il tourne tant qu'un de ses outils tourne ; sinon il passe en
/// erreur quand la MAJORITÉ des outils a échoué ou a été refusée (strictement plus de la
/// moitié) ; sinon il est fait. Un seul outil en échec sur six ne fait plus basculer le
/// cartouche au rouge : l'anneau et le décompte disent le détail.
fn tool_group_kind(tools: &[StepEntry]) -> StepKind {
    let issues = issues(tools);
    let total = issues.len();
    if issues.contains(&StepKind::Running) {
        StepKind::Running
    } else if issues.contains(&StepKind::Drafting) {
        StepKind::Drafting
    } else if issues.iter().filter(|issue| issue.en_erreur()).count() * 2 > total {
        StepKind::Failed
    } else if issues.contains(&StepKind::Stopped) {
        StepKind::Stopped
    } else {
        StepKind::Done
    }
}

/// La catégorie d'un arc de l'anneau : les couleurs des pastilles des étapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RingEtat {
    /// L'outil a abouti (ou n'a rien changé) : vert.
    Fait,
    /// L'outil tourne : bleu.
    EnCours,
    /// L'outil a échoué ou a été refusé : rouge.
    Echec,
    /// La personne a arrêté l'outil : gris.
    Arrete,
}

impl RingEtat {
    fn of(kind: StepKind) -> Self {
        match kind {
            StepKind::Drafting | StepKind::Running => Self::EnCours,
            StepKind::Failed | StepKind::Refused => Self::Echec,
            StepKind::Stopped => Self::Arrete,
            _ => Self::Fait,
        }
    }

    /// La couleur d'un arc, lue dans les variables que la feuille utilise déjà pour les
    /// pastilles (`--vw-ok`, `--vw-info`, `--vw-danger`).
    fn couleur(self) -> &'static str {
        match self {
            Self::Fait => "var(--vw-ok, #2e9e5b)",
            Self::EnCours => "var(--vw-info, #2563eb)",
            Self::Echec => "var(--vw-danger, #d9534f)",
            Self::Arrete => "var(--vw-muted, #8a8a8a)",
        }
    }
}

/// La géométrie de l'anneau : pour chaque outil, `(rotation_deg, long_d_arc, etat)`. Chaque
/// outil occupe `1/n` du cercle ; un petit jour sépare deux arcs. Pure : la proportion se
/// mesure sans navigateur.
fn ring_arcs(tools: &[StepEntry]) -> Vec<(f64, f64, RingEtat)> {
    let issues = issues(tools);
    let n = issues.len();
    if n == 0 {
        return Vec::new();
    }
    let segment = 100.0 / n as f64;
    let jour = if n > 1 { 1.0 } else { 0.0 };
    let long = segment - jour;
    issues
        .iter()
        .enumerate()
        .map(|(i, issue)| {
            let rotation = i as f64 * 360.0 / n as f64;
            (rotation, long, RingEtat::of(*issue))
        })
        .collect()
}

/// Le nombre d'outils « réussis » pour l'annonce de l'anneau : fait ou sans effet.
fn ring_reussis(tools: &[StepEntry]) -> usize {
    issues(tools)
        .iter()
        .filter(|issue| matches!(issue, StepKind::Done | StepKind::NoEffect))
        .count()
}

/// L'annonce de l'anneau : « 4 outils sur 6 ont réussi », accordé en nombre.
fn ring_label(tools: &[StepEntry]) -> String {
    let reussis = ring_reussis(tools);
    let total = issues(tools).len();
    let mot = if reussis == 1 {
        text::TOOL_ONE
    } else {
        text::TOOL_MANY
    };
    let verbe = if reussis == 1 {
        text::RING_SUCCEEDED
    } else {
        text::RING_SUCCEEDED_MANY
    };
    format!("{reussis} {mot} {} {total} {verbe}", text::RING_OUT_OF)
}

/// L'anneau des outils d'un groupe : un `<svg>` dont chaque arc est un outil, coloré par son
/// issue. `None` quand il n'y a aucun outil. Le dessin est une fonction pure des états.
fn tool_ring_svg(tools: &[StepEntry]) -> Option<String> {
    let arcs = ring_arcs(tools);
    if arcs.is_empty() {
        return None;
    }
    let label = ring_label(tools);
    let mut svg = format!(
        r#"<svg class="vw-tools-ring" viewBox="0 0 20 20" role="img" aria-label="{label}">"#,
        label = label.replace('&', "&amp;").replace('"', "&quot;"),
    );
    svg.push_str(
        r#"<circle cx="10" cy="10" r="7" fill="none" stroke-width="3" stroke="var(--vw-line, rgba(0,0,0,.10))" pathLength="100"></circle>"#,
    );
    for (rotation, long, etat) in arcs {
        let dasharray = format!("{long} {}", 100.0 - long);
        let couleur = etat.couleur();
        svg.push_str(&format!(
            r#"<circle cx="10" cy="10" r="7" fill="none" stroke-width="3" pathLength="100" transform="rotate({rotation} 10 10)" stroke-dasharray="{dasharray}" stroke="{couleur}"></circle>"#,
        ));
    }
    svg.push_str("</svg>");
    Some(svg)
}

/// La tête d'un groupe d'outils : « 3 outils · lire, écrire, compiler ».
fn tool_group_head(tools: &[StepEntry]) -> String {
    let noms: Vec<&str> = tools
        .iter()
        .filter_map(|entry| match entry {
            StepEntry::Tool { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let mot = if noms.len() == 1 { "outil" } else { "outils" };
    format!("{} {mot} · {}", noms.len(), noms.join(", "))
}

/// La queue d'un groupe d'outils : ce qui s'est passé, et en combien de temps — « 158 ms »,
/// « en cours », « 2 en erreur · 26 ms ». `None` quand il n'y a rien à dire : des outils
/// faits dont le journal ne porte aucune durée.
///
/// La durée est la SOMME des durées que les étapes portent — écriture de l'appel
/// (`redaction_ms`) et exécution (`ms`) —, jamais une horloge du rendu : une étape sans durée
/// n'en ajoute pas, et rien n'est inventé.
fn tool_group_tail(tools: &[StepEntry]) -> Option<String> {
    let issues = issues(tools);
    let total_ms: i64 = tools
        .iter()
        .filter_map(|entry| match entry {
            StepEntry::Tool { ms, draft_ms, .. } => Some(*ms + *draft_ms),
            _ => None,
        })
        .sum();
    let mut parts: Vec<String> = Vec::new();
    let erreurs = issues.iter().filter(|issue| issue.en_erreur()).count();
    if erreurs > 0 {
        parts.push(format!("{erreurs} en erreur"));
    }
    if issues.contains(&StepKind::Stopped) {
        parts.push(text::STEP_STOPPED.to_owned());
    }
    if issues.contains(&StepKind::Running) {
        parts.push(text::STEP_RUNNING.to_owned());
    } else if issues.contains(&StepKind::Drafting) {
        parts.push(text::STEP_DRAFTING.to_owned());
    }
    if total_ms > 0 {
        parts.push(duree_lisible(total_ms));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Le libellé d'un groupe d'outils : « 3 outils · lire, écrire, compiler · 1,2 s ». Sans
/// durée, la ligne ne nomme que les outils.
fn tool_group_label(tools: &[StepEntry]) -> String {
    match tool_group_tail(tools) {
        Some(tail) => format!("{} · {tail}", tool_group_head(tools)),
        None => tool_group_head(tools),
    }
}

/// Le temps d'une étape d'outil : ce qui se lit, et le détail en infobulle.
///
/// Le temps affiché est le TOTAL, écriture de l'appel comprise : un outil rendu en 64 ms
/// après 45 s d'écriture a coûté 45 s, pas 64 ms. Quand l'écriture a été mesurée, les deux
/// parts sont nommées. Tant que l'étape est ouverte, seule l'écriture est connue : l'exécution
/// n'a pas de durée avant son résultat.
fn step_time(kind: StepKind, ms: i64, draft_ms: i64) -> Option<(String, String)> {
    let redaction = format!("{} {}", text::STEP_DRAFT_TIME, duree_lisible(draft_ms));
    if kind.ouverte() {
        return (draft_ms > 0).then(|| (redaction.clone(), redaction));
    }
    match (draft_ms > 0, ms > 0) {
        (false, false) => None,
        (false, true) => Some((duree_lisible(ms), String::new())),
        (true, _) => {
            let execution = format!("{} {}", text::STEP_RUN_TIME, duree_lisible(ms));
            let detail = format!("{redaction} · {execution}");
            Some((
                format!("{} ({detail})", duree_lisible(ms + draft_ms)),
                detail,
            ))
        }
    }
}

/// Une étape d'outil, sur une ligne : sa pastille, son nom, son état, SA durée ; son
/// résultat dessous. Le résultat n'est PAS déversé par défaut : il ne s'ouvre qu'à
/// l'intérieur d'un groupe.
///
/// La durée est celle que l'étape porte : voir [`step_time`]. Une étape dont le journal ne
/// dit rien n'en affiche pas : zéro ne se distingue pas d'« inconnu », et « 0 ms » serait
/// une invention.
fn tool_item(tool: StepEntry) -> AnyView {
    match tool {
        StepEntry::Tool {
            name,
            state,
            resume,
            ms,
            draft_ms,
        } => {
            let kind = StepKind::of(&state);
            let time = step_time(kind, ms, draft_ms).map(|(texte, detail)| {
                view! {
                    <span class=class::STEP_TIME title=detail>{texte}</span>
                }
            });
            let detail = (!resume.is_empty()).then(|| {
                // Un résultat JSON ne se lit pas : il se résume (« 3 champs : compile, enabled,
                // module — … »), et le brut reste en infobulle. Mesuré dans l'Atelier :
                // `{"compile":{"vfs":"indisponible…` en clair sous un outil.
                let short = resume_lisible(&resume);
                let brut: String = resume.chars().take(600).collect();
                view! { <span class=class::STEP_RESUME title=brut>{short}</span> }
            });
            view! {
                <li class=class::STEP data-etat=kind.slug()>
                    <span class=class::STEP_MARK aria-hidden="true"></span>
                    <span class=class::STEP_NAME>{name}</span>
                    <span class=class::STEP_STATE>{state}</span>
                    {time}
                    {detail}
                </li>
            }
            .into_any()
        }
        _ => ().into_any(),
    }
}

/// Le résumé lisible d'un résultat d'outil : un texte reste un texte (400 caractères au plus) ;
/// un objet JSON devient « N champs : a, b, c — premier texte » ; un tableau, « N éléments ».
pub fn resume_lisible(resume: &str) -> String {
    let brut = resume.trim();
    let json = brut
        .starts_with(['{', '['])
        .then(|| serde_json::from_str::<serde_json::Value>(brut).ok())
        .flatten();
    let texte = match json {
        Some(serde_json::Value::Object(map)) => {
            let cles: Vec<&str> = map.keys().map(String::as_str).take(6).collect();
            let apercu = map
                .values()
                .find_map(|v| v.as_str().filter(|t| !t.trim().is_empty()))
                .map(|t| t.trim().chars().take(80).collect::<String>());
            let mut ligne = format!(
                "{} champ{} : {}{}",
                map.len(),
                if map.len() > 1 { "s" } else { "" },
                cles.join(", "),
                if map.len() > cles.len() { ", …" } else { "" }
            );
            if let Some(apercu) = apercu {
                ligne.push_str(" — ");
                ligne.push_str(&apercu);
            }
            ligne
        }
        Some(serde_json::Value::Array(items)) => {
            format!(
                "{} élément{}",
                items.len(),
                if items.len() > 1 { "s" } else { "" }
            )
        }
        _ => brut.to_string(),
    };
    texte.chars().take(400).collect()
}

/// Un groupe d'outils : un CADRE, replié sur une ligne qui dit combien, lesquels, comment
/// ça s'est fini et en combien de temps ; déplié, une ligne par outil.
fn tool_group(tools: Vec<StepEntry>) -> AnyView {
    let kind = tool_group_kind(&tools);
    // La ligne entière en infobulle : les noms se replient sur deux lignes au plus, et
    // au-delà ils restent lisibles ici.
    let label = tool_group_label(&tools);
    let head = tool_group_head(&tools);
    let tail = tool_group_tail(&tools).map(|tail| {
        // Le séparateur vit dans le texte : la ligne se lit « 3 outils · noms · durée »
        // d'un seul tenant, y compris pour un lecteur d'écran.
        view! { <span class=class::STEP_TIME>{format!("· {tail}")}</span> }
    });
    // L'anneau remplace la pastille unique du cartouche : chaque arc est un outil, donc un
    // seul échec ne masque plus les succès. Calculé AVANT `into_iter` (qui consomme `tools`).
    let marque = tool_ring_svg(&tools).map(|svg| {
        // Un `span` nu, pas la pastille : l'anneau se colore lui-même, la pastille reste
        // réservée à la ligne de chaque outil.
        view! { <span aria-hidden="true" inner_html=svg></span> }
    });
    let details = tools.into_iter().map(tool_item).collect_view();
    view! {
        <li class=class::STEP_GROUP data-etat=kind.slug()>
            <details>
                <summary class=class::STEP_GROUP_SUMMARY title=label>
                    {marque}
                    <span class=class::STEP_NAME>{head}</span>
                    {tail}
                </summary>
                <ol class=class::STEPS>{details}</ol>
            </details>
        </li>
    }
    .into_any()
}

/// One bubble: author, prose, tool steps.
fn bubble(ctx: Ctx, row: RowView) -> AnyView {
    if bulle_vide(&row) {
        return ().into_any();
    }
    let RowView {
        role,
        state,
        author,
        text,
        markdown: as_markdown,
        entries,
        representation,
        presentations,
        horodatage,
        duree_ms,
        debit,
        tour,
        annexe,
        meta,
    } = row;
    let markdown_link_host = use_context::<super::MarkdownLinkHost>();
    let class_name = bubble_class(&role, &state);
    let wrap_class = bubble_wrap_class(&role);
    let prose = prose_de_bulle(&text, &entries).map(|texte| {
        if as_markdown {
            view! { <div class=class::MESSAGE_BODY
            on:click:capture=move |event| super::markdown_click(markdown_link_host, event)
            inner_html=markdown::markdown(&texte)></div> }
            .into_any()
        } else {
            view! { <p class=class::MESSAGE_BODY>{texte}</p> }.into_any()
        }
    });
    // Le geste qui avait disparu : copier le texte d'une bulle. Il porte le TEXTE (le
    // markdown source), pas le HTML rendu — c'est ce qu'on veut coller ailleurs. Il n'est
    // dessiné que s'il y a quelque chose à copier : un bouton sur une bulle vide ne fait
    // rien et se demande pourquoi il est là.
    let a_copier = !text.trim().is_empty();
    let pour_copie = text.clone();
    let copie = RwSignal::new(false);
    let bouton_copie = a_copier.then(|| {
        view! {
            <button class=class::COPY title=text::COPY aria-label=text::COPY
                on:click=move |_| {
                    copie::copier(&pour_copie);
                    copie.set(true);
                    copie::oublier_apres(copie);
                }>
                {move || if copie.get() { text::COPIED } else { text::COPY }}
            </button>
        }
        .into_any()
    });
    // La page du module, sous le texte : le même nœud `html` que partout, donc le même garde
    // de chemin et le même hôte. Sans chemin, rien n'est monté.
    let page = representation.map(|path| super::html::render_html(ctx, &path, None, &[]));
    let historical = super::presentation::render(presentations);
    let steps = (!entries.is_empty()).then(|| {
        // Les outils CONSECUTIFS se replient en UNE ligne ; une phrase les coupe, comme
        // dans le journal. Le résultat brut d'un outil n'est pas déversé par défaut : il
        // s'ouvre dans le groupe, sur demande.
        let items = segmente(&entries)
            .into_iter()
            .map(|segment| match segment {
                Segment::Said(said) => view! {
                    <li class=class::MESSAGE_BODY
                        on:click:capture=move |event| super::markdown_click(markdown_link_host, event)
                        inner_html=markdown::markdown(&said)></li>
                }
                .into_any(),
                Segment::Noted(note) => view! {
                    <li class=class::STEP role="status">{note}</li>
                }
                .into_any(),
                Segment::Intervention(intervention) => view! {
                    <li class=class::MESSAGE_INTERVENTION>
                        <span class=class::MESSAGE_META>{text::INTERVENTION}</span>
                        <div class=class::MESSAGE_BODY>{intervention}</div>
                    </li>
                }
                .into_any(),
                Segment::Tools(tools) => tool_group(tools),
            })
            .collect_view();
        view! { <ol class=class::STEPS>{items}</ol> }.into_any()
    });
    // Le pied, sous le cadre et hors de sa couleur : l'heure d'envoi en relatif (l'absolu
    // reste en infobulle), le numéro de tour s'il a été lu dans le journal, la durée de
    // génération et le débit, si la ligne les porte, puis le bouton « copier ». Une
    // valeur absente ne se dessine pas.
    let encart = annexe.map(
        |Annexe {
             titre,
             detail,
             lignes,
             ton,
         }| {
            let etiquette = titre.clone();
            let lignes = (!lignes.is_empty()).then(|| {
                view! {
                    <ul class=class::MESSAGE_ANNEXE_LINES>
                        {lignes.into_iter().map(|ligne| view! { <li>{ligne}</li> }).collect_view()}
                    </ul>
                }
            });
            view! {
                <aside class=class::MESSAGE_ANNEXE data-ton=ton aria-label=etiquette>
                    <p class=class::MESSAGE_ANNEXE_HEAD>
                        <strong>{titre}</strong>
                        {detail.map(|detail| view! { <span>{detail}</span> })}
                    </p>
                    {lignes}
                </aside>
            }
            .into_any()
        },
    );
    let a_un_pied = a_copier
        || horodatage.is_some()
        || duree_ms > 0
        || tour.is_some()
        || debit.is_some()
        || !meta.is_empty();
    let pied = a_un_pied.then(|| {
        let quand = horodatage.as_deref().map(|iso| {
            let label = heure_relative(iso, js_sys::Date::now());
            let titre = iso.to_owned();
            view! { <span class=class::MESSAGE_WHEN title=titre>{label}</span> }.into_any()
        });
        let tours = tour.map(|n| {
            view! { <span class=class::MESSAGE_TURNS>{format!("{} {n}", text::TURN)}</span> }
                .into_any()
        });
        let duree = (duree_ms > 0).then(|| {
            view! { <span class=class::MESSAGE_DURATION>{duree_lisible(duree_ms)}</span> }
                .into_any()
        });
        let debit = debit.map(|(label, title)| {
            view! { <span class="message-debit" title=title>{label}</span> }
        });
        let mentions = meta
            .into_iter()
            .map(|mention| view! { <span class=class::MESSAGE_FOOT_META>{mention}</span> })
            .collect_view();
        view! {
            <div class=class::MESSAGE_FOOT>
                {quand}
                {mentions}
                {tours}
                {duree}
                {debit}
                {bouton_copie}
            </div>
        }
        .into_any()
    });
    view! {
        <div class=wrap_class>
            <div class=class_name>
                {author.map(|author| {
                    view! { <span class=class::MESSAGE_META>{author}</span> }.into_any()
                })}
                {prose}
                {page}
                {historical}
                {steps}
                {encart}
            </div>
            {pied}
        </div>
    }
    .into_any()
}

/// Ce que dit un indicateur d'activité : la phase, et la durée si elle est connue.
///
/// Une activité SANS phase n'est pas une activité : au repos, il n'y a rien à dire. Sans cette
/// règle, un indicateur posé dans un fil resterait affiché en permanence avec un tiret, et « — »
/// ne veut pas dire « au repos », il veut dire « je ne sais pas ». Même règle que l'avis : un
/// champ vide ne s'annonce pas. Une durée inconnue non plus : « t'écoute — » n'apprend rien.
fn activity(
    row: Option<&Value>,
    field: Option<&str>,
    duration: Option<&str>,
) -> Option<(String, Option<String>)> {
    let read = |field: &str| annonce(row.and_then(|row| data::value_of(row, field)));
    let phase = field.map_or_else(|| Some(text::DASH.to_owned()), read)?;
    Some((phase, duration.and_then(read)))
}

/// Ce qu'un avis annonce, ou `None` quand il n'a rien à dire.
///
/// C'est LA règle de la brique `notice`, isolée pour être mesurée sans DOM : une valeur
/// absente, nulle ou blanche n'annonce rien. Le contrat n'a pas de brique conditionnelle, et
/// aucun filtre ne sait dire « si ce champ est vide » ; c'est donc ici, et une seule fois,
/// que se décide ce qui apparaît et ce qui disparaît.
pub fn annonce(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.trim().is_empty() => None,
        Some(Value::String(text)) => Some(text.trim().to_owned()),
        Some(other) => Some(data::display(Some(other))),
    }
}

/// Un avis lu dans une ligne : une bannière dont le texte est un champ.
///
/// Le point qui compte : **un champ vide n'annonce rien**. Les états d'une brique parlent de
/// la LECTURE (chargement, vide, échec, refus) et aucun filtre ne dit « si ce champ est
/// vide » ; sans cette règle, un bandeau d'arrêt resterait affiché après la reprise, et un
/// bouton « Continuer » resterait sous un fil qui n'attend plus rien. Une lecture en échec,
/// elle, se dit toujours.
fn notice(
    ctx: Ctx,
    tone: Tone,
    entity: &str,
    filter: Option<&FilterExpr>,
    field: &str,
    action: Option<&str>,
    label: Option<&str>,
) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let field = field.to_owned();
    let action = action.map(str::to_owned);
    let label = label.map(str::to_owned);
    (move || {
        let snapshot = ctx.data.read();
        let reading = data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None);
        let (tone, message) = match &reading {
            Reading::Rows(rows) => {
                let Some(row) = rows.rows.first().copied() else {
                    return ().into_any();
                };
                let Some(text) = annonce(data::value_of(row, &field)) else {
                    return ().into_any();
                };
                (tone, text)
            }
            // Rien à annoncer tant que rien n'est arrivé : un avis n'est pas une tuile.
            Reading::Loading | Reading::Empty => return ().into_any(),
            Reading::Failed(reason) => (Tone::Error, (*reason).to_owned()),
            Reading::Denied(reason) => (Tone::Error, (*reason).to_owned()),
            Reading::Unknown => {
                return fallback(&format!("avis : {entity} ({})", text::UNKNOWN_ENTITY)).into_any();
            }
        };
        let id = match &reading {
            Reading::Rows(rows) => rows
                .rows
                .first()
                .and_then(|row| data::value_of(row, "id"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            _ => None,
        };
        let (class_name, role) = match tone {
            Tone::Error => (class::TONE_ERROR, "alert"),
            Tone::Warning => (class::TONE_WARNING, "status"),
            Tone::Success => (class::TONE_SUCCESS, "status"),
            Tone::Info => (class::TONE_INFO, "status"),
        };
        let gesture = action.clone().map(|name| {
            let label = ctx.label_of(&name, label.as_deref());
            let entity = entity.clone();
            view! {
                <button class=class::BUTTON title=name.clone()
                    on:click=move |_| {
                        if let Ok(intent) = action_intent(ctx, &name, Some(&entity), id.clone(), Vec::new()) {
                            ctx.on_intent.run(intent);
                        }
                    }>{label}</button>
            }
            .into_any()
        });
        view! {
            <div class=format!("{} {}", class::BANNER, class_name) role=role>
                <span>{message}</span>
                {gesture}
            </div>
        }
        .into_any()
    })
    .into_any()
}

/// La carte d'une question posée par l'agent : son texte, ses choix, la réponse déjà donnée.
///
/// Les lignes viennent de l'hôte (le tour en cours les tient, aucune table ne les range) ;
/// la carte vient du module. Un clic — ou une réponse tapée — émet une intention de réponse
/// que l'hôte remet au guichet de l'agent. Aucune action du module n'est appelée.
fn question_card(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    text_field: &str,
    options_field: &str,
    answer_field: Option<&str>,
) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let text_field = text_field.to_owned();
    let options_field = options_field.to_owned();
    let answer_field = answer_field.map(str::to_owned);
    (move || {
        let snapshot = ctx.data.read();
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let cards = rows
                    .rows
                    .iter()
                    .map(|row| {
                        let id = data::value_of(row, "id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let question = data::value_of(row, &text_field)
                            .map(|value| data::display(Some(value)))
                            .unwrap_or_default();
                        let answer = answer_field
                            .as_deref()
                            .and_then(|field| data::value_of(row, field))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|text| !text.is_empty())
                            .map(str::to_owned);
                        let choices: Vec<String> = data::value_of(row, &options_field)
                            .map(choice_list)
                            .unwrap_or_default();
                        let entity_click = entity.clone();
                        let already = answer.is_some();
                        let buttons = choices.into_iter().map(|choice| {
                            let (entity_click, id_click) =
                                (entity_click.clone(), id.clone());
                            let label = choice.clone();
                            view! {
                                <button class=class::QUESTION_CHOICE
                                    disabled=already
                                    on:click=move |_| {
                                        ctx.on_intent.run(Intent::Answer {
                                            entity: entity_click.clone(),
                                            id: id_click.clone(),
                                            choice: choice.clone(),
                                        });
                                    }>{label}</button>
                            }
                            .into_any()
                        });
                        let free = answer.is_none().then(|| {
                            let field_id = format!("vw-answer-{}", sanitise(&id));
                            let entity_key =
                                (entity.clone(), id.clone(), field_id.clone());
                            let entity_send =
                                (entity.clone(), id.clone(), field_id.clone());
                            view! {
                                <div class=class::QUESTION_FREE>
                                    <input class=class::INPUT
                                        id=field_id.clone()
                                        type="text"
                                        aria-label=text::ANSWER_FREE
                                        placeholder=text::ANSWER_FREE
                                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                                            if ev.key() != "Enter" {
                                                return;
                                            }
                                            if let Some(value) = input_value(&entity_key.2) {
                                                ctx.on_intent.run(Intent::Answer {
                                                    entity: entity_key.0.clone(),
                                                    id: entity_key.1.clone(),
                                                    choice: value,
                                                });
                                            }
                                        } />
                                    <button class=class::BUTTON aria-label=text::ANSWER
                                        title=text::ANSWER
                                        on:click=move |_| {
                                            if let Some(value) = input_value(&entity_send.2) {
                                                ctx.on_intent.run(Intent::Answer {
                                                    entity: entity_send.0.clone(),
                                                    id: entity_send.1.clone(),
                                                    choice: value,
                                                });
                                            }
                                        }>{text::ANSWER}</button>
                                </div>
                            }
                            .into_any()
                        });
                        let answered = answer.map(|answer| {
                            view! {
                                <p class=class::QUESTION_ANSWER>{format!("{} : {answer}", text::ANSWERED)}</p>
                            }
                            .into_any()
                        });
                        view! {
                            <div class=class::QUESTION role="group" aria-label=text::QUESTION>
                                <p class=class::QUESTION_TEXT>{question}</p>
                                <div class=class::QUESTION_CHOICES>{buttons.collect_view()}</div>
                                {answered}
                                {free}
                            </div>
                        }
                        .into_any()
                    })
                    .collect_view();
                view! { <div class=class::CHAT>{cards}</div> }.into_any()
            }
            Reading::Empty | Reading::Loading => ().into_any(),
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    })
    .into_any()
}

/// Les réponses possibles d'une ligne : une liste de textes, ou son texte JSON. Un texte
/// qui n'est pas une liste se lit comme UN choix — il ne disparaît pas.
fn choice_list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text.clone()),
                other => other.as_str().map(str::to_owned),
            })
            .collect(),
        Value::String(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(Value::Array(items)) => choice_list(&Value::Array(items)),
            _ if !raw.trim().is_empty() => vec![raw.clone()],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// Un identifiant qui peut servir d'`id` HTML.
fn sanitise(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// La valeur du champ `id`, lue dans le document de l'hôte.
fn input_value(id: &str) -> Option<String> {
    let element = web_sys::window()?.document()?.get_element_by_id(id)?;
    let element: web_sys::HtmlInputElement = element.dyn_into().ok()?;
    let value = element.value();
    (!value.trim().is_empty()).then(|| value.trim().to_owned())
}

/// The tone that reads a tool step's state without the colour carrying the meaning alone.
fn step_tone(state: &str) -> DesignTone {
    match StepKind::of(state) {
        StepKind::Done => DesignTone::Ok,
        StepKind::Failed | StepKind::Refused => DesignTone::Danger,
        StepKind::Drafting | StepKind::Running => DesignTone::Info,
        StepKind::Waiting => DesignTone::Warn,
        StepKind::NoEffect | StepKind::Stopped | StepKind::Other => DesignTone::Muted,
    }
}

fn tool_step(ctx: Ctx, entity: &str, filter: Option<&FilterExpr>, field: &str) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let field = field.to_owned();
    let name_field = display_field(ctx.module, &entity, &["name", "tool", "title", "step"]);
    (move || {
        let snapshot = ctx.data.get();
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let row = rows.rows.first().copied();
                let step_state = data::display(row.and_then(|row| data::value_of(row, &field)));
                let name = data::display(row.and_then(|row| data::value_of(row, &name_field)));
                view! {
                    <div class=class::TOOLSTEP>
                        {design::badge(step_state.clone(), step_tone(&step_state))}
                        <span>{name}</span>
                    </div>
                }
                .into_any()
            }
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    })
    .into_any()
}

fn queue(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    label: &str,
    sort: &[SortSpec],
) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let label = label.to_owned();
    let sort: Vec<SortSpec> = sort.to_vec();
    (move || {
        let snapshot = ctx.data.get();
        match data::read(&snapshot, &entity, filter.as_ref(), &sort, 0, None) {
            Reading::Rows(rows) => {
                let items = rows
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(index, row)| {
                        let text = data::display(data::value_of(row, &label));
                        view! {
                            <li class=class::QUEUE_ITEM>
                                <span class=class::QUEUE_INDEX>{(index + 1).to_string()}</span>
                                <span>{text}</span>
                            </li>
                        }
                        .into_any()
                    })
                    .collect_view();
                view! { <ol class=class::QUEUE>{items}</ol> }.into_any()
            }
            other => tile_for(ctx, &entity, &other, text::QUEUE_EMPTY),
        }
    })
    .into_any()
}

/// A bounded chart: one point per row of the reading, in read order. Rows whose field holds
/// no number are skipped; if none holds one, the state says so instead of an empty frame.
fn chart(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    field: &str,
    kind: &str,
    label: Option<&str>,
    height: Option<u32>,
) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let field = field.to_owned();
    let kind = kind.to_owned();
    let label = label.map(str::to_owned);
    (move || {
        let snapshot = ctx.data.get();
        let reading = data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None);
        let values: Vec<f64> = match &reading {
            Reading::Rows(rows) => rows
                .rows
                .iter()
                .filter_map(|row| match data::value_of(row, &field) {
                    Some(Value::Number(n)) => n.as_f64(),
                    Some(Value::String(s)) => s.parse::<f64>().ok(),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        // The container always says how many points it drew and which field it plots, even
        // when that is none: a measuring host (`apercu`) must see an empty chart.
        let points = values.len().to_string();
        if values.is_empty() {
            let why = match reading {
                Reading::Rows(_) => text::CHART_NO_NUMBER,
                _ => text::CHART_NO_ROW,
            };
            let body = match reading {
                Reading::Rows(_) | Reading::Empty => empty_tile(ctx, &entity, why),
                other => tile_for(ctx, &entity, &other, why),
            };
            return view! {
                <div class=class::CHART data-chart-points=points data-chart-field=field.clone()>
                    {body}
                </div>
            }
            .into_any();
        }
        let drawn = chart::draw(&kind, &values, height, label.as_deref());
        let title = label
            .clone()
            .map(|t| view! { <p class=class::CHART_TITLE>{t}</p> });
        view! {
            <div class=class::CHART data-chart-points=points data-chart-field=field.clone()>
                {title}
                <div class=class::CHART_SCROLL inner_html=drawn.svg></div>
            </div>
        }
        .into_any()
    })
    .into_any()
}

fn metrics(ctx: Ctx, entity: &str, filter: Option<&FilterExpr>, field: Option<&str>) -> AnyView {
    let entity = entity.to_owned();
    let filter = filter.cloned();
    let field = field.map(str::to_owned);
    (move || {
        let snapshot = ctx.data.get();
        let label = field
            .as_deref()
            .map(placement::humanise)
            .unwrap_or_else(|| placement::humanise(&entity));
        match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
            Reading::Rows(rows) => {
                let value = match field.as_deref() {
                    Some(field) => crate::model::count(data::sum(&rows.rows, field)),
                    None => crate::model::count(rows.total as f64),
                };
                view! { <div class=class::METRICS>{design::kpi(&label, value, String::new())}</div> }
                    .into_any()
            }
            // Zero rows is a number, not an emptiness: a counter of nothing says zero.
            Reading::Empty => view! {
                <div class=class::METRICS>{design::kpi(&label, text::ZERO.to_owned(), String::new())}</div>
            }
            .into_any(),
            other => tile_for(ctx, &entity, &other, text::NOTHING),
        }
    })
    .into_any()
}

fn program(
    ctx: Ctx,
    entity: &str,
    filter: Option<&FilterExpr>,
    args: &[ProgramArg],
    run: Run,
    columns: &[Column],
) -> AnyView {
    let entity_owned = entity.to_owned();
    let filter = filter.cloned();
    let id_base = next_id("vw-program");
    let values: Vec<(String, RwSignal<FieldValue>)> = args
        .iter()
        .map(|arg| (arg.name.clone(), RwSignal::new(FieldValue::Empty)))
        .collect();
    let controls: Vec<AnyView> = args
        .iter()
        .zip(values.iter())
        .map(|(arg, (name, signal))| {
            let kind = match arg.kind {
                ArgKind::Text | ArgKind::Date => Control::Text,
                ArgKind::Number => Control::Numeric,
                ArgKind::Bool => Control::Toggle,
            };
            control(
                ctx,
                &format!("{id_base}-{name}"),
                name,
                &placement::humanise(name),
                kind,
                false,
                FieldValue::Empty,
                *signal,
                None,
            )
        })
        .collect();
    let controls = controls.into_iter().collect_view();
    let heads: Vec<AnyView> = columns
        .iter()
        .map(|column| {
            let source = match &column.source {
                ColumnSource::Field { field } => format!(" · {}", placement::humanise(field)),
                ColumnSource::Count => " · n".to_owned(),
                ColumnSource::Sum { field } => {
                    format!(" · Σ {}", placement::humanise(field))
                }
            };
            let label = format!("{}{source}", placement::humanise(&column.name));
            view! { <span class=class::COLUMN>{label}</span> }.into_any()
        })
        .collect();
    let heads = heads.into_iter().collect_view();
    let scope = {
        let entity = entity_owned.clone();
        let filter = filter.clone();
        move || {
            let snapshot = ctx.data.get();
            match data::read(&snapshot, &entity, filter.as_ref(), &[], 0, None) {
                Reading::Rows(rows) => format!("{} ligne(s)", rows.total),
                Reading::Empty => text::ZERO.to_owned(),
                Reading::Loading => text::LOADING.to_owned(),
                Reading::Failed(reason) => reason.to_owned(),
                Reading::Denied(reason) => reason.to_owned(),
                Reading::Unknown => text::UNKNOWN_ENTITY.to_owned(),
            }
        }
    };
    let trigger = match run {
        Run::Manual => {
            let collect = values.clone();
            view! {
                <button class=class::BUTTON on:click=move |_| {
                    let args: Values = collect
                        .iter()
                        .map(|(name, signal)| (name.clone(), signal.get_untracked()))
                        .collect();
                    ctx.on_intent.run(Intent::Run {
                        entity: entity_owned.clone(),
                        args,
                    });
                }>{text::RUN}</button>
            }
            .into_any()
        }
        Run::OnChange => view! { <p class=class::HINT>{text::RUN_AUTO}</p> }.into_any(),
    };
    view! {
        <div class=class::PROGRAM>
            <div class=class::PROGRAM_ARGS>{controls}</div>
            {trigger}
            <div class=class::COLUMNS>{heads}</div>
            <p class=class::HINT>{text::PROGRAM_RESULT}" · "{scope}</p>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    //! The decisions this file takes *without* a DOM: which control a declared type
    //! becomes, what a click means, how a step's state reads as a tone. The views
    //! themselves need a browser; these do not.

    use super::*;

    #[test]
    fn a_code_keeps_digits_only_and_at_most_its_cells() {
        assert_eq!(super::code_digits("12 34-56", 6), "123456");
        assert_eq!(super::code_digits("1234567", 6), "123456");
        assert_eq!(super::code_digits("ab", 6), "");
    }

    #[test]
    fn a_phone_value_splits_and_joins() {
        assert_eq!(
            super::split_phone("+32 470123456"),
            ("32".into(), "470123456".into())
        );
        assert_eq!(super::split_phone("0612"), ("33".into(), "0612".into()));
        assert_eq!(super::join_phone("41", " 791234567 "), "+41 791234567");
    }

    #[test]
    fn un_resultat_json_se_resume_et_un_texte_reste_un_texte() {
        assert_eq!(
            super::resume_lisible(
                r#"{"compile":{"vfs":"indisponible"},"enabled":true,"module":"courses"}"#
            ),
            "3 champs : compile, enabled, module — courses"
        );
        assert_eq!(super::resume_lisible("[1, 2, 3]"), "3 éléments");
        assert_eq!(super::resume_lisible("[]"), "0 élément");
        assert_eq!(
            super::resume_lisible("7 module(s) installés — atelier 0.19.0"),
            "7 module(s) installés — atelier 0.19.0"
        );
        assert_eq!(super::resume_lisible("{pas du json"), "{pas du json");
        assert_eq!(super::resume_lisible(&"x".repeat(500)).chars().count(), 400);
    }
    use serde_json::json;
    use this_descriptor::views::HostSurface;

    fn view_desc(look: Option<this_descriptor::views::Look>) -> ViewDesc {
        ViewDesc {
            live: None,
            name: "invoices".into(),
            surface: Surface::Main,
            title: None,
            replaces: None,
            look,
            root: Node::Stack { children: vec![] },
        }
    }

    fn composer_module() -> ModuleDescriptor {
        ModuleDescriptor::from_json(
            &json!({
                "name": "atelier", "version": "1.0.0",
                "entities": [{"name": "note", "fields": [{"name": "titre", "ty": "string"}]}],
                "actions": [
                    {"kind": "agent_tool", "name": "resumer", "op": "send_message", "text": "Résume."},
                    {"kind": "create", "name": "noter", "entity": "note", "fields": ["titre"]},
                    {"kind": "agent_tool", "name": "stop", "op": "stop_run"}
                ],
                "views": [{"name": "saisie", "surface": "chat", "root": {"type": "stack", "children": [
                    {"type": "leaf", "brick": {"type": "text", "entity": "note", "field": "titre"}},
                    {"type": "leaf", "brick": {"type": "composer", "placeholder": "Écris…",
                        "actions": ["resumer", "noter"], "attachments": true}}
                ]}}]
            })
            .to_string(),
        )
        .expect("module")
    }

    #[test]
    fn a_composer_is_found_in_its_tree_and_read_as_a_spec() {
        let m = composer_module();
        let spec = ComposerSpec::find(&m.views[0].root).expect("a composer is declared");
        assert_eq!(
            spec,
            ComposerSpec {
                placeholder: Some("Écris…".into()),
                actions: vec!["resumer".into(), "noter".into()],
                attachments: true,
            }
        );
        let other = Node::Stack { children: vec![] };
        assert_eq!(
            ComposerSpec::find(&other),
            None,
            "no composer, the host keeps its own"
        );
    }

    #[test]
    fn a_tree_without_its_composer_keeps_the_rest_and_a_bare_composer_leaves_nothing() {
        let m = composer_module();
        let rest = without_composer(&m.views[0].root).expect("a text is left");
        let Node::Stack { children } = rest else {
            panic!("still a stack")
        };
        assert_eq!(children.len(), 1);
        let bare = Node::Leaf {
            brick: Box::new(Brick::Composer {
                placeholder: None,
                actions: vec![],
                attachments: false,
            }),
        };
        assert_eq!(without_composer(&bare), None);
        let only = Node::Stack {
            children: vec![bare],
        };
        assert_eq!(
            without_composer(&only),
            None,
            "an emptied container draws nothing"
        );
    }

    #[test]
    fn settings_lines_emit_navigate_with_its_module_and_a_secret_by_name() {
        let mut m = ModuleDescriptor::new("atelier", "1.0.0");
        m.actions.push(
            serde_json::from_str(
                r#"{"kind":"navigate","name":"ouvrir","view":"providers","module":"reglages"}"#,
            )
            .unwrap(),
        );
        m.actions.push(
            serde_json::from_str(r#"{"kind":"request_secret","name":"cle","secret":"api-key"}"#)
                .unwrap(),
        );
        assert_eq!(
            settings_intent(&m, "ouvrir"),
            Intent::Navigate {
                view: "providers".into(),
                action: Some("ouvrir".into()),
                module: Some("reglages".into()),
            }
        );
        let secret = settings_intent(&m, "cle");
        assert_eq!(
            secret,
            Intent::Secret {
                action: "cle".into(),
                secret: "api-key".into()
            }
        );
        // The intent carries a NAME: there is no field in which a value could travel.
        assert_eq!(secret.kind(), "secret");
        assert_eq!(secret.entity(), None);
    }

    /// Une surface de l'hôte : le module l'offre dans son menu, l'intention dit LAQUELLE et
    /// sous quel nom. L'hôte seul sait où elle vit — l'intention ne porte donc aucune entité.
    #[test]
    fn a_host_action_emits_the_surface_it_offers() {
        let mut m = ModuleDescriptor::new("atelier", "1.0.0");
        m.actions.push(
            serde_json::from_str(r#"{"kind":"host","name":"modules","surface":"modules"}"#)
                .unwrap(),
        );
        m.actions.push(
            serde_json::from_str(r#"{"kind":"host","name":"reglages","surface":"settings"}"#)
                .unwrap(),
        );
        assert_eq!(
            settings_intent(&m, "modules"),
            Intent::Host {
                action: "modules".into(),
                surface: HostSurface::Modules,
            }
        );
        let settings = settings_intent(&m, "reglages");
        assert_eq!(settings.kind(), "host");
        assert_eq!(settings.entity(), None);
        assert_eq!(settings.action(), Some("reglages"));
        assert!(matches!(
            settings,
            Intent::Host {
                surface: HostSurface::Settings,
                ..
            }
        ));
    }

    #[test]
    fn a_composer_action_emits_the_intent_a_button_would_without_a_row() {
        let m = composer_module();
        assert_eq!(
            composer_intent(&m, "resumer"),
            Intent::Tool {
                action: "resumer".into(),
                op: this_descriptor::views::AgentOp::SendMessage,
                entity: None,
                text: Some("Résume.".into()),
            }
        );
        assert!(matches!(
            composer_intent(&m, "noter"),
            Intent::Create { ref entity, .. } if entity == "note"
        ));
        assert!(matches!(
            composer_intent(&m, "stop"),
            Intent::Tool {
                op: this_descriptor::views::AgentOp::StopRun,
                ..
            }
        ));
    }

    #[test]
    fn a_declared_field_type_becomes_the_right_control() {
        assert_eq!(control_of_kind(Some(FieldKind::Bool)), Control::Toggle);
        assert_eq!(control_of_kind(Some(FieldKind::Int)), Control::Numeric);
        assert_eq!(control_of_kind(Some(FieldKind::Decimal)), Control::Numeric);
        assert_eq!(
            control_of_kind(Some(FieldKind::Enum(vec!["draft".into()]))),
            Control::Choice(vec!["draft".into()])
        );
        assert_eq!(
            control_of_kind(Some(FieldKind::Ref("customer".into()))),
            Control::Reference("customer".into())
        );
        assert_eq!(control_of_kind(Some(FieldKind::Json)), Control::Multiline);
        assert_eq!(control_of_kind(Some(FieldKind::Text)), Control::Text);
        // A field the descriptor does not declare (or a type this build predates) is still
        // editable rather than dropped.
        assert_eq!(control_of_kind(None), Control::Text);
    }

    #[test]
    fn a_brick_input_kind_wins_over_the_field_type() {
        assert_eq!(control_of_input(Input::Text, None), Control::Text);
        assert_eq!(control_of_input(Input::Date, None), Control::Date);
        assert_eq!(control_of_input(Input::Phone, None), Control::Phone);
        assert_eq!(control_of_input(Input::Live, None), Control::Live);
        assert_eq!(control_of_input(Input::Multiline, None), Control::Multiline);
        assert_eq!(control_of_input(Input::File, None), Control::File);
        assert_eq!(control_of_input(Input::Toggle, None), Control::Toggle);
        assert_eq!(
            control_of_input(Input::Reference, Some("customer")),
            Control::Reference("customer".into())
        );
        // Reference without a target: `views::issues` refuses it, the renderer keeps the
        // field usable as text and says the declaration is incomplete.
        assert_eq!(control_of_input(Input::Reference, None), Control::Text);
        assert_eq!(control_of_input(Input::Reference, Some("")), Control::Text);
    }

    #[test]
    fn an_empty_string_opens_an_empty_control_not_a_dash() {
        let row = serde_json::json!({ "telephone": "", "pseudo": "ada" });
        assert_eq!(value_from(Some(&row), "telephone"), FieldValue::Empty);
        assert_eq!(text_of(&value_from(Some(&row), "telephone")), "");
        assert_eq!(
            value_from(Some(&row), "pseudo"),
            FieldValue::Text("ada".into())
        );
    }

    #[test]
    fn every_click_kind_becomes_one_intent() {
        assert_eq!(
            click_intent(&Click::Select, "invoice", "42"),
            Intent::Select {
                entity: "invoice".into(),
                id: "42".into()
            }
        );
        assert_eq!(
            click_intent(&Click::OpenDetail, "invoice", "42"),
            Intent::Open {
                entity: "invoice".into(),
                id: "42".into()
            }
        );
        assert_eq!(
            click_intent(
                &Click::Navigate {
                    view: "detail".into()
                },
                "invoice",
                "42"
            ),
            Intent::Navigate {
                view: "detail".into(),
                action: None,
                module: None
            }
        );
    }

    #[test]
    fn a_row_value_becomes_a_form_value() {
        let row = json!({"flag": true, "off": false, "count": 3, "text": "abc", "none": null});
        assert_eq!(value_from(Some(&row), "flag"), FieldValue::Flag(true));
        assert_eq!(value_from(Some(&row), "off"), FieldValue::Flag(false));
        assert_eq!(
            value_from(Some(&row), "count"),
            FieldValue::Text("3".into())
        );
        assert_eq!(
            value_from(Some(&row), "text"),
            FieldValue::Text("abc".into())
        );
        assert_eq!(value_from(Some(&row), "none"), FieldValue::Empty);
        assert_eq!(value_from(Some(&row), "absent"), FieldValue::Empty);
        assert_eq!(value_from(None, "text"), FieldValue::Empty);
        assert_eq!(text_of(&FieldValue::Flag(true)), text::YES);
        assert_eq!(text_of(&FieldValue::Flag(false)), text::NO);
        assert_eq!(text_of(&FieldValue::Empty), "");
        assert_eq!(text_of(&FieldValue::File("a.pdf".into())), "a.pdf");
    }

    #[test]
    fn une_creation_ne_pre_remplit_pas_la_priorite_d_une_tache_existante() {
        // Un instantané avec une tâche existante priorité 7 : `nouvelle_tache` n'a pas de
        // filtre, donc sans correctif `data::first` aurait pré-rempli la création.
        let snapshot = Snapshot::new().with(
            "task",
            Feed::Ready(vec![json!({"title": "existante", "priority": 7})]),
        );
        // Création : aucune ligne n'est lue → la priorité reste vide.
        assert_eq!(edited_row(&snapshot, "task", None, true), None);
        assert_eq!(
            value_from(edited_row(&snapshot, "task", None, true), "priority"),
            FieldValue::Empty
        );
        // Mise à jour : la ligne est lue → la priorité est pré-remplie.
        assert_eq!(
            value_from(edited_row(&snapshot, "task", None, false), "priority"),
            FieldValue::Text("7".into())
        );
    }

    #[test]
    fn une_creation_porte_la_priorite_dans_l_intent_et_laisse_plan_au_contexte() {
        // L'action déclarée `creer_tache` (create, entité task, champs title/description/
        // priority/plan, plan lié au contexte) devient un `Intent::Create` qui porte les
        // valeurs saisies. `plan` est DANS `fields` (déclaré + fourni par from_context), mais
        // ABSENT de `values` : c'est `intent_with_context` qui le résout à la soumission.
        let action = Action::Create {
            name: "creer_tache".into(),
            label: None,
            entity: "task".into(),
            fields: vec![
                "title".into(),
                "description".into(),
                "priority".into(),
                "plan".into(),
            ],
            from_context: std::collections::BTreeMap::from([("plan".into(), "plan".into())]),
        };
        let values: Values = vec![
            ("title".to_string(), FieldValue::Text("T".to_string())),
            (
                "description".to_string(),
                FieldValue::Text("faire".to_string()),
            ),
            ("priority".to_string(), FieldValue::Text("7".to_string())),
        ];
        match intent_of(Some(action), "creer_tache", Some("task"), None, values) {
            Intent::Create {
                entity,
                fields,
                values,
                ..
            } => {
                assert_eq!(entity, "task");
                assert_eq!(
                    fields,
                    vec![
                        "title".to_string(),
                        "description".to_string(),
                        "priority".to_string(),
                        "plan".to_string()
                    ]
                );
                assert!(
                    values.contains(&("priority".to_string(), FieldValue::Text("7".to_string())))
                );
                // `plan` est déclaré (fields) mais fourni par le contexte, pas par la saisie.
                assert!(fields.iter().any(|f| f.as_str() == "plan"));
                assert!(!values.iter().any(|(f, _)| f == "plan"));
            }
            _ => panic!("une création doit produire Intent::Create"),
        }
    }

    #[test]
    fn a_tool_step_state_reads_as_a_tone_and_a_word() {
        assert_eq!(step_tone("succeeded"), DesignTone::Ok);
        assert_eq!(step_tone("FAILED"), DesignTone::Danger);
        assert_eq!(step_tone("running"), DesignTone::Info);
        assert_eq!(step_tone("pending"), DesignTone::Warn);
        assert_eq!(step_tone("quelque chose"), DesignTone::Muted);
    }

    #[test]
    fn every_device_capability_has_a_readable_label() {
        for capability in [
            DeviceCapability::Camera,
            DeviceCapability::Microphone,
            DeviceCapability::Location,
            DeviceCapability::Screen,
            DeviceCapability::DeviceMotion,
        ] {
            assert!(!capability_label(capability).is_empty());
        }
    }

    #[test]
    fn an_unknown_brick_is_described_not_swallowed() {
        let described = describe_brick(&Brick::Banner {
            tone: Tone::Info,
            text: "x".into(),
        });
        assert!(described.contains("Banner"), "{described}");
    }

    #[test]
    fn the_declared_look_becomes_classes() {
        let plain = view_classes(&view_desc(None));
        assert!(plain.contains(class::ACCENT_NEUTRAL));
        assert!(plain.contains(class::LAYOUT_STACK));
        assert!(plain.contains(class::TRANSITION_NONE));

        let chosen = view_classes(&view_desc(Some(this_descriptor::views::Look {
            accent: this_descriptor::views::Accent::Danger,
            layout: this_descriptor::views::Layout::Grid,
            transition: this_descriptor::views::Transition::Fade,
        })));
        assert!(chosen.contains(class::ACCENT_DANGER));
        assert!(chosen.contains(class::LAYOUT_GRID));
        assert!(chosen.contains(class::TRANSITION_FADE));
    }

    #[test]
    fn a_row_identifier_is_what_a_link_needs() {
        let snapshot = Snapshot::new().with(
            "invoice",
            Feed::Ready(vec![json!({"id": "7", "number": "F-7"})]),
        );
        assert_eq!(
            data::target_id(&snapshot, "invoice", None),
            Some("7".to_owned())
        );
        assert_eq!(data::target_id(&snapshot, "customer", None), None);
    }

    /// Une feuille enveloppée dans un `when` : l'état d'ouverture EST la condition, portée
    /// par une ligne de l'entité — la feuille n'est dessinée que si la condition tient.
    #[test]
    fn a_popup_draws_only_while_its_condition_holds() {
        let filter = FilterExpr::Cmp {
            field: "ouverte".into(),
            op: this_descriptor::FilterOp::Eq,
            value: json!("oui"),
        };
        let ouverte = Snapshot::new().with(
            "popup",
            Feed::Ready(vec![json!({"id": "1", "ouverte": "oui"})]),
        );
        assert_eq!(
            data::condition(&ouverte, "popup", &filter),
            data::Condition::Holds
        );
        let fermee = Snapshot::new().with(
            "popup",
            Feed::Ready(vec![json!({"id": "1", "ouverte": "non"})]),
        );
        assert_eq!(
            data::condition(&fermee, "popup", &filter),
            data::Condition::Fails
        );
        let absente = Snapshot::new().with("popup", Feed::Ready(vec![]));
        assert_eq!(
            data::condition(&absente, "popup", &filter),
            data::Condition::Absent
        );
    }

    /// Refermer une feuille émet un `Dismiss` UNE fois ; une feuille déjà fermée n'émet rien.
    #[test]
    fn closing_a_popup_emits_dismiss_only_while_open() {
        assert_eq!(
            dismiss_intent("detail", true),
            Some(Intent::Dismiss {
                view: "detail".into()
            })
        );
        assert_eq!(dismiss_intent("detail", false), None);
    }

    /// `Escape` est la touche qui referme une feuille (le fond, lui, est un clic DOM).
    #[test]
    fn escape_is_the_key_that_closes_a_popup() {
        assert!(is_escape("Escape"));
        assert!(!is_escape("Enter"));
        assert!(!is_escape(""));
    }
}

#[cfg(test)]
mod tests_action_row {
    use super::*;

    /// Le bouton qui atteint le code d'un module doit dire LAQUELLE des lignes.
    #[test]
    fn une_operation_qui_vise_une_entite_a_besoin_de_la_ligne() {
        let vise_une_entite = Action::Invoke {
            label: None,
            name: "terminer".into(),
            operation: "terminer".into(),
            entity: Some("tache".into()),
        };
        assert!(action_needs_row(Some(&vise_une_entite)));

        let operation_de_module = Action::Invoke {
            label: None,
            name: "recalculer".into(),
            operation: "recalculer".into(),
            entity: None,
        };
        assert!(
            !action_needs_row(Some(&operation_de_module)),
            "une opération de module ne doit pas être désactivée sur une entité vide"
        );
    }

    #[test]
    fn les_ecritures_ont_besoin_de_la_ligne_et_la_creation_non() {
        let update = Action::Update {
            label: None,
            name: "ranger".into(),
            entity: "tache".into(),
            fields: vec!["fait".into()],
        };
        let delete = Action::Delete {
            label: None,
            name: "jeter".into(),
            entity: "tache".into(),
        };
        let create = Action::Create {
            label: None,
            name: "ajouter".into(),
            entity: "tache".into(),
            fields: vec!["titre".into()],
            from_context: Default::default(),
        };
        assert!(action_needs_row(Some(&update)));
        assert!(action_needs_row(Some(&delete)));
        assert!(!action_needs_row(Some(&create)));
        assert!(!action_needs_row(None));
    }

    #[test]
    fn une_creation_lie_la_reference_au_contexte_et_refuse_son_absence() {
        let action: Action = serde_json::from_str(
            r#"{"kind":"create","name":"creer_tache","entity":"task",
                "fields":["description","plan"],"from_context":{"plan":"plan_ouvert"}}"#,
        )
        .unwrap();
        let open = "d8bf2afc-808b-4597-b8e8-ea6768672ae2";
        let context = Context::from([("plan_ouvert".into(), serde_json::json!(open))]);
        let supplied = || {
            vec![
                ("description".into(), FieldValue::text("Première tâche")),
                (
                    "plan".into(),
                    FieldValue::text("autre accusé par le formulaire"),
                ),
            ]
        };
        let intent = |context| {
            intent_with_context(
                Some(action.clone()),
                "creer_tache",
                Some("task"),
                None,
                supplied(),
                context,
            )
        };
        assert_eq!(
            intent(&context).unwrap(),
            Intent::Create {
                action: "creer_tache".into(),
                entity: "task".into(),
                fields: vec!["description".into(), "plan".into()],
                values: vec![
                    ("description".into(), FieldValue::text("Première tâche")),
                    ("plan".into(), FieldValue::text(open)),
                ],
            }
        );
        let absent = Context::new();
        assert!(intent(&absent).unwrap_err().contains("plan_ouvert"));
        // Négatifs : vide et mauvais UUID refusent la création.
        let vide = Context::from([("plan_ouvert".into(), serde_json::json!(""))]);
        assert!(intent(&vide).is_err());
        let mauvais = Context::from([("plan_ouvert".into(), serde_json::json!("pas-un-uuid"))]);
        assert!(intent(&mauvais).is_err());
    }

    /// Le chaînon manquant : l'intention d'une action de ligne porte l'identifiant de la
    /// ligne ET le nom de l'action — sinon le module reçoit un appel qu'il ne peut pas situer.
    #[test]
    fn une_action_de_ligne_porte_l_identifiant_de_la_ligne() {
        let autoriser = Action::Invoke {
            label: None,
            name: "autoriser".into(),
            operation: "autoriser".into(),
            entity: Some("autorisation".into()),
        };
        let intent = intent_of(
            Some(autoriser),
            "autoriser",
            Some("autorisation"),
            Some("cap-camera".into()),
            Vec::new(),
        );
        assert_eq!(
            intent,
            Intent::Invoke {
                action: "autoriser".into(),
                operation: "autoriser".into(),
                entity: Some("autorisation".into()),
                id: Some("cap-camera".into()),
                values: vec![],
            }
        );

        let retirer = Action::Delete {
            label: None,
            name: "retirer".into(),
            entity: "autorisation".into(),
        };
        assert_eq!(
            intent_of(
                Some(retirer),
                "retirer",
                Some("autorisation"),
                Some("cap-camera".into()),
                Vec::new(),
            ),
            Intent::Delete {
                action: "retirer".into(),
                entity: "autorisation".into(),
                id: Some("cap-camera".into()),
            }
        );
    }
}

#[cfg(test)]
mod tests_fil {
    //! Le corps du fil, mesuré sans DOM : ce qu'un journal d'outil devient, ce qu'une fenêtre
    //! de fil montre, ce qu'un avis annonce, ce qu'une carte de question propose.
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn a_first_history_page_can_wait_and_retry_without_any_messages() {
        let mut frame = FilFenetre {
            scope: "conversation-1".into(),
            opened: 0,
            older_moves: 0,
            newer_moves: 0,
            start: 0,
            total: 0,
            state: FilEtat::Vide,
            target: None,
            target_applied: None,
            target_error: None,
            reveal_target: None,
            history: Some(History {
                loading: true,
                ..Default::default()
            }),
        };
        assert!(frame.ready());
        assert!(frame.show_older());
        assert!(!frame.can_request());
        assert_eq!(frame.older_label(), text::OLDER_LOADING);
        frame.history = Some(History {
            error: Some("first page failed".into()),
            ..Default::default()
        });
        assert!(frame.ready());
        assert!(
            frame.can_request(),
            "Older also retries a failed first page"
        );
        assert_eq!(frame.older_label(), text::OLDER_RETRY);
        frame.history = Some(History::default());
        assert!(
            !frame.ready(),
            "a completed empty history is genuinely empty"
        );
        assert!(!frame.show_older());
        frame.state = FilEtat::Refuse("not permitted".into());
        frame.history = Some(History {
            has_more: true,
            ..Default::default()
        });
        assert!(!frame.ready());
        assert!(!frame.can_request(), "pagination cannot override a refusal");
    }

    // ---- le champ d'une entité d'un module requis --------------------------------------

    fn module_requerant(entites: &[&str], requis: &[&str]) -> ModuleDescriptor {
        let entites: Vec<_> = entites
            .iter()
            .map(|n| json!({"name": n, "fields": [{"name": "contenu", "ty": "text"}]}))
            .collect();
        let requis: Vec<_> = requis
            .iter()
            .map(|n| json!({"name": n, "version": "*"}))
            .collect();
        ModuleDescriptor::from_json(
            &json!({"name": if requis.is_empty() { "socle" } else { "atelier" },
                "version": "1.0.0", "requires": requis, "entities": entites})
            .to_string(),
        )
        .expect("module")
    }

    /// LE défaut de l'appareil : une bulle dont l'entité appartient à un module REQUIS lisait
    /// le champ « id » et affichait l'uuid. Avec le descripteur complété, elle lit `contenu`.
    #[test]
    fn le_champ_d_affichage_d_une_entite_d_un_module_requis_est_trouve() {
        let socle = module_requerant(&["message"], &[]);
        let atelier = module_requerant(&[], &["socle"]);
        let voulus = ["content", "text", "body", "message", "contenu"];

        let brut = StoredValue::new(atelier.clone());
        assert_eq!(display_field(brut, "message", &voulus), "id", "la cause");

        let complet = StoredValue::new(atelier.with_required_entities(&[&socle, &atelier]));
        assert_eq!(display_field(complet, "message", &voulus), "contenu");
    }

    // ---- les étapes d'outil d'une bulle --------------------------------------------------

    /// MESURÉ : le journal d'une bulle de l'Atelier est une LISTE d'objets rangée dans le
    /// champ `journal` d'une ligne. La brique `tool_step` lit UNE ligne d'une entité, donc
    /// elle ne peut pas atteindre l'étape d'une bulle : c'est la bulle qui les dessine.
    #[test]
    fn un_journal_de_bulle_devient_des_etapes_lisibles() {
        let journal = json!([
            { "genre": "dit", "texte": "je regarde" },
            { "id": "t1", "genre": "outil", "outil": "lire", "ms": 42,
              "refus": false, "echec": false, "en_cours": false, "resume": "3 lignes" },
            { "id": "t2", "genre": "outil", "outil": "ecrire", "ms": 7,
              "refus": true, "echec": false, "en_cours": false, "resume": "refusé" },
            { "id": "t3", "genre": "outil", "outil": "compiler", "ms": 0,
              "refus": false, "echec": true, "en_cours": false, "resume": "erreur" },
            { "id": "t4", "genre": "outil", "outil": "attendre", "ms": 0,
              "refus": false, "echec": false, "en_cours": true, "resume": "" },
            { "genre": "avis", "texte": "contexte coupé" }
        ]);
        let entrees = step_entries(&journal);
        assert_eq!(entrees.len(), 6, "{entrees:?}");
        assert_eq!(entrees[0], StepEntry::Said("je regarde".into()));
        assert_eq!(
            entrees[1],
            StepEntry::Tool {
                name: "lire".into(),
                state: "fait".into(),
                resume: "3 lignes".into(),
                ms: 42,
                draft_ms: 0
            }
        );
        // Les trois états qui comptent se lisent sans le texte : refusé, échoué, en cours.
        for (entree, attendu) in [
            (&entrees[2], "refusé"),
            (&entrees[3], "échec"),
            (&entrees[4], "en cours"),
        ] {
            let StepEntry::Tool { state, .. } = entree else {
                panic!("une étape d'outil attendue, pas {entree:?}");
            };
            assert_eq!(state, attendu);
        }
        assert_eq!(entrees[5], StepEntry::Noted("contexte coupé".into()));
    }

    #[test]
    fn un_journal_range_en_texte_json_se_lit_comme_un_journal() {
        let brut = json!(r#"[{"outil":"lire","etat":"fait","resume":"ok","ms":3}]"#);
        assert_eq!(
            step_entries(&brut),
            vec![StepEntry::Tool {
                name: "lire".into(),
                state: "fait".into(),
                resume: "ok".into(),
                ms: 3,
                draft_ms: 0
            }]
        );
    }

    /// Une bulle qui n'a pas de journal n'en dessine pas, et un champ qui n'est pas du JSON
    /// ne devient pas une étape inventée : le rendu d'un journal n'est pas un endroit où
    /// deviner.
    #[test]
    fn un_journal_absent_ou_illisible_ne_dessine_rien() {
        for vide in [
            json!(""),
            json!("pas du json"),
            json!("{}"),
            json!([]),
            json!(null),
        ] {
            assert!(
                step_entries(&vide).is_empty(),
                "{vide} a produit des étapes"
            );
        }
        // Un objet sans nom d'outil n'est pas une étape.
        assert!(step_entries(&json!([{"etat": "fait"}])).is_empty());
    }

    /// L'ordre du journal est l'ordre affiché : les phrases (`dit`) et les appels d'outil
    /// s'intercalent dans leur ordre chronologique, pas les outils groupés à la fin.
    #[test]
    fn un_journal_garde_l_ordre_des_phrases_et_des_outils() {
        let journal = json!([
            { "genre": "dit", "texte": "d'abord je regarde" },
            { "id": "t1", "genre": "outil", "outil": "lire", "ms": 42,
              "refus": false, "echec": false, "en_cours": false, "resume": "3 lignes" },
            { "genre": "dit", "texte": "puis j'écris" },
            { "id": "t2", "genre": "outil", "outil": "ecrire", "ms": 7,
              "refus": false, "echec": false, "en_cours": false, "resume": "écrit" }
        ]);
        let noms: Vec<String> = step_entries(&journal)
            .iter()
            .map(|e| match e {
                StepEntry::Said(texte) => format!("dit:{texte}"),
                StepEntry::Tool { name, .. } => format!("outil:{name}"),
                StepEntry::Noted(texte) => format!("avis:{texte}"),
                StepEntry::Intervention(texte) => format!("intervention:{texte}"),
            })
            .collect();
        assert_eq!(
            noms,
            vec![
                "dit:d'abord je regarde",
                "outil:lire",
                "dit:puis j'écris",
                "outil:ecrire"
            ]
        );
    }

    #[test]
    fn une_intervention_se_rend_entre_les_formulations_du_meme_message() {
        let journal = json!(
            r#"[
            {"genre":"dit","texte":"Je prépare."},
            {"genre":"intervention","texte":"Ajoute le schéma.","pieces":"[]"},
            {"genre":"dit","texte":"Avec le schéma…"}
        ]"#
        );
        let entries = step_entries(&journal);
        assert_eq!(
            segmente(&entries),
            vec![
                Segment::Said("Je prépare.".into()),
                Segment::Intervention("Ajoute le schéma.".into()),
                Segment::Said("Avec le schéma…".into()),
            ],
        );
        assert!(prose_de_bulle("Je prépare.\n\nAvec le schéma…", &entries).is_none());
    }

    /// Quand le journal porte les phrases, la prose n'est pas rendue une seconde fois :
    /// le champ `contenu` en est la copie fondue, et le doublerait en repoussant les
    /// outils après tout le texte.
    #[test]
    fn la_prose_n_est_pas_doublee_quand_le_journal_porte_les_phrases() {
        let dit_outil = vec![
            StepEntry::Said("je regarde".into()),
            StepEntry::Tool {
                name: "lire".into(),
                state: "fait".into(),
                resume: "3 lignes".into(),
                ms: 42,
                draft_ms: 0,
            },
            StepEntry::Said("voici".into()),
        ];
        assert_eq!(
            prose_de_bulle("je regarde\n\nvoici", &dit_outil),
            None,
            "le texte est déjà dans le journal"
        );

        // Sans phrase dans le journal, la prose est le contenu de la ligne.
        let outils_seuls = vec![StepEntry::Tool {
            name: "lire".into(),
            state: "fait".into(),
            resume: String::new(),
            ms: 0,
            draft_ms: 0,
        }];
        assert_eq!(
            prose_de_bulle("un texte", &outils_seuls),
            Some("un texte".to_string())
        );
        // Un texte blanc ne se rend jamais.
        assert_eq!(prose_de_bulle("   ", &[]), None);
    }

    // ---- le regroupement des outils d'une bulle ------------------------------------------

    /// Trois outils qui se suivent forment UN groupe d'une ligne, qui les nomme tous.
    #[test]
    fn trois_outils_consecutifs_forment_un_groupe_qui_les_nomme() {
        let outils = vec![
            StepEntry::Tool {
                name: "architecture".into(),
                state: "fait".into(),
                resume: "…".into(),
                ms: 67,
                draft_ms: 0,
            },
            StepEntry::Tool {
                name: "doc_forge".into(),
                state: "fait".into(),
                resume: "…".into(),
                ms: 1,
                draft_ms: 0,
            },
            StepEntry::Tool {
                name: "read_module".into(),
                state: "fait".into(),
                resume: "…".into(),
                ms: 90,
                draft_ms: 0,
            },
        ];
        let segments = segmente(&outils);
        assert_eq!(segments.len(), 1, "{segments:?}");
        let Segment::Tools(groupe) = &segments[0] else {
            panic!("un groupe attendu, pas {segments:?}");
        };
        assert_eq!(groupe.len(), 3);
        let label = tool_group_label(groupe);
        assert_eq!(
            label, "3 outils · architecture, doc_forge, read_module · 158 ms",
            "la ligne nomme les trois outils et la durée totale"
        );
    }

    fn outil(name: &str, state: &str, ms: i64) -> StepEntry {
        StepEntry::Tool {
            name: name.into(),
            state: state.into(),
            resume: String::new(),
            ms,
            draft_ms: 0,
        }
    }

    /// Un appel dont l'écriture a été mesurée.
    fn outil_ecrit(name: &str, state: &str, ms: i64, draft_ms: i64) -> StepEntry {
        StepEntry::Tool {
            name: name.into(),
            state: state.into(),
            resume: String::new(),
            ms,
            draft_ms,
        }
    }

    /// Le cas rapporté : un appel affiché « 64 ms » qui a mis 45 s à s'écrire. Le temps lu
    /// est le total, et les deux parts sont nommées.
    #[test]
    fn le_temps_d_une_etape_compte_l_ecriture_de_l_appel() {
        assert_eq!(
            step_time(StepKind::Done, 64, 45_000),
            Some((
                "45 s (rédaction 45 s · exécution 64 ms)".into(),
                "rédaction 45 s · exécution 64 ms".into()
            ))
        );
        // Sans mesure d'écriture, rien ne change : la durée d'exécution seule.
        assert_eq!(
            step_time(StepKind::Done, 64, 0),
            Some(("64 ms".into(), String::new()))
        );
        assert_eq!(step_time(StepKind::Done, 0, 0), None);
        // Tant que l'étape est ouverte, seule l'écriture est connue.
        for ouverte in [StepKind::Drafting, StepKind::Running] {
            assert_eq!(
                step_time(ouverte, 0, 12_000)
                    .map(|(texte, _)| texte)
                    .as_deref(),
                Some("rédaction 12 s")
            );
            assert_eq!(step_time(ouverte, 0, 0), None);
        }
        // Un échec garde son total.
        assert_eq!(
            step_time(StepKind::Failed, 500, 2_000)
                .map(|(texte, _)| texte)
                .as_deref(),
            Some("2.5 s (rédaction 2.0 s · exécution 500 ms)")
        );
    }

    /// Le journal dit qu'un appel s'écrit (`en_redaction`) et combien de temps il y a mis.
    #[test]
    fn un_appel_en_redaction_se_lit_du_journal_et_son_groupe_le_dit() {
        let journal = json!([
            { "genre": "outil", "outil": "execute", "en_redaction": true, "redaction_ms": 3000 },
            { "genre": "outil", "outil": "lire", "ms": 64, "redaction_ms": 45000,
              "en_cours": false }
        ]);
        let entrees = step_entries(&journal);
        assert_eq!(entrees[0], outil_ecrit("execute", "en rédaction", 0, 3000));
        assert_eq!(entrees[1], outil_ecrit("lire", "fait", 64, 45_000));
        assert_eq!(StepKind::of("en rédaction"), StepKind::Drafting);
        assert_eq!(StepKind::Drafting.slug(), "redaction");
        // Le groupe n'est pas fini tant qu'un appel s'écrit, et son temps compte l'écriture.
        assert_eq!(tool_group_kind(&entrees), StepKind::Drafting);
        assert_eq!(
            tool_group_label(&entrees),
            "2 outils · execute, lire · en rédaction · 48 s"
        );
        // Un outil qui tourne l'emporte sur un appel qui s'écrit.
        let mixte = vec![
            outil("a", "en cours", 0),
            outil_ecrit("b", "en rédaction", 0, 10),
        ];
        assert_eq!(tool_group_kind(&mixte), StepKind::Running);
    }

    // ---- l'issue du groupe et l'anneau des outils ---------------------------------------

    /// Un seul échec ne fait plus basculer le cartouche au rouge : la majorité (strictement
    /// plus de la moitié) doit échouer. L'anneau, lui, garde un arc par outil.
    #[test]
    fn le_groupe_ne_passe_en_erreur_que_si_la_majorite_echoue() {
        let un_echec_sur_trois = vec![
            outil("a", "fait", 1),
            outil("b", "fait", 1),
            outil("c", "échec", 1),
        ];
        assert_eq!(tool_group_kind(&un_echec_sur_trois), StepKind::Done);

        let deux_sur_trois = vec![
            outil("a", "échec", 1),
            outil("b", "échec", 1),
            outil("c", "fait", 1),
        ];
        assert_eq!(tool_group_kind(&deux_sur_trois), StepKind::Failed);

        let tous = vec![outil("a", "échec", 1), outil("b", "refusé", 1)];
        assert_eq!(tool_group_kind(&tous), StepKind::Failed);
    }

    /// L'anneau donne un arc égal par outil, coloré par son issue, et une annonce qui dit le
    /// décompte. La géométrie est pure : elle se mesure sans navigateur.
    #[test]
    fn l_anneau_donne_un_arc_par_outil_et_son_decompte() {
        let outils = vec![
            outil("a", "fait", 0),
            outil("b", "échec", 0),
            outil("c", "fait", 0),
            outil("d", "en cours", 0),
        ];
        let arcs = ring_arcs(&outils);
        assert_eq!(arcs.len(), 4);
        assert_eq!(arcs[0].0, 0.0);
        assert_eq!(arcs[1].0, 90.0);
        assert_eq!(arcs[2].0, 180.0);
        assert_eq!(arcs[3].0, 270.0);
        // 1/4 du cercle = 25 unités, moins le jour de 1 = 24.
        assert_eq!(arcs[0].1, 24.0);
        assert_eq!(arcs[1].2, RingEtat::Echec);
        assert_eq!(arcs[3].2, RingEtat::EnCours);

        assert_eq!(ring_label(&outils), "2 outils sur 4 ont réussi");
        assert_eq!(
            tool_ring_svg(&outils).map(|svg| svg.matches("<circle").count()),
            Some(5), // la piste + 4 arcs
        );
        // Un outil unique : pas de jour, un cercle plein.
        let seul = vec![outil("a", "fait", 0)];
        assert_eq!(ring_arcs(&seul), vec![(0.0, 100.0, RingEtat::Fait)]);
        assert_eq!(ring_label(&seul), "1 outil sur 1 a réussi");
    }

    // ---- l'horodatage et le tour ---------------------------------------------------------

    /// Le numéro de tour se lit dans le journal (le `tour` de chaque `dit`) : il n'y a pas de
    /// champ dédié sur la ligne. Un journal sans `dit` n'a pas de tour.
    #[test]
    fn le_numero_de_tour_vient_du_journal_et_rien_d_autre() {
        let journal = json!([
            { "genre": "dit", "texte": "a", "tour": 1 },
            { "genre": "outil", "outil": "x" },
            { "genre": "dit", "texte": "b", "tour": 2 }
        ]);
        assert_eq!(tour_de_journal(&journal), Some(2));
        assert_eq!(tour_de_journal(&json!([])), None);
        assert_eq!(
            tour_de_journal(&json!([{"genre": "outil", "outil": "x"}])),
            None
        );
        // La forme texte JSON du journal se lit aussi.
        assert_eq!(
            tour_de_journal(&json!(r#"[{"genre":"dit","texte":"a","tour":3}]"#)),
            Some(3)
        );
    }

    /// Un horodatage ISO se lit en millisecondes, et le libellé relatif suit les seuils :
    /// « à l'instant », « il y a N min », « il y a N h », puis la date-heure absolue.
    #[test]
    fn l_heure_se_lit_en_relatif_puis_en_absolu() {
        assert_eq!(horodatage_ms("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(horodatage_ms("1970-01-01T00:00:01Z"), Some(1000.0));
        assert_eq!(horodatage_ms("1970-01-01T00:00:00.500Z"), Some(500.0));
        assert_eq!(horodatage_ms("1970-01-01T00:00:00.5009Z"), Some(500.0));
        assert_eq!(horodatage_ms("pas une date"), None);
        assert_eq!(horodatage_ms("1970-13-01T00:00:00Z"), None);

        let debut = "1970-01-01T00:00:00Z";
        assert_eq!(heure_relative(debut, 0.0), "à l'instant");
        assert_eq!(heure_relative(debut, 120_000.0), "il y a 2 min");
        assert_eq!(heure_relative(debut, 3_600_000.0), "il y a 1 h");
        assert_eq!(
            heure_relative(debut, 2.0 * 86_400_000.0),
            "1970-01-01 00:00"
        );
        // Un horodatage illisible ne fabrique pas une heure.
        assert_eq!(heure_relative("???", 0.0), "");
    }

    /// L'état d'une étape se lit en français comme en anglais : c'est le journal de
    /// l'Atelier (« fait », « en cours », « refusé », « échec ») qui tombait en « neutre ».
    #[test]
    fn l_etat_d_un_outil_se_lit_en_francais_comme_en_anglais() {
        for (etat, issue, slug) in [
            ("fait", StepKind::Done, "fait"),
            ("succeeded", StepKind::Done, "fait"),
            ("en cours", StepKind::Running, "en-cours"),
            ("running", StepKind::Running, "en-cours"),
            ("échec", StepKind::Failed, "echec"),
            ("FAILED", StepKind::Failed, "echec"),
            ("refusé", StepKind::Refused, "refuse"),
            ("sans effet", StepKind::NoEffect, "sans-effet"),
            ("pending", StepKind::Waiting, "attente"),
            ("arrêté", StepKind::Stopped, "arrete"),
            ("cancelled", StepKind::Stopped, "arrete"),
            ("quelque chose", StepKind::Other, "autre"),
        ] {
            assert_eq!(StepKind::of(etat), issue, "{etat}");
            assert_eq!(StepKind::of(etat).slug(), slug, "{etat}");
        }
        // Et le ton suit : un refus français n'est plus gris.
        assert_eq!(step_tone("refusé"), DesignTone::Danger);
        assert_eq!(step_tone("fait"), DesignTone::Ok);
        assert_eq!(step_tone("en cours"), DesignTone::Info);
    }

    /// Le journal de l'Atelier porte l'issue en drapeaux : chacun se lit, « sans effet »
    /// compris, et un outil en cours ne passe jamais pour fait.
    #[test]
    fn les_drapeaux_du_journal_donnent_l_issue_de_chaque_outil() {
        let journal = json!([
            {"genre": "outil", "outil": "a", "ms": 12, "en_cours": false, "refus": false},
            {"genre": "outil", "outil": "b", "ms": 0, "en_cours": true},
            {"genre": "outil", "outil": "c", "ms": 3, "refus": true},
            {"genre": "outil", "outil": "d", "ms": 4, "echec": true},
            {"genre": "outil", "outil": "e", "ms": 5, "sans_effet": true},
        ]);
        let issues: Vec<StepKind> = step_entries(&journal)
            .iter()
            .map(|entree| match entree {
                StepEntry::Tool { state, .. } => StepKind::of(state),
                autre => panic!("un outil attendu, pas {autre:?}"),
            })
            .collect();
        assert_eq!(
            issues,
            vec![
                StepKind::Done,
                StepKind::Running,
                StepKind::Refused,
                StepKind::Failed,
                StepKind::NoEffect
            ]
        );
    }

    /// La ligne repliée dit ce qui s'est passé : un groupe tourne tant qu'un outil tourne,
    /// il est en erreur dès qu'un outil a échoué ou a été refusé, et sa durée est la somme
    /// des durées que les étapes PORTENT — une étape sans durée n'en invente pas.
    #[test]
    fn la_ligne_d_un_groupe_dit_l_issue_et_la_duree_reelle() {
        // (a) Un outil, fait.
        let un = vec![outil("list_modules", "fait", 20)];
        assert_eq!(tool_group_kind(&un), StepKind::Done);
        assert_eq!(tool_group_label(&un), "1 outil · list_modules · 20 ms");

        // (c) Un outil en cours : le groupe tourne, et la durée est celle des outils finis.
        let en_cours = vec![
            outil("list_modules", "fait", 1),
            outil("demander_choix", "en cours", 0),
        ];
        assert_eq!(tool_group_kind(&en_cours), StepKind::Running);
        assert_eq!(
            tool_group_label(&en_cours),
            "2 outils · list_modules, demander_choix · en cours · 1 ms"
        );

        // (d) Des outils en erreur : comptés, et le groupe le dit.
        let erreurs = vec![
            outil("list_modules", "fait", 25),
            outil("rows", "refusé", 1),
            outil("graph_node", "échec", 0),
        ];
        assert_eq!(tool_group_kind(&erreurs), StepKind::Failed);
        assert_eq!(
            tool_group_label(&erreurs),
            "3 outils · list_modules, rows, graph_node · 2 en erreur · 26 ms"
        );

        // (e) La personne a arrêté : le groupe le dit, et ne compte pas une erreur.
        let arretes = vec![outil("rows", "fait", 6), outil("web_search", "arrêté", 20)];
        assert_eq!(tool_group_kind(&arretes), StepKind::Stopped);
        assert_eq!(
            tool_group_label(&arretes),
            "2 outils · rows, web_search · arrêté · 26 ms"
        );
        let anneau = tool_ring_svg(&arretes).unwrap();
        assert!(anneau.contains("var(--vw-muted") && !anneau.contains("var(--vw-danger"));
        assert_eq!(ring_label(&arretes), "1 outil sur 2 a réussi");

        // Aucune durée dans le journal : la ligne n'en affiche pas, elle n'écrit pas « 0 ms ».
        let sans_duree = vec![outil("lire", "fait", 0), outil("ecrire", "fait", 0)];
        assert_eq!(tool_group_tail(&sans_duree), None);
        assert_eq!(tool_group_label(&sans_duree), "2 outils · lire, ecrire");
    }

    /// Un texte de l'agent entre deux outils coupe le groupe : quatre outils, deux groupes,
    /// et le texte garde sa place chronologique.
    #[test]
    fn un_texte_entre_deux_outils_coupe_le_groupe() {
        let entries = vec![
            StepEntry::Tool {
                name: "a".into(),
                state: "fait".into(),
                resume: String::new(),
                ms: 1,
                draft_ms: 0,
            },
            StepEntry::Tool {
                name: "b".into(),
                state: "fait".into(),
                resume: String::new(),
                ms: 1,
                draft_ms: 0,
            },
            StepEntry::Said("je regarde".into()),
            StepEntry::Tool {
                name: "c".into(),
                state: "fait".into(),
                resume: String::new(),
                ms: 1,
                draft_ms: 0,
            },
            StepEntry::Tool {
                name: "d".into(),
                state: "fait".into(),
                resume: String::new(),
                ms: 1,
                draft_ms: 0,
            },
        ];
        let segments = segmente(&entries);
        assert_eq!(
            segments,
            vec![
                Segment::Tools(vec![
                    StepEntry::Tool {
                        name: "a".into(),
                        state: "fait".into(),
                        resume: String::new(),
                        ms: 1,
                        draft_ms: 0,
                    },
                    StepEntry::Tool {
                        name: "b".into(),
                        state: "fait".into(),
                        resume: String::new(),
                        ms: 1,
                        draft_ms: 0,
                    },
                ]),
                Segment::Said("je regarde".into()),
                Segment::Tools(vec![
                    StepEntry::Tool {
                        name: "c".into(),
                        state: "fait".into(),
                        resume: String::new(),
                        ms: 1,
                        draft_ms: 0,
                    },
                    StepEntry::Tool {
                        name: "d".into(),
                        state: "fait".into(),
                        resume: String::new(),
                        ms: 1,
                        draft_ms: 0,
                    },
                ]),
            ],
            "le texte coupe le groupe, les outils qui se suivent se regroupent"
        );
    }

    /// Le résultat brut d'un outil ne fait pas partie de la ligne de groupe : replié, il ne
    /// s'ouvre que sur demande.
    #[test]
    fn le_resultat_brut_ne_est_pas_deverse_dans_la_ligne_de_groupe() {
        let outils = vec![StepEntry::Tool {
            name: "read_module".into(),
            state: "fait".into(),
            resume: "{\"compile\":{},\"enabled\":true}".into(),
            ms: 90,
            draft_ms: 0,
        }];
        let label = tool_group_label(&outils);
        assert!(
            !label.contains("compile"),
            "le brut n'est pas dans la ligne : {label}"
        );
        assert!(label.contains("read_module"), "{label}");
    }

    // ---- la fenêtre du fil ---------------------------------------------------------------

    /// La règle qui compte : un fil se lit par le BAS, et élargir la fenêtre ne perd rien.
    #[test]
    fn une_fenetre_de_fil_montre_les_derniers_et_grandit_vers_le_haut() {
        // 5 messages, fenêtre de 2 : les 2 derniers, 3 cachés en haut.
        assert_eq!(thread_window(5, 2), (3, 2));
        // On élargit de 2 : les 4 derniers, dont les 2 déjà affichés. Rien n'est perdu.
        assert_eq!(thread_window(5, 4), (1, 4));
        // Plus large que le fil : tout, rien de caché.
        assert_eq!(thread_window(5, 40), (0, 5));
        assert_eq!(thread_hidden(5, 40), 0);
        // Une fenêtre nulle ou un fil vide ne cachent rien.
        assert_eq!(thread_hidden(0, 40), 0);
        assert_eq!(thread_window(5, 0), (5, 0));
    }

    /// Mesure de la propriété qui compte, sur toutes les tailles : la fenêtre élargie
    /// CONTIENT la fenêtre étroite, et la fin du fil est toujours visible.
    #[test]
    fn elargir_la_fenetre_garde_ce_qui_etait_deja_affiche() {
        for total in 0..12usize {
            for pas in 1..=4u32 {
                let (mut premier, _) = thread_window(total, pas as usize);
                let mut vu = Vec::new();
                for fenetre in 1..=6u32 {
                    let (debut, _) = thread_window(total, (pas * fenetre) as usize);
                    assert!(
                        debut <= premier,
                        "élargir a caché un message (total {total}, pas {pas})"
                    );
                    premier = debut;
                    vu.push(debut);
                }
                let fin = thread_window(total, u32::MAX as usize);
                assert_eq!(fin, (0, total), "une fenêtre immense montre tout");
            }
        }
    }

    // ---- ce qu'un avis annonce ------------------------------------------------------------

    #[test]
    fn un_avis_ne_se_dessine_que_s_il_a_quelque_chose_a_dire() {
        assert_eq!(annonce(None), None);
        assert_eq!(annonce(Some(&json!(null))), None);
        assert_eq!(annonce(Some(&json!(""))), None);
        assert_eq!(annonce(Some(&json!("   "))), None);
        assert_eq!(
            annonce(Some(&json!("Le travail est plus long que prévu."))),
            Some("Le travail est plus long que prévu.".into())
        );
        // Un champ qui n'est pas du texte s'annonce quand même : 3 tentatives, c'est un fait.
        assert_eq!(annonce(Some(&json!(3))), Some("3".into()));
    }

    /// Un indicateur d'activité ne montre que ce qu'il sait.
    #[test]
    fn une_duree_inconnue_ne_laisse_pas_de_tiret() {
        let dit = |row: Value| activity(Some(&row), Some("phase"), Some("duree"));
        for row in [
            json!({"phase": "t'écoute"}),
            json!({"phase": "t'écoute", "duree": ""}),
        ] {
            assert_eq!(dit(row), Some(("t'écoute".into(), None)));
        }
        assert_eq!(
            dit(json!({"phase": "réfléchit", "duree": "3 s"})),
            Some(("réfléchit".into(), Some("3 s".into())))
        );
        assert_eq!(dit(json!({"phase": " ", "duree": "3 s"})), None, "au repos");
    }

    // ---- une carte de question ------------------------------------------------------------

    #[test]
    fn les_choix_d_une_question_se_lisent_en_liste_ou_en_texte() {
        assert_eq!(
            choice_list(&json!(["Budget", "Sport"])),
            vec!["Budget".to_string(), "Sport".to_string()]
        );
        assert_eq!(
            choice_list(&json!(r#"["Budget","Sport"]"#)),
            vec!["Budget".to_string(), "Sport".to_string()]
        );
        // Un choix unique écrit comme un texte ne disparaît pas : il vaut UN choix.
        assert_eq!(choice_list(&json!("Budget")), vec!["Budget".to_string()]);
        assert!(choice_list(&json!("")).is_empty());
        assert!(choice_list(&json!(null)).is_empty());
    }

    /// La carte de question d'un fil : son texte, ses choix, la réponse déjà donnée.
    #[test]
    fn une_carte_de_question_se_lit_dans_les_champs_que_le_module_nomme() {
        let module = ModuleDescriptor::from_json(
            &json!({
                "name": "atelier", "version": "1.0.0",
                "entities": [{
                    "name": "demande", "plural": "demandes",
                    "fields": [
                        {"name": "texte", "ty": "string"},
                        {"name": "choix", "ty": {"list": "string"}},
                        {"name": "reponse", "ty": "string", "optional": true}
                    ]
                }],
                "views": []
            })
            .to_string(),
        )
        .expect("le module se lit");
        let brique = Brick::Question {
            entity: "demande".into(),
            filter: None,
            text: "texte".into(),
            options: "choix".into(),
            answer: Some("reponse".into()),
        };
        let mut module = module;
        module.normalize();
        if let Some(entite) = brique.entity() {
            assert_eq!(entite, "demande");
        }

        let snapshot = Snapshot::new().with(
            "demande",
            Feed::Ready(vec![json!({
                "id": "question-1", "texte": "Sur quoi ?", "choix": ["Budget", "Sport"],
                "reponse": ""
            })]),
        );
        let lecture = crate::views::state::brick_reading(&brique, &snapshot)
            .expect("une carte de question lit une entité");
        let rows = lecture.rows().expect("une question posée");
        assert_eq!(rows.rows.len(), 1);
        assert_eq!(
            data::display(data::value_of(rows.rows[0], "texte")),
            "Sur quoi ?"
        );
        assert!(annonce(data::value_of(rows.rows[0], "reponse")).is_none());
        assert_eq!(
            choice_list(data::value_of(rows.rows[0], "choix").expect("les choix")),
            vec!["Budget".to_string(), "Sport".to_string()]
        );
        assert_eq!(
            data::value_of(rows.rows[0], "id").and_then(Value::as_str),
            Some("question-1"),
            "l'identifiant du guichet est ce que la réponse doit nommer"
        );
    }

    /// Le contrat refuse une carte de question dont les champs n'existent pas : une vue
    /// fausse se dit à la validation, pas à l'écran.
    #[test]
    fn une_carte_de_question_sur_un_champ_inconnu_est_refusee() {
        let module = ModuleDescriptor::from_json(
            &json!({
                "name": "atelier", "version": "1.0.0",
                "entities": [{"name": "demande", "plural": "demandes",
                    "fields": [{"name": "texte", "ty": "string"}]}],
                "views": [{ "name": "fil", "surface": "chat", "root": {"type": "leaf",
                    "brick": {"type": "question", "entity": "demande", "text": "texte",
                              "options": "choix"}}}]
            })
            .to_string(),
        )
        .expect("le module se lit");
        let refus = module
            .check(
                &this_descriptor::CustomRegistry::default(),
                this_descriptor::CheckProfile::Compiled,
            )
            .expect_err("un champ lu qui n'existe pas est refusé");
        let codes: Vec<&str> = refus.iter().map(|i| i.code.0.as_str()).collect();
        assert!(
            codes
                .iter()
                .any(|code| code.ends_with("view_field_unknown")),
            "{codes:?}"
        );
    }

    // ---- le fil par ligne ---------------------------------------------------------------

    /// Les champs d'une entité `message` : `contenu` porte le texte, `role` porte l'auteur.
    fn champs_message() -> ChampsBulle {
        ChampsBulle {
            content: "contenu".into(),
            author: None,
            role: Some("role".into()),
            state: None,
            steps: None,
            representation: None,
            presentations: Some("presentations".into()),
            horodatage: None,
            duree: None,
        }
    }

    #[test]
    fn une_presentation_seule_est_visible_et_reste_une_reference_historique() {
        let reference = json!({"type":"module_view","format":1,"id":"card-1","mode":"historical",
            "module":{"name":"counter","version":"1.0.0","view":"main"},
            "fallback":"<script>plain fallback</script>"});
        let snapshot = Snapshot::new().with(
            "message",
            Feed::Ready(vec![
                json!({"id":"m1","role":"agent","presentations":[reference]}),
                json!({"id":"m2","role":"agent"}),
            ]),
        );
        let row = ligne_en_bulle(&snapshot, "message", "m1", &champs_message(), true).unwrap();
        assert!(!bulle_vide(&row));
        assert!(
            row.representation.is_none(),
            "historical data must never become an iframe path"
        );
        assert_eq!(row.presentations.len(), 1);
        assert_eq!(
            row.presentations[0].fallback,
            "<script>plain fallback</script>"
        );
        let absent = ligne_en_bulle(&snapshot, "message", "m2", &champs_message(), true).unwrap();
        assert!(absent.presentations.is_empty());
        let undeclared = ChampsBulle {
            presentations: None,
            ..champs_message()
        };
        let row = ligne_en_bulle(&snapshot, "message", "m1", &undeclared, true).unwrap();
        assert!(row.presentations.is_empty());
    }

    /// L'encart et les mentions d'hôte se lisent dans la ligne, bornés ; une forme
    /// inattendue ne dessine rien, et un encart seul suffit à ce qu'une bulle existe.
    #[test]
    fn l_encart_et_les_mentions_d_hote_se_lisent_dans_la_ligne() {
        let snapshot = Snapshot::new().with(
            "message",
            Feed::Ready(vec![
                json!({"id": "m1", "contenu": "Écrit complet.", "role": "agent",
                    (MESSAGE_ANNEXE_FIELD): {"titre": "Dit à voix haute", "detail": " plus court ",
                        "lignes": ["Une phrase.", "  ", 3, "Deux."], "ton": "attention"},
                    (MESSAGE_META_FIELD): ["voix Théo", "", 7, "A relu 3 notes"]}),
                json!({"id": "m2", "contenu": "x", "role": "agent",
                    (MESSAGE_ANNEXE_FIELD): {"detail": "sans titre"}, (MESSAGE_META_FIELD): "pas une liste"}),
                json!({"id": "m3", "role": "agent", (MESSAGE_ANNEXE_FIELD): {"titre": "Seul", "ton": "inconnu"}}),
            ]),
        );
        let champs = champs_message();
        let bulle = ligne_en_bulle(&snapshot, "message", "m1", &champs, true).unwrap();
        assert_eq!(
            bulle.annexe,
            Some(Annexe {
                titre: "Dit à voix haute".into(),
                detail: Some("plus court".into()),
                lignes: vec!["Une phrase.".into(), "Deux.".into()],
                ton: "attention",
            })
        );
        assert_eq!(
            bulle.meta,
            vec!["voix Théo".to_string(), "A relu 3 notes".into()]
        );
        let sans = ligne_en_bulle(&snapshot, "message", "m2", &champs, true).unwrap();
        assert!(sans.annexe.is_none());
        assert!(sans.meta.is_empty());
        let seule = ligne_en_bulle(&snapshot, "message", "m3", &champs, true).unwrap();
        assert_eq!(seule.annexe.as_ref().map(|a| a.ton), Some("neutre"));
        assert!(
            !bulle_vide(&seule),
            "un encart seul est quelque chose à montrer"
        );
        let long = "é".repeat(ANNEXE_TEXTE_MAX + 5);
        let borne = annexe_de(Some(&json!({"titre": long}))).unwrap();
        assert_eq!(borne.titre.chars().count(), ANNEXE_TEXTE_MAX + 1);
        assert!(borne.titre.ends_with('…'));
    }

    /// Une bulle ne lit QUE sa ligne : les champs extraits viennent de la ligne dont on
    /// donne l'`id`, jamais d'une autre, et une ligne absente ne dessine rien.
    #[test]
    fn une_bulle_ne_lit_que_sa_ligne() {
        let snapshot = Snapshot::new().with(
            "message",
            Feed::Ready(vec![
                json!({"id": "m1", "contenu": "premier", "role": "utilisateur"}),
                json!({"id": "m2", "contenu": "deuxième", "role": "module"}),
                json!({"id": "m3", "contenu": "réponse", "role": "agent",
                    (MESSAGE_DEBIT_FIELD): {"label": "66 tok/s moy.", "title": "moyenne décodage 66 tok/s"}}),
            ]),
        );
        let champs = champs_message();
        let bulle = ligne_en_bulle(&snapshot, "message", "m2", &champs, false).expect("m2 existe");
        assert_eq!(bulle.text, "deuxième");
        assert_eq!(bulle.role, "module");
        assert!(bulle.debit.is_none());
        let reponse = ligne_en_bulle(&snapshot, "message", "m3", &champs, false).unwrap();
        assert_eq!(
            reponse.debit,
            Some(("66 tok/s moy.".into(), "moyenne décodage 66 tok/s".into()))
        );
        // Une ligne absente : rien, pas la première ligne du feed.
        assert!(ligne_en_bulle(&snapshot, "message", "absent", &champs, false).is_none());
    }

    /// Un tour qui vient de s'ouvrir n'a rien reçu : sa ligne n'a ni contenu ni journal. Elle
    /// ne se lit PAS comme un tiret (« — » veut dire « je ne sais pas » dans une cellule, pas
    /// « j'attends » dans un fil), et une bulle qui n'a rien à montrer ne se dessine pas.
    #[test]
    fn une_bulle_sans_contenu_ne_montre_ni_tiret_ni_cadre() {
        let snapshot = Snapshot::new().with(
            "message",
            Feed::Ready(vec![
                // Le tour ouvert de l'Atelier : champs vides absents de la ligne.
                json!({"id": "vivant", "role": "agent", "etat": "en_cours"}),
                json!({"id": "nul", "role": "agent", "contenu": null}),
                json!({"id": "blanc", "role": "agent", "contenu": "  \n"}),
                json!({"id": "outil", "role": "agent",
                       "journal": [{"outil": "lire", "en_cours": true}]}),
                json!({"id": "plein", "role": "agent", "contenu": "bonjour"}),
            ]),
        );
        let champs = ChampsBulle {
            steps: Some("journal".into()),
            state: Some("etat".into()),
            ..champs_message()
        };
        let bulle = |id: &str| ligne_en_bulle(&snapshot, "message", id, &champs, true).unwrap();
        for id in ["vivant", "nul", "blanc"] {
            let ligne = bulle(id);
            assert!(!ligne.text.contains(text::DASH), "{id} : {:?}", ligne.text);
            assert_eq!(prose_de_bulle(&ligne.text, &ligne.entries), None, "{id}");
            assert!(bulle_vide(&ligne), "{id} n'a rien à montrer");
        }
        // Un outil en cours, sans un mot : la bulle existe, elle montre son outil.
        assert!(!bulle_vide(&bulle("outil")));
        assert!(!bulle_vide(&bulle("plein")));
        assert_eq!(bulle("plein").text, "bonjour");
    }

    /// Sans `representation` dans la brique, la bulle ne lit aucun chemin : une ligne qui
    /// porte pourtant un champ `rendu` s'affiche exactement comme avant (texte seul).
    #[test]
    fn une_bulle_sans_representation_ne_lit_aucun_chemin() {
        let snapshot = Snapshot::new().with(
            "message",
            Feed::Ready(vec![
                json!({"id": "m1", "contenu": "bonjour", "role": "module", "rendu": "ui/graphe.html"}),
            ]),
        );
        let bulle = ligne_en_bulle(&snapshot, "message", "m1", &champs_message(), false).unwrap();
        assert_eq!(bulle.representation, None);
        assert_eq!(bulle.text, "bonjour");
        assert!(!bulle_vide(&bulle));
    }

    /// Avec `representation`, la bulle lit le chemin dans SA ligne : blanc ou absent, il ne
    /// désigne rien. Une page sans texte se dessine (elle a quelque chose à montrer), et ce
    /// chemin-là passe le garde du nœud `html` que `render_html` applique avant de monter.
    /// Le montage DOM lui-même ne se mesure pas ici (il ne tourne que dans le navigateur).
    #[test]
    fn une_bulle_porte_le_chemin_de_sa_ligne_et_le_garde_le_valide() {
        let snapshot = Snapshot::new().with(
            "message",
            Feed::Ready(vec![
                json!({"id": "m1", "contenu": "voici", "role": "module", "rendu": " ui/graphe.html "}),
                json!({"id": "m2", "contenu": "rien", "role": "module", "rendu": "   "}),
                json!({"id": "m3", "role": "module", "rendu": "ui/graphe.html"}),
            ]),
        );
        let champs = ChampsBulle {
            representation: Some("rendu".into()),
            ..champs_message()
        };
        let lue = |id: &str| ligne_en_bulle(&snapshot, "message", id, &champs, false).unwrap();
        assert_eq!(lue("m1").representation.as_deref(), Some("ui/graphe.html"));
        assert_eq!(lue("m2").representation, None);
        assert!(!bulle_vide(&lue("m3")), "une page sans texte se dessine");

        // Le même chemin que `render_html` reçoit : le garde du module l'accepte.
        assert!(this_descriptor::views::html_resolve("billing", "1.0.0", "ui/graphe.html").is_ok());

        // Changer seulement le chemin change la bulle : le `Memo` par ligne la redessine.
        let avec = lue("m1");
        let mut sans = avec.clone();
        sans.representation = None;
        assert_ne!(sans, avec);
    }

    /// Un chemin hors du module, ou qui n'est pas une page HTML, est refusé par le garde
    /// existant (celui du nœud `html`) : la bulle ne monte rien de ce chemin.
    #[test]
    fn un_chemin_de_bulle_hors_module_ou_non_html_est_refuse_par_le_garde() {
        for (path, reason) in [
            ("../secret.html", "html_path_outside_module"),
            ("/modules/autre/1.0.0/x.html", "html_path_outside_module"),
            ("ui/graphe.svg", "html_svg_refused"),
            ("ui/graphe.txt", "html_extension_refused"),
        ] {
            let verdict = this_descriptor::views::html_resolve("billing", "1.0.0", path)
                .map_err(|(code, _)| code);
            assert_eq!(verdict, Err(reason), "{path}");
        }
    }

    /// Le rendu peut ne pas bouger alors que chaque lecture recopie tout le fil.
    /// Vérifier l'identité du tampon pendant l'emprunt, pas un temps dépendant du CPU.
    #[test]
    fn trois_pages_empruntent_le_meme_fil_a_chaque_version() {
        let owner = Owner::new();
        owner.with(|| {
            let lignes = (0..120)
                .map(|i| json!({"id": i.to_string(), "contenu": "texte"}))
                .collect();
            let source = RwSignal::new(Snapshot::new().with("message", Feed::Ready(lignes)));
            let data: Signal<Snapshot> = Memo::new(move |_| source.get()).into();
            let lecteurs: Vec<_> = (0..120)
                .map(|i| {
                    let id = i.to_string();
                    memo_lecture(data, move |snapshot| {
                        let lignes = snapshot.rows("message")?;
                        let texte = snapshot.row("message", &id)?.get("contenu")?.as_str()?;
                        Some((lignes.as_ptr() as usize, texte.len()))
                    })
                })
                .collect();
            for texte in ["texte", "texte en cours", "texte terminé"] {
                source.update(|s| {
                    if let Some(Feed::Ready(lignes)) = s.feeds.get_mut("message") {
                        lignes[119]["contenu"] = json!(texte);
                    }
                });
                let adresse = data.with_untracked(|s| s.rows("message").unwrap().as_ptr() as usize);
                for (i, lecteur) in lecteurs.iter().enumerate() {
                    let attendu = if i == 119 { texte } else { "texte" };
                    assert_eq!(lecteur.get_untracked(), Some((adresse, attendu.len())));
                }
            }
            source.set(Snapshot::new().with("message", Feed::Denied("fermé".into())));
            assert!(lecteurs.iter().all(|l| l.get_untracked().is_none()));
        });
    }

    /// Un fil se lit ligne par ligne : une ligne qui change ne redessine qu'ELLE. C'est la
    /// propriété que le `Memo` par `id` de `bubble_ligne` garantit, mesurée sur le vrai
    /// moteur réactif (sans DOM) : trois lignes, on change la deuxième, seul son rendu
    /// s'exécute.
    #[test]
    fn une_ligne_qui_change_ne_redessine_que_sa_bulle() {
        let owner = Owner::new();
        owner.set();

        let champs = champs_message();
        let lignes = vec![
            json!({"id": "m1", "contenu": "premier", "role": "utilisateur"}),
            json!({"id": "m2", "contenu": "deuxième", "role": "module"}),
            json!({"id": "m3", "contenu": "troisième", "role": "module"}),
        ];
        let data = RwSignal::new(Snapshot::new().with("message", Feed::Ready(lignes.clone())));

        // Ce que `bubble_ligne` fait : un `Memo` par ligne (la lecture de la bulle), et une
        // fermeture de rendu qui compte chacune de ses exécutions — c'est elle qui reflète
        // le travail du DOM (redessiner la bulle).
        let rendus: Vec<(String, Arc<AtomicUsize>, Memo<Option<RowView>>)> = ["m1", "m2", "m3"]
            .iter()
            .map(|id| {
                let id = id.to_string();
                let ligne = memo_lecture(data.into(), {
                    let id = id.clone();
                    let champs = champs.clone();
                    move |snapshot| ligne_en_bulle(snapshot, "message", &id, &champs, false)
                });
                let compteur = Arc::new(AtomicUsize::new(0));
                let rendu = Memo::new({
                    let compteur = Arc::clone(&compteur);
                    move |_| {
                        compteur.fetch_add(1, Ordering::SeqCst);
                        ligne.get()
                    }
                });
                (id, compteur, rendu)
            })
            .collect();

        // Premier rendu : chaque bulle se dessine exactement une fois. `get_untracked` : le
        // harnais de test lit, il n'est pas lui-même un abonné réactif.
        for (_, compteur, rendu) in &rendus {
            let _ = rendu.get_untracked();
            assert_eq!(
                compteur.load(Ordering::SeqCst),
                1,
                "le premier rendu dessine chaque bulle une fois"
            );
        }

        // On modifie UN message : m2 change, m1 et m3 restent identiques.
        let mut lignes2 = lignes.clone();
        lignes2[1] = json!({"id": "m2", "contenu": "deuxième (modifié)", "role": "module"});
        data.set(Snapshot::new().with("message", Feed::Ready(lignes2)));

        // Le fil relit chaque bulle : seul m2 doit avoir changé, donc seul son rendu se
        // réexécute.
        for (id, compteur, rendu) in &rendus {
            let _ = rendu.get_untracked();
            let n = compteur.load(Ordering::SeqCst);
            if id == "m2" {
                assert_eq!(n, 2, "m2 a changé, son rendu se réexécute");
            } else {
                assert_eq!(n, 1, "{id} n'a pas changé, son rendu ne se réexécute pas");
            }
        }

        // La ligne lue est bien la nouvelle (lecture sans suivi : c'est un constat, pas un
        // rendu).
        assert_eq!(
            data.get_untracked()
                .row("message", "m2")
                .and_then(|row| row.get("contenu")),
            Some(&json!("deuxième (modifié)"))
        );
    }
}
