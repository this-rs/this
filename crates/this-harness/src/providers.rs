//! Un [`Transport`] adossé au client de `this-llm-providers` : le moteur d'un provider
//! (OpenAI-compatible) répond à un tour du harnais.
//!
//! Ce que ce transport DÉCLARE et ce qu'il ne fait pas (#288) :
//! - il honore la paire routée : il envoie le modèle de la requête, et renvoie dans
//!   [`Reply::served`] le modèle que le moteur NOMME dans sa réponse. Le harnais ne réputé
//!   la paire atteinte que si les deux concordent ;
//! - il transmet l'exigence de validation exacte quand le harnais conserve un fil entier.
//! - il ne rend pas le quota (`Failure::quota`) : le client ne distingue pas encore un
//!   quota d'un refus ordinaire. Un 429 reste un `Http(429)` ; le harnais ne devine rien ;
//! - les outils sont exécutés par le harnais (ce n'est pas une famille A) : aucune
//!   permission n'est donnée au moteur.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::Value;
use this_llm_providers::{
    DecodeTiming, ErrorKind, Finish as LlmFinish, PrefillTiming, ProviderClient, ProviderError,
    Turn, TurnReply, TurnRequest,
};

use crate::ports::{Cancel, Delta, Transport};
use crate::wire::{Code, Failure, Finish, Reply, Request, TokenUsage, ToolCall};

/// Résultat de l'appel au transport, pas verdict sur le tour ni sur l'outil.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttemptOutcome {
    Completed(Finish),
    Failed {
        code: Code,
        status: Option<u16>,
    },
    /// La future a été abandonnée avant sa résolution (p. ex. par le harnais).
    Dropped,
}

/// Métadonnées d'un appel au client HTTP. Aucun prompt, contenu, argument
/// d'outil, URL, secret, ni corps d'erreur n'est exposé par cet observateur.
/// Un appel au client peut échouer localement sans aucun échange HTTP.
/// Les unités de temps du moteur sont en ms ; les durées locales sont
/// monotones et ne mesurent pas le temps de calcul isolé du fournisseur.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderAttempt {
    /// Ordre d'ouverture par instance de transport, à partir de 1.
    pub sequence: u64,
    pub asked_model: Option<String>,
    pub served_model: Option<String>,
    pub elapsed: Duration,
    /// Premier fragment texte, raisonnement ou outil (pas premier SSE).
    pub first_generated: Option<Duration>,
    pub usage: Option<TokenUsage>,
    pub cached_input_tokens: Option<u64>,
    pub cache_created_input_tokens: Option<u64>,
    pub prefill: Option<PrefillTiming>,
    pub decode: Option<DecodeTiming>,
    pub outcome: AttemptOutcome,
}

type Observer = dyn Fn(ProviderAttempt) + Send + Sync;

struct Attempt<'a> {
    observer: &'a Observer,
    start: Instant,
    report: Option<ProviderAttempt>,
}

impl Attempt<'_> {
    fn sample(&mut self, turn: &Turn) {
        if let Some(report) = self.report.as_mut() {
            if report.served_model.is_none() {
                report.served_model = observable_model(turn.served());
            }
            report.first_generated = turn.first_generated();
            report.cached_input_tokens = turn.cached_input_tokens();
            report.cache_created_input_tokens = turn.cache_created_input_tokens();
            report.prefill = turn.prefill_timing();
            report.decode = turn.decode_timing();
        }
    }

    fn settle(&mut self, reply: &Result<Reply, Failure>) {
        if let Some(report) = self.report.as_mut() {
            match reply {
                Ok(reply) => {
                    report.usage = reply.usage;
                    report.outcome = AttemptOutcome::Completed(reply.finish);
                }
                Err(failure) => {
                    report.outcome = AttemptOutcome::Failed {
                        code: failure.code,
                        status: failure.status,
                    };
                }
            }
        }
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if let Some(mut report) = self.report.take() {
            report.elapsed = self.start.elapsed();
            (self.observer)(report);
        }
    }
}

fn observable_model(name: Option<&str>) -> Option<String> {
    name.filter(|s| {
        !s.is_empty()
            && s.len() <= 128
            && !s.contains("://")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.:/@".contains(&b))
    })
    .map(str::to_owned)
}

/// Un transport qui parle au moteur par le client de `this-llm-providers`.
pub struct ProviderTransport {
    client: ProviderClient,
    observer: Option<Arc<Observer>>,
    attempts: AtomicU64,
}

impl ProviderTransport {
    pub fn new(client: ProviderClient) -> Self {
        Self {
            client,
            observer: None,
            attempts: AtomicU64::new(0),
        }
    }

    /// Opt-in, une notification par appel commencé au transport, y compris si
    /// sa future est abandonnée. La callback hôte doit être courte,
    /// non bloquante et ne pas paniquer. Elle ne modifie ni budget ni routage.
    pub fn with_attempt_observer(
        mut self,
        observer: impl Fn(ProviderAttempt) + Send + Sync + 'static,
    ) -> Self {
        self.observer = Some(Arc::new(observer));
        self
    }

    async fn stream_inner(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
        mut attempt: Option<&mut Attempt<'_>>,
    ) -> Result<Reply, Failure> {
        let mut turn_request =
            TurnRequest::new(request.openai_messages()).with_model(request.model());
        if let Some(tools) = request.openai_tools() {
            turn_request = turn_request.with_tools(tools);
        }
        let exact = request.requires_provider_context_validation();
        let mut turn = self
            .client
            .open_turn_with_context_validation(turn_request, exact)
            .await
            .map_err(|error| opening_failure(error, exact))?;
        if let Some(report) = attempt.as_deref_mut().and_then(|a| a.report.as_mut()) {
            report.asked_model = observable_model(Some(turn.model()));
        }
        loop {
            if cancel.is_cancelled() {
                // Lâcher le tour rend sa réservation de budget (testé côté client).
                return Err(Failure::aborted());
            }
            let piece = turn.next().await;
            if let Some(attempt) = attempt.as_deref_mut() {
                attempt.sample(&turn);
            }
            match piece.map_err(failure_of)? {
                Some(piece) => delta(&piece),
                None => break,
            }
        }
        reply_of(turn.complete().map_err(failure_of)?)
    }
}

#[async_trait(?Send)]
impl Transport for ProviderTransport {
    async fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        let mut attempt = self.observer.as_deref().map(|observer| Attempt {
            observer,
            start: Instant::now(),
            report: Some(ProviderAttempt {
                sequence: self
                    .attempts
                    .fetch_add(1, Ordering::Relaxed)
                    .saturating_add(1),
                asked_model: observable_model(
                    request.model().or(self.client.config().model.as_deref()),
                ),
                served_model: None,
                elapsed: Duration::ZERO,
                first_generated: None,
                usage: None,
                cached_input_tokens: None,
                cache_created_input_tokens: None,
                prefill: None,
                decode: None,
                outcome: AttemptOutcome::Dropped,
            }),
        });
        let result = self
            .stream_inner(request, cancel, delta, attempt.as_mut())
            .await;
        if let Some(attempt) = &mut attempt {
            attempt.settle(&result);
        }
        result
    }

    fn honors_route(&self) -> bool {
        true
    }
}

/// La réponse du client, dans la forme du harnais. Le modèle servi est celui que le moteur a
/// nommé ; un appel d'outil dont les arguments ne se lisent pas est un refus, pas un appel
/// exécuté à moitié.
fn reply_of(reply: TurnReply) -> Result<Reply, Failure> {
    let calls = reply
        .tool_calls
        .iter()
        .map(call_of)
        .collect::<Result<Vec<_>, _>>()?;
    // L'usage n'est remonté que MESURÉ : quand le client le tient de la réponse du moteur,
    // pas de l'estimation réservée (`usage_measured`). Un transport qui ne mesure rien — ou un
    // moteur qui ne déclare rien — laisse `usage` absent : jamais un zéro inventé (#288).
    let usage = reply.usage_measured.then_some(TokenUsage {
        prompt_tokens: reply.usage.input_tokens,
        completion_tokens: reply.usage.output_tokens,
    });
    Ok(Reply {
        text: reply.content,
        calls,
        finish: finish_of(&reply.finish),
        served: reply.served,
        usage,
    })
}

fn finish_of(finish: &LlmFinish) -> Finish {
    match finish {
        LlmFinish::Stop => Finish::Stop,
        LlmFinish::ToolCalls => Finish::Tools,
        LlmFinish::Length => Finish::Length,
        // Une raison que le moteur nomme sans que nous la connaissions : on ne suppose pas
        // une fin normale.
        LlmFinish::Other(_) => Finish::Open,
    }
}

/// Un appel au format OpenAI (`id`, `function.name`, `function.arguments` en chaîne JSON).
fn call_of(value: &Value) -> Result<ToolCall, Failure> {
    let id = value["id"]
        .as_str()
        .ok_or_else(|| Failure::new(Code::Unreadable, "appel d'outil sans identifiant"))?;
    let name = value["function"]["name"]
        .as_str()
        .ok_or_else(|| Failure::new(Code::Unreadable, "appel d'outil sans nom"))?;
    let raw = value["function"]["arguments"].as_str().unwrap_or("");
    let arguments = if raw.trim().is_empty() {
        Value::Object(serde_json::Map::new())
    } else {
        serde_json::from_str(raw).map_err(|error| {
            Failure::new(
                Code::Unreadable,
                format!("arguments de l'outil {name} illisibles : {error}"),
            )
        })?
    };
    Ok(ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments,
    })
}

/// Le refus d'OUVRIR un tour, avec ce que le harnais peut en faire.
///
/// Sur la route ordinaire, `ProviderError::Context` est le garde-fou du client AVANT l'envoi :
/// il compte le JSON rendu à 3 caractères par jeton, et refuse dès que ce compte atteint la
/// fenêtre qu'il connaît (réglée, ou annoncée par `/models`). Le harnais, lui, tient son
/// budget à 4 caractères par jeton, sur le texte seul.
///
/// MESURÉ le 24/12/2026 (agent sans écran de l'Atelier, moteur scripté, fenêtre de 200 000 et
/// budget aux 4/5) : le client refusait un fil à 76 % du budget du harnais (sorties d'outils
/// pleines de retours à la ligne, que le JSON double) et à 91 % au mieux (texte sans
/// échappement). Le budget n'était donc jamais atteint, le compacteur jamais appelé, et le
/// tour finissait sur « la requête demande N tokens… » — sur TOUT moteur dont la fenêtre est
/// connue.
///
/// Ce refus porte donc son compte, comme un refus mesuré : la reprise du harnais règle son
/// budget sur celui qui décide si la demande part, compacte, et renvoie (`session.rs`,
/// [`crate::Failure::context_overflow`]). Rien n'est perdu à le faire : la demande refusée
/// n'était pas partie.
///
/// Sur la route VALIDÉE par le moteur (`exact`), la même variante dit autre chose : la
/// fenêtre servie est trop petite pour ce chemin, quel que soit le fil. Raccourcir le fil n'y
/// changerait rien, et la compaction est durable : elle reste une panne.
fn opening_failure(error: ProviderError, exact: bool) -> Failure {
    let estimated = match &error {
        ProviderError::Context { needed, window } if !exact => Some((*needed, *window)),
        _ => None,
    };
    let failure = failure_of(error);
    match estimated {
        Some((needed, window)) => failure.with_context_overflow(needed, window),
        None => failure,
    }
}

/// Une panne du client, dans la famille que le harnais sait commuter.
fn failure_of(error: ProviderError) -> Failure {
    let message = error.to_string();
    let (code, status) = match error.kind() {
        ErrorKind::Unreachable => (Code::Unreachable, None),
        ErrorKind::Http(status) => (Code::Http, Some(status)),
        ErrorKind::Truncated => (Code::Truncated, None),
        ErrorKind::Unreadable => (Code::Unreadable, None),
        ErrorKind::Timeout => (Code::Timeout, None),
        ErrorKind::Provider => (Code::Provider, None),
    };
    let mut failure = Failure::new(code, message);
    failure.status = status;
    if let ProviderError::ExactContextOverflow { needed, window } = error {
        failure = failure.with_context_overflow(needed, window);
    }
    failure
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn turn(
        content: &str,
        tool_calls: Vec<Value>,
        finish: LlmFinish,
        served: Option<&str>,
    ) -> TurnReply {
        turn_mesure(content, tool_calls, finish, served, false, 0, 0)
    }

    fn turn_mesure(
        content: &str,
        tool_calls: Vec<Value>,
        finish: LlmFinish,
        served: Option<&str>,
        usage_measured: bool,
        input: u64,
        output: u64,
    ) -> TurnReply {
        TurnReply {
            content: content.to_string(),
            tool_calls,
            finish,
            model: "demande".to_string(),
            served: served.map(str::to_owned),
            usage: this_llm_providers::Usage {
                input_tokens: input,
                output_tokens: output,
                cost_micros: 0,
            },
            usage_measured,
        }
    }

    #[test]
    fn la_reponse_garde_le_modele_servi_et_le_texte() {
        let reply =
            reply_of(turn("bonjour", vec![], LlmFinish::Stop, Some("m2"))).expect("réponse");
        assert_eq!(reply.text, "bonjour");
        assert_eq!(reply.served.as_deref(), Some("m2"));
        assert_eq!(reply.finish, Finish::Stop);
    }

    #[test]
    fn une_reponse_sans_modele_nomme_reste_sans_modele_servi() {
        let reply = reply_of(turn("ok", vec![], LlmFinish::Stop, None)).expect("réponse");
        assert_eq!(reply.served, None);
    }

    #[test]
    fn la_reponse_propage_l_usage_mesure() {
        let reply = reply_of(turn_mesure(
            "bonjour",
            vec![],
            LlmFinish::Stop,
            Some("m2"),
            true,
            45,
            35,
        ))
        .expect("réponse");
        assert_eq!(
            reply.usage,
            Some(TokenUsage {
                prompt_tokens: 45,
                completion_tokens: 35,
            })
        );
    }

    #[test]
    fn une_reponse_sans_usage_mesure_ne_declare_aucun_usage() {
        // Un usage non mesuré est l'estimation réservée du client : la déguiser en mesure
        // inventerait un compte que le moteur n'a pas fait. `usage` reste absent.
        let reply = reply_of(turn_mesure(
            "bonjour",
            vec![],
            LlmFinish::Stop,
            None,
            false,
            1000,
            0,
        ))
        .expect("réponse");
        assert_eq!(reply.usage, None);
    }

    #[test]
    fn les_raisons_de_fin_se_traduisent_sans_supposer_une_fin_normale() {
        assert_eq!(finish_of(&LlmFinish::Stop), Finish::Stop);
        assert_eq!(finish_of(&LlmFinish::ToolCalls), Finish::Tools);
        assert_eq!(finish_of(&LlmFinish::Length), Finish::Length);
        assert_eq!(
            finish_of(&LlmFinish::Other("content_filter".into())),
            Finish::Open
        );
    }

    #[test]
    fn un_appel_d_outil_relit_ses_arguments_json() {
        let call = call_of(&json!({
            "id": "call_1", "type": "function",
            "function": { "name": "lire", "arguments": "{\"path\":\"a.txt\"}" }
        }))
        .expect("appel");
        assert_eq!(call.id, "call_1");
        assert_eq!(call.name, "lire");
        assert_eq!(call.arguments, json!({ "path": "a.txt" }));
    }

    #[test]
    fn des_arguments_vides_valent_un_objet_vide() {
        let call = call_of(&json!({ "id": "c", "function": { "name": "ping", "arguments": "" } }))
            .expect("appel");
        assert_eq!(call.arguments, json!({}));
    }

    #[test]
    fn des_arguments_illisibles_sont_un_refus_pas_un_appel_partiel() {
        let failure = call_of(&json!({
            "id": "c", "function": { "name": "lire", "arguments": "{\"path\":" }
        }))
        .expect_err("refus");
        assert_eq!(failure.code, Code::Unreadable);
        assert!(failure.message.contains("lire"), "{}", failure.message);
    }

    #[test]
    fn le_refus_avant_envoi_porte_son_compte_sauf_sur_la_route_validee() {
        let (needed, window) = (204_067, 200_000);
        // Route ordinaire : le garde-fou du client. La reprise du harnais peut s'en servir.
        let ordinaire = opening_failure(ProviderError::Context { needed, window }, false);
        assert_eq!(ordinaire.code, Code::Provider);
        assert_eq!(
            ordinaire.context_overflow,
            Some(crate::ContextOverflow { needed, window })
        );
        assert!(ordinaire.message.contains("204067") && ordinaire.message.contains("200000"));
        // Route validée : la même variante dit que la fenêtre servie ne suffit pas à ce
        // chemin. Raccourcir le fil n'y ferait rien : pas de compte, donc pas de compaction.
        let chemin = opening_failure(
            ProviderError::Context {
                needed: 1_048_576,
                window: 131_072,
            },
            true,
        );
        assert!(chemin.context_overflow.is_none());
        // Le refus mesuré par le moteur garde son compte, sur l'une et l'autre route.
        for exact in [false, true] {
            let mesure = opening_failure(
                ProviderError::ExactContextOverflow { needed, window },
                exact,
            );
            assert_eq!(
                mesure.context_overflow,
                Some(crate::ContextOverflow { needed, window })
            );
        }
        // Une autre panne d'ouverture reste ce qu'elle était.
        let muet = opening_failure(ProviderError::Timeout("silence".into()), false);
        assert_eq!(muet.code, Code::Timeout);
        assert!(muet.context_overflow.is_none());
    }

    #[test]
    fn chaque_panne_du_client_arrive_dans_sa_famille() {
        let http = failure_of(ProviderError::Status {
            code: 503,
            excerpt: "indisponible".into(),
        });
        assert_eq!(http.code, Code::Http);
        assert_eq!(http.status, Some(503));

        assert_eq!(
            failure_of(ProviderError::Transport("refusée".into())).code,
            Code::Unreachable
        );
        assert_eq!(
            failure_of(ProviderError::Timeout("silence".into())).code,
            Code::Timeout
        );
        assert_eq!(failure_of(ProviderError::StreamCut).code, Code::Truncated);
        assert_eq!(
            failure_of(ProviderError::Parse("json".into())).code,
            Code::Unreadable
        );
        assert_eq!(
            failure_of(ProviderError::NoModel("x".into())).code,
            Code::Provider
        );
        // Une panne qui n'est pas une panne réseau reste hors d'`Unreachable`.
        assert_ne!(
            failure_of(ProviderError::NoModel("x".into())).code,
            Code::Unreachable
        );
    }

    #[test]
    fn un_appel_sans_identifiant_ou_sans_nom_est_refuse() {
        let sans_id = call_of(&json!({ "function": { "name": "x", "arguments": "{}" } }));
        assert_eq!(sans_id.expect_err("refus").code, Code::Unreadable);
        let sans_nom = call_of(&json!({ "id": "c", "function": { "arguments": "{}" } }));
        assert_eq!(sans_nom.expect_err("refus").code, Code::Unreadable);
    }
}

/// Explicit, local-only alternative for supervised native hosts.
#[cfg(unix)]
pub mod state_head;
