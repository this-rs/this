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
        if blocks.iter().any(|block| {
            matches!(block, PresentationBlock::ModuleView(reference)
                if !reference.valid() || !within_serialized_limit(reference, MAX_PRESENTATION_BLOCK_BYTES))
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

/// Known references or raw future data. Both variants are inert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresentationBlock {
    ModuleView(Box<HistoricalPresentation>),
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
        Self::Unknown { raw }
    }

    /// A fallback is always plain text; the caller must never treat it as markup.
    pub fn fallback(&self) -> &str {
        let text = match self {
            Self::ModuleView(reference) => Some(reference.fallback.as_str()),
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
