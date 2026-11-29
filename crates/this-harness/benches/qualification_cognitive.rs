//! Banc du chemin Harness::send_conversation, sans dépendance de mesure.
//!
//! cargo bench --offline --locked -p this-harness --bench qualification_cognitive -- --samples 1000 --warmup 100
//!
//! Chaque échantillon part d'un harnais neuf. Le chronomètre couvre l'envoi
//! jusqu'à l'arrêt, avec des ports en mémoire et un transport immédiat.
//! La construction des fixtures et les vérifications sont hors mesure.

use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::executor::block_on;
use this_harness::cognition::{
    Classification, LearnedClass, Prototype, SemanticEncoder, TaskRepr, classer,
};
use this_harness::routing::{
    ArmKey, ArmStats, Candidate, Capabilities, CostBasis, Learning, MemoryPool, Pick, RouterSpec,
    RoutingSettings, SequenceSeeds, TurnRouter,
};
use this_harness::{
    Cancel, ConversationIdentity, ConversationMemory, ConversationMessage,
    ConversationMessageSource, Delta, Event, Failure, Finish, Harness, Limits, MemoryAssertion,
    MemoryExchange, MemoryQuery, Message, Outcome, Reply, Request, Running, Stop, ToolCall,
    ToolSpec, Toolbox, Transport, estimate_request_tokens, estimate_tokens,
};

const QUESTION: &str = "Quand a lieu la prochaine livraison après la sauvegarde ?";
const SOURCE_ID: &str = "question-banc";
const CONSIGNE: &str = "Réponds à la demande de la personne.";
const REPONSE: &str = "La livraison est prévue vendredi après la sauvegarde.";
const FOURNISSEUR: &str = "fournisseur-local";
const MODELE_RETENU: &str = "modele-prioritaire";
const AUTRES_MODELES: [&str; 2] = ["modele-standard", "modele-secours"];
const CLASSE: &str = "prototype-7";
const DIMENSION: usize = 128;
const PROTOTYPES: usize = 24;
const NOMBRE_SOUVENIRS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cas {
    SansMemoire,
    PortVide,
    RappelPrecharge,
    RouteCognitive,
    RappelEtRoute,
}

impl Cas {
    fn nom(self) -> &'static str {
        match self {
            Self::SansMemoire => "sans_memoire",
            Self::PortVide => "port_vide",
            Self::RappelPrecharge => "rappel_precharge",
            Self::RouteCognitive => "route_cognitive",
            Self::RappelEtRoute => "rappel_et_route",
        }
    }

    fn avec_memoire(self) -> bool {
        self == Self::PortVide || self.avec_rappel()
    }

    fn avec_rappel(self) -> bool {
        matches!(self, Self::RappelPrecharge | Self::RappelEtRoute)
    }

    fn avec_route(self) -> bool {
        matches!(self, Self::RouteCognitive | Self::RappelEtRoute)
    }
}

#[derive(Default)]
struct Trace {
    tours: Cell<usize>,
    demande: RefCell<Option<Request>>,
    contexte: RefCell<Option<String>>,
    encodages: Cell<usize>,
    classes: Cell<usize>,
    bras_reconnus: Cell<usize>,
    fins_servies: Cell<usize>,
    lectures: Cell<usize>,
    lectures_affirmations: Cell<usize>,
    observations: Cell<usize>,
}

struct Moteur {
    trace: Rc<Trace>,
    garder_demande: bool,
}

#[async_trait(?Send)]
impl Transport for Moteur {
    async fn stream(&self, request: &Request, _: &Cancel, delta: Delta) -> Result<Reply, Failure> {
        self.trace.tours.set(self.trace.tours.get() + 1);
        if self.garder_demande {
            self.trace.demande.replace(Some(request.clone()));
        }
        delta(REPONSE);
        Ok(Reply {
            text: REPONSE.into(),
            finish: Finish::Stop,
            served: request.model().map(str::to_owned),
            ..Reply::default()
        })
    }

    fn honors_route(&self) -> bool {
        true
    }
}

struct AucunOutil;

#[async_trait(?Send)]
impl Toolbox for AucunOutil {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    async fn call(&self, _: &ToolCall) -> Outcome {
        panic!("aucun outil n'est offert dans ce banc");
    }
}

struct Memoire {
    trace: Rc<Trace>,
    echanges: Vec<MemoryExchange>,
}

#[async_trait(?Send)]
impl ConversationMemory for Memoire {
    async fn observe(&self, exchange: &MemoryExchange) -> Result<(), String> {
        if exchange
            .source
            .as_ref()
            .is_some_and(|source| source.id == SOURCE_ID)
        {
            self.trace
                .observations
                .set(self.trace.observations.get() + 1);
        }
        Ok(())
    }

    async fn recall(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        self.trace.lectures.set(self.trace.lectures.get() + 1);
        Ok(self.echanges.clone())
    }

    async fn recall_assertions(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryAssertion>, String> {
        self.trace
            .lectures_affirmations
            .set(self.trace.lectures_affirmations.get() + 1);
        Ok(Vec::new())
    }
}

fn identite(conversation: &str, session: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: "hote-banc".into(),
        scope: "dossier-banc".into(),
        conversation: conversation.into(),
        session: session.into(),
    }
}

fn exemples() -> Vec<MemoryExchange> {
    (0..NOMBRE_SOUVENIRS)
        .map(|index| MemoryExchange {
            identity: identite("livraison-precedente", "session-precedente"),
            input_id: index as u64,
            source: Some(ConversationMessageSource {
                id: format!("souvenir-banc-{index}"),
                author: "utilisateur".into(),
            }),
            at_ms: 1_000 + index as u64,
            user: format!("Note {index}. {REPONSE}"),
            assistant: Some("J'ai retenu cette date pour le projet.".into()),
            stop: Stop::Done,
        })
        .collect()
}

fn vecteur(index: usize) -> Vec<f32> {
    let mut vector = vec![0.0; DIMENSION];
    vector[index] = 1.0;
    vector
}

struct Encodeur(Rc<Trace>);

impl SemanticEncoder for Encodeur {
    fn encode(&self, _: &str) -> Option<Vec<f32>> {
        self.0.encodages.set(self.0.encodages.get() + 1);
        Some(vecteur(7))
    }
}

struct Apprentissage {
    trace: Rc<Trace>,
    prototypes: Vec<Prototype>,
    bras: Vec<ArmStats>,
}

#[async_trait(?Send)]
impl Learning for Apprentissage {
    async fn classify(&self, repr: &TaskRepr) -> Classification {
        self.trace.classes.set(self.trace.classes.get() + 1);
        classer(repr, &self.prototypes, 0.95, 255)
    }

    async fn arms(&self, class: &str) -> Vec<ArmStats> {
        if class == CLASSE {
            self.trace
                .bras_reconnus
                .set(self.trace.bras_reconnus.get() + 1);
            self.bras.clone()
        } else {
            Vec::new()
        }
    }

    async fn settle(&self, _: u128, served: Option<&Pick>, stop: &Stop, _: Option<&str>) {
        if *stop == Stop::Done
            && served
                .is_some_and(|pair| pair.provider_id == FOURNISSEUR && pair.model == MODELE_RETENU)
        {
            self.trace
                .fins_servies
                .set(self.trace.fins_servies.get() + 1);
        }
    }
}

fn routeur(trace: Rc<Trace>) -> Rc<TurnRouter> {
    let modeles = [MODELE_RETENU, AUTRES_MODELES[0], AUTRES_MODELES[1]];
    let pool = modeles
        .into_iter()
        .map(|modele| Candidate {
            cost_basis: CostBasis::Subscription,
            healthy: Some(true),
            ..Candidate::new(
                FOURNISSEUR,
                modele,
                Capabilities {
                    tools: true,
                    images: false,
                    reasoning: false,
                    context_window: Some(32_000),
                },
            )
        })
        .collect();
    let bras = modeles
        .into_iter()
        .map(|modele| {
            let (alpha, beta) = if modele == MODELE_RETENU {
                (2_000.0, 1.0)
            } else {
                (1.0, 2_000.0)
            };
            ArmStats {
                n: 2_000,
                ..ArmStats::fresh(ArmKey::new(CLASSE, FOURNISSEUR, modele), alpha, beta)
            }
        })
        .collect();
    let prototypes = (0..PROTOTYPES)
        .map(|index| Prototype {
            class: LearnedClass(format!("prototype-{index}")),
            vector: vecteur(index),
        })
        .collect();
    let spec = RouterSpec::new(
        Rc::new(MemoryPool::new(pool)),
        Rc::new(SequenceSeeds::from(73)),
        FOURNISSEUR,
        "auto",
    )
    .auto()
    .settings(RoutingSettings {
        exploration_epsilon: 0.0,
        ..RoutingSettings::default()
    })
    .encoder(Rc::new(Encodeur(trace.clone())))
    .learning(Rc::new(Apprentissage {
        trace,
        prototypes,
        bras,
    }));
    Rc::new(TurnRouter::new(spec))
}

fn preparer(cas: Cas, garder_demande: bool) -> (Harness, Rc<Trace>) {
    let trace = Rc::new(Trace::default());
    let journal = trace.clone();
    let harnais = Harness::new(
        CONSIGNE,
        Limits::default(),
        Rc::new(Moteur {
            trace: trace.clone(),
            garder_demande,
        }),
        Rc::new(AucunOutil),
        move |event| {
            if let Event::ConversationMemoryContext { text } = event {
                journal.contexte.replace(text);
            }
        },
    );
    let harnais = if cas.avec_memoire() {
        harnais.with_scoped_conversation_memory(Rc::new(Memoire {
            trace: trace.clone(),
            echanges: if cas.avec_rappel() {
                exemples()
            } else {
                Vec::new()
            },
        }))
    } else {
        harnais
    };
    let harnais = if cas.avec_route() {
        harnais.with_router(routeur(trace.clone()))
    } else {
        harnais
    };
    (harnais, trace)
}

fn echantillon(cas: Cas, garder_demande: bool) -> (Duration, Rc<Trace>) {
    let (harnais, trace) = preparer(cas, garder_demande);
    let message = ConversationMessage {
        identity: identite("livraison-en-cours", "session-courante"),
        id: SOURCE_ID.into(),
        author: "utilisateur".into(),
        text: QUESTION.into(),
    };
    let debut = Instant::now();
    let arret = block_on(harnais.send_conversation(black_box(message), QUESTION, Vec::new()));
    let duree = debut.elapsed();

    assert_eq!(arret, Running::Ran(Stop::Done));
    assert_eq!(trace.tours.get(), 1);
    let attendu = usize::from(cas.avec_memoire());
    assert_eq!(trace.lectures.get(), attendu);
    assert_eq!(trace.lectures_affirmations.get(), attendu);
    assert_eq!(trace.observations.get(), attendu);
    let attendu = usize::from(cas.avec_route());
    assert_eq!(trace.encodages.get(), attendu);
    assert_eq!(trace.classes.get(), attendu);
    assert_eq!(trace.bras_reconnus.get(), attendu);
    assert_eq!(trace.fins_servies.get(), attendu);
    assert_eq!(trace.contexte.borrow().is_some(), cas.avec_rappel());
    (duree, trace)
}

struct Volume {
    tours: usize,
    contexte_octets: usize,
    contexte_jetons: usize,
    requete_jetons: usize,
}

fn volume_verifie(cas: Cas) -> Volume {
    let (_, trace) = echantillon(cas, true);
    let demande = trace.demande.take().expect("requête vue par le moteur");
    let attendu = cas.avec_route().then_some(MODELE_RETENU);
    assert_eq!(demande.model(), attendu);
    let fil = demande.thread();
    assert_eq!(fil.first(), Some(&Message::system(CONSIGNE)));
    assert_eq!(fil.last(), Some(&Message::user(QUESTION)));

    let (contexte_octets, contexte_jetons) = match trace.contexte.take() {
        Some(contexte) => {
            assert_eq!(fil.len(), 3);
            assert_eq!(fil[1].text(), contexte);
            assert!(matches!(fil[1], Message::System { .. }));
            for index in 0..NOMBRE_SOUVENIRS {
                assert!(contexte.contains(&format!("souvenir-banc-{index}")));
            }
            (contexte.len(), estimate_tokens(&fil[1..2]))
        }
        None => {
            assert_eq!(fil.len(), 2);
            (0, 0)
        }
    };
    Volume {
        tours: trace.tours.get(),
        contexte_octets,
        contexte_jetons,
        requete_jetons: estimate_request_tokens(&demande),
    }
}

fn mediane(durees: &[Duration]) -> Duration {
    let milieu = durees.len() / 2;
    let haut = durees[milieu];
    if durees.len().is_multiple_of(2) {
        let bas = durees[milieu - 1];
        bas + (haut - bas) / 2
    } else {
        haut
    }
}

fn mesurer(cas: Cas, samples: usize, warmup: usize) {
    let volume = volume_verifie(cas);
    for _ in 0..warmup {
        echantillon(cas, false);
    }
    let mut durees: Vec<_> = (0..samples).map(|_| echantillon(cas, false).0).collect();
    durees.sort_unstable();
    // Rang supérieur : ceil(0,95 n), ramené à un indice de tableau.
    let p95 = durees[samples - samples / 20 - 1];
    println!(
        "{};{};{};{:.3};{:.3};{};{};{}",
        cas.nom(),
        samples,
        volume.tours,
        mediane(&durees).as_secs_f64() * 1e6,
        p95.as_secs_f64() * 1e6,
        volume.contexte_octets,
        volume.contexte_jetons,
        volume.requete_jetons,
    );
}

fn nombre(arg: &str, valeur: Option<String>) -> Result<usize, String> {
    valeur
        .and_then(|s| s.parse::<NonZeroUsize>().ok())
        .map(NonZeroUsize::get)
        .ok_or_else(|| format!("{arg} attend un entier strictement positif"))
}

fn main() -> Result<(), String> {
    let (mut samples, mut warmup) = (1_000, 100);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--samples" => samples = nombre(&arg, args.next())?,
            "--warmup" => warmup = nombre(&arg, args.next())?,
            "--bench" => {}
            "--test" => (samples, warmup) = (1, 1),
            "-h" | "--help" => {
                println!("qualification_cognitive [--samples N] [--warmup N]");
                return Ok(());
            }
            _ => return Err(format!("option inconnue : {arg}")),
        }
    }

    println!(
        "# echauffement={warmup} par cas, {}, {}, transport et memoire en RAM",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!(
        "# rappel={NOMBRE_SOUVENIRS} echanges, route={PROTOTYPES} prototypes x {DIMENSION} dimensions, 3 modeles"
    );
    println!(
        "cas;n;tours_par_envoi;mediane_us;p95_us;contexte_octets;contexte_jetons_estimes;requete_jetons_estimes"
    );
    for cas in [
        Cas::SansMemoire,
        Cas::PortVide,
        Cas::RappelPrecharge,
        Cas::RouteCognitive,
        Cas::RappelEtRoute,
    ] {
        mesurer(cas, samples, warmup);
    }
    Ok(())
}
