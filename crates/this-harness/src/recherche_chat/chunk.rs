use super::{Chunk, ChunkId, Error, Passage, Source, SourceRevision, text_hash};
use serde::{Deserialize, Serialize};

/// Increment for every normalization or splitting algorithm change.
pub const CHUNKER_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChunkConfig {
    pub version: u32,
    /// Real model input limit, including any tokenizer special tokens.
    pub max_tokens: usize,
    /// Upper bound, not a promise of exact overlap. Never crosses paragraphs.
    pub overlap_tokens: usize,
    /// Operational safety bound. Exceeding it fails the whole document.
    pub max_chunks: usize,
}

impl ChunkConfig {
    pub fn validate(&self) -> Result<(), Error> {
        if self.version != CHUNKER_VERSION
            || self.max_tokens == 0
            || self.overlap_tokens >= self.max_tokens
            || self.max_chunks == 0
        {
            return Err(Error::Invalid("invalid chunk version/budget/overlap/limit"));
        }
        Ok(())
    }
}

/// Pure adapter for the **actual** model tokenizer, with truncation disabled.
/// Include BOS/EOS/etc in the count. No whitespace/character estimate is supplied
/// by this crate: a false count would make a false model-limit guarantee.
pub trait TokenCounter {
    fn count_tokens(&self, text: &str) -> Result<usize, String>;
}

pub fn normaliser(raw: &str) -> String {
    normalize_with_map(raw).0
}

pub(super) fn normalize_with_map(raw: &str) -> (String, Vec<(usize, usize)>) {
    let mut text = String::with_capacity(raw.len());
    let mut map = vec![(0, 0)];
    let mut chars = raw.char_indices().peekable();
    while let Some((offset, c)) = chars.next() {
        let mut end = offset + c.len_utf8();
        if c == '\r' {
            text.push('\n');
            if chars.peek().is_some_and(|(_, next)| *next == '\n') {
                end = chars.next().expect("peeked LF").0 + 1;
            }
        } else {
            text.push(c);
        }
        map.push((text.len(), end));
    }
    (text, map)
}

/// Paragraphs first; oversized paragraphs become token-checked UTF-8 windows.
/// Every nonempty byte, including separators and the tail, is covered. Windows
/// are checked after slicing: no assumption that tokenizer counts are monotonic.
/// Exponential prefix growth picks a conservative fitting window rather than
/// estimating tokens from characters. All-or-error: no silent partial documents.
pub fn decouper(
    source: Source,
    revision: impl Into<String>,
    raw: &str,
    config: ChunkConfig,
    tokenizer: &dyn TokenCounter,
) -> Result<Vec<Chunk>, Error> {
    source.validate()?;
    config.validate()?;
    let revision = revision.into();
    if revision.trim().is_empty() {
        return Err(Error::Invalid("source revision is required"));
    }
    let normalized = normaliser(raw);
    let source_revision = SourceRevision {
        revision,
        normalized_sha256: text_hash(&normalized),
    };
    let count = |s: &str| tokenizer.count_tokens(s).map_err(Error::Tokenizer);
    let mut chunks = Vec::new();
    let mut paragraph_start = 0;
    let mut paragraph_ends: Vec<usize> = normalized
        .match_indices("\n\n")
        .map(|(i, _)| i + 2)
        .collect();
    if paragraph_ends.last().copied() != Some(normalized.len()) {
        paragraph_ends.push(normalized.len());
    }
    for paragraph_end in paragraph_ends {
        let boundaries: Vec<usize> = normalized[paragraph_start..paragraph_end]
            .char_indices()
            .map(|(i, _)| paragraph_start + i)
            .chain(std::iter::once(paragraph_end))
            .collect();
        let mut start_index = 0;
        while start_index + 1 < boundaries.len() {
            let start = boundaries[start_index];
            let remaining = boundaries.len() - 1 - start_index;
            let mut width = 1;
            let mut fitted = 0;
            loop {
                if count(&normalized[start..boundaries[start_index + width]])? > config.max_tokens {
                    if fitted == 0 {
                        return Err(Error::TokenTooLarge { offset: start });
                    }
                    break;
                }
                fitted = width;
                if width == remaining {
                    break;
                }
                width = width.saturating_mul(2).min(remaining);
            }
            let end_index = start_index + fitted;
            let end = boundaries[end_index];
            if chunks.len() == config.max_chunks {
                return Err(Error::ChunkLimit {
                    limit: config.max_chunks,
                });
            }
            chunks.push(Chunk {
                id: ChunkId {
                    source: source.clone(),
                    source_revision: source_revision.clone(),
                    chunker: config,
                    ordinal: chunks.len(),
                },
                passage: Passage {
                    text: normalized[start..end].to_string(),
                    start,
                    end,
                },
            });
            if end == paragraph_end {
                break;
            }
            // Strictly advance even when a tokenizer counts whitespace as zero.
            // A zero overlap never retains a suffix, even if its token count is 0.
            let mut overlap_index = if config.overlap_tokens == 0 {
                end_index
            } else {
                start_index + 1
            };
            while overlap_index < end_index
                && count(&normalized[boundaries[overlap_index]..end])? > config.overlap_tokens
            {
                overlap_index += (end_index - overlap_index).div_ceil(2);
            }
            start_index = overlap_index;
        }
        paragraph_start = paragraph_end;
    }
    Ok(chunks)
}
