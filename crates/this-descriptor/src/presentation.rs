//! Durable, inert references from a message to an exact module view.
//!
//! This is data, not a renderer, installation, grant or command. Reading a document never
//! resolves a resource or invokes a module. A historical block MUST NOT mount executable
//! HTML or adopt the currently installed/latest version. Opening a live instance requires
//! a separate, explicit host action and its current authorization checks.
//!
//! Keep the stored JSON even when a newer format or damaged document cannot be understood.
//! [`PresentationDocument::blocks`] is the bounded read boundary; do not deserialize stored
//! message strings straight into a renderer. Unknown blocks retain their raw value but may
//! only contribute [`PresentationBlock::fallback`] as **plain text**, never as HTML.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

pub const PRESENTATION_FORMAT: u32 = 1;
pub const MAX_PRESENTATION_DOCUMENT_BYTES: usize = 256 * 1024;
pub const MAX_PRESENTATION_BLOCKS: usize = 32;
pub const MAX_PRESENTATION_BLOCK_BYTES: usize = 64 * 1024;
pub const MAX_PRESENTATION_FALLBACK_BYTES: usize = 16 * 1024;
pub const UNSUPPORTED_PRESENTATION_FALLBACK: &str = "Présentation non prise en charge";

/// A durable message field, including unsupported or malformed future contents.
///
/// Empty/absent legacy fields mean no blocks. The original string is retained exactly,
/// including whitespace, and no parsing is attempted above the document byte limit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresentationDocument {
    json: String,
}

impl PresentationDocument {
    pub fn from_persisted(json: impl Into<String>) -> Self {
        Self { json: json.into() }
    }

    pub fn as_json(&self) -> &str {
        &self.json
    }

    pub fn is_empty(&self) -> bool {
        self.json.is_empty()
    }

    /// Validate a bounded list without losing a damaged/unsupported stored document.
    pub fn blocks(&self) -> Result<Vec<PresentationBlock>, PresentationDocumentError> {
        if self.json.len() > MAX_PRESENTATION_DOCUMENT_BYTES {
            return Err(PresentationDocumentError::DocumentTooLarge);
        }
        if self.json.is_empty() {
            return Ok(Vec::new());
        }
        let value: Value =
            serde_json::from_str(&self.json).map_err(|_| PresentationDocumentError::InvalidJson)?;
        let Value::Array(values) = value else {
            return Err(PresentationDocumentError::ExpectedArray);
        };
        if values.len() > MAX_PRESENTATION_BLOCKS {
            return Err(PresentationDocumentError::TooManyBlocks);
        }
        let mut ids = BTreeSet::new();
        for value in &values {
            if let Some(id) = value.get("id").and_then(Value::as_str)
                && !ids.insert(id)
            {
                return Err(PresentationDocumentError::DuplicateId);
            }
        }
        Ok(values
            .into_iter()
            .map(PresentationBlock::from_value)
            .collect())
    }

    /// Build a new document through the same bounded boundary used by stored messages.
    pub fn from_blocks(blocks: &[PresentationBlock]) -> Result<Self, PresentationDocumentError> {
        if blocks.len() > MAX_PRESENTATION_BLOCKS {
            return Err(PresentationDocumentError::TooManyBlocks);
        }
        if !within_serialized_limit(blocks, MAX_PRESENTATION_DOCUMENT_BYTES) {
            return Err(PresentationDocumentError::DocumentTooLarge);
        }
        if blocks.iter().any(|block| match block {
            PresentationBlock::ModuleView(reference) => {
                !reference.valid()
                    || !within_serialized_limit(reference, MAX_PRESENTATION_BLOCK_BYTES)
            }
            PresentationBlock::Inline(inline) => {
                !inline.valid() || !within_serialized_limit(inline, MAX_PRESENTATION_BLOCK_BYTES)
            }
            PresentationBlock::Unknown { .. } => false,
        }) {
            return Err(PresentationDocumentError::InvalidBlock);
        }
        let json =
            serde_json::to_string(blocks).map_err(|_| PresentationDocumentError::InvalidJson)?;
        let document = Self { json };
        document.blocks()?;
        Ok(document)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PresentationDocumentError {
    #[error("presentation.document_too_large")]
    DocumentTooLarge,
    #[error("presentation.invalid_json")]
    InvalidJson,
    #[error("presentation.expected_array")]
    ExpectedArray,
    #[error("presentation.too_many_blocks")]
    TooManyBlocks,
    #[error("presentation.duplicate_id")]
    DuplicateId,
    #[error("presentation.invalid_block")]
    InvalidBlock,
}

/// Exact identity, never a semver requirement such as `^1`, `*` or `latest`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleViewRef {
    pub name: String,
    pub version: semver::Version,
    pub view: String,
}

/// Reference to an immutable capture. `id` is opaque, not a fetchable URL or a grant.
/// The host must resolve it under its resource policy and check the digest before use.
/// This crate does not establish that the resource exists, is safe, or is an image.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotRef {
    pub id: String,
    pub sha256: String,
    pub media_type: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentationMode {
    Historical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentationKind {
    ModuleView,
}

/// A recognized historical reference. No credentials, permissions or tool arguments.
/// Extra fields fail closed to an unknown inert block instead of being silently dropped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoricalPresentation {
    #[serde(rename = "type")]
    pub kind: PresentationKind,
    pub format: u32,
    /// Stable within the message; must not be regenerated on reload.
    pub id: String,
    pub mode: PresentationMode,
    pub module: ModuleViewRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<SnapshotRef>,
    /// Plain text only, available even if module/resource resolution fails.
    pub fallback: String,
}

impl HistoricalPresentation {
    pub fn new(id: impl Into<String>, module: ModuleViewRef, fallback: impl Into<String>) -> Self {
        Self {
            kind: PresentationKind::ModuleView,
            format: PRESENTATION_FORMAT,
            id: id.into(),
            mode: PresentationMode::Historical,
            module,
            instance: None,
            snapshot: None,
            fallback: fallback.into(),
        }
    }

    fn valid(&self) -> bool {
        self.format == PRESENTATION_FORMAT
            && opaque_id(&self.id)
            && crate::naming::is_identifier(&self.module.name)
            && crate::naming::is_identifier(&self.module.view)
            && self.instance.as_deref().is_none_or(opaque_id)
            && fallback(&self.fallback).is_some()
            && self.snapshot.as_ref().is_none_or(|snapshot| {
                opaque_id(&snapshot.id)
                    && snapshot.sha256.len() == 64
                    && snapshot
                        .sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    && !snapshot.media_type.is_empty()
                    && snapshot.media_type.len() <= 128
                    && !snapshot.media_type.chars().any(char::is_control)
            })
    }
}

fn opaque_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

fn fallback(text: &str) -> Option<&str> {
    (!text.trim().is_empty() && text.len() <= MAX_PRESENTATION_FALLBACK_BYTES).then_some(text)
}

/// Count serialized bytes with a stopping writer, not a second potentially huge buffer.
fn within_serialized_limit<T: Serialize + ?Sized>(value: &T, limit: usize) -> bool {
    struct Budget(usize);
    impl std::io::Write for Budget {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.0 {
                return Err(std::io::Error::other("presentation size limit"));
            }
            self.0 -= bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Budget(limit), value).is_ok()
}

// ─── Inline presentations: data carried by the message, drawn by the framework ───────────
//
// An inline block is DATA: a chart, a table, a graph, a typed drawing, a page, an image
// reference, or an opaque host-scoped scene reference (never the scene document). The
// framework draws the first four itself (SVG built from these values, every text escaped,
// colours from the theme). A page is the only one with code: it is never mounted
// on replay, only after an explicit click, in an opaque-origin frame without network.

pub const INLINE_FORMAT: u32 = 1;
pub const MAX_INLINE_TEXT: usize = 200;
pub const MAX_INLINE_SERIES: usize = 8;
pub const MAX_INLINE_POINTS: usize = 500;
pub const MAX_INLINE_COLUMNS: usize = 20;
pub const MAX_INLINE_ROWS: usize = 200;
pub const MAX_INLINE_NODES: usize = 200;
pub const MAX_INLINE_EDGES: usize = 400;
pub const MAX_INLINE_SHAPES: usize = 300;
pub const MAX_INLINE_POLYLINE_POINTS: usize = 200;
pub const MAX_INLINE_CANVAS: f64 = 2000.0;
pub const MAX_INLINE_PAGE_BYTES: usize = 48 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InlineKindTag {
    Inline,
}

/// Inline data or an opaque host reference carried by the message. No module or grant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InlinePresentation {
    #[serde(rename = "type")]
    pub kind: InlineKindTag,
    pub format: u32,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub content: InlineContent,
    /// Plain text only, shown when the content cannot be drawn and read by assistive tech.
    pub fallback: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum InlineContent {
    Chart {
        style: ChartStyle,
        labels: Vec<String>,
        series: Vec<ChartSeries>,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<TableCell>>,
    },
    Graph {
        #[serde(default)]
        directed: bool,
        nodes: Vec<GraphNode>,
        #[serde(default)]
        edges: Vec<GraphEdge>,
    },
    Drawing {
        width: f64,
        height: f64,
        shapes: Vec<Shape>,
    },
    Page {
        html: String,
    },
    /// A live view already held by the host, named by an opaque host-scoped id. No scene
    /// document, renderer, path or URL travels in the message. The id is 1..=64 bytes of
    /// `[a-z0-9._-]`; `alt` is non-empty plain text bounded like an image's alt text.
    Scene {
        scene: String,
        alt: String,
    },
    /// An image already held by the host's blob store, named by its sha256. The bytes never
    /// travel in the message: the host resolves the reference and draws it outside any page,
    /// so the page policy (no local path, no network) does not apply.
    Media {
        sha256: String,
        media_type: String,
        alt: String,
    },
}

/// The image types a `media` block may name. Anything else is refused, not guessed.
pub const MEDIA_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartStyle {
    Bar,
    Line,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartSeries {
    pub name: String,
    pub values: Vec<f64>,
}

/// A cell is text or a number — never markup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TableCell {
    Number(f64),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphNode {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The only colours a drawing may name: theme roles and a fixed palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tint {
    #[default]
    Accent,
    Muted,
    Line,
    Text,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        #[serde(default)]
        fill: Tint,
        #[serde(default)]
        stroke: Option<Tint>,
    },
    Circle {
        cx: f64,
        cy: f64,
        r: f64,
        #[serde(default)]
        fill: Tint,
        #[serde(default)]
        stroke: Option<Tint>,
    },
    Ellipse {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        #[serde(default)]
        fill: Tint,
        #[serde(default)]
        stroke: Option<Tint>,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        #[serde(default)]
        stroke: Tint,
    },
    Polyline {
        points: Vec<[f64; 2]>,
        #[serde(default)]
        stroke: Tint,
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        fill: Option<Tint>,
    },
    Text {
        x: f64,
        y: f64,
        text: String,
        #[serde(default)]
        size: Option<f64>,
        #[serde(default)]
        fill: Tint,
    },
}

fn short_text(text: &str) -> bool {
    text.len() <= MAX_INLINE_TEXT && !text.chars().any(char::is_control)
}

fn coordinate(value: f64) -> bool {
    value.is_finite() && (-MAX_INLINE_CANVAS..=MAX_INLINE_CANVAS * 2.0).contains(&value)
}

fn length(value: f64) -> bool {
    value.is_finite() && (0.0..=MAX_INLINE_CANVAS * 2.0).contains(&value)
}

impl Shape {
    fn valid(&self) -> bool {
        match self {
            Shape::Rect {
                x,
                y,
                width,
                height,
                ..
            } => coordinate(*x) && coordinate(*y) && length(*width) && length(*height),
            Shape::Circle { cx, cy, r, .. } => coordinate(*cx) && coordinate(*cy) && length(*r),
            Shape::Ellipse { cx, cy, rx, ry, .. } => {
                coordinate(*cx) && coordinate(*cy) && length(*rx) && length(*ry)
            }
            Shape::Line { x1, y1, x2, y2, .. } => {
                [x1, y1, x2, y2].into_iter().all(|v| coordinate(*v))
            }
            Shape::Polyline { points, .. } => {
                (2..=MAX_INLINE_POLYLINE_POINTS).contains(&points.len())
                    && points.iter().all(|[x, y]| coordinate(*x) && coordinate(*y))
            }
            Shape::Text {
                x, y, text, size, ..
            } => {
                coordinate(*x)
                    && coordinate(*y)
                    && !text.trim().is_empty()
                    && short_text(text)
                    && size.is_none_or(|s| s.is_finite() && (4.0..=96.0).contains(&s))
            }
        }
    }
}

impl InlineContent {
    fn valid(&self) -> bool {
        match self {
            InlineContent::Chart { labels, series, .. } => {
                let points = labels.len();
                (1..=MAX_INLINE_POINTS).contains(&points)
                    && labels.iter().all(|l| short_text(l))
                    && (1..=MAX_INLINE_SERIES).contains(&series.len())
                    && series.iter().all(|s| {
                        short_text(&s.name)
                            && s.values.len() == points
                            && s.values.iter().all(|v| v.is_finite())
                    })
            }
            InlineContent::Table { columns, rows } => {
                (1..=MAX_INLINE_COLUMNS).contains(&columns.len())
                    && columns.iter().all(|c| short_text(c))
                    && rows.len() <= MAX_INLINE_ROWS
                    && rows.iter().all(|row| {
                        row.len() == columns.len()
                            && row.iter().all(|cell| match cell {
                                TableCell::Number(n) => n.is_finite(),
                                TableCell::Text(t) => short_text(t),
                            })
                    })
            }
            InlineContent::Graph { nodes, edges, .. } => {
                let mut ids = BTreeSet::new();
                (1..=MAX_INLINE_NODES).contains(&nodes.len())
                    && edges.len() <= MAX_INLINE_EDGES
                    && nodes.iter().all(|n| {
                        opaque_id(&n.id)
                            && short_text(&n.id)
                            && n.label.as_deref().is_none_or(short_text)
                            && n.group.as_deref().is_none_or(short_text)
                            && ids.insert(n.id.as_str())
                    })
                    && edges.iter().all(|e| {
                        ids.contains(e.from.as_str())
                            && ids.contains(e.to.as_str())
                            && e.label.as_deref().is_none_or(short_text)
                    })
            }
            InlineContent::Drawing {
                width,
                height,
                shapes,
            } => {
                width.is_finite()
                    && height.is_finite()
                    && (1.0..=MAX_INLINE_CANVAS).contains(width)
                    && (1.0..=MAX_INLINE_CANVAS).contains(height)
                    && (1..=MAX_INLINE_SHAPES).contains(&shapes.len())
                    && shapes.iter().all(Shape::valid)
            }
            InlineContent::Page { html } => {
                !html.trim().is_empty() && html.len() <= MAX_INLINE_PAGE_BYTES
            }
            InlineContent::Scene { scene, alt } => {
                (1..=64).contains(&scene.len())
                    && scene.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b)
                    })
                    && !alt.trim().is_empty()
                    && short_text(alt)
            }
            InlineContent::Media {
                sha256,
                media_type,
                alt,
            } => {
                sha256.len() == 64
                    && sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    && MEDIA_TYPES.contains(&media_type.as_str())
                    && !alt.trim().is_empty()
                    && short_text(alt)
            }
        }
    }
}

impl InlinePresentation {
    pub fn new(
        id: impl Into<String>,
        title: Option<String>,
        content: InlineContent,
        fallback: impl Into<String>,
    ) -> Self {
        Self {
            kind: InlineKindTag::Inline,
            format: INLINE_FORMAT,
            id: id.into(),
            title,
            content,
            fallback: fallback.into(),
        }
    }

    pub fn valid(&self) -> bool {
        self.format == INLINE_FORMAT
            && opaque_id(&self.id)
            && self.title.as_deref().is_none_or(short_text)
            && fallback(&self.fallback).is_some()
            && self.content.valid()
    }
}

/// Known references, inline data, or raw future data. A page is the only block with code,
/// and it is never mounted on replay.
#[derive(Clone, Debug, PartialEq)]
pub enum PresentationBlock {
    ModuleView(Box<HistoricalPresentation>),
    Inline(Box<InlinePresentation>),
    Unknown { raw: Value },
}

impl PresentationBlock {
    pub fn from_value(raw: Value) -> Self {
        let within_budget = within_serialized_limit(&raw, MAX_PRESENTATION_BLOCK_BYTES);
        if within_budget
            && let Ok(reference) = serde_json::from_value::<HistoricalPresentation>(raw.clone())
            && reference.valid()
        {
            return Self::ModuleView(Box::new(reference));
        }
        if within_budget
            && raw.get("type").and_then(Value::as_str) == Some("inline")
            && let Ok(inline) = serde_json::from_value::<InlinePresentation>(raw.clone())
            && inline.valid()
        {
            return Self::Inline(Box::new(inline));
        }
        Self::Unknown { raw }
    }

    /// The stable id of any block, recognized or not.
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::ModuleView(reference) => Some(&reference.id),
            Self::Inline(inline) => Some(&inline.id),
            Self::Unknown { raw } => raw.get("id").and_then(Value::as_str),
        }
    }

    /// A fallback is always plain text; the caller must never treat it as markup.
    pub fn fallback(&self) -> &str {
        let text = match self {
            Self::ModuleView(reference) => Some(reference.fallback.as_str()),
            Self::Inline(inline) => Some(inline.fallback.as_str()),
            Self::Unknown { raw } => raw.get("fallback").and_then(Value::as_str),
        };
        text.and_then(fallback)
            .unwrap_or(UNSUPPORTED_PRESENTATION_FALLBACK)
    }
}

impl Serialize for PresentationBlock {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::ModuleView(reference) => reference.serialize(serializer),
            Self::Inline(inline) => inline.serialize(serializer),
            Self::Unknown { raw } => raw.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PresentationBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Value::deserialize(deserializer).map(Self::from_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn block() -> Value {
        json!({
            "type":"module_view", "format":1, "id":"block:stable-1", "mode":"historical",
            "module":{"name":"diagnostic", "version":"1.2.3+build.4", "view":"etat"},
            "instance":"connection:one", "fallback":"Diagnostic observé à cette date.",
            "snapshot":{"id":"capture:one", "sha256":"a".repeat(64), "media_type":"image/png"}
        })
    }

    fn inline(content: Value) -> Value {
        json!({"type":"inline","format":1,"id":"inline:1","title":"Titre",
            "content":content,"fallback":"Résumé en texte."})
    }

    fn chart() -> Value {
        json!({"kind":"chart","style":"bar","labels":["lun","mar"],
            "series":[{"name":"visites","values":[3.0,5.5]}]})
    }

    #[test]
    fn every_inline_kind_is_recognized_and_roundtrips() {
        let contents = [
            chart(),
            json!({"kind":"table","columns":["nom","n"],"rows":[["a",1],["b",2.5]]}),
            json!({"kind":"graph","directed":true,"nodes":[{"id":"a","label":"A"},{"id":"b","group":"g"}],
                "edges":[{"from":"a","to":"b","label":"appelle"}]}),
            json!({"kind":"drawing","width":200,"height":100,"shapes":[
                {"shape":"rect","x":1,"y":2,"width":30,"height":10,"fill":"blue"},
                {"shape":"circle","cx":50,"cy":50,"r":10},
                {"shape":"line","x1":0,"y1":0,"x2":10,"y2":10,"stroke":"muted"},
                {"shape":"polyline","points":[[0,0],[5,5],[10,0]],"closed":true,"fill":"green"},
                {"shape":"text","x":5,"y":90,"text":"légende","size":12}]}),
            json!({"kind":"page","html":"<canvas id=c></canvas><script>/*dessin*/</script>"}),
            json!({"kind":"scene","scene":"atelier.dragon-1","alt":"Dragon vivant"}),
            json!({"kind":"media","sha256":"a".repeat(64),"media_type":"image/png","alt":"Rendu du dragon"}),
        ];
        for content in contents {
            let value = inline(content);
            let block = PresentationBlock::from_value(value.clone());
            assert!(matches!(block, PresentationBlock::Inline(_)), "{value}");
            assert_eq!(block.id(), Some("inline:1"));
            assert_eq!(block.fallback(), "Résumé en texte.");
            // Numbers become f64 (`1` → `1.0`) : the block, not the text, is what survives.
            let relu = PresentationBlock::from_value(serde_json::to_value(&block).unwrap());
            assert_eq!(relu, block);
            assert!(PresentationDocument::from_blocks(&[block]).is_ok());
        }
    }

    #[test]
    fn scene_roundtrips_as_an_opaque_reference_only() {
        let value =
            inline(json!({"kind":"scene","scene":"atelier.dragon-1_2","alt":"Dragon vivant"}));
        let block = PresentationBlock::from_value(value.clone());
        let PresentationBlock::Inline(reference) = &block else {
            panic!("recognized scene reference")
        };
        assert_eq!(
            reference.content,
            InlineContent::Scene {
                scene: "atelier.dragon-1_2".into(),
                alt: "Dragon vivant".into(),
            }
        );
        assert_eq!(serde_json::to_value(&block).unwrap(), value);
        let document = PresentationDocument::from_blocks(std::slice::from_ref(&block)).unwrap();
        assert_eq!(document.blocks().unwrap(), vec![block]);
    }

    #[test]
    fn scene_refuses_invalid_ids_alt_and_unknown_fields_without_guessing() {
        for id in [
            "".to_owned(),
            "a".repeat(65),
            "UPPER".into(),
            "a b".into(),
            "scène".into(),
            "a:b".into(),
            "a/b".into(),
            "a\\b".into(),
            "a\n".into(),
        ] {
            let value = inline(json!({"kind":"scene","scene":id,"alt":"Scène"}));
            let parsed: InlinePresentation = serde_json::from_value(value.clone()).unwrap();
            assert!(!parsed.valid(), "{id:?}");
            assert_eq!(
                PresentationDocument::from_blocks(&[PresentationBlock::Inline(Box::new(parsed))]),
                Err(PresentationDocumentError::InvalidBlock)
            );
            let block = PresentationBlock::from_value(value.clone());
            assert!(matches!(block, PresentationBlock::Unknown { .. }), "{id:?}");
            assert_eq!(block.fallback(), "Résumé en texte.");
            assert_eq!(serde_json::to_value(block).unwrap(), value);
        }
        for alt in [
            "".to_owned(),
            " ".into(),
            "a\n".into(),
            "x".repeat(MAX_INLINE_TEXT + 1),
            "é".repeat(MAX_INLINE_TEXT / 2 + 1),
        ] {
            let value = inline(json!({"kind":"scene","scene":"dragon","alt":alt}));
            let parsed: InlinePresentation = serde_json::from_value(value.clone()).unwrap();
            assert!(!parsed.valid());
            assert!(matches!(
                PresentationBlock::from_value(value),
                PresentationBlock::Unknown { .. }
            ));
        }
        let content = json!({"kind":"scene","scene":"dragon","alt":"Scène","document":{}});
        assert!(serde_json::from_value::<InlineContent>(content.clone()).is_err());
        assert!(matches!(
            PresentationBlock::from_value(inline(content)),
            PresentationBlock::Unknown { .. }
        ));
        assert!(matches!(
            PresentationBlock::from_value(inline(json!({"kind":"scene","scene":"a".repeat(64),
            "alt":"x".repeat(MAX_INLINE_TEXT)}))),
            PresentationBlock::Inline(_)
        ));
    }

    #[test]
    fn scene_documents_still_obey_count_and_byte_limits() {
        let block = PresentationBlock::from_value(inline(
            json!({"kind":"scene","scene":"dragon","alt":"Scène"}),
        ));
        assert_eq!(
            PresentationDocument::from_blocks(&vec![block; MAX_PRESENTATION_BLOCKS + 1]),
            Err(PresentationDocumentError::TooManyBlocks)
        );
        let values: Vec<Value> = (0..MAX_PRESENTATION_BLOCKS)
            .map(|i| {
                let mut value = inline(json!({"kind":"scene","scene":"dragon","alt":"Scène"}));
                value["id"] = json!(format!("scene:{i}"));
                value["fallback"] = json!("x".repeat(MAX_PRESENTATION_FALLBACK_BYTES));
                value
            })
            .collect();
        let json = serde_json::to_string(&values).unwrap();
        assert!(json.len() > MAX_PRESENTATION_DOCUMENT_BYTES);
        assert_eq!(
            PresentationDocument::from_persisted(json).blocks(),
            Err(PresentationDocumentError::DocumentTooLarge)
        );
        let blocks: Vec<_> = values
            .into_iter()
            .map(PresentationBlock::from_value)
            .collect();
        assert!(
            blocks
                .iter()
                .all(|b| matches!(b, PresentationBlock::Inline(_)))
        );
        assert_eq!(
            PresentationDocument::from_blocks(&blocks),
            Err(PresentationDocumentError::DocumentTooLarge)
        );
    }

    #[test]
    fn invalid_inline_blocks_fall_back_to_inert_text() {
        let mut extra = inline(chart());
        extra["permissions"] = json!(["exec"]);
        let mut extra_content = chart();
        extra_content["script"] = json!("x");
        let invalid = [
            extra,
            inline(extra_content),
            // a series that does not match the labels
            inline(
                json!({"kind":"chart","style":"line","labels":["a"],"series":[{"name":"s","values":[1,2]}]}),
            ),
            // an edge to an unknown node
            inline(json!({"kind":"graph","nodes":[{"id":"a"}],"edges":[{"from":"a","to":"z"}]})),
            // duplicate node ids
            inline(json!({"kind":"graph","nodes":[{"id":"a"},{"id":"a"}]})),
            // a table row of the wrong width
            inline(json!({"kind":"table","columns":["a","b"],"rows":[["x"]]})),
            // a colour that is not in the palette
            inline(
                json!({"kind":"drawing","width":10,"height":10,"shapes":[{"shape":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#ff0000"}]}),
            ),
            // an out-of-range canvas
            inline(
                json!({"kind":"drawing","width":99999,"height":10,"shapes":[{"shape":"circle","cx":0,"cy":0,"r":1}]}),
            ),
            inline(json!({"kind":"page","html":"x".repeat(MAX_INLINE_PAGE_BYTES + 1)})),
            inline(json!({"kind":"page","html":"  "})),
            // a media reference that is not a sha256, a type outside the list, or no alt text
            inline(json!({"kind":"media","sha256":"ABC","media_type":"image/png","alt":"x"})),
            inline(
                json!({"kind":"media","sha256":"a".repeat(64),"media_type":"image/svg+xml","alt":"x"}),
            ),
            inline(
                json!({"kind":"media","sha256":"a".repeat(64),"media_type":"image/png","alt":" "}),
            ),
            inline(json!({"kind":"unknown"})),
        ];
        for value in invalid {
            let block = PresentationBlock::from_value(value.clone());
            assert!(
                matches!(block, PresentationBlock::Unknown { .. }),
                "{value}"
            );
        }
        let mut no_fallback = inline(chart());
        no_fallback["fallback"] = json!(" ");
        assert!(matches!(
            PresentationBlock::from_value(no_fallback),
            PresentationBlock::Unknown { .. }
        ));
    }

    #[test]
    fn authoring_refuses_an_invalid_inline_block() {
        let mut inline = InlinePresentation::new(
            "inline:x",
            None,
            InlineContent::Chart {
                style: ChartStyle::Line,
                labels: vec!["a".into()],
                series: vec![ChartSeries {
                    name: "s".into(),
                    values: vec![f64::NAN],
                }],
            },
            "repli",
        );
        assert!(!inline.valid());
        assert_eq!(
            PresentationDocument::from_blocks(&[PresentationBlock::Inline(Box::new(
                inline.clone()
            ))]),
            Err(PresentationDocumentError::InvalidBlock)
        );
        inline.content = InlineContent::Chart {
            style: ChartStyle::Line,
            labels: vec!["a".into()],
            series: vec![ChartSeries {
                name: "s".into(),
                values: vec![1.0],
            }],
        };
        let document =
            PresentationDocument::from_blocks(&[PresentationBlock::Inline(Box::new(inline))])
                .unwrap();
        assert!(matches!(
            document.blocks().unwrap()[0],
            PresentationBlock::Inline(_)
        ));
    }

    #[test]
    fn exact_historical_reference_roundtrips_without_resolving_anything() {
        let value = block();
        let parsed: PresentationBlock = serde_json::from_value(value.clone()).unwrap();
        let PresentationBlock::ModuleView(reference) = &parsed else {
            panic!("recognized v1")
        };
        assert_eq!(reference.id, "block:stable-1");
        assert_eq!(reference.mode, PresentationMode::Historical);
        assert_eq!(reference.module.version.to_string(), "1.2.3+build.4");
        assert_eq!(serde_json::to_value(parsed).unwrap(), value);
    }

    #[test]
    fn latest_ranges_live_modes_unknown_formats_and_authority_fields_are_not_admitted() {
        for version in ["latest", "*", "^1.2.3", "1.2", ">=1.0.0"] {
            let mut value = block();
            value["module"]["version"] = json!(version);
            assert!(matches!(
                PresentationBlock::from_value(value),
                PresentationBlock::Unknown { .. }
            ));
        }
        for (field, value) in [
            ("mode", json!("live")),
            ("format", json!(2)),
            ("grant", json!("all")),
            ("type", json!("future")),
        ] {
            let mut raw = block();
            raw[field] = value;
            let parsed = PresentationBlock::from_value(raw.clone());
            assert!(matches!(parsed, PresentationBlock::Unknown { .. }));
            assert_eq!(serde_json::to_value(parsed).unwrap(), raw);
        }
    }

    #[test]
    fn unknown_and_malformed_blocks_keep_raw_data_and_plain_text_fallback() {
        for value in [
            json!({"type":"future", "fallback":"<script>not executable</script>", "future":{"x":1}}),
            json!(null),
            json!(7),
        ] {
            let parsed = PresentationBlock::from_value(value.clone());
            assert!(matches!(parsed, PresentationBlock::Unknown { .. }));
            assert_eq!(serde_json::to_value(parsed).unwrap(), value);
        }
        let parsed = PresentationBlock::from_value(
            json!({"fallback":"x".repeat(MAX_PRESENTATION_FALLBACK_BYTES + 1)}),
        );
        assert_eq!(parsed.fallback(), UNSUPPORTED_PRESENTATION_FALLBACK);
        let parsed = PresentationBlock::from_value(json!({"fallback":""}));
        assert_eq!(parsed.fallback(), UNSUPPORTED_PRESENTATION_FALLBACK);
    }

    #[test]
    fn legacy_empty_documents_and_multiple_blocks_have_stable_identity() {
        assert!(PresentationDocument::default().blocks().unwrap().is_empty());
        let mut second = block();
        second["id"] = json!("block:stable-2");
        let original = format!("[\n{},\n{}\n]", block(), second);
        let document = PresentationDocument::from_persisted(original.clone());
        let read = document.blocks().unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(document.as_json(), original);
        assert_eq!(
            PresentationDocument::from_blocks(&read)
                .unwrap()
                .blocks()
                .unwrap(),
            read
        );
    }

    #[test]
    fn damaged_or_over_budget_documents_are_preserved_but_not_consumed() {
        for (raw, expected) in [
            ("{".to_string(), PresentationDocumentError::InvalidJson),
            ("{}".to_string(), PresentationDocumentError::ExpectedArray),
            (
                " ".repeat(MAX_PRESENTATION_DOCUMENT_BYTES + 1),
                PresentationDocumentError::DocumentTooLarge,
            ),
            (
                json!(vec![Value::Null; MAX_PRESENTATION_BLOCKS + 1]).to_string(),
                PresentationDocumentError::TooManyBlocks,
            ),
            (
                json!([block(), block()]).to_string(),
                PresentationDocumentError::DuplicateId,
            ),
        ] {
            let document = PresentationDocument::from_persisted(raw.clone());
            assert_eq!(document.blocks().unwrap_err(), expected);
            assert_eq!(document.as_json(), raw);
        }
    }

    #[test]
    fn invalid_identity_snapshot_and_large_known_block_remain_inert() {
        for field in ["id", "instance"] {
            let mut value = block();
            value[field] = json!("");
            assert!(matches!(
                PresentationBlock::from_value(value),
                PresentationBlock::Unknown { .. }
            ));
        }
        let mut value = block();
        value["snapshot"]["sha256"] = json!("not-a-digest");
        assert!(matches!(
            PresentationBlock::from_value(value),
            PresentationBlock::Unknown { .. }
        ));
        let mut value = block();
        value["fallback"] = json!("x".repeat(MAX_PRESENTATION_FALLBACK_BYTES + 1));
        assert!(matches!(
            PresentationBlock::from_value(value),
            PresentationBlock::Unknown { .. }
        ));
        let mut value = block();
        value["id"] = json!("x".repeat(MAX_PRESENTATION_BLOCK_BYTES));
        assert!(matches!(
            PresentationBlock::from_value(value),
            PresentationBlock::Unknown { .. }
        ));
    }

    #[test]
    fn authoring_checks_budgets_and_does_not_silently_admit_an_invalid_known_block() {
        let parsed = PresentationBlock::from_value(block());
        let PresentationBlock::ModuleView(mut reference) = parsed else {
            panic!("recognized v1")
        };
        reference.id.clear();
        assert_eq!(
            PresentationDocument::from_blocks(&[PresentationBlock::ModuleView(reference)])
                .unwrap_err(),
            PresentationDocumentError::InvalidBlock
        );
        let oversized = PresentationBlock::Unknown {
            raw: json!({"future":"x".repeat(MAX_PRESENTATION_DOCUMENT_BYTES)}),
        };
        assert_eq!(
            PresentationDocument::from_blocks(&[oversized]).unwrap_err(),
            PresentationDocumentError::DocumentTooLarge
        );
        assert_eq!(
            PresentationDocument::from_blocks(&vec![
                PresentationBlock::Unknown { raw: Value::Null };
                MAX_PRESENTATION_BLOCKS + 1
            ])
            .unwrap_err(),
            PresentationDocumentError::TooManyBlocks
        );
        let deeply_nested = format!("[{}null{}]", "[".repeat(150), "]".repeat(150));
        assert_eq!(
            PresentationDocument::from_persisted(deeply_nested)
                .blocks()
                .unwrap_err(),
            PresentationDocumentError::InvalidJson
        );
    }
}
