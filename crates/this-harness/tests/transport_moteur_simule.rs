//! `ProviderTransport` de bout en bout contre un MOTEUR SIMULÉ local (une vraie socket, le
//! dialecte OpenAI-compatible) : ce que le raccordement réel opt-in prouve sur un vrai moteur,
//! ce fichier le prouve EN CI, sans clé ni réseau. Les deux se complètent : ici la forme du
//! dialogue et les familles de panne ; là-bas le fait qu'un vrai moteur parle ce dialecte.
//!
//! Le moteur simulé lit la requête, et choisit sa réponse d'après elle :
//! - `GET /v1/models` : un catalogue d'un modèle, `qwen-test` ;
//! - un modèle autre que `qwen-test` : `400` ;
//! - `SCENARIO:outil` sans résultat d'outil encore dans le fil : un appel `lire {"path":"a"}` ;
//! - sinon : « Bon » + « jour », en flux, avec le modèle NOMMÉ `qwen-test` dans chaque événement ;
//! - `SCENARIO:autre_nom` : la même réponse, mais le moteur nomme `qwen-autre` (routé ≠ servi).

#![cfg(all(feature = "providers", not(target_arch = "wasm32")))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{Value, json};
use this_harness::providers::ProviderTransport;
use this_harness::{
    Cancel, Delta, Event, Failure, Harness, Limits, Outcome, Reply, Request, RouteContextBudget,
    Running, Stop, TokenUsage, ToolCall, ToolSpec, Toolbox, Transport,
};
use this_llm::{CredentialRef, Preset};
use this_llm_providers::{
    Clock as LlmClock, Hub, MemoryStore, ProviderClient, ProviderConfig, ProviderId, Secrets,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// ── Le moteur simulé ────────────────────────────────────────────────────────

type ReponseHttp = (&'static str, &'static str, String);

async fn moteur(
    listener: TcpListener,
    repondre: impl Fn(&str) -> ReponseHttp + Clone + Send + 'static,
) {
    loop {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let repondre = repondre.clone();
        tokio::spawn(async move {
            let mut brut = Vec::new();
            let mut morceau = [0u8; 4096];
            loop {
                let lu = socket.read(&mut morceau).await.unwrap_or(0);
                if lu == 0 {
                    break;
                }
                brut.extend_from_slice(&morceau[..lu]);
                if let Some(fin) = trouve(&brut, b"\r\n\r\n") {
                    let tete = String::from_utf8_lossy(&brut[..fin]).to_ascii_lowercase();
                    let longueur = tete
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if brut.len() >= fin + 4 + longueur {
                        break;
                    }
                }
            }
            let requete = String::from_utf8_lossy(&brut).to_string();
            if dernier_utilisateur(&requete).contains("SCENARIO:lent") {
                // Un flux LENT : dix morceaux espacés de 150 ms, écrits au fil de l'eau. Un client
                // qui coupe voit le moteur s'arrêter d'écrire ; le flux complet dure ~1,5 s.
                let entete = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                if socket.write_all(entete.as_bytes()).await.is_err() {
                    return;
                }
                for i in 0..10 {
                    let evenement = delta("qwen-test", &format!("p{i} "), None);
                    let ligne = format!("data: {evenement}\n\n");
                    if socket.write_all(ligne.as_bytes()).await.is_err() {
                        return;
                    }
                    let _ = socket.flush().await;
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                }
                let _ = socket.write_all(b"data: [DONE]\n\n").await;
                let _ = socket.shutdown().await;
                return;
            }
            let (statut, type_contenu, corps) = repondre(&requete);
            let reponse = format!(
                "HTTP/1.1 {statut}\r\nContent-Type: {type_contenu}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corps}",
                corps.len()
            );
            let _ = socket.write_all(reponse.as_bytes()).await;
            let _ = socket.shutdown().await;
        });
    }
}

/// Le texte du DERNIER message utilisateur de la requête. Un scénario se décide sur le tour
/// en cours, pas sur l'historique : sinon un marqueur resterait actif pour toujours.
fn dernier_utilisateur(requete: &str) -> &str {
    // `serde_json` trie les clés : `content` peut précéder `role`. On prend donc l'OBJET entier
    // qui porte le dernier `"role":"user"`, de son `{` à son `}`.
    let Some(position) = requete.rfind("\"role\":\"user\"") else {
        return "";
    };
    let debut = requete[..position].rfind('{').unwrap_or(0);
    let fin = requete[position..]
        .find('}')
        .map_or(requete.len(), |i| position + i + 1);
    &requete[debut..fin]
}

fn trouve(meule: &[u8], aiguille: &[u8]) -> Option<usize> {
    meule
        .windows(aiguille.len())
        .position(|fenetre| fenetre == aiguille)
}

fn sse(evenements: &[Value]) -> String {
    let mut corps: String = evenements
        .iter()
        .map(|e| format!("data: {e}\n\n"))
        .collect();
    corps.push_str("data: [DONE]\n\n");
    corps
}

fn delta(nom: &str, texte: &str, fin: Option<&str>) -> Value {
    json!({
        "model": nom,
        "choices": [{"index": 0, "delta": {"content": texte}, "finish_reason": fin}]
    })
}

/// L'usage que le moteur simulé déclare pour un tour de texte : une **mesure**, jamais une
/// estimation. Deux valeurs fixes, pour que le test les relise exactement.
const USAGE_PROMPT: u64 = 45;
const USAGE_COMPLETION: u64 = 35;

/// L'événement final du flux : le dialecte OpenAI met l'usage dans le dernier morceau, avec le
/// `finish_reason` et un `delta` vide.
fn usage_event(nom: &str, prompt: u64, completion: u64) -> Value {
    json!({
        "model": nom,
        "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": prompt, "completion_tokens": completion}
    })
}

fn route(requete: &str) -> ReponseHttp {
    if requete.starts_with("GET /v1/models") {
        return (
            "200 OK",
            "application/json",
            json!({"data": [{"id": "qwen-test", "max_model_len": 4096}]}).to_string(),
        );
    }
    if !requete.starts_with("POST /v1/chat/completions") {
        return (
            "404 Not Found",
            "application/json",
            json!({"error": "?"}).to_string(),
        );
    }
    if !requete.contains("\"model\":\"qwen-test\"") {
        return (
            "400 Bad Request",
            "application/json",
            json!({"error": "modèle inconnu"}).to_string(),
        );
    }
    // Le modèle que le moteur NOMME : le demandé, sauf si le scénario le fait mentir.
    let nom = if requete.contains("SCENARIO:autre_nom") {
        "qwen-autre"
    } else {
        "qwen-test"
    };
    // Un appel d'outil, une seule fois : dès que le fil porte un résultat d'outil, on conclut.
    let outil = requete.contains("SCENARIO:outil") && !requete.contains("\"role\":\"tool\"");
    let evenements = if outil {
        vec![
            json!({"model": nom, "choices": [{"index": 0, "delta": {"tool_calls": [
                {"index": 0, "id": "call_1", "function": {"name": "lire", "arguments": "{\"pa"}}
            ]}, "finish_reason": null}]}),
            json!({"model": nom, "choices": [{"index": 0, "delta": {"tool_calls": [
                {"index": 0, "function": {"arguments": "th\":\"a\"}"}}
            ]}, "finish_reason": null}]}),
            json!({"model": nom, "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
        ]
    } else if requete.contains("SCENARIO:image") {
        // Le moteur répond à la présence d'une image : `image_url` dans le corps reçu.
        let vue = if requete.contains("image_url") {
            "image_url_vue"
        } else {
            "image_absente"
        };
        vec![delta(nom, vue, Some("stop"))]
    } else {
        vec![
            delta(nom, "Bon", None),
            delta(nom, "jour", None),
            usage_event(nom, USAGE_PROMPT, USAGE_COMPLETION),
        ]
    };
    ("200 OK", "text/event-stream", sse(&evenements))
}

async fn demarre_moteur() -> String {
    demarre_moteur_avec(route).await
}

async fn demarre_moteur_avec(
    repondre: impl Fn(&str) -> ReponseHttp + Clone + Send + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("port libre");
    let adresse = listener.local_addr().expect("adresse locale");
    tokio::spawn(moteur(listener, repondre));
    format!("http://{adresse}/v1")
}

// ── Le côté harnais ─────────────────────────────────────────────────────────

struct Jour;

impl LlmClock for Jour {
    fn day(&self) -> u64 {
        0
    }
}

fn client(base_url: &str, modele: &str) -> ProviderClient {
    let mut config = ProviderConfig::new(
        ProviderId::new("local").unwrap(),
        "Moteur simulé",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = base_url.to_string();
    config.model = Some(modele.to_string());
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), Jour).unwrap();
    hub.upsert(config.clone()).unwrap();
    hub.set_active(Some(&config.id)).unwrap();
    hub.client(&config.id).expect("client")
}

/// Enveloppe `ProviderTransport` et note `Reply::served` de chaque tour.
struct Temoin {
    inner: ProviderTransport,
    servis: RefCell<Vec<Option<String>>>,
    usages: RefCell<Vec<Option<TokenUsage>>>,
}

#[async_trait(?Send)]
impl Transport for Temoin {
    async fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        let issue = self.inner.stream(request, cancel, delta).await;
        if let Ok(reply) = &issue {
            self.servis.borrow_mut().push(reply.served.clone());
            self.usages.borrow_mut().push(reply.usage);
        }
        issue
    }

    fn honors_route(&self) -> bool {
        self.inner.honors_route()
    }
}

fn temoin(client: ProviderClient) -> Rc<Temoin> {
    Rc::new(Temoin {
        inner: ProviderTransport::new(client),
        servis: RefCell::new(Vec::new()),
        usages: RefCell::new(Vec::new()),
    })
}

struct SansOutil;

#[async_trait(?Send)]
impl Toolbox for SansOutil {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        Outcome::refused("refusé", format!("aucun outil : {}", call.name))
    }
}

/// Un outil `lire` qui note ses appels et rend `bonjour`.
struct Lire(Rc<RefCell<Vec<ToolCall>>>);

#[async_trait(?Send)]
impl Toolbox for Lire {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "lire".into(),
            description: "Lit un fichier".into(),
            parameters: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
            parallel_safe: false,
        }]
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.0.borrow_mut().push(call.clone());
        Outcome::ok("bonjour")
    }
}

type Journal = Rc<RefCell<Vec<Event>>>;

fn harness(transport: Rc<dyn Transport>, tools: Rc<dyn Toolbox>) -> (Harness, Journal) {
    let journal: Journal = Rc::default();
    let sink = journal.clone();
    let harness = Harness::new(
        "Tu es bref.",
        Limits::default(),
        transport,
        tools,
        move |e| sink.borrow_mut().push(e),
    );
    (harness, journal)
}

fn stopped(journal: &Journal) -> (Stop, String, Option<String>) {
    journal
        .borrow()
        .iter()
        .find_map(|e| match e {
            Event::Stopped {
                stop, text, code, ..
            } => Some((stop.clone(), text.clone(), code.clone())),
            _ => None,
        })
        .expect("un Stopped")
}

fn deltas(journal: &Journal) -> Vec<String> {
    journal
        .borrow()
        .iter()
        .filter_map(|e| match e {
            Event::Delta { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// ── Les preuves ─────────────────────────────────────────────────────────────

const MODELE_INKLING: &str = "inkling-2-mini";

async fn inkling_sans_comptage(slot: Option<u32>) -> (String, Arc<Mutex<Vec<String>>>) {
    let appels = Arc::new(Mutex::new(Vec::new()));
    let vus = appels.clone();
    let base = demarre_moteur_avec(move |requete| {
        let en_tete = requete.lines().next().expect("ligne HTTP");
        let chemin = en_tete.rsplit_once(' ').expect("version HTTP").0;
        vus.lock().unwrap().push(chemin.to_owned());
        match chemin {
            "GET /v1/models" => (
                "200 OK",
                "application/json",
                json!({"data": [{
                    "id": MODELE_INKLING,
                    "meta": {"n_ctx": slot, "n_ctx_train": 1_048_576}
                }]})
                .to_string(),
            ),
            "POST /v1/chat/completions" => (
                "200 OK",
                "text/event-stream",
                sse(&[delta(MODELE_INKLING, "Bonjour", Some("stop"))]),
            ),
            _ => ("404 Not Found", "application/json", "{}".into()),
        }
    })
    .await;
    (base, appels)
}

#[tokio::test]
async fn le_transport_refuse_avant_generation_si_le_slot_inkling_n_est_plus_confirme() {
    for (slot, raison, code) in [
        (Some(65_536), "la fenêtre en fait 65536", "provider"),
        (None, "slot ne sont plus confirmés", "unreadable"),
    ] {
        let (base, appels) = inkling_sans_comptage(slot).await;
        let transport = Rc::new(ProviderTransport::new(client(&base, MODELE_INKLING)));
        let (harnais, journal) = harness(transport, Rc::new(SansOutil));
        let harnais =
            harnais.with_context_budget_for_route(|_| Some(RouteContextBudget::ProviderValidated));
        let issue = harnais.send("Dis bonjour.").await;

        assert_eq!(appels.lock().unwrap().as_slice(), &["GET /v1/models"]);
        assert!(
            matches!(issue, Running::Ran(Stop::Failed(ref detail)) if detail.contains(raison)),
            "{issue:?}"
        );
        assert_eq!(stopped(&journal).2.as_deref(), Some(code));
        assert!(deltas(&journal).is_empty());
    }
}

#[tokio::test]
async fn le_transport_ordinaire_utilise_inkling_sans_endpoint_de_comptage() {
    let (base, appels) = inkling_sans_comptage(Some(1_048_576)).await;
    let transport = Rc::new(ProviderTransport::new(client(&base, MODELE_INKLING)));
    let (harnais, journal) = harness(transport, Rc::new(SansOutil));

    assert_eq!(harnais.send("Dis bonjour.").await, Running::Ran(Stop::Done));
    assert_eq!(deltas(&journal), &["Bonjour"]);
    assert_eq!(
        appels.lock().unwrap().as_slice(),
        &["GET /v1/models", "POST /v1/chat/completions"]
    );
}

/// Le flux du moteur arrive morceau par morceau au harnais, et le modèle que le moteur nomme
/// arrive dans `Reply::served`.
#[tokio::test]
async fn le_flux_du_moteur_arrive_au_harnais_avec_le_modele_nomme() {
    let base = demarre_moteur().await;
    let transport = temoin(client(&base, "qwen-test"));
    let (harness, journal) = harness(transport.clone(), Rc::new(SansOutil));

    let issue = harness.send("Dis bonjour.").await;
    let (stop, text, code) = stopped(&journal);
    assert_eq!(
        issue,
        Running::Ran(Stop::Done),
        "{stop:?} {code:?} {text:?}"
    );
    assert_eq!(
        deltas(&journal),
        vec!["Bon".to_string(), "jour".to_string()]
    );
    assert_eq!(text, "Bonjour");
    assert_eq!(
        transport.servis.borrow().as_slice(),
        &[Some("qwen-test".to_string())]
    );
}

/// L'usage MESURÉ que le moteur déclare arrive au harnais : d'abord dans `Reply::usage` du
/// transport, puis dans `Event::Usage` pour l'hôte. Le nombre n'est jamais une estimation.
#[tokio::test]
async fn l_usage_mesure_du_moteur_arrive_au_harnais() {
    let base = demarre_moteur().await;
    let transport = temoin(client(&base, "qwen-test"));
    let (harness, journal) = harness(transport.clone(), Rc::new(SansOutil));

    let issue = harness.send("Dis bonjour.").await;
    assert_eq!(issue, Running::Ran(Stop::Done), "{:?}", stopped(&journal));

    // La réponse du transport porte l'usage mesuré.
    assert_eq!(
        transport.usages.borrow().as_slice(),
        &[Some(TokenUsage {
            prompt_tokens: USAGE_PROMPT,
            completion_tokens: USAGE_COMPLETION,
        })]
    );
    // Et l'hôte le reçoit comme événement.
    let usages: Vec<(u64, u64)> = journal
        .borrow()
        .iter()
        .filter_map(|e| match e {
            Event::Usage {
                prompt_tokens,
                completion_tokens,
            } => Some((*prompt_tokens, *completion_tokens)),
            _ => None,
        })
        .collect();
    assert_eq!(usages, vec![(USAGE_PROMPT, USAGE_COMPLETION)]);
}

/// Routé ≠ servi : quand le moteur nomme un AUTRE modèle que celui demandé, c'est cet autre
/// nom qui arrive au harnais — ni le demandé, ni rien. Le tour, lui, réussit : la règle
/// d'apprentissage (session.rs) décide ensuite de ne pas créditer la paire.
#[tokio::test]
async fn un_moteur_qui_nomme_un_autre_modele_le_dit_au_harnais() {
    let base = demarre_moteur().await;
    let transport = temoin(client(&base, "qwen-test"));
    let (harness, journal) = harness(transport.clone(), Rc::new(SansOutil));

    let issue = harness.send("SCENARIO:autre_nom").await;
    assert_eq!(issue, Running::Ran(Stop::Done), "{:?}", stopped(&journal));
    assert_eq!(
        transport.servis.borrow().as_slice(),
        &[Some("qwen-autre".to_string())]
    );
}

/// Un appel d'outil fragmenté dans le flux est recollé, relu en JSON, EXÉCUTÉ par le harnais,
/// et le résultat repart au moteur, qui conclut.
#[tokio::test]
async fn un_appel_d_outil_fragmente_est_recolle_et_execute_par_le_harnais() {
    let base = demarre_moteur().await;
    let appels = Rc::new(RefCell::new(Vec::new()));
    let transport = temoin(client(&base, "qwen-test"));
    let (harness, journal) = harness(transport.clone(), Rc::new(Lire(appels.clone())));

    let issue = harness.send("SCENARIO:outil").await;
    let (stop, text, code) = stopped(&journal);
    assert_eq!(
        issue,
        Running::Ran(Stop::Done),
        "{stop:?} {code:?} {text:?}"
    );

    let appels = appels.borrow();
    assert_eq!(appels.len(), 1, "{appels:?}");
    assert_eq!(appels[0].name, "lire");
    assert_eq!(appels[0].id, "call_1");
    assert_eq!(appels[0].arguments, json!({"path": "a"}));

    let (uses, results) = journal.borrow().iter().fold((0, 0), |(u, r), e| match e {
        Event::ToolUse { tool, .. } if tool == "lire" => (u + 1, r),
        Event::ToolResult { tool, text, .. } if tool == "lire" && text == "bonjour" => (u, r + 1),
        _ => (u, r),
    });
    assert_eq!((uses, results), (1, 1));
    assert_eq!(text, "Bonjour", "le moteur conclut après le résultat");
    assert_eq!(
        transport.servis.borrow().len(),
        2,
        "deux tours, deux réponses"
    );
}

/// Un statut d'erreur du moteur est une panne `http` : le moteur a répondu. Jamais `unreachable`.
#[tokio::test]
async fn un_statut_d_erreur_du_moteur_est_une_panne_http() {
    let base = demarre_moteur().await;
    let transport = temoin(client(&base, "modele-absent"));
    let (harness, journal) = harness(transport, Rc::new(SansOutil));

    let issue = harness.send("Dis bonjour.").await;
    let (stop, _, code) = stopped(&journal);
    assert!(matches!(issue, Running::Ran(Stop::Failed(_))), "{issue:?}");
    assert_eq!(code.as_deref(), Some("http"), "{stop:?}");
}

/// Un moteur qu'on ne joint pas est `unreachable` : rien n'a été servi, et la boucle le
/// distingue d'une réponse en erreur.
#[tokio::test]
async fn un_moteur_injoignable_est_une_panne_unreachable() {
    // Un port réservé puis libéré : personne n'écoute.
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
        l.local_addr().expect("adresse").port()
    };
    let transport = temoin(client(&format!("http://127.0.0.1:{port}/v1"), "qwen-test"));
    let (harness, journal) = harness(transport.clone(), Rc::new(SansOutil));

    let issue = harness.send("Dis bonjour.").await;
    let (stop, _, code) = stopped(&journal);
    assert!(matches!(issue, Running::Ran(Stop::Failed(_))), "{issue:?}");
    assert_eq!(code.as_deref(), Some("unreachable"), "{stop:?}");
    assert!(transport.servis.borrow().is_empty(), "rien n'a été servi");
}

// ── La doublure est versionnée (#288, C5) ───────────────────────────────────

/// Le dialecte que ce moteur simulé imite. Une doublure n'est contrôlée que si l'on sait DE
/// QUOI elle est la doublure.
pub const DIALECTE: &str = "openai/chat-completions+sse";

/// La dernière exécution RÉELLE qui a confirmé que ce dialecte est bien celui d'un vrai
/// moteur : `moteur · modèle · date UTC · SHA de this`. Toute exécution réussie de
/// `tests/raccordement_transport.rs` (opt-in) la met à jour ; une date qui vieillit se lit.
pub const VALIDE_CONTRE: &str = "deepseek · deepseek-flash · 2026-11-23T01:52Z · this 5898000 (même code que 26e73d7, rebasé sur main)";

#[test]
fn le_moteur_simule_declare_son_dialecte_et_sa_derniere_validation_reelle() {
    assert_eq!(DIALECTE, "openai/chat-completions+sse");
    let champs: Vec<&str> = VALIDE_CONTRE.split(" · ").collect();
    assert_eq!(champs.len(), 4, "{VALIDE_CONTRE}");
    assert!(
        champs[2].contains('T') && champs[2].ends_with('Z'),
        "date UTC attendue : {}",
        champs[2]
    );
    assert!(
        champs[3].starts_with("this "),
        "SHA de this attendu : {}",
        champs[3]
    );
}

// ── L'annulation en plein flux (#288, « interruption ») ────────────────────────

/// Enveloppe `ProviderTransport` : après le PREMIER morceau reçu, demande l'interruption du tour
/// (comme le fait le transport `Cancels` des tests de `mode_auto`). Le harnais ne voit que les
/// morceaux, pas le moteur : c'est donc le transport qui coupe.
struct Interrompt {
    inner: ProviderTransport,
    handle: Rc<RefCell<Option<this_harness::Handle>>>,
    coupe: Rc<std::cell::Cell<bool>>,
}

#[async_trait(?Send)]
impl Transport for Interrompt {
    async fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        let handle = self.handle.clone();
        let coupe = self.coupe.clone();
        let relais: Delta = Rc::new(move |morceau: &str| {
            delta(morceau);
            if !coupe.get() {
                coupe.set(true);
                if let Some(h) = handle.borrow().as_ref() {
                    h.interrupt();
                }
            }
        });
        self.inner.stream(request, cancel, relais).await
    }

    fn honors_route(&self) -> bool {
        true
    }
}

fn interrompt(base: &str) -> (Rc<Interrompt>, Rc<RefCell<Option<this_harness::Handle>>>) {
    let handle = Rc::new(RefCell::new(None));
    let transport = Rc::new(Interrompt {
        inner: ProviderTransport::new(client(base, "qwen-test")),
        handle: handle.clone(),
        coupe: Rc::new(std::cell::Cell::new(false)),
    });
    (transport, handle)
}

/// Contrôle : sans annulation, le flux lent va jusqu'au bout. Sans ce témoin, « l'annulation a
/// coupé » ne prouverait rien (un flux déjà court aurait fini de lui-même).
#[tokio::test]
async fn le_flux_lent_sans_annulation_va_jusqu_au_bout() {
    let base = demarre_moteur().await;
    let transport = temoin(client(&base, "qwen-test"));
    let (harness, journal) = harness(transport, Rc::new(SansOutil));

    let debut = std::time::Instant::now();
    let issue = harness.send("SCENARIO:lent").await;
    let duree = debut.elapsed();
    let (stop, _, code) = stopped(&journal);
    assert_eq!(issue, Running::Ran(Stop::Done), "{stop:?} {code:?}");
    assert_eq!(deltas(&journal).len(), 10, "dix morceaux attendus");
    assert!(
        duree >= std::time::Duration::from_millis(1200),
        "flux trop court : {duree:?}"
    );
}

/// L'interruption en plein flux : le tour s'arrête, le moteur n'écrit plus (le client a coupé),
/// et l'attente totale est bien inférieure à celle du flux complet.
#[tokio::test]
async fn une_annulation_en_plein_flux_coupe_le_tour_et_le_moteur() {
    let base = demarre_moteur().await;
    let (transport, handle) = interrompt(&base);
    let (harness, journal) = harness(transport, Rc::new(SansOutil));
    *handle.borrow_mut() = Some(harness.handle());

    let debut = std::time::Instant::now();
    let issue = harness.send("SCENARIO:lent").await;
    let duree = debut.elapsed();
    let (stop, _, code) = stopped(&journal);
    let morceaux = deltas(&journal).len();

    assert!(
        matches!(issue, Running::Ran(Stop::Interrupted | Stop::Cancelled)),
        "{issue:?} {stop:?} {code:?}"
    );
    assert!(
        (1..10).contains(&morceaux),
        "morceaux reçus avant coupure : {morceaux}"
    );
    assert!(
        duree < std::time::Duration::from_millis(1000),
        "le flux complet dure ~1,5 s ; coupé il doit finir avant : {duree:?}"
    );
    eprintln!("ANNULATION en flux : {morceaux}/10 morceaux reçus, arrêt {stop:?} en {duree:?}");
}

// ── Les images jointes (#288, « images/documents ») ────────────────────────────

/// Une image jointe au message part vers le moteur sous forme `image_url` : le moteur la VOIT.
/// Contrôle : sans image, le même scénario répond « image_absente ».
#[tokio::test]
async fn une_image_jointe_arrive_au_moteur_sous_forme_image_url() {
    let base = demarre_moteur().await;
    let transport = temoin(client(&base, "qwen-test"));
    let (harness, journal) = harness(transport, Rc::new(SansOutil));

    let image = this_harness::ImagePart::new(
        "image/png",
        this_harness::ImageSource::Base64("iVBORw0KGgo=".into()),
    );
    let issue = harness
        .send_with_images("SCENARIO:image décris-la", vec![image])
        .await;
    let (stop, text, code) = stopped(&journal);
    assert_eq!(
        issue,
        Running::Ran(Stop::Done),
        "{stop:?} {code:?} {text:?}"
    );
    assert_eq!(text, "image_url_vue", "le moteur n'a pas reçu l'image");
}

#[tokio::test]
async fn sans_image_le_moteur_ne_recoit_aucun_image_url() {
    let base = demarre_moteur().await;
    let transport = temoin(client(&base, "qwen-test"));
    let (harness, journal) = harness(transport, Rc::new(SansOutil));

    let issue = harness.send("SCENARIO:image décris-la").await;
    let (stop, text, code) = stopped(&journal);
    assert_eq!(
        issue,
        Running::Ran(Stop::Done),
        "{stop:?} {code:?} {text:?}"
    );
    assert_eq!(
        text, "image_absente",
        "un message sans image ne doit rien porter"
    );
}

/// La reprise (#288) : après une coupure en plein flux, le message SUIVANT passe par le même
/// transport et le même harnais, et le moteur répond normalement. Une coupure n'empoisonne pas
/// le tour suivant (ni l'état, ni la connexion, ni la réservation de budget).
#[tokio::test]
async fn apres_une_coupure_le_message_suivant_aboutit_sur_le_meme_harnais() {
    let base = demarre_moteur().await;
    let (transport, handle) = interrompt(&base);
    let (harness, journal) = harness(transport, Rc::new(SansOutil));
    *handle.borrow_mut() = Some(harness.handle());

    let coupe = harness.send("SCENARIO:lent").await;
    assert!(
        matches!(coupe, Running::Ran(Stop::Interrupted | Stop::Cancelled)),
        "{coupe:?}"
    );

    // Le message suivant : le moteur n'est plus coupé (le relais ne coupe qu'une fois).
    journal.borrow_mut().clear();
    let suite = harness.send("Dis bonjour.").await;
    let (stop, text, code) = stopped(&journal);
    assert_eq!(
        suite,
        Running::Ran(Stop::Done),
        "{stop:?} {code:?} {text:?}"
    );
    assert_eq!(text, "Bonjour", "le tour suivant doit aboutir");
}
