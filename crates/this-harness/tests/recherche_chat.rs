//! Contract fixtures only: synthetic vectors and token counters, no model or I/O.
use this_harness::recherche_chat::*;

fn id(n: u64) -> SourceId {
    SourceId::new(format!("00000000-0000-4000-8000-{n:012x}")).unwrap()
}

fn message(n: u64, conversation: u64) -> Source {
    Source::Message {
        source_id: id(n),
        conversation_id: id(conversation),
    }
}

fn config() -> ChunkConfig {
    ChunkConfig {
        version: 1,
        max_tokens: 32,
        overlap_tokens: 4,
        max_chunks: 1000,
    }
}

struct Scalars;
impl TokenCounter for Scalars {
    fn count_tokens(&self, text: &str) -> Result<usize, String> {
        Ok(text.chars().count())
    }
}

fn space() -> EmbeddingSpace {
    EmbeddingSpace {
        model: this_harness::EmbeddingModel {
            nom: "synthetic-body-model".into(),
            dimension: 2,
            revision: Some("fixture-1".into()),
        },
        weights_sha256: [1; 32],
        tokenizer_sha256: [2; 32],
        chunker: config(),
    }
}

fn vector(values: Vec<f32>) -> StampedVector {
    StampedVector {
        space: space(),
        values,
    }
}

fn candidate(n: u64, conversation: u64, body: &str, values: Vec<f32>) -> Candidate {
    Candidate {
        chunk: decouper(message(n, conversation), "rev-1", body, config(), &Scalars)
            .unwrap()
            .remove(0),
        vector: vector(values),
    }
}

fn limits() -> Limits {
    Limits {
        per_group: 50,
        min_score: -1.0,
    }
}

#[test]
fn uuid_identity_is_canonical_and_checked_on_json_entry() {
    let a = SourceId::new("A0B1C2D3-0000-4000-8000-000000000001").unwrap();
    assert_eq!(a.as_str(), "a0b1c2d3-0000-4000-8000-000000000001");
    let encoded = serde_json::to_string(&a).unwrap();
    assert_eq!(serde_json::from_str::<SourceId>(&encoded).unwrap(), a);
    for bad in [
        "not-a-uuid",
        "00000000000040008000000000000001",
        "g0000000-0000-4000-8000-000000000001",
        "00000000_0000-4000-8000-000000000001",
    ] {
        assert!(SourceId::new(bad).is_err());
        assert!(serde_json::from_value::<SourceId>(serde_json::json!(bad)).is_err());
    }
}

#[test]
fn normalized_hash_does_not_fold_case_accents_or_unicode_composition() {
    assert_eq!(normaliser("A\r\nB\rC"), "A\nB\nC");
    assert_eq!(text_hash(&normaliser("A\r\nB")), text_hash("A\nB"));
    assert_ne!(text_hash("É"), text_hash("é"));
    assert_ne!(text_hash("é"), text_hash("e\u{301}"));
    assert_ne!(text_hash("body"), text_hash("body "));
}

#[test]
fn unicode_offsets_resolve_against_current_raw_text_and_revision() {
    let raw = "été 👩🏽‍💻\r\n\r\n東京 e\u{301} fin 🦀";
    let chunks = decouper(message(1, 100), "r1", raw, config(), &Scalars).unwrap();
    assert_eq!(chunks.len(), 2);
    for chunk in &chunks {
        chunk.validate().unwrap();
        let range = chunk.resolve("r1", raw).unwrap();
        assert!(raw.is_char_boundary(range.start) && raw.is_char_boundary(range.end));
        assert_eq!(normaliser(&raw[range]), chunk.passage.text);
        assert_eq!(
            chunk.id.source_revision.normalized_sha256,
            text_hash(&normaliser(raw))
        );
        assert_eq!(chunk.resolve("r2", raw), Err(Error::StaleSource));
        assert_eq!(
            chunk.resolve("r1", &format!("{raw}!")),
            Err(Error::StaleSource)
        );
        // Equivalent LF text has a new byte mapping but not a new text hash.
        let lf = normaliser(raw);
        assert_eq!(&lf[chunk.resolve("r1", &lf).unwrap()], &chunk.passage.text);
    }
    assert_eq!(chunks.last().unwrap().passage.end, normaliser(raw).len());
}

#[test]
fn corrupt_passage_cannot_resolve_to_another_identical_text() {
    let raw = "identique\n\nidentique";
    let mut chunks = decouper(message(1, 100), "r1", raw, config(), &Scalars).unwrap();
    let first = chunks.remove(0);
    let second = chunks.remove(0);
    assert_ne!(first.id, second.id);
    assert_ne!(
        first.resolve("r1", raw).unwrap(),
        second.resolve("r1", raw).unwrap()
    );
    let mut corrupt = second.clone();
    corrupt.passage.start += 1;
    assert!(corrupt.resolve("r1", raw).is_err());
    corrupt = second;
    corrupt.passage.text = "x".repeat(corrupt.passage.text.len());
    assert!(corrupt.resolve("r1", raw).is_err());
}

#[test]
fn long_unicode_paragraph_has_bounded_overlap_and_no_uncovered_tail() {
    let raw = format!("{}終端🦀", "é a👩🏽‍💻 東京 ".repeat(75));
    let cfg = ChunkConfig {
        max_tokens: 19,
        overlap_tokens: 3,
        ..config()
    };
    let chunks = decouper(message(1, 100), "r1", &raw, cfg, &Scalars).unwrap();
    assert!(chunks.len() > 5);
    let mut covered = vec![false; raw.len()];
    for (ordinal, chunk) in chunks.iter().enumerate() {
        assert_eq!(chunk.id.ordinal, ordinal);
        assert!(Scalars.count_tokens(&chunk.passage.text).unwrap() <= cfg.max_tokens);
        assert_eq!(
            &raw[chunk.passage.start..chunk.passage.end],
            chunk.passage.text
        );
        covered[chunk.passage.start..chunk.passage.end].fill(true);
        if ordinal > 0 {
            let previous = &chunks[ordinal - 1].passage;
            assert!(chunk.passage.start > previous.start);
            assert!(chunk.passage.start <= previous.end);
            assert!(raw[chunk.passage.start..previous.end].chars().count() <= cfg.overlap_tokens);
        }
    }
    assert!(covered.into_iter().all(|byte| byte));
    assert!(chunks.last().unwrap().passage.text.ends_with("終端🦀"));
}

#[test]
fn paragraphs_are_kept_separate_and_zero_overlap_really_means_zero() {
    let raw = "premier\n\nsecond\n\nfin";
    let chunks = decouper(message(1, 100), "r1", raw, config(), &Scalars).unwrap();
    assert_eq!(
        chunks
            .iter()
            .map(|c| c.passage.text.as_str())
            .collect::<Vec<_>>(),
        ["premier\n\n", "second\n\n", "fin"]
    );
    let cfg = ChunkConfig {
        max_tokens: 4,
        overlap_tokens: 0,
        ..config()
    };
    let chunks = decouper(message(1, 100), "r1", "abcdefghij", cfg, &Scalars).unwrap();
    for pair in chunks.windows(2) {
        assert_eq!(pair[0].passage.end, pair[1].passage.start);
    }
}

#[test]
fn tokenizer_special_tokens_and_errors_are_not_silent_truncation() {
    struct Specials;
    impl TokenCounter for Specials {
        fn count_tokens(&self, text: &str) -> Result<usize, String> {
            Ok(text.chars().count() + 2)
        }
    }
    let cfg = ChunkConfig {
        max_tokens: 6,
        overlap_tokens: 1,
        ..config()
    };
    let chunks = decouper(message(1, 100), "r1", "abcdefghijk", cfg, &Specials).unwrap();
    assert!(
        chunks
            .iter()
            .all(|c| Specials.count_tokens(&c.passage.text).unwrap() <= 6)
    );
    assert_eq!(chunks.last().unwrap().passage.end, 11);
    assert!(matches!(
        decouper(
            message(1, 100),
            "r1",
            "🦀",
            ChunkConfig {
                max_tokens: 2,
                overlap_tokens: 0,
                ..config()
            },
            &Specials
        ),
        Err(Error::TokenTooLarge { offset: 0 })
    ));
    struct Broken;
    impl TokenCounter for Broken {
        fn count_tokens(&self, _: &str) -> Result<usize, String> {
            Err("synthetic failure".into())
        }
    }
    assert_eq!(
        decouper(message(1, 100), "r1", "body", config(), &Broken),
        Err(Error::Tokenizer("synthetic failure".into()))
    );
    assert!(matches!(
        decouper(
            message(1, 100),
            "r1",
            "abcdefghijk",
            ChunkConfig {
                max_tokens: 2,
                overlap_tokens: 0,
                max_chunks: 1,
                ..config()
            },
            &Scalars
        ),
        Err(Error::ChunkLimit { limit: 1 })
    ));
}

#[test]
fn invalid_chunk_policy_note_version_or_revision_is_rejected() {
    for cfg in [
        ChunkConfig {
            version: 2,
            ..config()
        },
        ChunkConfig {
            max_tokens: 0,
            ..config()
        },
        ChunkConfig {
            overlap_tokens: 32,
            ..config()
        },
        ChunkConfig {
            max_chunks: 0,
            ..config()
        },
    ] {
        assert!(decouper(message(1, 100), "r1", "body", cfg, &Scalars).is_err());
    }
    assert!(
        decouper(
            Source::Note {
                source_id: id(1),
                note_version: " ".into()
            },
            "r1",
            "body",
            config(),
            &Scalars
        )
        .is_err()
    );
    assert!(decouper(message(1, 100), " ", "body", config(), &Scalars).is_err());
    assert!(
        decouper(message(1, 100), "r1", "", config(), &Scalars)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn identical_bodies_retain_distinct_message_and_conversation_identity() {
    let candidates = [
        candidate(1, 100, "same body", vec![1.0, 0.0]),
        candidate(2, 200, "same body", vec![1.0, 0.0]),
    ];
    let groups = classer(&vector(vec![1.0, 0.0]), &candidates, limits()).unwrap();
    assert_eq!(groups.messages.len(), 2);
    assert_eq!(groups.conversations.len(), 2);
    assert_ne!(groups.messages[0].source_id, groups.messages[1].source_id);
    assert_eq!(
        groups.messages[0].passage.text,
        groups.messages[1].passage.text
    );
    groups.validate().unwrap();
}

#[test]
fn chunks_deduplicate_before_limits_and_conversation_uses_max_not_sum() {
    let chunks = decouper(
        message(1, 100),
        "rev-1",
        "first passage\n\nother passage",
        config(),
        &Scalars,
    )
    .unwrap();
    let mut same_message = Candidate {
        chunk: chunks[0].clone(),
        vector: vector(vec![0.6, 0.8]),
    };
    let second_chunk = Candidate {
        chunk: chunks[1].clone(),
        vector: vector(vec![0.8, 0.6]),
    };
    let competitors = candidate(
        3,
        200,
        "one strong proof",
        vec![0.9, (1.0_f32 - 0.9_f32.powi(2)).sqrt()],
    );
    let mut candidates = vec![
        same_message.clone(),
        second_chunk,
        candidate(2, 100, "another message", vec![0.6, 0.8]),
        competitors,
    ];
    let groups = classer(
        &vector(vec![1.0, 0.0]),
        &candidates,
        Limits {
            per_group: 2,
            min_score: 0.0,
        },
    )
    .unwrap();
    assert_eq!(groups.messages.len(), 2);
    assert_eq!(groups.messages[1].source_id, id(1));
    assert_eq!(groups.messages[1].chunk_id.ordinal, 1);
    assert_eq!(groups.conversations.len(), 2);
    assert_eq!(groups.conversations[0].source_id, id(200));
    assert_eq!(groups.conversations[1].source_id, id(100));
    assert!((groups.conversations[1].score - 0.8).abs() < 1e-6);
    groups.validate().unwrap();
    candidates.reverse();
    assert_eq!(
        groups,
        classer(
            &vector(vec![1.0, 0.0]),
            &candidates,
            Limits {
                per_group: 2,
                min_score: 0.0
            }
        )
        .unwrap()
    );
    same_message.vector.values = vec![f32::NAN, 1.0];
    assert!(classer(&vector(vec![1.0, 0.0]), &[same_message], limits()).is_err());
}

#[test]
fn title_and_folder_alone_never_enter_body_ranking() {
    // A host may retain provenance separately; only a visible body becomes a candidate.
    let title = "quantum physics";
    let folder = "quantum physics";
    let body = "bread and butter";
    assert_eq!(title, folder);
    let query = vector(vec![1.0, 0.0]);
    // Synthetic encoder: semantic axes are deliberately orthogonal.
    let body_candidate = candidate(1, 100, body, vec![0.0, 1.0]);
    let groups = classer(
        &query,
        &[body_candidate],
        Limits {
            per_group: 20,
            min_score: 0.5,
        },
    )
    .unwrap();
    assert!(groups.is_empty());
    assert!(classer(&query, &[], limits()).unwrap().is_empty());
    // A title/conversation document is not even an embeddable source variant.
    assert!(
        serde_json::from_value::<Source>(serde_json::json!({
            "type": "conversation", "source_id": id(100), "title": title, "folder": folder
        }))
        .is_err()
    );
}

#[test]
fn model_weights_tokenizer_and_chunk_policy_cannot_be_mixed() {
    let expected = space();
    for changed in [
        EmbeddingSpace {
            model: this_harness::EmbeddingModel {
                nom: "other".into(),
                ..expected.model.clone()
            },
            ..expected.clone()
        },
        EmbeddingSpace {
            model: this_harness::EmbeddingModel {
                dimension: 3,
                ..expected.model.clone()
            },
            ..expected.clone()
        },
        EmbeddingSpace {
            model: this_harness::EmbeddingModel {
                revision: Some("fixture-2".into()),
                ..expected.model.clone()
            },
            ..expected.clone()
        },
        EmbeddingSpace {
            weights_sha256: [3; 32],
            ..expected.clone()
        },
        EmbeddingSpace {
            tokenizer_sha256: [4; 32],
            ..expected.clone()
        },
        EmbeddingSpace {
            chunker: ChunkConfig {
                overlap_tokens: 3,
                ..config()
            },
            ..expected.clone()
        },
    ] {
        assert!(expected.verify(&changed).is_err());
        let mut candidate = candidate(1, 100, "body", vec![1.0, 0.0]);
        candidate.vector.space = changed;
        assert!(classer(&vector(vec![1.0, 0.0]), &[candidate], limits()).is_err());
    }
    let absent = EmbeddingSpace {
        model: this_harness::EmbeddingModel {
            revision: None,
            ..expected.model.clone()
        },
        ..expected.clone()
    };
    assert!(absent.validate().is_err());
    assert_eq!(
        EmbeddingSpace::from_embed(&this_harness::SansEmbed, [1; 32], [2; 32], config()),
        Err(Error::Embed(this_harness::EmbedError::Unsupported))
    );
    for values in [
        vec![],
        vec![0.0, 0.0],
        vec![f32::INFINITY, 0.0],
        vec![1.0, 0.0, 0.0],
    ] {
        assert!(vector(values).validate().is_err());
    }
}

#[test]
fn stale_versions_or_conversation_owners_are_rejected_before_ranking() {
    let first = candidate(1, 100, "body", vec![1.0, 0.0]);
    let mut changed = first.clone();
    changed.chunk.id.source_revision.revision = "rev-2".into();
    assert_eq!(
        classer(&vector(vec![1.0, 0.0]), &[first.clone(), changed], limits()),
        Err(Error::ConflictingSource)
    );
    let mut moved = first.clone();
    moved.chunk.id.source = message(1, 200);
    assert_eq!(
        classer(&vector(vec![1.0, 0.0]), &[first, moved], limits()),
        Err(Error::ConflictingSource)
    );
}

#[test]
fn duplicate_chunk_identity_must_not_hide_a_contradictory_payload_or_vector() {
    let first = candidate(1, 100, "same body", vec![1.0, 0.0]);
    // An idempotent index replay is harmless.
    classer(
        &vector(vec![1.0, 0.0]),
        &[first.clone(), first.clone()],
        limits(),
    )
    .unwrap();
    let mut changed_vector = first.clone();
    changed_vector.vector.values = vec![0.0, 1.0];
    assert_eq!(
        classer(
            &vector(vec![1.0, 0.0]),
            &[first.clone(), changed_vector],
            limits()
        ),
        Err(Error::ConflictingChunk)
    );
    let mut changed_passage = first.clone();
    changed_passage.chunk.passage.text = "fake body".into();
    assert_eq!(
        classer(&vector(vec![1.0, 0.0]), &[first, changed_passage], limits()),
        Err(Error::ConflictingChunk)
    );
}

#[test]
fn ipc_groups_cannot_mix_individually_valid_embedding_spaces() {
    let candidates = [
        candidate(1, 100, "body one", vec![1.0, 0.0]),
        candidate(2, 200, "body two", vec![1.0, 0.0]),
    ];
    let groups = classer(&vector(vec![1.0, 0.0]), &candidates, limits()).unwrap();
    let mut different_in_group = groups.clone();
    different_in_group.messages[1].space.weights_sha256 = [9; 32];
    different_in_group.messages[1].validate().unwrap();
    assert!(different_in_group.validate().is_err());
    let mut different_across_group = groups;
    different_across_group.conversations[0]
        .space
        .tokenizer_sha256 = [9; 32];
    different_across_group.conversations[0].validate().unwrap();
    assert!(different_across_group.validate().is_err());
}

#[test]
fn reading_embed_stamp_never_calls_embedding() {
    struct StampOnly(this_harness::EmbeddingModel);
    #[async_trait::async_trait(?Send)]
    impl this_harness::Embed for StampOnly {
        fn modele(&self) -> Option<&this_harness::EmbeddingModel> {
            Some(&self.0)
        }
        async fn embed(&self, _: &[String]) -> Result<Vec<Vec<f32>>, this_harness::EmbedError> {
            panic!("a pure stamp constructor must never call the embedding backend")
        }
    }
    let expected = space();
    let actual = EmbeddingSpace::from_embed(
        &StampOnly(expected.model.clone()),
        expected.weights_sha256,
        expected.tokenizer_sha256,
        expected.chunker,
    )
    .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn note_version_and_message_proof_are_explicit_in_serialized_results() {
    let note_chunk = decouper(
        Source::Note {
            source_id: id(7),
            note_version: "note-v3".into(),
        },
        "store-v9",
        "current note",
        config(),
        &Scalars,
    )
    .unwrap()
    .remove(0);
    let candidates = [
        candidate(1, 100, "body", vec![1.0, 0.0]),
        Candidate {
            chunk: note_chunk,
            vector: vector(vec![1.0, 0.0]),
        },
    ];
    let groups = classer(&vector(vec![1.0, 0.0]), &candidates, limits()).unwrap();
    groups.validate().unwrap();
    assert_eq!(groups.notes[0].note_version.as_deref(), Some("note-v3"));
    assert_eq!(groups.notes[0].conversation_id, None);
    assert_eq!(groups.conversations[0].source_id, id(100));
    assert_eq!(groups.conversations[0].chunk_id.source, message(1, 100));
    let encoded = serde_json::to_value(&groups).unwrap();
    assert_eq!(encoded["notes"][0]["result_type"], "note");
    assert_eq!(
        encoded["conversations"][0]["chunk_id"]["source"]["type"],
        "message"
    );
    let roundtrip: Groups = serde_json::from_value(encoded).unwrap();
    assert_eq!(roundtrip, groups);
    let mut bad = groups.messages[0].clone();
    bad.source_id = id(999);
    assert!(bad.validate().is_err());
    bad = groups.messages[0].clone();
    bad.score = f64::NAN;
    assert!(bad.validate().is_err());
    bad = groups.messages[0].clone();
    bad.rank = 0;
    assert!(bad.validate().is_err());
    bad = groups.messages[0].clone();
    bad.source_revision.revision = "forged".into();
    assert!(bad.validate().is_err());
}

fn response() -> SearchResponse {
    SearchResponse {
        contract_version: CONTRACT_VERSION,
        request_id: 42,
        index_generation: "generation-1".into(),
        state: SearchState::Pret,
        coverage: Coverage {
            indexed_sources: 1000,
            eligible_sources: Some(1000),
            scan_complete: true,
        },
        reason: None,
        groups: Groups::default(),
    }
}

#[test]
fn coverage_is_not_result_count_and_unknown_totals_are_never_ready() {
    let ready = response();
    ready.validate().unwrap(); // Ready corpus may legitimately have no hits.
    assert!(ready.groups.is_empty());
    let mut partial = ready.clone();
    partial.coverage.eligible_sources = None;
    partial.coverage.scan_complete = false;
    assert!(partial.validate().is_err());
    partial.state = SearchState::Partiel;
    partial.validate().unwrap();
    partial.coverage.eligible_sources = Some(999);
    assert!(partial.validate().is_err());
    let mut unknown_version = ready.clone();
    unknown_version.contract_version = 999;
    assert!(unknown_version.validate().is_err());
    let mut false_partial = ready;
    false_partial.state = SearchState::Partiel;
    assert!(false_partial.validate().is_err());
}

#[test]
fn states_roundtrip_and_refusal_unavailability_cannot_hide_as_empty_ready() {
    for (state, wire) in [
        (SearchState::EnCours, "en_cours"),
        (SearchState::Partiel, "partiel"),
        (SearchState::Pret, "pret"),
        (SearchState::Refuse, "refuse"),
        (SearchState::Indisponible, "indisponible"),
    ] {
        assert_eq!(serde_json::to_value(state).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<SearchState>(serde_json::json!(wire)).unwrap(),
            state
        );
    }
    assert!(serde_json::from_value::<SearchState>(serde_json::json!("future-state")).is_err());
    for state in [SearchState::Refuse, SearchState::Indisponible] {
        let mut result = response();
        result.state = state;
        assert!(result.validate().is_err());
        result.reason = Some("local model absent".into());
        result.validate().unwrap();
        result.groups = classer(
            &vector(vec![1.0, 0.0]),
            &[candidate(1, 100, "body", vec![1.0, 0.0])],
            limits(),
        )
        .unwrap();
        assert!(result.validate().is_err());
    }
}
