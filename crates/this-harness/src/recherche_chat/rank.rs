use super::{Chunk, EmbeddingSpace, Error, ResultType, SearchResult, Source};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StampedVector {
    pub space: EmbeddingSpace,
    pub values: Vec<f32>,
}

impl StampedVector {
    pub fn validate(&self) -> Result<(), Error> {
        self.space.validate()?;
        crate::embed::verifier_vecteur(&self.space.model, &self.values)?;
        Ok(())
    }
}

/// Body chunk only. No title, folder, summary, lexical hit or graph bonus field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub chunk: Chunk,
    pub vector: StampedVector,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub per_group: usize,
    pub min_score: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Groups {
    pub messages: Vec<SearchResult>,
    pub conversations: Vec<SearchResult>,
    pub notes: Vec<SearchResult>,
}

impl Groups {
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.conversations.is_empty() && self.notes.is_empty()
    }

    pub fn validate(&self) -> Result<(), Error> {
        let mut space: Option<&EmbeddingSpace> = None;
        for (group, kind) in [
            (&self.messages, ResultType::Message),
            (&self.conversations, ResultType::Conversation),
            (&self.notes, ResultType::Note),
        ] {
            let mut ids = std::collections::BTreeSet::new();
            for (i, result) in group.iter().enumerate() {
                result.validate()?;
                if let Some(expected) = space {
                    expected.verify(&result.space)?;
                } else {
                    space = Some(&result.space);
                }
                if result.result_type != kind
                    || result.rank != i + 1
                    || !ids.insert(&result.source_id)
                    || (i > 0 && group[i - 1].score < result.score)
                {
                    return Err(Error::Invalid("invalid group kind/ranks/order/duplicates"));
                }
            }
        }
        Ok(())
    }
}

/// Exact pure cosine reranking of the candidates selected by a host index. This
/// is NOT a persistent index, and candidate count is NOT corpus coverage.
/// Deduplication precedes limits; conversations = max message passage, never sum.
/// Equal scores use stable source/chunk identities, independent of input order.
pub fn classer(
    query: &StampedVector,
    candidates: &[Candidate],
    limits: Limits,
) -> Result<Groups, Error> {
    query.validate()?;
    if !limits.min_score.is_finite() || !(-1.0..=1.0).contains(&limits.min_score) {
        return Err(Error::Invalid("min_score must be finite cosine in [-1, 1]"));
    }
    let mut versions = BTreeMap::new();
    let mut chunks = BTreeMap::new();
    let mut scored = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        candidate.chunk.validate()?;
        candidate.vector.validate()?;
        query.space.verify(&candidate.vector.space)?;
        if candidate.chunk.id.chunker != query.space.chunker {
            return Err(Error::SpaceMismatch);
        }
        let id = &candidate.chunk.id;
        if chunks
            .insert(id, candidate)
            .is_some_and(|prior| prior != candidate)
        {
            return Err(Error::ConflictingChunk);
        }
        let version = (&id.source, &id.source_revision);
        if versions
            .insert(id.source.source_id(), version)
            .is_some_and(|prior| prior != version)
        {
            return Err(Error::ConflictingSource);
        }
        let score = crate::cosinus(&query.values, &candidate.vector.values)
            .ok_or(Error::Invalid("undefined cosine"))?
            .clamp(-1.0, 1.0);
        if score >= limits.min_score {
            scored.push((candidate, score));
        }
    }
    scored.sort_by(|(a, sa), (b, sb)| sb.total_cmp(sa).then_with(|| a.chunk.id.cmp(&b.chunk.id)));
    let mut groups = Groups::default();
    let mut seen_sources = std::collections::BTreeSet::new();
    let mut seen_conversations = std::collections::BTreeSet::new();
    for (candidate, score) in scored {
        let id = &candidate.chunk.id;
        if !seen_sources.insert(id.source.source_id()) {
            continue;
        }
        let (kind, conversation_id, note_version) = match &id.source {
            Source::Message {
                conversation_id, ..
            } => (ResultType::Message, Some(conversation_id.clone()), None),
            Source::Note { note_version, .. } => {
                (ResultType::Note, None, Some(note_version.clone()))
            }
        };
        let result = SearchResult {
            result_type: kind,
            source_id: id.source.source_id().clone(),
            conversation_id: conversation_id.clone(),
            note_version,
            chunk_id: id.clone(),
            passage: candidate.chunk.passage.clone(),
            score,
            rank: 0,
            source_revision: id.source_revision.clone(),
            space: query.space.clone(),
        };
        if let Some(conversation_id) = conversation_id
            && seen_conversations.insert(conversation_id.clone())
            && groups.conversations.len() < limits.per_group
        {
            groups.conversations.push(SearchResult {
                result_type: ResultType::Conversation,
                source_id: conversation_id,
                rank: groups.conversations.len() + 1,
                ..result.clone()
            });
        }
        let group = if kind == ResultType::Message {
            &mut groups.messages
        } else {
            &mut groups.notes
        };
        if group.len() < limits.per_group {
            group.push(SearchResult {
                rank: group.len() + 1,
                ..result
            });
        }
    }
    Ok(groups)
}
