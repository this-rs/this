//! Pont HTTP local de DÉVELOPPEMENT : expose les commandes du compte (les mêmes que
//! `this_account_client::tauri`) en `POST /invoke/{commande}` sur `127.0.0.1`, pour qu'une
//! page web compilée hors coquille (captures, essais dans un navigateur) parle à un VRAI
//! `this-account-server` par le VRAI client — sans réimplémenter le parcours.
//!
//! - Écoute sur `127.0.0.1` seulement ; CORS accordé aux seules origines locales.
//! - Session en MÉMOIRE (`SessionMemoire`) : rien n'est écrit au trousseau de la machine.
//! - La clé publique d'appareil est dérivée d'une graine fixe (`--graine`) : un appareil de
//!   test, pas celui de l'utilisateur.
//! - Les réponses sont celles des commandes Tauri : un `EtatCompte` (200) ou un
//!   `ErreurPage` (400). Aucun jeton ne sort.
//! - `--simuler nom=json` : une commande PROPRE à l'app (ex. `atrium_etat`) rendue telle
//!   quelle, pour que la page s'exécute en entier hors coquille.
//!
//! ```text
//! cargo run -p this-account-client --example pont_http -- \
//!     --service http://127.0.0.1:8787 --port 8790 \
//!     --simuler 'atrium_etat={"enregistre":true,"compte":"z6Mk…"}'
//! ```

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use chrono::NaiveDate;
use serde_json::{Value, json};
use this_account_client::{ClientCompte, ConfigClient, ErreurPage, Plateforme, SessionMemoire};

struct Pont {
    client: ClientCompte,
    service: String,
    simulees: HashMap<String, Value>,
}

fn origine_locale(entetes: &HeaderMap) -> Option<HeaderValue> {
    let o = entetes.get(header::ORIGIN)?;
    let s = o.to_str().ok()?;
    let hote = s
        .strip_prefix("http://")?
        .split(':')
        .next()
        .unwrap_or_default();
    matches!(hote, "127.0.0.1" | "localhost").then(|| o.clone())
}

fn avec_cors(entetes: &HeaderMap, mut r: Response) -> Response {
    if let Some(o) = origine_locale(entetes) {
        let h = r.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("POST, OPTIONS"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("content-type"),
        );
    }
    r
}

fn erreur(code: &str, message: impl Into<String>) -> ErreurPage {
    ErreurPage {
        code: code.into(),
        message: message.into(),
        reessayer_apres_s: None,
        essais_restants: None,
    }
}

fn texte(a: &Value, cle: &str) -> Result<String, ErreurPage> {
    a[cle]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| erreur("pont.argument", format!("argument `{cle}` manquant")))
}

async fn executer(p: &Pont, commande: &str, a: &Value) -> Result<Value, ErreurPage> {
    let c = &p.client;
    let etat = |e| serde_json::to_value(e).map_err(|e| erreur("pont.serde", e.to_string()));
    match commande {
        "compte_demarrer" => etat(
            c.demarrer(&texte(a, "identifiant")?, a["indicatif"].as_str())
                .await?,
        ),
        "compte_verifier" => etat(c.verifier(&texte(a, "code")?).await?),
        "compte_inscrire" => {
            let naissance = match a["naissance"].as_str() {
                Some(d) => Some(
                    NaiveDate::parse_from_str(d, "%Y-%m-%d")
                        .map_err(|_| erreur("pont.argument", "naissance : AAAA-MM-JJ"))?,
                ),
                None => None,
            };
            etat(c.inscrire(&texte(a, "pseudo")?, naissance).await?)
        }
        "compte_etat" => etat(c.etat_local()?),
        "compte_valider" => etat(c.valider_au_premier_plan().await),
        "compte_deconnecter" => etat(c.deconnecter().await),
        "compte_profil_lire" => etat(c.profil_lire().await?),
        "compte_profil_ecrire" => etat(
            c.profil_ecrire(a["profil"].clone(), a["revision"].as_u64())
                .await?,
        ),
        "compte_appareils" => {
            c.appareils().await?;
            etat(c.etat_local()?)
        }
        "compte_revoquer_appareil" => etat(c.revoquer_appareil(&texte(a, "id")?).await?),
        "compte_moi" => {
            c.moi().await?;
            c.appareils().await?;
            etat(c.etat_local()?)
        }
        "compte_renvoyer" => etat(c.renvoyer().await?),
        "compte_abandonner" => etat(c.abandonner_parcours()?),
        "compte_pseudo_disponible" => Ok(json!(c.pseudo_disponible(&texte(a, "pseudo")?).await?)),
        "compte_service" => Ok(json!({
            "url": p.service, "source": "pont", "erreur": null, "pret": true
        })),
        autre => p
            .simulees
            .get(autre)
            .cloned()
            .ok_or_else(|| erreur("pont.commande_inconnue", format!("commande `{autre}`"))),
    }
}

async fn invoquer(
    State(p): State<Arc<Pont>>,
    Path(commande): Path<String>,
    entetes: HeaderMap,
    corps: String,
) -> Response {
    let args: Value = serde_json::from_str(&corps).unwrap_or(Value::Null);
    let r = match executer(&p, &commande, &args).await {
        Ok(v) => (StatusCode::OK, axum::Json(v)).into_response(),
        Err(e) => {
            // Le journal du pont : la commande et le CODE d'erreur, jamais les arguments
            // (le code de vérification y passe).
            eprintln!("pont: {commande} → {}", e.code);
            (StatusCode::BAD_REQUEST, axum::Json(e)).into_response()
        }
    };
    avec_cors(&entetes, r)
}

async fn pre_vol(entetes: HeaderMap) -> Response {
    avec_cors(&entetes, StatusCode::NO_CONTENT.into_response())
}

#[tokio::main]
async fn main() {
    let mut service = "http://127.0.0.1:8787".to_string();
    let mut port: u16 = 8790;
    let mut graine: u8 = 7;
    let mut simulees = HashMap::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut valeur = || args.next().expect("valeur manquante");
        match a.as_str() {
            "--service" => service = valeur(),
            "--port" => port = valeur().parse().expect("--port"),
            "--graine" => graine = valeur().parse().expect("--graine"),
            "--simuler" => {
                let v = valeur();
                let (nom, j) = v.split_once('=').expect("--simuler nom=json");
                simulees.insert(nom.to_string(), serde_json::from_str(j).expect("json"));
            }
            autre => panic!("option inconnue : {autre}"),
        }
    }
    let cle = ed25519_dalek::SigningKey::from_bytes(&[graine; 32])
        .verifying_key()
        .to_bytes();
    let config = ConfigClient::new(&service, cle, "Pont de développement", Plateforme::Macos);
    let client =
        ClientCompte::new(config, Box::new(SessionMemoire::new())).expect("URL de service refusée");
    let pont = Arc::new(Pont {
        client,
        service,
        simulees,
    });
    let app = Router::new()
        .route("/invoke/{commande}", post(invoquer).options(pre_vol))
        .with_state(pont);
    let ecoute = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("port occupé");
    eprintln!("pont: http://127.0.0.1:{port}/invoke/<commande>");
    axum::serve(ecoute, app).await.expect("serve");
}
