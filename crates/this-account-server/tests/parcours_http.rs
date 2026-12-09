//! Tests d'intégration HTTP du service de comptes : le vrai routeur (framework + routes
//! `/v1`), un store obrain sur disque, le canal simulé.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
use ed25519_dalek::pkcs8::{EncodePrivateKey, EncodePublicKey};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use this_account::annuaire::ServiceConfigure;
use this_account::droits::Droit;
use this_account::test_support::cle_appareil;
use this_account::{Annuaire, CompteId, IdentifiantNormalise};
use this_account_server::canal::ConsoleCodes;
use this_account_server::limite::Regles;
use this_account_server::store_obrain::StoreObrain;
use this_account_server::{
    Assemblage, HorlogeServeur, Parametres, Reglages, assembler, canal_simule,
};
use tower::ServiceExt;

const ISSUER: &str = "this-account-test";

fn cles() -> (String, String) {
    let k = SigningKey::from_bytes(&[7u8; 32]);
    (
        k.to_pkcs8_pem(LineEnding::LF).unwrap().to_string(),
        k.verifying_key().to_public_key_pem(LineEnding::LF).unwrap(),
    )
}

/// Une réponse lue : statut, en-têtes (texte), corps.
#[derive(Debug, Clone)]
struct Lu {
    statut: StatusCode,
    entetes: Vec<(String, String)>,
    brut: String,
    json: Value,
}

struct Banc {
    router: Router,
    console: ConsoleCodes,
    _assemblage: Assemblage,
    /// Toutes les réponses reçues par ce banc.
    journal: Arc<Mutex<Vec<Lu>>>,
}

fn banc(dossier: &Path) -> Banc {
    banc_avec(
        dossier,
        Regles {
            renvoi_ms: 0,
            ..Regles::default()
        },
    )
}

fn banc_avec(dossier: &Path, regles: Regles) -> Banc {
    banc_complet(dossier, regles, Annuaire::default())
}

fn banc_complet(dossier: &Path, regles: Regles, annuaire: Annuaire) -> Banc {
    let (privee, publique) = cles();
    let (canal, console) = canal_simule();
    let a = assembler(Parametres {
        store: StoreObrain::ouvrir(&dossier.join("comptes.obrain")).unwrap(),
        poivre: vec![9u8; 32],
        cle_privee_pem: privee,
        cle_publique_pem: publique,
        issuer: ISSUER.into(),
        access_ttl_secs: 900,
        refresh_ttl_secs: 3600,
        canal,
        horloge: HorlogeServeur::systeme(),
        regles,
        reglages: Reglages::default(),
        age_minimal: None,
        annuaire,
    })
    .unwrap();
    Banc {
        router: a.router.clone(),
        console,
        _assemblage: a,
        journal: Arc::default(),
    }
}

impl Banc {
    async fn appel(
        &self,
        methode: Method,
        uri: &str,
        jeton: Option<&str>,
        corps: Option<Value>,
    ) -> Lu {
        self.appel_ip(methode, uri, jeton, corps, [127, 0, 0, 1])
            .await
    }

    async fn appel_ip(
        &self,
        methode: Method,
        uri: &str,
        jeton: Option<&str>,
        corps: Option<Value>,
        ip: [u8; 4],
    ) -> Lu {
        let mut r = Request::builder().method(methode).uri(uri);
        if let Some(j) = jeton {
            r = r.header("authorization", format!("Bearer {j}"));
        }
        let mut req = match corps {
            Some(c) => r
                .header("content-type", "application/json")
                .body(Body::from(c.to_string()))
                .unwrap(),
            None => r.body(Body::empty()).unwrap(),
        };
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from((ip, 40000))));
        let rep = self.router.clone().oneshot(req).await.unwrap();
        let statut = rep.status();
        let entetes = rep
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        let octets = rep.into_body().collect().await.unwrap().to_bytes();
        let brut = String::from_utf8_lossy(&octets).to_string();
        let json = serde_json::from_slice(&octets).unwrap_or(Value::Null);
        let lu = Lu {
            statut,
            entetes,
            brut,
            json,
        };
        self.journal.lock().unwrap().push(lu.clone());
        lu
    }

    fn code(&self, identifiant: &IdentifiantNormalise) -> String {
        self.console
            .dernier_code(identifiant)
            .expect("code émis")
            .code
    }

    async fn start(&self, identifier: &str) -> Lu {
        self.appel(
            Method::POST,
            "/v1/auth/start",
            None,
            Some(json!({ "identifier": identifier })),
        )
        .await
    }

    async fn verify(&self, identifier: &str, code: &str, graine: u8) -> Lu {
        self.appel(
            Method::POST,
            "/v1/auth/verify",
            None,
            Some(json!({
                "identifier": identifier,
                "code": code,
                "device_pubkey": cle_appareil(graine).hex(),
                "device_name": "iPhone",
                "platform": "ios",
            })),
        )
        .await
    }

    async fn signup(&self, ticket: &str, username: &str, graine: u8) -> Lu {
        self.appel(
            Method::POST,
            "/v1/auth/signup",
            None,
            Some(json!({
                "signup_ticket": ticket,
                "username": username,
                "device_pubkey": cle_appareil(graine).hex(),
                "device_name": "Mac",
                "platform": "macos",
            })),
        )
        .await
    }

    /// Inscription complète : rend la réponse du signup.
    async fn inscrire(&self, email: &str, pseudo: &str, graine: u8) -> Lu {
        let id = IdentifiantNormalise::email(email).unwrap();
        assert_eq!(self.start(email).await.statut, StatusCode::ACCEPTED);
        let v = self.verify(email, &self.code(&id), graine).await;
        assert_eq!(v.statut, StatusCode::OK, "{}", v.brut);
        assert_eq!(v.json["status"], "signup_required");
        let s = self
            .signup(v.json["signup_ticket"].as_str().unwrap(), pseudo, graine)
            .await;
        assert_eq!(s.statut, StatusCode::CREATED, "{}", s.brut);
        s
    }
}

fn acces(l: &Lu) -> String {
    l.json["tokens"]["access_token"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn nouveau_compte_puis_compte_existant_de_bout_en_bout() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());

    // Nouveau compte, par téléphone avec indicatif choisi.
    let tel = "06 12 34 56 78";
    let id =
        IdentifiantNormalise::telephone(this_account::Indicatif::new(33).unwrap(), tel).unwrap();
    let s = b
        .appel(
            Method::POST,
            "/v1/auth/start",
            None,
            Some(json!({ "identifier": tel, "country_code": "+33" })),
        )
        .await;
    assert_eq!(s.statut, StatusCode::ACCEPTED, "{}", s.brut);
    let v = b
        .appel(
            Method::POST,
            "/v1/auth/verify",
            None,
            Some(json!({
                "identifier": "+33612345678",
                "code": b.code(&id),
                "device_pubkey": cle_appareil(1).hex(),
                "platform": "ios",
            })),
        )
        .await;
    assert_eq!(v.json["status"], "signup_required", "{}", v.brut);
    assert_eq!(
        b.appel(
            Method::GET,
            "/v1/username-available?username=@Theo",
            None,
            None
        )
        .await
        .json["available"],
        true
    );
    let inscrit = b
        .signup(v.json["signup_ticket"].as_str().unwrap(), "@Theo", 1)
        .await;
    assert_eq!(inscrit.statut, StatusCode::CREATED, "{}", inscrit.brut);
    assert_eq!(inscrit.json["account"]["username"], "theo");
    assert_eq!(inscrit.json["tokens"]["audience"], "account");
    let compte_id = inscrit.json["account"]["id"].clone();
    assert_eq!(
        b.appel(
            Method::GET,
            "/v1/username-available?username=theo",
            None,
            None
        )
        .await
        .json["available"],
        false
    );

    // /v1/me avec le jeton d'accès : le compte vient du jeton vérifié par le framework.
    let me = b
        .appel(Method::GET, "/v1/me", Some(&acces(&inscrit)), None)
        .await;
    assert_eq!(me.statut, StatusCode::OK, "{}", me.brut);
    assert_eq!(me.json["account"]["id"], compte_id);
    assert_eq!(me.json["identifiers"][0]["value"], "+33612345678");
    // Sans jeton : refusé.
    assert_eq!(
        b.appel(Method::GET, "/v1/me", None, None).await.statut,
        StatusCode::UNAUTHORIZED
    );

    // Compte existant, second appareil : connexion directe, même compte.
    b.start("+33612345678").await;
    let v2 = b.verify("+33612345678", &b.code(&id), 2).await;
    assert_eq!(v2.statut, StatusCode::OK, "{}", v2.brut);
    assert_eq!(v2.json["status"], "signed_in");
    assert_eq!(v2.json["account"]["id"], compte_id);
    let devices = b
        .appel(Method::GET, "/v1/me/devices", Some(&acces(&v2)), None)
        .await;
    assert_eq!(devices.json["devices"].as_array().unwrap().len(), 2);

    // Mauvais code : refusé, essais restants annoncés.
    b.start("+33612345678").await;
    let bon = b.code(&id);
    let faux = if bon == "000000" { "000001" } else { "000000" };
    let r = b.verify("+33612345678", faux, 2).await;
    assert_eq!(r.statut, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json["error"]["code"], "account.code_incorrect");
    assert_eq!(r.json["remaining_attempts"], 4);

    // Profil, version optimiste.
    let j = acces(&v2);
    let p = b.appel(Method::GET, "/v1/me/profile", Some(&j), None).await;
    assert_eq!(p.json["revision"], Value::Null);
    let mut profil = p.json["profile"].clone();
    profil["voix"]["lecture_auto"] = json!(true);
    let w = b
        .appel(
            Method::PUT,
            "/v1/me/profile",
            Some(&j),
            Some(json!({ "profile": profil, "revision": null })),
        )
        .await;
    assert_eq!(w.statut, StatusCode::OK, "{}", w.brut);
    assert_eq!(w.json["revision"], 1);
    let conflit = b
        .appel(
            Method::PUT,
            "/v1/me/profile",
            Some(&j),
            Some(json!({ "profile": profil, "revision": null })),
        )
        .await;
    assert_eq!(conflit.statut, StatusCode::CONFLICT);
    assert_eq!(conflit.json["current_revision"], 1);
    assert_eq!(
        b.appel(
            Method::PUT,
            "/v1/me/profile",
            Some(&j),
            Some(json!({ "profile": profil, "revision": 1 }))
        )
        .await
        .json["revision"],
        2
    );

    // Révocation d'un appareil : marqué révoqué, et il ne peut plus se reconnecter.
    let app1 = inscrit.json["device"]["id"].as_str().unwrap().to_string();
    let rev = b
        .appel(
            Method::DELETE,
            &format!("/v1/me/devices/{app1}"),
            Some(&j),
            None,
        )
        .await;
    assert_eq!(rev.statut, StatusCode::OK, "{}", rev.brut);
    b.start("+33612345678").await;
    let refuse = b.verify("+33612345678", &b.code(&id), 1).await;
    assert_eq!(refuse.statut, StatusCode::FORBIDDEN);
    assert_eq!(refuse.json["error"]["code"], "account.appareil_revoque");
}

#[tokio::test]
async fn signup_sans_ticket_ou_ticket_rejoue_refuse() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());

    // Pas de ticket du tout.
    let sans = b
        .appel(
            Method::POST,
            "/v1/auth/signup",
            None,
            Some(json!({ "username": "pirate", "device_pubkey": cle_appareil(3).hex(), "platform": "ios" })),
        )
        .await;
    assert!(sans.statut.is_client_error(), "{}", sans.brut);
    // Un ticket inventé.
    let faux = b.signup("pas-un-ticket", "pirate", 3).await;
    assert_eq!(faux.statut, StatusCode::UNAUTHORIZED);
    assert_eq!(faux.json["error"]["code"], "account.ticket_inconnu");

    // Un vrai ticket, utilisé deux fois.
    let id = IdentifiantNormalise::email("a@exemple.fr").unwrap();
    b.start("a@exemple.fr").await;
    let v = b.verify("a@exemple.fr", &b.code(&id), 4).await;
    let ticket = v.json["signup_ticket"].as_str().unwrap().to_string();
    assert_eq!(
        b.signup(&ticket, "aurelie", 4).await.statut,
        StatusCode::CREATED
    );
    let rejoue = b.signup(&ticket, "aurelie_bis", 5).await;
    assert_eq!(rejoue.statut, StatusCode::UNAUTHORIZED, "{}", rejoue.brut);
    assert_eq!(rejoue.json["error"]["code"], "account.ticket_deja_utilise");
    assert_eq!(
        b.appel(
            Method::GET,
            "/v1/username-available?username=aurelie_bis",
            None,
            None
        )
        .await
        .json["available"],
        true,
        "aucun compte créé par le ticket rejoué"
    );
}

#[tokio::test]
async fn start_repond_pareil_pour_un_compte_connu_et_inconnu() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    b.inscrire("connu@exemple.fr", "connu", 6).await;

    let connu = b.start("connu@exemple.fr").await;
    let inconnu = b.start("inconnu@exemple.fr").await;
    assert_eq!(connu.statut, StatusCode::ACCEPTED);
    assert_eq!(connu.statut, inconnu.statut);
    assert_eq!(connu.brut, inconnu.brut, "corps identiques");
    let sans_date = |l: &Lu| {
        let mut e: Vec<_> = l
            .entetes
            .iter()
            .filter(|(k, _)| k != "date")
            .cloned()
            .collect();
        e.sort();
        e
    };
    assert_eq!(
        sans_date(&connu),
        sans_date(&inconnu),
        "en-têtes identiques"
    );
    // Les deux ont bien reçu un code (même chemin).
    assert!(
        b.console
            .dernier_code(&IdentifiantNormalise::email("inconnu@exemple.fr").unwrap())
            .is_some()
    );
}

/// Le code apparaît-il comme un « mot » (pas au milieu d'un identifiant hexadécimal ou
/// base64, où six chiffres d'affilée arrivent par hasard) ?
fn contient_le_code(texte: &str, code: &str) -> bool {
    texte.match_indices(code).any(|(i, _)| {
        let avant = texte[..i].chars().next_back();
        let apres = texte[i + code.len()..].chars().next();
        let mot = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
        !mot(avant) && !mot(apres)
    })
}

fn valeurs_contiennent(v: &Value, code: &str) -> bool {
    match v {
        Value::String(s) => contient_le_code(s, code),
        Value::Number(n) => n.to_string() == code.trim_start_matches('0') || n.to_string() == code,
        Value::Array(a) => a.iter().any(|x| valeurs_contiennent(x, code)),
        Value::Object(o) => o.values().any(|x| valeurs_contiennent(x, code)),
        _ => false,
    }
}

#[tokio::test]
async fn le_code_simule_n_apparait_dans_aucune_reponse_http() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let mut codes = Vec::new();
    let email = "secret@exemple.fr";
    let id = IdentifiantNormalise::email(email).unwrap();

    // Tout le parcours, en relevant chaque code émis.
    let s = b.start(email).await;
    let code = b.code(&id);
    codes.push(code.clone());
    assert!(!s.brut.contains(&code), "réponse de start : {}", s.brut);
    let faux = if code == "000000" { "000001" } else { "000000" };
    b.verify(email, faux, 8).await;
    let v = b.verify(email, &code, 8).await;
    let inscrit = b
        .signup(v.json["signup_ticket"].as_str().unwrap(), "secret", 8)
        .await;
    let j = acces(&inscrit);
    b.start(email).await;
    let code2 = b.code(&id);
    codes.push(code2.clone());
    let connexion = b.verify(email, &code2, 9).await;
    assert_eq!(connexion.json["status"], "signed_in");
    b.start("autre@exemple.fr").await;
    codes.push(b.code(&IdentifiantNormalise::email("autre@exemple.fr").unwrap()));
    for uri in [
        "/v1/me",
        "/v1/me/devices",
        "/v1/me/profile",
        "/auth/keys",
        "/v1/username-available?username=secret",
    ] {
        b.appel(Method::GET, uri, Some(&j), None).await;
    }

    b.appel(
        Method::POST,
        "/v1/me/service-token",
        Some(&j),
        Some(json!({ "aud": "voix" })),
    )
    .await;
    b.appel(
        Method::POST,
        "/auth/refresh",
        None,
        Some(json!({ "refresh_token": inscrit.json["tokens"]["refresh_token"] })),
    )
    .await;
    let journal = b.journal.lock().unwrap();
    assert!(journal.len() >= 10);
    for lu in journal.iter() {
        for code in &codes {
            assert!(
                !valeurs_contiennent(&lu.json, code),
                "code dans un corps JSON : {}",
                lu.brut
            );
            assert!(
                !contient_le_code(&lu.brut, code),
                "code dans un corps : {}",
                lu.brut
            );
            for (k, v) in &lu.entetes {
                assert!(!contient_le_code(v, code), "code dans l'en-tête {k}");
            }
        }
    }
    // Le code est bien lisible par l'opérateur, lui.
    assert_eq!(b.console.dernier_code(&id).unwrap().code, code2);
}

#[tokio::test]
async fn un_jeton_d_une_autre_audience_est_refuse_sur_me() {
    use this::core::auth::sts::{LoginCredentials, StsService};
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let inscrit = b.inscrire("aud@exemple.fr", "audience", 10).await;
    let compte: uuid::Uuid = serde_json::from_value(inscrit.json["account"]["id"].clone()).unwrap();

    // Même clé, même émetteur, même sujet : seule l'audience diffère.
    let (privee, _) = cles();
    let voix = StsService::new(&privee, ISSUER.into())
        .unwrap()
        .with_audience("voix");
    voix.register_user("x".into(), "y".into(), compte, compte, vec![]);
    let jeton_voix = voix
        .login(&LoginCredentials {
            username: "x".into(),
            password: "y".into(),
        })
        .unwrap()
        .access_token;
    let r = b
        .appel(Method::GET, "/v1/me", Some(&jeton_voix), None)
        .await;
    assert_eq!(r.statut, StatusCode::UNAUTHORIZED, "{}", r.brut);
    // Le jeton aud=account du même compte passe.
    assert_eq!(
        b.appel(Method::GET, "/v1/me", Some(&acces(&inscrit)), None)
            .await
            .statut,
        StatusCode::OK
    );
    // Un refresh token n'ouvre pas /v1/me.
    let refresh = inscrit.json["tokens"]["refresh_token"].as_str().unwrap();
    assert_eq!(
        b.appel(Method::GET, "/v1/me", Some(refresh), None)
            .await
            .statut,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn limitation_par_identifiant_et_par_ip() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    for _ in 0..5 {
        assert_eq!(
            b.start("flood@exemple.fr").await.statut,
            StatusCode::ACCEPTED
        );
    }
    let r = b.start("flood@exemple.fr").await;
    assert_eq!(r.statut, StatusCode::TOO_MANY_REQUESTS);
    assert!(r.entetes.iter().any(|(k, _)| k == "retry-after"));
    // Un autre identifiant depuis la même IP passe encore…
    assert_eq!(
        b.start("autre@exemple.fr").await.statut,
        StatusCode::ACCEPTED
    );
    // …jusqu'à la borne par IP (20).
    let mut derniers = StatusCode::OK;
    for i in 0..30 {
        derniers = b
            .appel_ip(
                Method::POST,
                "/v1/auth/start",
                None,
                Some(json!({ "identifier": format!("u{i}@exemple.fr") })),
                [10, 0, 0, 1],
            )
            .await
            .statut;
    }
    assert_eq!(derniers, StatusCode::TOO_MANY_REQUESTS);

    // Délai de renvoi imposé par le serveur.
    let d2 = tempfile::tempdir().unwrap();
    let b2 = banc_avec(d2.path(), Regles::default());
    assert_eq!(
        b2.start("vite@exemple.fr").await.statut,
        StatusCode::ACCEPTED
    );
    let trop_tot = b2.start("vite@exemple.fr").await;
    assert_eq!(trop_tot.statut, StatusCode::TOO_MANY_REQUESTS);
    assert!(trop_tot.json["retry_after"].as_u64().unwrap() <= 30);
}

#[tokio::test]
async fn apres_redemarrage_tout_est_relu_depuis_obrain() {
    let dir = tempfile::tempdir().unwrap();
    let (compte, jeton, appareil);
    {
        let b = banc(dir.path());
        let inscrit = b.inscrire("persist@exemple.fr", "persistant", 11).await;
        compte = inscrit.json["account"]["id"].clone();
        appareil = inscrit.json["device"]["id"].clone();
        jeton = acces(&inscrit);
        let mut profil = b
            .appel(Method::GET, "/v1/me/profile", Some(&jeton), None)
            .await
            .json["profile"]
            .clone();
        profil["voix"]["lecture_auto"] = json!(true);
        let w = b
            .appel(
                Method::PUT,
                "/v1/me/profile",
                Some(&jeton),
                Some(json!({ "profile": profil, "revision": null })),
            )
            .await;
        assert_eq!(w.json["revision"], 1);
        // Un challenge en cours avec un essai raté.
        b.start("persist@exemple.fr").await;
        let code = b.code(&IdentifiantNormalise::email("persist@exemple.fr").unwrap());
        let faux = if code == "000000" { "000001" } else { "000000" };
        assert_eq!(
            b.verify("persist@exemple.fr", faux, 11).await.json["remaining_attempts"],
            4
        );
    } // Tout est rendu : routeur, service, store (verrou exclusif relâché).

    let b = banc(dir.path());
    let me = b.appel(Method::GET, "/v1/me", Some(&jeton), None).await;
    assert_eq!(me.statut, StatusCode::OK, "{}", me.brut);
    assert_eq!(me.json["account"]["id"], compte);
    assert_eq!(me.json["account"]["username"], "persistant");
    let p = b
        .appel(Method::GET, "/v1/me/profile", Some(&jeton), None)
        .await;
    assert_eq!(p.json["revision"], 1);
    assert_eq!(p.json["profile"]["voix"]["lecture_auto"], true);
    let d = b
        .appel(Method::GET, "/v1/me/devices", Some(&jeton), None)
        .await;
    assert_eq!(d.json["devices"][0]["id"], appareil);
    assert_eq!(
        b.appel(
            Method::GET,
            "/v1/username-available?username=persistant",
            None,
            None
        )
        .await
        .json["available"],
        false
    );
    // Le compteur d'essais du challenge a survécu : le prochain faux code en laisse 3.
    let r = b.verify("persist@exemple.fr", "999999", 11).await;
    assert!(
        r.json["remaining_attempts"] == 3 || r.json["error"]["code"] == "account.code_incorrect"
    );
    assert_eq!(r.json["remaining_attempts"], 3, "{}", r.brut);
    // L'audit aussi.
    let audit = b._assemblage.service.comptes.store().audit().unwrap();
    assert!(audit.iter().any(|e| e.action == "compte.cree"));
    assert!(audit.iter().any(|e| e.action == "profil.ecrit"));
    assert!(audit.iter().all(|e| {
        e.identifiant
            .as_deref()
            .is_none_or(|i| !i.contains("persist@"))
    }));
}

fn refresh_de(l: &Lu) -> String {
    l.json["tokens"]["refresh_token"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn rafraichir(b: &Banc, refresh: &str) -> Lu {
    b.appel(
        Method::POST,
        "/auth/refresh",
        None,
        Some(json!({ "refresh_token": refresh })),
    )
    .await
}

/// Le payload d'un JWT, sans vérification (lecture des claims dans un test).
fn claims(jwt: &str) -> Value {
    use base64::Engine;
    let p = jwt.split('.').nth(1).unwrap();
    serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(p)
            .unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn jeton_de_service_par_audience_et_refus_croise() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let inscrit = b.inscrire("svc@exemple.fr", "service", 20).await;
    let j = acces(&inscrit);
    let c = claims(&j);
    assert_eq!(c["aud"], "account");
    assert_eq!(c["ext"]["device"], inscrit.json["device"]["id"]);

    let voix = b
        .appel(
            Method::POST,
            "/v1/me/service-token",
            Some(&j),
            Some(json!({ "aud": "voix" })),
        )
        .await;
    assert_eq!(voix.statut, StatusCode::OK, "{}", voix.brut);
    let jv = acces(&voix);
    assert_eq!(claims(&jv)["aud"], "voix");
    assert_eq!(claims(&jv)["sub"], inscrit.json["account"]["id"]);
    // Un jeton aud=voix n'ouvre pas /v1/me…
    assert_eq!(
        b.appel(Method::GET, "/v1/me", Some(&jv), None).await.statut,
        StatusCode::UNAUTHORIZED
    );
    // …ni ne permet d'obtenir d'autres jetons.
    assert_eq!(
        b.appel(
            Method::POST,
            "/v1/me/service-token",
            Some(&jv),
            Some(json!({ "aud": "atrium" }))
        )
        .await
        .statut,
        StatusCode::UNAUTHORIZED
    );
    // Audiences hors liste refusées (dont `account` et `forge`, reportée).
    for aud in ["account", "forge", "inconnue"] {
        let r = b
            .appel(
                Method::POST,
                "/v1/me/service-token",
                Some(&j),
                Some(json!({ "aud": aud })),
            )
            .await;
        assert_eq!(
            r.statut,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{aud} : {}",
            r.brut
        );
    }
    // Émettre un jeton de service ne ferme pas la session du compte sur l'appareil.
    let r = rafraichir(&b, &refresh_de(&inscrit)).await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(
        claims(r.json["access_token"].as_str().unwrap())["aud"],
        "account"
    );
    // Le jeton rafraîchi garde l'appareil et ouvre /v1/me.
    let j2 = r.json["access_token"].as_str().unwrap();
    assert_eq!(
        b.appel(Method::GET, "/v1/me", Some(j2), None).await.statut,
        StatusCode::OK
    );
}

#[tokio::test]
async fn revoquer_un_appareil_ferme_ses_sessions_immediatement() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let mac = b.inscrire("rev@exemple.fr", "revocation", 21).await;
    let id = IdentifiantNormalise::email("rev@exemple.fr").unwrap();
    b.start("rev@exemple.fr").await;
    let iphone = b.verify("rev@exemple.fr", &b.code(&id), 22).await;
    assert_eq!(iphone.json["status"], "signed_in");
    let voix_mac = b
        .appel(
            Method::POST,
            "/v1/me/service-token",
            Some(&acces(&mac)),
            Some(json!({ "aud": "voix" })),
        )
        .await;

    // Depuis l'iPhone, on révoque le Mac.
    let id_mac = mac.json["device"]["id"].as_str().unwrap();
    let r = b
        .appel(
            Method::DELETE,
            &format!("/v1/me/devices/{id_mac}"),
            Some(&acces(&iphone)),
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert!(
        r.json["sessions_revoked"].as_u64().unwrap() >= 2,
        "{}",
        r.brut
    );

    // Tout de suite : l'accès du Mac est refusé, ses refresh (compte et voix) aussi.
    let me = b
        .appel(Method::GET, "/v1/me", Some(&acces(&mac)), None)
        .await;
    assert_eq!(me.statut, StatusCode::UNAUTHORIZED);
    assert_eq!(me.json["error"]["code"], "account.appareil_revoque");
    assert!(!rafraichir(&b, &refresh_de(&mac)).await.statut.is_success());
    assert!(
        !rafraichir(&b, &refresh_de(&voix_mac))
            .await
            .statut
            .is_success()
    );
    // L'iPhone continue.
    assert_eq!(
        b.appel(Method::GET, "/v1/me", Some(&acces(&iphone)), None)
            .await
            .statut,
        StatusCode::OK
    );
    assert_eq!(
        rafraichir(&b, &refresh_de(&iphone)).await.statut,
        StatusCode::OK
    );
    // Un appareil d'un autre compte : inconnu.
    let autre = b.inscrire("autre-rev@exemple.fr", "autre_rev", 23).await;
    let id_autre = autre.json["device"]["id"].as_str().unwrap();
    assert_eq!(
        b.appel(
            Method::DELETE,
            &format!("/v1/me/devices/{id_autre}"),
            Some(&acces(&iphone)),
            None
        )
        .await
        .statut,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn les_refresh_survivent_au_redemarrage_et_leurs_revocations_aussi() {
    let dir = tempfile::tempdir().unwrap();
    let (vivant, rejoue);
    {
        let b = banc(dir.path());
        let s = b.inscrire("rr@exemple.fr", "refresh_redemarrage", 24).await;
        // Un refresh consommé (rotation) avant le redémarrage…
        rejoue = refresh_de(&s);
        let r = rafraichir(&b, &rejoue).await;
        assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
        vivant = r.json["refresh_token"].as_str().unwrap().to_string();
    }
    let b = banc(dir.path());
    // …reste consommé après : le rejouer est refusé (et révoque la famille).
    assert!(!rafraichir(&b, &rejoue).await.statut.is_success());
    assert!(
        !rafraichir(&b, &vivant).await.statut.is_success(),
        "famille révoquée au rejeu"
    );

    // Et un refresh vivant traverse le redémarrage.
    let dir2 = tempfile::tempdir().unwrap();
    let garde;
    {
        let b = banc(dir2.path());
        garde = refresh_de(&b.inscrire("rr2@exemple.fr", "refresh_vivant", 25).await);
    }
    let b = banc(dir2.path());
    let r = rafraichir(&b, &garde).await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(
        b.appel(
            Method::GET,
            "/v1/me",
            Some(r.json["access_token"].as_str().unwrap()),
            None
        )
        .await
        .statut,
        StatusCode::OK
    );
}

#[tokio::test]
async fn ajouter_un_identifiant_sur_preuve_de_possession() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let s = b.inscrire("principal@exemple.fr", "multi", 30).await;
    let j = acces(&s);
    let tel =
        IdentifiantNormalise::telephone(this_account::Indicatif::new(33).unwrap(), "0699887766")
            .unwrap();

    b.start("+33699887766").await;
    let bon = b.code(&tel);
    let faux = if bon == "000000" { "000001" } else { "000000" };
    let r = b
        .appel(
            Method::POST,
            "/v1/me/identifiers",
            Some(&j),
            Some(json!({ "identifier": "+33699887766", "code": faux })),
        )
        .await;
    assert_eq!(r.statut, StatusCode::UNAUTHORIZED, "{}", r.brut);
    let r = b
        .appel(
            Method::POST,
            "/v1/me/identifiers",
            Some(&j),
            Some(json!({ "identifier": "+33699887766", "code": bon })),
        )
        .await;
    assert_eq!(r.statut, StatusCode::CREATED, "{}", r.brut);
    assert!(r.json.get("signup_ticket").is_none());
    let me = b.appel(Method::GET, "/v1/me", Some(&j), None).await;
    assert_eq!(me.json["identifiers"].as_array().unwrap().len(), 2);
    // Le nouvel identifiant connecte au même compte.
    b.start("+33699887766").await;
    let v = b.verify("+33699887766", &b.code(&tel), 31).await;
    assert_eq!(v.json["account"]["id"], s.json["account"]["id"]);

    // L'identifiant d'un autre compte est refusé, même avec le bon code.
    let autre = b.inscrire("autre-id@exemple.fr", "autre_id", 32).await;
    let email = IdentifiantNormalise::email("principal@exemple.fr").unwrap();
    b.start("principal@exemple.fr").await;
    let r = b
        .appel(
            Method::POST,
            "/v1/me/identifiers",
            Some(&acces(&autre)),
            Some(json!({ "identifier": "principal@exemple.fr", "code": b.code(&email) })),
        )
        .await;
    assert_eq!(r.statut, StatusCode::CONFLICT, "{}", r.brut);
    // Sans jeton : refusé.
    assert_eq!(
        b.appel(
            Method::POST,
            "/v1/me/identifiers",
            None,
            Some(json!({ "identifier": "x@y.fr", "code": "1" }))
        )
        .await
        .statut,
        StatusCode::UNAUTHORIZED
    );
}

// ── L'annuaire des services ──────────────────────────────────────────────────────────

fn annuaire() -> Annuaire {
    let entree = |id: &str, modele: Option<&str>| ServiceConfigure {
        id: id.into(),
        url: format!("https://{id}.exemple.fr/"),
        audience: None,
        default_model: modele.map(Into::into),
    };
    Annuaire::try_from(vec![
        entree("voix", None),
        entree("llm", Some("modele-1")),
        entree("forge", None),
    ])
    .unwrap()
}

#[tokio::test]
async fn l_annuaire_ne_rend_que_les_services_permis() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc_complet(
        dir.path(),
        Regles {
            renvoi_ms: 0,
            ..Regles::default()
        },
        annuaire(),
    );
    // Sans jeton, ou avec un jeton illisible : refusé.
    for jeton in [None, Some("pas.un.jeton")] {
        let r = b.appel(Method::GET, "/v1/me/services", jeton, None).await;
        assert_eq!(r.statut, StatusCode::UNAUTHORIZED, "{}", r.brut);
        assert!(!r.brut.contains("exemple.fr"), "{}", r.brut);
    }
    let inscrit = b.inscrire("ana@exemple.fr", "ana", 1).await;
    let j = acces(&inscrit);
    let compte: CompteId = serde_json::from_value(inscrit.json["account"]["id"].clone()).unwrap();
    let droits = &b._assemblage.service.droits;
    let lire = || b.appel(Method::GET, "/v1/me/services", Some(&j), None);
    let jeton = |aud: &'static str| {
        b.appel(
            Method::POST,
            "/v1/me/service-token",
            Some(&j),
            Some(json!({ "aud": aud })),
        )
    };

    // Fermé par défaut : un simple membre ne voit rien, et n'obtient ni `llm` ni `forge`.
    let r = lire().await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(r.json, json!({ "services": [] }));
    for aud in ["llm", "forge"] {
        let r = jeton(aud).await;
        assert_eq!(r.statut, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.brut);
    }

    // Sans `forge.build`, la forge est absente. Un droit pris en compte tout de suite.
    for d in ["voix.utiliser", "llm.utiliser"] {
        droits.accorder(compte, &Droit::lire(d).unwrap()).unwrap();
    }
    assert_eq!(
        lire().await.json,
        json!({ "services": [
            { "id": "voix", "url": "https://voix.exemple.fr", "audience": "voix" },
            { "id": "llm", "url": "https://llm.exemple.fr", "audience": "llm",
              "default_model": "modele-1" },
        ] })
    );
    let llm = jeton("llm").await;
    assert_eq!(llm.statut, StatusCode::OK, "{}", llm.brut);
    assert_eq!(claims(&acces(&llm))["aud"], "llm");
    // Un jeton de service n'ouvre pas l'annuaire.
    let r = b
        .appel(Method::GET, "/v1/me/services", Some(&acces(&llm)), None)
        .await;
    assert_eq!(r.statut, StatusCode::UNAUTHORIZED, "{}", r.brut);

    let forge = Droit::lire("forge.build").unwrap();
    droits.accorder(compte, &forge).unwrap();
    assert_eq!(lire().await.json["services"][2]["id"], "forge");
    let jf = jeton("forge").await;
    assert_eq!(jf.statut, StatusCode::OK, "{}", jf.brut);

    // Droit retiré : la forge disparaît, et son jeton ne se rafraîchit plus.
    droits.retirer(compte, &forge).unwrap();
    assert_eq!(lire().await.json["services"].as_array().unwrap().len(), 2);
    let r = rafraichir(&b, &refresh_de(&jf)).await;
    assert_eq!(r.statut, StatusCode::UNAUTHORIZED, "{}", r.brut);
}

#[tokio::test]
async fn un_annuaire_vide_rend_une_liste_vide() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let j = acces(&b.inscrire("bo@exemple.fr", "bobo", 1).await);
    let r = b
        .appel(Method::GET, "/v1/me/services", Some(&j), None)
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(r.json, json!({ "services": [] }));
}
