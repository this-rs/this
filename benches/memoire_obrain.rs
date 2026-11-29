//! Rappel de la mémoire conversationnelle sur le vrai magasin Obrain.
//!
//! cargo bench --no-default-features --features obrain-cognitive --bench memoire_obrain -- --samples 100 --warmup 15 --sizes 32,256,1024
//!
//! Le chargement, la réouverture et le premier rappel sont chronométrés séparément.
//! Les percentiles portent sur des rappels répétés du même magasin déjà ouvert.

use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

use this::memoire_conversation::ObrainConversationMemory;
use this::storage::ObrainStore;
use this_harness::{
    ConversationIdentity, ConversationMemory, ConversationMessageSource, MemoryExchange,
    MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef, MemoryQuery, Stop,
};

const QUERY: &str = "bastion";
const ANCHOR: &str = "source-bastion";
const RELATED: &str = "source-sauvegarde";

struct Options {
    samples: usize,
    warmup: usize,
    sizes: Vec<usize>,
}

impl Options {
    fn parse() -> Self {
        let mut options = Self {
            samples: 100,
            warmup: 15,
            sizes: vec![32, 256, 1024],
        };
        let mut args = std::env::args().skip(1);
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--bench" => {}
                "--test" => {
                    options.samples = 1;
                    options.warmup = 0;
                    options.sizes = vec![8];
                }
                "--samples" => {
                    options.samples = args
                        .next()
                        .expect("nombre de mesures")
                        .parse()
                        .expect("entier")
                }
                "--warmup" => {
                    options.warmup = args
                        .next()
                        .expect("nombre d'échauffements")
                        .parse()
                        .expect("entier")
                }
                "--sizes" => {
                    let sizes = args.next().expect("tailles séparées par des virgules");
                    options.sizes = sizes
                        .split(',')
                        .map(|n| n.parse().expect("entier"))
                        .collect();
                }
                _ => panic!("argument inconnu : {flag}"),
            }
        }
        assert!(options.samples > 0, "au moins une mesure");
        assert!(
            options.sizes.iter().all(|&n| n <= 100_000),
            "100 000 distracteurs au maximum par taille"
        );
        options
    }
}

fn identity(scope: &str, conversation: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: "agent-banc".into(),
        scope: scope.into(),
        conversation: conversation.into(),
        session: format!("session-{conversation}"),
    }
}

fn exchange(
    identity: ConversationIdentity,
    input_id: u64,
    source_id: String,
    user: String,
) -> MemoryExchange {
    MemoryExchange {
        identity,
        input_id,
        source: Some(ConversationMessageSource {
            id: source_id,
            author: "personne-banc".into(),
        }),
        at_ms: input_id,
        user,
        assistant: None,
        stop: Stop::Done,
    }
}

fn source(conversation: &str, id: &str) -> MemoryMessageRef {
    MemoryMessageRef {
        conversation: conversation.into(),
        id: id.into(),
    }
}

fn ouvrir(path: &Path) -> ObrainConversationMemory {
    ObrainConversationMemory::new(ObrainStore::open(path).expect("ouverture Obrain"))
}

async fn precharger(memory: &ObrainConversationMemory, size: usize) {
    let decoy_scope = identity("privé", "autre-dossier");
    memory
        .observe(&exchange(
            decoy_scope,
            1,
            "privé".into(),
            "Bastion confidentiel".into(),
        ))
        .await
        .expect("homonyme privé");
    let anchor = exchange(
        identity("production", "infrastructure"),
        1,
        ANCHOR.into(),
        "Accès au bastion".into(),
    );
    let related = exchange(
        identity("production", "continuité"),
        2,
        RELATED.into(),
        "Sauvegarde obsolète".into(),
    );
    memory.observe(&anchor).await.expect("ancre");
    memory.observe(&related).await.expect("parole associable");

    let distractors = identity("production", "archives");
    for i in 0..size {
        memory.observe(&exchange(
            distractors.clone(),
            i as u64 + 1,
            format!("archive-{i}"),
            format!("Inventaire des livraisons précédentes. Annexe de la semaine numéro {i}. Le lot respecte la répartition des composants."),
        )).await.expect("distracteur");
    }
}

fn verifier(reponse: &[MemoryExchange], expected: &[&str]) {
    let ids: Vec<_> = reponse
        .iter()
        .map(|row| row.source.as_ref().expect("source").id.as_str())
        .collect();
    assert_eq!(ids, expected, "le banc doit exercer le rappel annoncé");
}

fn percentile(sorted: &[Duration], percent: usize) -> f64 {
    let rank = (sorted.len() * percent).div_ceil(100);
    sorted[rank - 1].as_secs_f64() * 1e6
}

struct Case<'a> {
    mode: &'a str,
    visible: usize,
    expected: &'a [&'a str],
    preload_ms: f64,
}

async fn mesurer(path: &Path, options: &Options, case: Case<'_>) {
    let start = Instant::now();
    let memory = ouvrir(path);
    let reopen_us = start.elapsed().as_secs_f64() * 1e6;
    let read_identity = identity("production", "reprise");
    let query = MemoryQuery {
        identity: &read_identity,
        text: QUERY,
    };

    let start = Instant::now();
    let first = memory.recall(&query).await.expect("premier rappel");
    let first_us = start.elapsed().as_secs_f64() * 1e6;
    verifier(&first, case.expected);

    for _ in 0..options.warmup {
        verifier(
            &memory
                .recall(black_box(&query))
                .await
                .expect("échauffement"),
            case.expected,
        );
    }
    let mut durations = Vec::with_capacity(options.samples);
    for _ in 0..options.samples {
        let start = Instant::now();
        let output = memory
            .recall(black_box(&query))
            .await
            .expect("rappel mesuré");
        durations.push(start.elapsed());
        verifier(black_box(&output), case.expected);
    }
    durations.sort_unstable();
    println!(
        "{},{},{},{},{:.2},{reopen_us:.2},{first_us:.2},{:.2},{:.2},{}",
        case.mode,
        case.visible,
        options.samples,
        options.warmup,
        case.preload_ms,
        percentile(&durations, 50),
        percentile(&durations, 95),
        case.expected.len()
    );
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let options = Options::parse();
    let root = tempfile::tempdir().expect("répertoire de mesure");
    let empty = root.path().join("vide.obrain");
    drop(ouvrir(&empty));

    println!(
        "mode,echanges_visibles,mesures,echauffement,prechargement_ms,reouverture_us,premier_rappel_us,p50_us,p95_us,rappels"
    );
    mesurer(
        &empty,
        &options,
        Case {
            mode: "vide",
            visible: 0,
            expected: &[],
            preload_ms: 0.0,
        },
    )
    .await;

    for (index, &size) in options.sizes.iter().enumerate() {
        let path = root.path().join(format!("precharge-{index}.obrain"));
        let memory = ouvrir(&path);
        let start = Instant::now();
        precharger(&memory, size).await;
        let preload_ms = start.elapsed().as_secs_f64() * 1e3;
        drop(memory);
        mesurer(
            &path,
            &options,
            Case {
                mode: "precharge_lexical",
                visible: size + 2,
                expected: &[ANCHOR],
                preload_ms,
            },
        )
        .await;

        let memory = ouvrir(&path);
        let start = Instant::now();
        memory
            .feedback(&MemoryFeedback {
                id: "associer-sauvegarde".into(),
                identity: identity("production", "infrastructure"),
                first: source("infrastructure", ANCHOR),
                second: source("continuité", RELATED),
                kind: MemoryFeedbackKind::Useful,
            })
            .await
            .expect("association confirmée");
        let preload_ms = preload_ms + start.elapsed().as_secs_f64() * 1e3;
        drop(memory);
        mesurer(
            &path,
            &options,
            Case {
                mode: "precharge_synaptique",
                visible: size + 2,
                expected: &[ANCHOR, RELATED],
                preload_ms,
            },
        )
        .await;
    }
}
