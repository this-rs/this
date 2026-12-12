//! An explicit, one-shot message navigation request, separate from history fetching.
//!
//! The host first supplies an authorised page around the source UUID, then publishes a
//! target. The renderer never fetches earlier pages to find it. A new `request_id`
//! repeats a navigation to the same UUID after the reader has moved elsewhere.

use std::ops::Range;

use serde_json::{Map, Value, json};

use super::data::Snapshot;

/// Reserved host context entry. Use [`Snapshot::with_message_target`] rather than
/// constructing this JSON by hand. Keeping it in the existing context is additive:
/// neither `Snapshot` nor `History` gains a required struct-literal field.
pub const MESSAGE_TARGETS_CONTEXT: &str = "_this_ui_message_targets";

/// A navigation request to an exact source UUID, never to its text or global rank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageTarget {
    message_id: String,
    request_id: u64,
}

impl MessageTarget {
    /// Validate a hyphenated UUID and preserve its exact source spelling. `request_id`
    /// is host-owned: change it for a new navigation, retain it for ordinary updates.
    pub fn new(message_id: impl Into<String>, request_id: u64) -> Result<Self, MessageTargetError> {
        let message_id = message_id.into();
        let bytes = message_id.as_bytes();
        if bytes.len() != 36
            || !bytes.iter().enumerate().all(|(index, byte)| {
                if matches!(index, 8 | 13 | 18 | 23) {
                    *byte == b'-'
                } else {
                    byte.is_ascii_hexdigit()
                }
            })
        {
            return Err(MessageTargetError::InvalidMessageId);
        }
        Ok(Self {
            message_id,
            request_id,
        })
    }

    pub fn message_id(&self) -> &str {
        &self.message_id
    }

    pub fn request_id(&self) -> u64 {
        self.request_id
    }
}

/// A target failure is explicit; none of these errors authorises fetching or falling
/// back to a different message with identical text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageTargetError {
    InvalidMessageId,
    MalformedContext,
    MissingMessage,
    UnpagedThread,
}

impl std::fmt::Display for MessageTargetError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidMessageId => "message target is not a hyphenated UUID",
            Self::MalformedContext => "message target context is malformed",
            Self::MissingMessage => "message target is absent from the supplied scoped page",
            Self::UnpagedThread => "message target requires host history and a nonzero page size",
        })
    }
}

impl std::error::Error for MessageTargetError {}

impl Snapshot {
    /// Request a bounded message window around this UUID. The host must provide
    /// `History` and a nonzero message `page_size`, plus the already loaded source page.
    /// A target is consumed once per `(message_id, request_id)` within the current
    /// resolved filter scope; appends do not pin the reader to it afterwards.
    pub fn with_message_target(mut self, entity: impl Into<String>, target: MessageTarget) -> Self {
        let targets = self
            .context
            .entry(MESSAGE_TARGETS_CONTEXT.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !targets.is_object() {
            *targets = Value::Object(Map::new());
        }
        targets.as_object_mut().expect("target object").insert(
            entity.into(),
            json!({
                "message_id": target.message_id,
                "request_id": target.request_id,
            }),
        );
        self
    }

    /// Remove the request when leaving search or changing its access scope. This does
    /// not mutate any feed, history cursor or source row.
    pub fn without_message_target(mut self, entity: &str) -> Self {
        if let Some(targets) = self
            .context
            .get_mut(MESSAGE_TARGETS_CONTEXT)
            .and_then(Value::as_object_mut)
        {
            targets.remove(entity);
        }
        self
    }

    /// Read and validate a request, including raw context supplied by a host. A malformed
    /// request is not silently treated as an absent one.
    pub fn message_target(
        &self,
        entity: &str,
    ) -> Result<Option<MessageTarget>, MessageTargetError> {
        let Some(targets) = self.context.get(MESSAGE_TARGETS_CONTEXT) else {
            return Ok(None);
        };
        let targets = targets
            .as_object()
            .ok_or(MessageTargetError::MalformedContext)?;
        let Some(target) = targets.get(entity) else {
            return Ok(None);
        };
        let id = target
            .get("message_id")
            .and_then(Value::as_str)
            .ok_or(MessageTargetError::MalformedContext)?;
        let request = target
            .get("request_id")
            .and_then(Value::as_u64)
            .ok_or(MessageTargetError::MalformedContext)?;
        MessageTarget::new(id, request).map(Some)
    }
}

/// Pure window placement over **only the scoped, loaded IDs supplied by the host**.
/// At most three pages are returned, with the target near the middle. An absent UUID
/// yields `MissingMessage`; no rank, content match, I/O or pagination is attempted.
pub fn message_target_window(
    ids: &[String],
    page_size: usize,
    target: &MessageTarget,
) -> Result<Range<usize>, MessageTargetError> {
    if page_size == 0 {
        return Err(MessageTargetError::UnpagedThread);
    }
    let index = ids
        .iter()
        .position(|id| id == target.message_id())
        .ok_or(MessageTargetError::MissingMessage)?;
    let capacity = page_size.saturating_mul(3);
    let start = index
        .saturating_sub(capacity / 2)
        .min(ids.len().saturating_sub(capacity));
    Ok(start..start.saturating_add(capacity).min(ids.len()))
}

#[cfg(test)]
mod tests {
    use super::super::{Feed, History};
    use super::*;

    fn uuid(index: usize) -> String {
        format!("00000000-0000-4000-8000-{index:012x}")
    }

    #[test]
    fn exact_uuid_target_preserves_legacy_struct_literals_and_distinguishes_identical_texts() {
        let first = uuid(1);
        let second = uuid(2);
        // Existing callers constructing either public struct remain source compatible.
        let snapshot = Snapshot {
            feeds: [(
                "message".into(),
                Feed::Ready(vec![
                    json!({"id": first, "content": "identical 🦀"}),
                    json!({"id": second, "content": "identical 🦀"}),
                ]),
            )]
            .into(),
            history: [(
                "message".into(),
                History {
                    has_more: false,
                    loading: false,
                    error: None,
                },
            )]
            .into(),
            online: false,
            context: Default::default(),
        };
        assert_eq!(snapshot.message_target("message"), Ok(None));
        let target = MessageTarget::new(&second, 7).unwrap();
        let selected = snapshot
            .clone()
            .with_message_target("message", target.clone());
        assert_eq!(selected.message_target("message"), Ok(Some(target.clone())));
        assert_eq!(selected.rows("message"), snapshot.rows("message"));
        let ids = vec![first, second];
        let range = message_target_window(&ids, 1, &target).unwrap();
        assert!(ids[range].contains(&target.message_id().to_owned()));
        assert_eq!(
            selected
                .without_message_target("message")
                .message_target("message"),
            Ok(None)
        );
    }

    #[test]
    fn targets_are_bounded_at_both_ends_and_missing_is_never_another_row() {
        let ids: Vec<_> = (0..10_000).map(uuid).collect();
        for index in [0, 1, 50, 5_000, 9_999] {
            let target = MessageTarget::new(uuid(index), 1).unwrap();
            let range = message_target_window(&ids, 40, &target).unwrap();
            assert_eq!(range.len(), 120);
            assert!(range.contains(&index));
        }
        let target = MessageTarget::new(uuid(20_000), 1).unwrap();
        assert_eq!(
            message_target_window(&ids, 40, &target),
            Err(MessageTargetError::MissingMessage)
        );
        assert_eq!(
            message_target_window(&ids, 0, &target),
            Err(MessageTargetError::UnpagedThread)
        );
    }

    #[test]
    fn invalid_or_malformed_context_is_named() {
        for id in [
            "",
            "not-a-uuid",
            "00000000-0000-4000-8000-00000000000é",
            "00000000_0000_4000_8000_000000000001",
        ] {
            assert_eq!(
                MessageTarget::new(id, 1),
                Err(MessageTargetError::InvalidMessageId)
            );
        }
        let snapshot = Snapshot::new().with_context(
            MESSAGE_TARGETS_CONTEXT,
            json!({"message": {"message_id": uuid(1)}}),
        );
        assert_eq!(
            snapshot.message_target("message"),
            Err(MessageTargetError::MalformedContext)
        );
        let snapshot = Snapshot::new().with_context(
            MESSAGE_TARGETS_CONTEXT,
            json!({"message": {"message_id": "same text", "request_id": 1}}),
        );
        assert_eq!(
            snapshot.message_target("message"),
            Err(MessageTargetError::InvalidMessageId)
        );
    }

    #[test]
    fn a_target_never_bypasses_the_message_filter_scope() {
        use this_descriptor::{FilterExpr, FilterOp};
        let target = MessageTarget::new(uuid(2), 1).unwrap();
        let snapshot = Snapshot::new()
            .with(
                "message",
                Feed::Ready(vec![
                    json!({"id": uuid(1), "conversation": "allowed", "content": "same"}),
                    json!({"id": uuid(2), "conversation": "other", "content": "same"}),
                ]),
            )
            .with_message_target("message", target.clone());
        let filter = FilterExpr::Cmp {
            field: "conversation".into(),
            op: FilterOp::Eq,
            value: json!("allowed"),
        };
        let reading = super::super::data::read(&snapshot, "message", Some(&filter), &[], 0, None);
        let ids: Vec<_> = reading
            .rows()
            .unwrap()
            .rows
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            message_target_window(&ids, 40, &target),
            Err(MessageTargetError::MissingMessage)
        );
    }
}
