//! Pure, local-search contracts. No index, model, transport, storage or UI is opened.
//!
//! The host supplies **visible message/current note bodies only**, exact tokenizer
//! counts (without truncation), and vectors produced through [`crate::Embed`] or
//! checked with [`crate::verifier`]. Titles/folders are deliberately not inputs.
//! Source access, current note versions and revision revalidation remain host duties.
//! Unlike agent recall, unavailable embeddings never imply a lexical fallback.

mod chunk;
mod rank;

pub use chunk::{CHUNKER_VERSION, ChunkConfig, TokenCounter, decouper, normaliser};
pub use rank::{Candidate, Groups, Limits, StampedVector, classer};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ops::Range;

/// Contract/normalization version. Changing it requires a new index generation.
pub const CONTRACT_VERSION: u32 = 1;

/// Canonical hyphenated UUID, case-normalized on entry. Equal text is NOT identity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SourceId(String);

impl SourceId {
    pub fn new(value: impl Into<String>) -> Result<Self, Error> {
        let value = value.into();
        if value.len() != 36
            || !value.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
        {
            return Err(Error::Invalid("source_id must be a hyphenated UUID"));
        }
        Ok(Self(value.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SourceId {
    type Error = Error;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<SourceId> for String {
    fn from(value: SourceId) -> Self {
        value.0
    }
}

/// Only current notes and visible messages can be embedded. A conversation is
/// derived from message evidence, never a separate title/summary document.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Source {
    Message {
        source_id: SourceId,
        conversation_id: SourceId,
    },
    Note {
        source_id: SourceId,
        note_version: String,
    },
}

impl Source {
    pub fn source_id(&self) -> &SourceId {
        match self {
            Self::Message { source_id, .. } | Self::Note { source_id, .. } => source_id,
        }
    }

    pub fn validate(&self) -> Result<(), Error> {
        if let Self::Note { note_version, .. } = self
            && note_version.trim().is_empty()
        {
            return Err(Error::Invalid("note_version is required"));
        }
        Ok(())
    }
}

/// SHA-256 of LF-normalized UTF-8 bytes (CRLF and lone CR become LF).
/// No trimming, case/accent folding or Unicode composition is performed.
pub type TextHash = [u8; 32];

pub fn text_hash(normalized: &str) -> TextHash {
    Sha256::digest(normalized.as_bytes()).into()
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceRevision {
    /// Opaque canonical store revision; not a timestamp guessed by this module.
    pub revision: String,
    pub normalized_sha256: TextHash,
}

/// Complete chunk identity, including source identity, content and chunking policy.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChunkId {
    pub source: Source,
    pub source_revision: SourceRevision,
    pub chunker: ChunkConfig,
    pub ordinal: usize,
}

/// Half-open **byte** offsets into normalized text, never character or DOM ranks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passage {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    pub id: ChunkId,
    pub passage: Passage,
}

impl Chunk {
    /// Revalidate revision AND normalized hash before mapping to the current raw
    /// text. Returns raw UTF-8 offsets; CRLF mapping is recomputed, not persisted.
    /// Markdown/DOM mapping is deliberately not inferred from plain-text offsets.
    pub fn resolve(&self, revision: &str, current: &str) -> Result<Range<usize>, Error> {
        self.validate()?;
        let (normalized, boundaries) = chunk::normalize_with_map(current);
        if self.id.source_revision.revision != revision
            || self.id.source_revision.normalized_sha256 != text_hash(&normalized)
        {
            return Err(Error::StaleSource);
        }
        if normalized.get(self.passage.start..self.passage.end) != Some(self.passage.text.as_str())
        {
            return Err(Error::Invalid("passage offsets/text do not match source"));
        }
        let raw = |offset| {
            boundaries
                .binary_search_by_key(&offset, |(normalized, _)| *normalized)
                .map(|index| boundaries[index].1)
                .map_err(|_| Error::Invalid("offset is not a UTF-8 boundary"))
        };
        Ok(raw(self.passage.start)?..raw(self.passage.end)?)
    }

    pub fn validate(&self) -> Result<(), Error> {
        self.id.source.validate()?;
        self.id.chunker.validate()?;
        if self.id.source_revision.revision.trim().is_empty() {
            return Err(Error::Invalid("source revision is required"));
        }
        if self.passage.start >= self.passage.end
            || self.passage.end - self.passage.start != self.passage.text.len()
            || self.passage.text.contains('\r')
        {
            return Err(Error::Invalid("invalid normalized passage"));
        }
        Ok(())
    }
}

/// Embedding index stamp. The existing model name/dimension/revision equality
/// check is reused; weight/tokenizer digests and chunk policy also must match.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddingSpace {
    pub model: crate::EmbeddingModel,
    pub weights_sha256: TextHash,
    pub tokenizer_sha256: TextHash,
    pub chunker: ChunkConfig,
}

impl EmbeddingSpace {
    /// Reads the port stamp only; never calls Embed::embed or downloads a model.
    pub fn from_embed(
        embed: &dyn crate::Embed,
        weights_sha256: TextHash,
        tokenizer_sha256: TextHash,
        chunker: ChunkConfig,
    ) -> Result<Self, Error> {
        let space = Self {
            model: embed
                .modele()
                .ok_or(crate::EmbedError::Unsupported)?
                .clone(),
            weights_sha256,
            tokenizer_sha256,
            chunker,
        };
        space.validate()?;
        Ok(space)
    }

    pub fn validate(&self) -> Result<(), Error> {
        self.chunker.validate()?;
        if self.model.nom.trim().is_empty()
            || self.model.dimension == 0
            || self
                .model
                .revision
                .as_ref()
                .is_none_or(|r| r.trim().is_empty())
        {
            return Err(Error::Invalid(
                "search requires a named, dimensioned, revisioned model",
            ));
        }
        Ok(())
    }

    pub fn verify(&self, other: &Self) -> Result<(), Error> {
        self.validate()?;
        other.validate()?;
        crate::verifier_espace(&self.model, &other.model)?;
        if self.weights_sha256 != other.weights_sha256
            || self.tokenizer_sha256 != other.tokenizer_sha256
            || self.chunker != other.chunker
        {
            return Err(Error::SpaceMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultType {
    Message,
    Conversation,
    Note,
}

/// A conversation result carries its exact source message in `chunk_id.source`.
/// All ranks are 1-based within a group, all scores are cosine in [-1, 1].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub result_type: ResultType,
    pub source_id: SourceId,
    pub conversation_id: Option<SourceId>,
    pub note_version: Option<String>,
    pub chunk_id: ChunkId,
    pub passage: Passage,
    pub score: f64,
    pub rank: usize,
    pub source_revision: SourceRevision,
    pub space: EmbeddingSpace,
}

impl SearchResult {
    pub fn validate(&self) -> Result<(), Error> {
        self.space.validate()?;
        Chunk {
            id: self.chunk_id.clone(),
            passage: self.passage.clone(),
        }
        .validate()?;
        if self.source_revision != self.chunk_id.source_revision
            || self.chunk_id.chunker != self.space.chunker
            || self.rank == 0
            || !self.score.is_finite()
            || !(-1.0..=1.0).contains(&self.score)
        {
            return Err(Error::Invalid(
                "invalid result revision, space, score or rank",
            ));
        }
        let valid = match (&self.chunk_id.source, self.result_type) {
            (
                Source::Message {
                    source_id,
                    conversation_id,
                },
                ResultType::Message,
            ) => {
                &self.source_id == source_id
                    && self.conversation_id.as_ref() == Some(conversation_id)
                    && self.note_version.is_none()
            }
            (
                Source::Message {
                    conversation_id, ..
                },
                ResultType::Conversation,
            ) => {
                &self.source_id == conversation_id
                    && self.conversation_id.as_ref() == Some(conversation_id)
                    && self.note_version.is_none()
            }
            (
                Source::Note {
                    source_id,
                    note_version,
                },
                ResultType::Note,
            ) => {
                &self.source_id == source_id
                    && self.note_version.as_ref() == Some(note_version)
                    && self.conversation_id.is_none()
            }
            _ => false,
        };
        if !valid {
            return Err(Error::Invalid(
                "result does not identify its source evidence",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchState {
    EnCours,
    Partiel,
    Pret,
    Refuse,
    Indisponible,
}

/// Coverage is independent of result limits. Unknown totals stay `None`, never 0.
/// Counts are accessible current sources, not chunks or query hits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub indexed_sources: u64,
    pub eligible_sources: Option<u64>,
    pub scan_complete: bool,
}

impl Coverage {
    pub fn is_complete(&self) -> bool {
        self.scan_complete && self.eligible_sources == Some(self.indexed_sources)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchResponse {
    pub contract_version: u32,
    /// Echoed by host so an old response cannot replace a newer query.
    pub request_id: u64,
    pub index_generation: String,
    pub state: SearchState,
    pub coverage: Coverage,
    /// Named refusal/unavailability/partial reason, without user content.
    pub reason: Option<String>,
    pub groups: Groups,
}

impl SearchResponse {
    /// Call at IPC boundaries after deserialization. Unknown enum states fail
    /// deserialization; no failure may masquerade as an empty ready response.
    pub fn validate(&self) -> Result<(), Error> {
        if self.contract_version != CONTRACT_VERSION
            || self.index_generation.trim().is_empty()
            || self
                .coverage
                .eligible_sources
                .is_some_and(|n| n < self.coverage.indexed_sources)
            || (self.state == SearchState::Pret && !self.coverage.is_complete())
            || (self.state == SearchState::Partiel && self.coverage.is_complete())
        {
            return Err(Error::Invalid(
                "inconsistent response version, generation or coverage",
            ));
        }
        if matches!(self.state, SearchState::Refuse | SearchState::Indisponible)
            && (self.reason.as_ref().is_none_or(|r| r.trim().is_empty()) || !self.groups.is_empty())
        {
            return Err(Error::Invalid(
                "refusal/unavailability requires reason and no results",
            ));
        }
        self.groups.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid(&'static str),
    Tokenizer(String),
    /// Even one UTF-8 scalar cannot fit; never silently drop it.
    TokenTooLarge {
        offset: usize,
    },
    ChunkLimit {
        limit: usize,
    },
    StaleSource,
    ConflictingSource,
    ConflictingChunk,
    SpaceMismatch,
    Embed(crate::EmbedError),
}

impl From<crate::EmbedError> for Error {
    fn from(value: crate::EmbedError) -> Self {
        Self::Embed(value)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(reason) => f.write_str(reason),
            Self::Tokenizer(_) => f.write_str("tokenizer failed (details available to caller)"),
            Self::TokenTooLarge { offset } => {
                write!(f, "token budget cannot cover UTF-8 scalar at {offset}")
            }
            Self::ChunkLimit { limit } => write!(
                f,
                "chunk limit {limit} exceeded; no partial document returned"
            ),
            Self::StaleSource => f.write_str("source revision/hash changed; reread and rerank"),
            Self::ConflictingSource => {
                f.write_str("multiple versions or owners of one source; reconcile before ranking")
            }
            Self::ConflictingChunk => {
                f.write_str("contradictory passage or vector for one chunk identity")
            }
            Self::SpaceMismatch => f.write_str("embedding weights/tokenizer/chunker mismatch"),
            Self::Embed(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}
