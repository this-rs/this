//! Tests d'intégration HTTP de l'administration : le vrai routeur (framework + `/v1/*` +
//! `/v1/admin/*`), un store obrain sur disque, le canal simulé, une horloge réglable.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
use ed25519_dalek::pkcs8::{EncodePrivateKey, EncodePublicKey};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use this_account::droits::Droit;
use this_account::test_support::{HorlogeReglable, cle_appareil};
use this_account::{CompteId, IdentifiantNormalise};
use this_account_server::canal::ConsoleCodes;
use this_account_server::limite::Regles;
use this_account_server::store_obrain::StoreObrain;
use this_account_server::{
    Assemblage, HorlogeServeur, Parametres, Reglages, assembler, canal_simule,
};
use tower::ServiceExt;

const ISSUER: &str = "this-account-test";
const DEBUT_MS: i64 = 1_765_000_000_000;

fn cles() -> (String, String) {
    let k = SigningKey::from_bytes(&[7u8; 32]);
    (
        k.to_pkcs8_pem(LineEnding::LF).unwrap().to_string(),
        k.verifying_key().to_public_key_pem(LineEnding::LF).unwrap(),
    )
}

#[derive(Debug, Clone)]
struct Lu {
    statut: StatusCode,
    brut: String,
    json: Value,
}

struct Banc {
    router: Router,
    console: ConsoleCodes,
    horloge: Arc<HorlogeReglable>,
    a: Assemblage,
    reponses: std::sync::Mutex<Vec<String>>,
}

fn banc(dossier: &Path) -> Banc {
    banc_avec(dossier, &[])
}

/// Le banc avec la liste `bootstrap_admins`.
fn banc_avec(dossier: &Path, admins: &[&str]) -> Banc {
    banc_complet(dossier, admins, &[])
}

/// Le banc avec les admins initiaux et les audiences payantes.
fn banc_complet(dossier: &Path, admins: &[&str], payants: &[&str]) -> Banc {
    let (privee, publique) = cles();
    let (canal, console) = canal_simule();
    let horloge = Arc::new(HorlogeReglable::a(DEBUT_MS));
    let a = assembler(Parametres {
        store: StoreObrain::ouvrir(&dossier.join("comptes.obrain")).unwrap(),
        poivre: vec![9u8; 32],
        cle_privee_pem: privee,
        cle_publique_pem: publique,
        issuer: ISSUER.into(),
        access_ttl_secs: 900,
        refresh_ttl_secs: 3600,
        canal,
        horloge: HorlogeServeur::injectee(horloge.clone()),
        regles: Regles {
            renvoi_ms: 0,
            ..Regles::default()
        },
        reglages: Reglages {
            admins_initiaux: admins.iter().map(|a| a.to_string()).collect(),
            services_payants: payants.iter().map(|a| a.to_string()).collect(),
            ..Reglages::default()
        },
        age_minimal: None,
        annuaire: Default::default(),
    })
    .unwrap();
    Banc {
        router: a.router.clone(),
        console,
        horloge,
        a,
        reponses: Default::default(),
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
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
        let rep = self.router.clone().oneshot(req).await.unwrap();
        let statut = rep.status();
        let octets = rep.into_body().collect().await.unwrap().to_bytes();
        let brut = String::from_utf8_lossy(&octets).to_string();
        self.reponses.lock().unwrap().push(brut.clone());
        Lu {
            statut,
            json: serde_json::from_slice(&octets).unwrap_or(Value::Null),
            brut,
        }
    }

    fn code(&self, email: &str) -> String {
        self.console
            .dernier_code(&IdentifiantNormalise::email(email).unwrap())
            .expect("code émis")
            .code
    }

    async fn verify(&self, email: &str, graine: u8) -> Lu {
        assert_eq!(
            self.appel(
                Method::POST,
                "/v1/auth/start",
                None,
                Some(json!({ "identifier": email }))
            )
            .await
            .statut,
            StatusCode::ACCEPTED
        );
        self.appel(
            Method::POST,
            "/v1/auth/verify",
            None,
            Some(json!({
                "identifier": email,
                "code": self.code(email),
                "device_pubkey": cle_appareil(graine).hex(),
                "device_name": "Appareil",
                "platform": "ios",
            })),
        )
        .await
    }

    /// Inscription (avec invitation éventuelle) : rend la réponse du signup.
    async fn inscrire_avec(
        &self,
        email: &str,
        pseudo: &str,
        graine: u8,
        invitation: Option<&str>,
    ) -> Lu {
        let v = self.verify(email, graine).await;
        assert_eq!(v.json["status"], "signup_required", "{}", v.brut);
        let mut corps = json!({
            "signup_ticket": v.json["signup_ticket"],
            "username": pseudo,
            "device_pubkey": cle_appareil(graine).hex(),
            "device_name": "Mac",
            "platform": "macos",
        });
        if let Some(i) = invitation {
            corps["invitation"] = json!(i);
        }
        self.appel(Method::POST, "/v1/auth/signup", None, Some(corps))
            .await
    }

    async fn inscrire(&self, email: &str, pseudo: &str, graine: u8) -> Lu {
        let s = self.inscrire_avec(email, pseudo, graine, None).await;
        assert_eq!(s.statut, StatusCode::CREATED, "{}", s.brut);
        s
    }

    /// Un admin : inscrit, puis rôle accordé directement dans l'IAM (l'amorçage CLI est
    /// testé à part).
    async fn admin(&self, email: &str, pseudo: &str, graine: u8) -> Lu {
        let s = self.inscrire(email, pseudo, graine).await;
        self.a
            .service
            .droits
            .accorder(id_de(&s), &Droit::admin())
            .unwrap();
        s
    }

    async fn admin_appel(
        &self,
        methode: Method,
        uri: &str,
        jeton: &str,
        corps: Option<Value>,
    ) -> Lu {
        self.appel(methode, uri, Some(jeton), corps).await
    }

    fn audit(&self) -> Vec<this_account_server::store_obrain::EntreeAudit> {
        self.a.service.comptes.store().audit().unwrap()
    }
}

fn id_de(l: &Lu) -> CompteId {
    serde_json::from_value(l.json["account"]["id"].clone()).unwrap()
}

fn acces(l: &Lu) -> String {
    l.json["tokens"]["access_token"]
        .as_str()
        .unwrap()
        .to_string()
}

fn refresh(l: &Lu) -> String {
    l.json["tokens"]["refresh_token"]
        .as_str()
        .unwrap()
        .to_string()
}

fn claims(jwt: &str) -> Value {
    let p = jwt.split('.').nth(1).unwrap();
    serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(p)
            .unwrap(),
    )
    .unwrap()
}

async fn jeton_de_service(b: &Banc, jeton: &str, aud: &str) -> Lu {
    b.appel(
        Method::POST,
        "/v1/me/service-token",
        Some(jeton),
        Some(json!({ "aud": aud })),
    )
    .await
}

fn scopes(jwt: &str) -> Vec<String> {
    claims(jwt)["scopes"]
        .as_array()
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

/// Toute la surface `/v1/admin/*`, avec des identifiants plausibles.
fn surface_admin(cible: &str) -> Vec<(Method, String, Option<Value>)> {
    let u = format!("/v1/admin/users/{cible}");
    vec![
        (Method::GET, "/v1/admin/users".into(), None),
        (
            Method::GET,
            "/v1/admin/users?q=a&offset=0&limit=5".into(),
            None,
        ),
        (Method::GET, u.clone(), None),
        (Method::DELETE, u.clone(), None),
        (Method::POST, format!("{u}/suspend"), None),
        (Method::POST, format!("{u}/reactivate"), None),
        (Method::GET, format!("{u}/devices"), None),
        (
            Method::DELETE,
            format!("{u}/devices/device-0000000000000000"),
            None,
        ),
        (Method::GET, format!("{u}/identities"), None),
        (Method::DELETE, format!("{u}/identities/forge/x"), None),
        (Method::GET, format!("{u}/rights"), None),
        (
            Method::POST,
            format!("{u}/rights"),
            Some(json!({ "right": "voix.utiliser" })),
        ),
        (Method::DELETE, format!("{u}/rights/voix.utiliser"), None),
        (Method::POST, format!("{u}/sessions/revoke"), None),
        (Method::GET, "/v1/admin/rights".into(), None),
        (Method::GET, "/v1/admin/invitations".into(), None),
        (
            Method::POST,
            "/v1/admin/invitations".into(),
            Some(json!({ "rights": ["voix.utiliser"] })),
        ),
        (Method::POST, "/v1/admin/invitations/x/expire".into(), None),
        (Method::GET, "/v1/admin/audit".into(), None),
        (Method::GET, "/v1/admin/verification-codes".into(), None),
    ]
}

#[tokio::test]
async fn un_membre_recoit_403_sur_toute_la_surface_admin() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let membre = b.inscrire("membre@exemple.fr", "membre", 2).await;
    let cible = id_de(&admin).to_string();
    // Le membre a le rôle de base, rien de plus.
    assert_eq!(claims(&acces(&membre))["roles"], json!(["membre"]));
    for (m, uri, corps) in surface_admin(&cible) {
        let r = b
            .appel(m.clone(), &uri, Some(&acces(&membre)), corps.clone())
            .await;
        assert_eq!(r.statut, StatusCode::FORBIDDEN, "{m} {uri} : {}", r.brut);
        assert_eq!(r.json["error"]["code"], "account.admin_requis");
        // Sans jeton : 401, jamais de donnée.
        let r = b.appel(m.clone(), &uri, None, corps).await;
        assert_eq!(r.statut, StatusCode::UNAUTHORIZED, "{m} {uri}");
    }
    // Rien n'a changé : l'admin est toujours actif et toujours admin.
    assert!(b.a.service.droits.est_admin(id_de(&admin)));
    assert!(b.audit().iter().all(|e| !e.action.starts_with("admin.")));
}

#[tokio::test]
async fn retirer_voix_utiliser_le_prochain_jeton_aud_voix_n_a_plus_ce_scope() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let membre = b.inscrire("membre@exemple.fr", "membre", 2).await;
    let (a, m) = (acces(&admin), id_de(&membre));
    for droit in ["voix.utiliser", "voix.cloner", "forge.build"] {
        let r = b
            .admin_appel(
                Method::POST,
                &format!("/v1/admin/users/{m}/rights"),
                &a,
                Some(json!({ "right": droit })),
            )
            .await;
        assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    }
    // Un droit hors catalogue est refusé.
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/rights"),
            &a,
            Some(json!({ "right": "voix.root" })),
        )
        .await;
    assert_eq!(r.statut, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.brut);

    // Le jeton de service voix porte ses scopes voix, jamais forge.build.
    let t = jeton_de_service(&b, &acces(&membre), "voix").await;
    assert_eq!(t.statut, StatusCode::OK, "{}", t.brut);
    let jeton_voix = t.json["tokens"]["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let c = claims(&jeton_voix);
    assert_eq!(c["aud"], "voix");
    assert_eq!(c["roles"], json!(["membre"]));
    assert_eq!(scopes(&jeton_voix), ["voix.cloner", "voix.utiliser"]);
    let refresh_voix = t.json["tokens"]["refresh_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Retrait : le prochain jeton aud=voix n'a plus voix.utiliser (neuf comme au refresh).
    let r = b
        .admin_appel(
            Method::DELETE,
            &format!("/v1/admin/users/{m}/rights/voix.utiliser"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    let neuf = jeton_de_service(&b, &acces(&membre), "voix").await;
    assert_eq!(
        scopes(neuf.json["tokens"]["access_token"].as_str().unwrap()),
        ["voix.cloner"]
    );
    // Le refresh de l'ancienne famille a été remplacé par l'émission neuve ; le refresh du
    // nouveau jeton relit les droits.
    let rafraichi = b
        .appel(
            Method::POST,
            "/auth/refresh",
            None,
            Some(json!({ "refresh_token": neuf.json["tokens"]["refresh_token"] })),
        )
        .await;
    assert_eq!(rafraichi.statut, StatusCode::OK, "{}", rafraichi.brut);
    assert_eq!(
        scopes(rafraichi.json["access_token"].as_str().unwrap()),
        ["voix.cloner"]
    );
    let _ = refresh_voix;

    // Le jeton aud=account porte tous les droits (l'autorité), pas de rôle admin.
    let me = b
        .appel(
            Method::POST,
            "/auth/refresh",
            None,
            Some(json!({ "refresh_token": refresh(&membre) })),
        )
        .await;
    assert_eq!(me.statut, StatusCode::OK, "{}", me.brut);
    let compte = me.json["access_token"].as_str().unwrap();
    assert_eq!(claims(compte)["roles"], json!(["membre"]));
    assert_eq!(scopes(compte), ["forge.build", "voix.cloner"]);
    // Retrait du droit réservé : forge.build disparaît aussi au refresh suivant.
    b.admin_appel(
        Method::DELETE,
        &format!("/v1/admin/users/{m}/rights/forge.build"),
        &a,
        None,
    )
    .await;
    let me = b
        .appel(
            Method::POST,
            "/auth/refresh",
            None,
            Some(json!({ "refresh_token": me.json["refresh_token"] })),
        )
        .await;
    assert_eq!(
        scopes(me.json["access_token"].as_str().unwrap()),
        ["voix.cloner"]
    );
}

#[tokio::test]
async fn les_droits_survivent_au_redemarrage() {
    let dir = tempfile::tempdir().unwrap();
    let (m, jeton);
    {
        let b = banc(dir.path());
        let admin = b.admin("root@exemple.fr", "root", 1).await;
        let membre = b.inscrire("membre@exemple.fr", "membre", 2).await;
        m = id_de(&membre);
        b.admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/rights"),
            &acces(&admin),
            Some(json!({ "right": "atrium.relais" })),
        )
        .await;
        jeton = acces(&membre);
    }
    let b = banc(dir.path());
    assert!(
        b.a.service.droits.est_admin(
            b.a.service
                .comptes
                .store()
                .comptes()
                .unwrap()
                .into_iter()
                .find(|c| c.pseudo == "root")
                .unwrap()
                .id
        )
    );
    let t = jeton_de_service(&b, &jeton, "atrium").await;
    assert_eq!(t.statut, StatusCode::OK, "{}", t.brut);
    assert_eq!(
        scopes(t.json["tokens"]["access_token"].as_str().unwrap()),
        ["atrium.relais"]
    );
}

#[tokio::test]
async fn suspendre_revoque_toutes_les_sessions_et_refuse_la_connexion() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let membre = b.inscrire("membre@exemple.fr", "membre", 2).await;
    let (a, m) = (acces(&admin), id_de(&membre));
    // Un second appareil et un jeton de service : trois familles de refresh vivantes.
    let second = b.verify("membre@exemple.fr", 3).await;
    assert_eq!(second.json["status"], "signed_in", "{}", second.brut);
    let service = jeton_de_service(&b, &acces(&second), "voix").await;
    let refreshs = [
        refresh(&membre),
        refresh(&second),
        service.json["tokens"]["refresh_token"]
            .as_str()
            .unwrap()
            .to_string(),
    ];

    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/suspend"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(r.json["account"]["status"], "suspended");
    assert!(
        r.json["sessions_revoked"].as_u64().unwrap() >= 3,
        "{}",
        r.brut
    );

    // Toutes les sessions sont mortes : plus aucun refresh, plus d'accès au compte.
    for rt in &refreshs {
        let r = b
            .appel(
                Method::POST,
                "/auth/refresh",
                None,
                Some(json!({ "refresh_token": rt })),
            )
            .await;
        assert_ne!(
            r.statut,
            StatusCode::OK,
            "refresh encore valide : {}",
            r.brut
        );
    }
    let me = b
        .appel(Method::GET, "/v1/me", Some(&acces(&membre)), None)
        .await;
    assert!(
        me.statut == StatusCode::PRECONDITION_FAILED || me.statut == StatusCode::FORBIDDEN,
        "{} {}",
        me.statut,
        me.brut
    );
    // La connexion est refusée (le code est valide, le compte ne l'est pas).
    let connexion = b.verify("membre@exemple.fr", 2).await;
    assert_ne!(connexion.statut, StatusCode::OK, "{}", connexion.brut);
    assert_eq!(connexion.json["error"]["code"], "account.compte_inactif");
    assert!(connexion.json.get("tokens").is_none());

    // Réactivation : la connexion revient.
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/reactivate"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    let connexion = b.verify("membre@exemple.fr", 2).await;
    assert_eq!(connexion.json["status"], "signed_in", "{}", connexion.brut);

    // L'audit porte l'auteur, la cible et avant/après.
    let e = b
        .audit()
        .into_iter()
        .find(|e| e.action == "admin.compte.suspendu")
        .unwrap();
    assert_eq!(e.auteur, Some(id_de(&admin)));
    assert_eq!(e.compte, Some(m));
    assert_eq!(e.details["avant"]["status"], "active");
    assert_eq!(e.details["apres"]["status"], "suspended");
}

#[tokio::test]
async fn chaque_geste_admin_est_audite_avec_auteur_cible_avant_apres() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let membre = b.inscrire("membre@exemple.fr", "membre", 2).await;
    let (a, ida, m) = (acces(&admin), id_de(&admin), id_de(&membre));
    let u = format!("/v1/admin/users/{m}");
    // Une identité rattachée à détacher.
    b.a.service
        .comptes
        .rattacher_identite(m, this_account::TypeIdentite::Voix, "voix-42", "test")
        .unwrap();
    let appareil = membre.json["device"]["id"].as_str().unwrap().to_string();

    let gestes: Vec<(Method, String, Option<Value>, &str, StatusCode)> = vec![
        (
            Method::POST,
            format!("{u}/rights"),
            Some(json!({ "right": "voix.utiliser" })),
            "admin.droit.accorde",
            StatusCode::OK,
        ),
        (
            Method::DELETE,
            format!("{u}/rights/voix.utiliser"),
            None,
            "admin.droit.retire",
            StatusCode::OK,
        ),
        (
            Method::DELETE,
            format!("{u}/identities/voix/voix-42"),
            None,
            "admin.identite.detachee",
            StatusCode::OK,
        ),
        (
            Method::DELETE,
            format!("{u}/devices/{appareil}"),
            None,
            "admin.appareil.revoque",
            StatusCode::OK,
        ),
        (
            Method::POST,
            format!("{u}/sessions/revoke"),
            None,
            "admin.sessions.revoquees",
            StatusCode::OK,
        ),
        (
            Method::POST,
            "/v1/admin/invitations".into(),
            Some(json!({ "rights": ["voix.utiliser"], "note": "pour Léa" })),
            "admin.invitation.creee",
            StatusCode::CREATED,
        ),
        (
            Method::POST,
            format!("{u}/suspend"),
            None,
            "admin.compte.suspendu",
            StatusCode::OK,
        ),
        (
            Method::POST,
            format!("{u}/reactivate"),
            None,
            "admin.compte.reactive",
            StatusCode::OK,
        ),
        (
            Method::DELETE,
            u.clone(),
            None,
            "admin.compte.supprime",
            StatusCode::OK,
        ),
    ];
    let mut secret = None;
    for (methode, uri, corps, action, attendu) in gestes {
        let r = b.admin_appel(methode.clone(), &uri, &a, corps).await;
        assert_eq!(r.statut, attendu, "{methode} {uri} : {}", r.brut);
        if action == "admin.invitation.creee" {
            secret = r.json["secret"].as_str().map(String::from);
            let id = r.json["invitation"]["id"].as_str().unwrap().to_string();
            let r = b
                .admin_appel(
                    Method::POST,
                    &format!("/v1/admin/invitations/{id}/expire"),
                    &a,
                    None,
                )
                .await;
            assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
        }
        let e = b
            .audit()
            .into_iter()
            .rev()
            .find(|e| e.action == action)
            .unwrap_or_else(|| panic!("pas d'audit pour {action}"));
        assert_eq!(e.auteur, Some(ida), "{action}");
        assert!(
            e.details.get("avant").is_some() && e.details.get("apres").is_some(),
            "{action} : {}",
            e.details
        );
        if action != "admin.invitation.creee" {
            assert_eq!(e.compte, Some(m), "{action}");
        }
    }
    let actions: Vec<String> = b.audit().into_iter().map(|e| e.action).collect();
    assert!(
        actions.iter().any(|a| a == "admin.invitation.expiree"),
        "admin.invitation.expiree manquant"
    );
    // Avant/après des droits.
    let e = b
        .audit()
        .into_iter()
        .find(|e| e.action == "admin.droit.accorde")
        .unwrap();
    assert_eq!(e.details["avant"], json!(["account.membre"]));
    assert_eq!(
        e.details["apres"],
        json!(["account.membre", "voix.utiliser"])
    );
    // Le secret d'invitation n'est ni dans l'audit, ni dans la liste.
    let secret = secret.unwrap();
    let liste = b
        .admin_appel(Method::GET, "/v1/admin/invitations", &a, None)
        .await;
    assert!(!liste.brut.contains(&secret));
    assert!(!serde_json::to_string(&b.audit()).unwrap().contains(&secret));
    // Suppression avec rétention : close, purge datée, sessions et appareils révoqués.
    let d = b.admin_appel(Method::GET, &u, &a, None).await;
    assert_eq!(d.json["account"]["status"], "closed", "{}", d.brut);
    assert!(d.json["account"]["purge_after"].as_i64().unwrap() > DEBUT_MS);
    assert!(
        d.json["devices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| !x["revoked_at"].is_null())
    );
    // Journal filtrable.
    let f = b
        .admin_appel(
            Method::GET,
            &format!("/v1/admin/audit?action=admin.droit&account={m}&author={ida}&limit=10"),
            &a,
            None,
        )
        .await;
    assert_eq!(f.json["total"], 2, "{}", f.brut);
    assert_eq!(f.json["entries"][0]["action"], "admin.droit.retire");
    let p = b
        .admin_appel(Method::GET, "/v1/admin/audit?limit=2&offset=1", &a, None)
        .await;
    assert_eq!(p.json["entries"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn les_gestes_destructeurs_exigent_une_reauthentification_recente() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let membre = b.inscrire("membre@exemple.fr", "membre", 2).await;
    let (ancien, m) = (acces(&admin), id_de(&membre));
    // Frais : accepté.
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/sessions/revoke"),
            &ancien,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);

    // 11 minutes plus tard, le même jeton (encore valide) ne suffit plus.
    b.horloge.avancer_ms(11 * 60 * 1000);
    for (methode, uri) in [
        (Method::POST, format!("/v1/admin/users/{m}/suspend")),
        (Method::DELETE, format!("/v1/admin/users/{m}")),
        (
            Method::DELETE,
            format!("/v1/admin/users/{m}/rights/voix.utiliser"),
        ),
        (Method::POST, format!("/v1/admin/users/{m}/sessions/revoke")),
    ] {
        let r = b.admin_appel(methode.clone(), &uri, &ancien, None).await;
        assert_eq!(
            r.statut,
            StatusCode::UNAUTHORIZED,
            "{methode} {uri} : {}",
            r.brut
        );
        assert_eq!(r.json["error"]["code"], "account.reauth_requise");
    }
    // Les gestes non destructeurs et les lectures passent toujours.
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/rights"),
            &ancien,
            Some(json!({ "right": "voix.utiliser" })),
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(
        b.admin_appel(Method::GET, "/v1/admin/users", &ancien, None)
            .await
            .statut,
        StatusCode::OK
    );
    // Un refresh ne ré-authentifie pas : auth_time reste celui de la vraie vérification.
    let rafraichi = b
        .appel(
            Method::POST,
            "/auth/refresh",
            None,
            Some(json!({ "refresh_token": refresh(&admin) })),
        )
        .await;
    assert_eq!(rafraichi.statut, StatusCode::OK, "{}", rafraichi.brut);
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/suspend"),
            rafraichi.json["access_token"].as_str().unwrap(),
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::UNAUTHORIZED, "{}", r.brut);

    // Se reconnecter (code) rétablit le geste.
    let neuf = b.verify("root@exemple.fr", 1).await;
    assert_eq!(neuf.json["status"], "signed_in", "{}", neuf.brut);
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/users/{m}/suspend"),
            &acces(&neuf),
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
}

#[tokio::test]
async fn le_dernier_admin_ne_peut_pas_se_retirer() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let (a, ida) = (acces(&admin), id_de(&admin));
    for (m, uri) in [
        (Method::POST, format!("/v1/admin/users/{ida}/suspend")),
        (Method::DELETE, format!("/v1/admin/users/{ida}")),
        (
            Method::DELETE,
            format!("/v1/admin/users/{ida}/rights/account.admin"),
        ),
    ] {
        let r = b.admin_appel(m.clone(), &uri, &a, None).await;
        assert_eq!(
            r.statut,
            StatusCode::PRECONDITION_FAILED,
            "{m} {uri} : {}",
            r.brut
        );
        assert_eq!(r.json["error"]["code"], "account.dernier_admin");
    }
    assert!(b.a.service.droits.est_admin(ida));
    // Avec un second admin, le retrait devient possible — et prend effet à l'instant.
    let second = b.admin("deux@exemple.fr", "deux", 2).await;
    let r = b
        .admin_appel(
            Method::DELETE,
            &format!("/v1/admin/users/{ida}/rights/account.admin"),
            &acces(&second),
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    let r = b
        .admin_appel(Method::GET, "/v1/admin/users", &a, None)
        .await;
    assert_eq!(
        r.statut,
        StatusCode::FORBIDDEN,
        "retrait immédiat : {}",
        r.brut
    );
}

#[tokio::test]
async fn la_route_des_codes_simules_est_admin_seulement_et_sa_lecture_est_auditee() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let membre = b.inscrire("membre@exemple.fr", "membre", 2).await;
    // Un code en cours pour une personne qui veut se connecter.
    let start = b
        .appel(
            Method::POST,
            "/v1/auth/start",
            None,
            Some(json!({ "identifier": "attente@exemple.fr" })),
        )
        .await;
    assert_eq!(start.statut, StatusCode::ACCEPTED);
    let code = b.code("attente@exemple.fr");

    let r = b
        .appel(
            Method::GET,
            "/v1/admin/verification-codes",
            Some(&acces(&membre)),
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);
    assert!(!r.brut.contains(&code));
    assert!(b.audit().iter().all(|e| e.action != "admin.codes.lus"));

    let r = b
        .admin_appel(
            Method::GET,
            "/v1/admin/verification-codes",
            &acces(&admin),
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    let codes = r.json["codes"].as_array().unwrap();
    let c = codes
        .iter()
        .find(|c| c["code"] == code.as_str())
        .unwrap_or_else(|| panic!("code absent : {}", r.brut));
    // Identifiant masqué, jamais en clair.
    assert_eq!(c["identifier"], "at***@exemple.fr");
    assert!(!r.brut.contains("attente@"));
    // La lecture est auditée, avec l'auteur ; le code n'y figure pas.
    let e = b
        .audit()
        .into_iter()
        .find(|e| e.action == "admin.codes.lus")
        .expect("lecture auditée");
    assert_eq!(e.auteur, Some(id_de(&admin)));
    assert!(
        e.details["identifiants"]
            .to_string()
            .contains("at***@exemple.fr")
    );
    assert!(!serde_json::to_string(&b.audit()).unwrap().contains(&code));

    // Un code consommé n'est plus « en cours ».
    let v = b
        .appel(
            Method::POST,
            "/v1/auth/verify",
            None,
            Some(json!({
                "identifier": "attente@exemple.fr", "code": code,
                "device_pubkey": cle_appareil(9).hex(), "platform": "ios",
            })),
        )
        .await;
    assert_eq!(v.statut, StatusCode::OK, "{}", v.brut);
    let r = b
        .admin_appel(
            Method::GET,
            "/v1/admin/verification-codes",
            &acces(&admin),
            None,
        )
        .await;
    assert!(
        r.json["codes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["code"] != code.as_str()),
        "{}",
        r.brut
    );

    // Aucune AUTRE réponse du banc ne contient un code : seule cette route l'expose.
    let tout = b.reponses.lock().unwrap().clone();
    let porteuses = tout.iter().filter(|t| t.contains(&code)).count();
    assert_eq!(
        porteuses, 1,
        "le code ne doit sortir que par la route admin"
    );
}

#[tokio::test]
async fn invitations_droits_pre_attaches_expiration_et_usage_unique() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let a = acces(&admin);
    let creer = |droits: Value| {
        b.admin_appel(
            Method::POST,
            "/v1/admin/invitations",
            &a,
            Some(json!({ "rights": droits })),
        )
    };
    // Droit hors catalogue refusé.
    assert_eq!(
        creer(json!(["forge.sudo"])).await.statut,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let inv = creer(json!(["voix.utiliser", "forge.build"])).await;
    assert_eq!(inv.statut, StatusCode::CREATED, "{}", inv.brut);
    let secret = inv.json["secret"].as_str().unwrap().to_string();
    let id = inv.json["invitation"]["id"].as_str().unwrap().to_string();
    assert_eq!(inv.json["invitation"]["status"], "pending");

    // Inscription avec invitation : membre + droits pré-attachés dans les jetons.
    let s = b
        .inscrire_avec("lea@exemple.fr", "lea", 5, Some(&secret))
        .await;
    assert_eq!(s.statut, StatusCode::CREATED, "{}", s.brut);
    assert_eq!(claims(&acces(&s))["roles"], json!(["membre"]));
    assert_eq!(scopes(&acces(&s)), ["forge.build", "voix.utiliser"]);
    let v = jeton_de_service(&b, &acces(&s), "voix").await;
    assert_eq!(
        scopes(v.json["tokens"]["access_token"].as_str().unwrap()),
        ["voix.utiliser"]
    );
    let liste = b
        .admin_appel(Method::GET, "/v1/admin/invitations", &a, None)
        .await;
    assert_eq!(liste.json["invitations"][0]["status"], "used");

    // Usage unique : la même invitation ne sert pas deux fois (l'inscription est refusée
    // AVANT de créer le compte).
    let deux = b
        .inscrire_avec("max@exemple.fr", "max", 6, Some(&secret))
        .await;
    assert_eq!(
        deux.statut,
        StatusCode::PRECONDITION_FAILED,
        "{}",
        deux.brut
    );
    assert_eq!(deux.json["error"]["code"], "account.invitation_invalide");
    // Un secret inventé : même réponse.
    let faux = b
        .inscrire_avec("max@exemple.fr", "max", 6, Some("inv_inventee"))
        .await;
    assert_eq!(faux.json["error"]["code"], "account.invitation_invalide");

    // Expirée à la main : refusée, sans toucher au compte.
    let inv2 = creer(json!(["atrium.relais"])).await;
    let (secret2, id2) = (
        inv2.json["secret"].as_str().unwrap().to_string(),
        inv2.json["invitation"]["id"].as_str().unwrap().to_string(),
    );
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/invitations/{id2}/expire"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.json["invitation"]["status"], "expired", "{}", r.brut);
    let refusee = b
        .inscrire_avec("max@exemple.fr", "max", 6, Some(&secret2))
        .await;
    assert_eq!(refusee.json["error"]["code"], "account.invitation_invalide");
    // Une invitation déjà utilisée ne s'expire pas.
    let r = b
        .admin_appel(
            Method::POST,
            &format!("/v1/admin/invitations/{id}/expire"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::PRECONDITION_FAILED);

    // Expirée par l'échéance : l'horloge avance.
    let inv3 = b
        .admin_appel(
            Method::POST,
            "/v1/admin/invitations",
            &a,
            Some(json!({ "rights": ["atrium.relais"], "expires_in_secs": 3600 })),
        )
        .await;
    let secret3 = inv3.json["secret"].as_str().unwrap().to_string();
    b.horloge.avancer_ms(2 * 3600 * 1000);
    let tard = b
        .inscrire_avec("max@exemple.fr", "max", 6, Some(&secret3))
        .await;
    assert_eq!(tard.json["error"]["code"], "account.invitation_invalide");

    // Un compte existant présente une invitation : droits accordés, audités.
    let inv4 = creer(json!(["voix.cloner"])).await;
    let membre = b.inscrire("max@exemple.fr", "max", 6).await;
    let r = b
        .appel(
            Method::POST,
            "/v1/me/invitation",
            Some(&acces(&membre)),
            Some(json!({ "invitation": inv4.json["secret"] })),
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(r.json["granted"], json!(["voix.cloner"]));
    assert!(b.audit().iter().any(|e| e.action == "invitation.acceptee"));
}

#[tokio::test]
async fn utilisateurs_liste_recherche_detail_appareils_identites() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let a = acces(&admin);
    for (i, p) in ["alice", "alain", "bruno", "carla"].iter().enumerate() {
        b.inscrire(&format!("{p}@exemple.fr"), p, 10 + i as u8)
            .await;
    }
    let tous = b
        .admin_appel(Method::GET, "/v1/admin/users?limit=2", &a, None)
        .await;
    assert_eq!(tous.json["total"], 5);
    assert_eq!(tous.json["users"].as_array().unwrap().len(), 2);
    let page2 = b
        .admin_appel(Method::GET, "/v1/admin/users?limit=2&offset=4", &a, None)
        .await;
    assert_eq!(page2.json["users"].as_array().unwrap().len(), 1);
    let al = b
        .admin_appel(Method::GET, "/v1/admin/users?q=Al", &a, None)
        .await;
    let pseudos: Vec<&str> = al.json["users"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert_eq!(pseudos, ["alain", "alice"], "{}", al.brut);
    // Recherche par identifiant ; l'identifiant n'est jamais rendu en clair.
    let par_mail = b
        .admin_appel(Method::GET, "/v1/admin/users?q=bruno@exemple", &a, None)
        .await;
    assert_eq!(par_mail.json["total"], 1);
    assert!(!par_mail.brut.contains("bruno@"));
    let id = par_mail.json["users"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let d = b
        .admin_appel(Method::GET, &format!("/v1/admin/users/{id}"), &a, None)
        .await;
    assert_eq!(d.statut, StatusCode::OK, "{}", d.brut);
    assert_eq!(d.json["account"]["rights"], json!(["account.membre"]));
    assert_eq!(d.json["devices"].as_array().unwrap().len(), 1);
    assert_eq!(
        b.admin_appel(Method::GET, "/v1/admin/users/pas-un-uuid", &a, None)
            .await
            .statut,
        StatusCode::NOT_FOUND
    );

    // Identités rattachées : voir, détacher (un autre compte ne peut pas détacher la sienne).
    let cid: CompteId = serde_json::from_value(json!(id)).unwrap();
    b.a.service
        .comptes
        .rattacher_identite(
            cid,
            this_account::TypeIdentite::Forge,
            "theo@forge",
            "forge:login",
        )
        .unwrap();
    let ids = b
        .admin_appel(
            Method::GET,
            &format!("/v1/admin/users/{id}/identities"),
            &a,
            None,
        )
        .await;
    assert_eq!(ids.json["linked_identities"][0]["subject"], "theo@forge");
    let autre = b
        .admin_appel(Method::GET, "/v1/admin/users?q=carla", &a, None)
        .await;
    let autre_id = autre.json["users"][0]["id"].as_str().unwrap();
    let r = b
        .admin_appel(
            Method::DELETE,
            &format!("/v1/admin/users/{autre_id}/identities/forge/theo@forge"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::NOT_FOUND, "{}", r.brut);
    let r = b
        .admin_appel(
            Method::DELETE,
            &format!("/v1/admin/users/{id}/identities/forge/theo@forge"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    let ids = b
        .admin_appel(
            Method::GET,
            &format!("/v1/admin/users/{id}/identities"),
            &a,
            None,
        )
        .await;
    assert!(ids.json["linked_identities"].as_array().unwrap().is_empty());
    // Détaché : le sujet redevient rattachable (à n'importe quel compte).
    b.a.service
        .comptes
        .rattacher_identite(
            serde_json::from_value(json!(autre_id)).unwrap(),
            this_account::TypeIdentite::Forge,
            "theo@forge",
            "forge:login",
        )
        .unwrap();

    // Appareils : voir et révoquer (les sessions de l'appareil tombent).
    let devs = b
        .admin_appel(
            Method::GET,
            &format!("/v1/admin/users/{id}/devices"),
            &a,
            None,
        )
        .await;
    let dev = devs.json["devices"][0]["id"].as_str().unwrap().to_string();
    assert!(devs.json["devices"][0]["revoked_at"].is_null());
    let r = b
        .admin_appel(
            Method::DELETE,
            &format!("/v1/admin/users/{id}/devices/{dev}"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    let devs = b
        .admin_appel(
            Method::GET,
            &format!("/v1/admin/users/{id}/devices"),
            &a,
            None,
        )
        .await;
    assert!(!devs.json["devices"][0]["revoked_at"].is_null());
    // Un appareil d'un autre compte n'est pas révocable par ce chemin.
    let r = b
        .admin_appel(
            Method::DELETE,
            &format!("/v1/admin/users/{autre_id}/devices/{dev}"),
            &a,
            None,
        )
        .await;
    assert_eq!(r.statut, StatusCode::NOT_FOUND, "{}", r.brut);
    // Catalogue des droits.
    let cat = b
        .admin_appel(Method::GET, "/v1/admin/rights", &a, None)
        .await;
    let forge = cat.json["services"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["service"] == "forge")
        .unwrap();
    assert_eq!(forge["reserved"], true);
}

/// L'amorçage CLI : le binaire accorde `account.admin` à un compte existant, serveur arrêté
/// (le store est à verrou exclusif), puis le serveur le voit.
#[tokio::test]
async fn amorcage_du_premier_admin_par_la_ligne_de_commande() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let id;
    {
        let b = banc(dir.path());
        let s = b.inscrire("premier@exemple.fr", "premier", 1).await;
        id = id_de(&s);
        // Pas encore admin : l'API le refuse.
        assert_eq!(
            b.admin_appel(Method::GET, "/v1/admin/users", &acces(&s), None)
                .await
                .statut,
            StatusCode::FORBIDDEN
        );
    } // serveur arrêté : le verrou est relâché.
    let config = dir.path().join("account-server.yaml");
    std::fs::write(
        &config,
        "data_dir: .\npepper_file: secrets/pepper.hex\nsigning_key_file: secrets/k.pem\npublic_key_file: secrets/k.pub.pem\n",
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_this-account-server");
    let lancer = |args: &[&str]| {
        let s = Command::new(bin).args(args).output().unwrap();
        (
            s.status.success(),
            String::from_utf8_lossy(&s.stdout).to_string(),
            String::from_utf8_lossy(&s.stderr).to_string(),
        )
    };
    let c = config.to_str().unwrap();

    // Un pseudo inconnu est refusé : la commande ne crée aucun compte.
    let (ok, _, err) = lancer(&["admin", "grant", c, "--pseudo", "fantome"]);
    assert!(!ok && err.contains("aucun compte"), "{err}");
    // Un droit hors catalogue aussi.
    let (ok, _, _) = lancer(&[
        "admin",
        "grant",
        c,
        "--pseudo",
        "premier",
        "--right",
        "root.tout",
    ]);
    assert!(!ok);
    // Le pseudo est normalisé (`@Premier`).
    let (ok, out, err) = lancer(&["admin", "grant", c, "--pseudo", "@Premier"]);
    assert!(ok, "{err}");
    assert!(
        out.contains("account.admin") && out.contains("accordé"),
        "{out}"
    );
    // Idempotent.
    let (ok, out, _) = lancer(&["admin", "grant", c, "--pseudo", "premier"]);
    assert!(ok && out.contains("déjà le cas"), "{out}");
    let (ok, out, _) = lancer(&["admin", "rights", c, "--pseudo", "premier"]);
    assert!(ok && out.contains("account.admin"), "{out}");

    // Le serveur redémarre : le compte est admin, et le geste est audité.
    let b = banc(dir.path());
    assert!(b.a.service.droits.est_admin(id));
    let e = b
        .audit()
        .into_iter()
        .find(|e| e.action == "cli.droit.accorde")
        .expect("audit du geste CLI");
    assert_eq!(e.compte, Some(id));
    assert_eq!(e.details["par"], "cli");
    assert_eq!(e.details["avant"], json!(["account.membre"]));
    assert_eq!(
        e.details["apres"],
        json!(["account.admin", "account.membre"])
    );
    // Reconnexion : le jeton porte le rôle, l'API admin s'ouvre.
    let v = b.verify("premier@exemple.fr", 1).await;
    assert_eq!(claims(&acces(&v))["roles"], json!(["admin", "membre"]));
    assert_eq!(
        b.admin_appel(Method::GET, "/v1/admin/users", &acces(&v), None)
            .await
            .statut,
        StatusCode::OK
    );
    drop(b);

    // Retrait (dépannage).
    let (ok, out, err) = lancer(&["admin", "revoke", c, "--pseudo", "premier"]);
    assert!(ok && out.contains("retiré"), "{out} {err}");
    let b = banc(dir.path());
    assert!(!b.a.service.droits.est_admin(id));
}

/// La liste admin est triée par pseudo (id en départage) : même ordre à chaque requête,
/// pages jointives sans doublon ni trou, quelles que soient les valeurs aléatoires des ids.
#[tokio::test]
async fn la_liste_admin_est_deterministe_et_la_pagination_stable() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let a = acces(&admin);
    for (i, p) in ["zoe", "alice", "alain", "bruno", "carla", "dora"]
        .iter()
        .enumerate()
    {
        b.inscrire(&format!("{p}@exemple.fr"), p, 20 + i as u8)
            .await;
    }
    let pseudos = |l: &Lu| -> Vec<String> {
        l.json["users"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["username"].as_str().unwrap().to_string())
            .collect()
    };
    let attendu = ["alain", "alice", "bruno", "carla", "dora", "root", "zoe"];
    for _ in 0..5 {
        let tous = b
            .admin_appel(Method::GET, "/v1/admin/users", &a, None)
            .await;
        assert_eq!(pseudos(&tous), attendu);
        let mut recomposee = Vec::new();
        for offset in (0..7).step_by(3) {
            let page = b
                .admin_appel(
                    Method::GET,
                    &format!("/v1/admin/users?limit=3&offset={offset}"),
                    &a,
                    None,
                )
                .await;
            recomposee.extend(pseudos(&page));
        }
        assert_eq!(recomposee, attendu);
    }
}

// ── Les premiers administrateurs désignés par la configuration ──────────────────────────

fn jeton(l: &Lu) -> String {
    l.json["tokens"]["access_token"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn est_admin(b: &Banc, jeton: &str) -> StatusCode {
    b.appel(Method::GET, "/v1/admin/rights", Some(jeton), None)
        .await
        .statut
}

#[tokio::test]
async fn l_identifiant_liste_devient_admin_a_l_inscription_et_lui_seul() {
    let d = tempfile::tempdir().unwrap();
    // La casse saisie dans la configuration ne compte pas : l'identifiant est normalisé.
    let b = banc_avec(d.path(), &["Chef@Exemple.fr"]);
    let chef = b.inscrire("chef@exemple.fr", "chef", 1).await;
    let autre = b.inscrire("autre@exemple.fr", "autre", 2).await;
    assert_eq!(est_admin(&b, &jeton(&chef)).await, StatusCode::OK);
    assert_eq!(est_admin(&b, &jeton(&autre)).await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn un_compte_deja_inscrit_est_nomme_au_redemarrage() {
    let d = tempfile::tempdir().unwrap();
    let avant = {
        let b = banc(d.path());
        let chef = b.inscrire("chef@exemple.fr", "chef", 1).await;
        assert_eq!(est_admin(&b, &jeton(&chef)).await, StatusCode::FORBIDDEN);
        jeton(&chef)
    };
    let b = banc_avec(d.path(), &["chef@exemple.fr"]);
    // Le rôle est relu à chaque requête : le jeton d'avant suffit.
    assert_eq!(est_admin(&b, &avant).await, StatusCode::OK);
}

// ── Conditions d'accès ─────────────────────────────────────────────────────────────────

const EMPREINTE_1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const EMPREINTE_2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

async fn publier(b: &Banc, admin: &str, corps: Value) -> Lu {
    b.admin_appel(Method::POST, "/v1/admin/conditions", admin, Some(corps))
        .await
}

#[tokio::test]
async fn sans_conditions_publiees_le_jeton_de_service_reste_delivre() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let m = b.inscrire("m@exemple.fr", "membre", 2).await;
    let r = jeton_de_service(&b, &acces(&m), "voix").await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert!(r.json.get("conditions_grace_until").is_none());
}

#[tokio::test]
async fn les_conditions_non_acceptees_refusent_puis_l_acceptation_ouvre() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let m = b.inscrire("m@exemple.fr", "membre", 2).await;
    let (a, jm) = (acces(&admin), acces(&m));

    // Un membre ne publie rien.
    let r = publier(&b, &jm, json!({"version": 1, "fingerprint": EMPREINTE_1})).await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);
    // Une empreinte qui n'est pas hexadécimale est refusée.
    let r = publier(&b, &a, json!({"version": 1, "fingerprint": "pas-un-hache"})).await;
    assert_eq!(r.statut, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.brut);

    let r = publier(&b, &a, json!({"version": 1, "fingerprint": EMPREINTE_1})).await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);

    let r = jeton_de_service(&b, &jm, "voix").await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN, "{}", r.brut);
    assert_eq!(r.json["error"]["code"], "account.conditions_non_acceptees");
    assert_eq!(r.json["version"], 1);

    // Un texte que la personne n'a pas vu (autre empreinte) ne s'accepte pas.
    let r = b
        .appel(
            Method::POST,
            "/v1/me/conditions/accept",
            Some(&jm),
            Some(json!({"version": 1, "fingerprint": EMPREINTE_2})),
        )
        .await;
    assert_eq!(r.statut, StatusCode::NOT_FOUND, "{}", r.brut);
    assert_eq!(
        jeton_de_service(&b, &jm, "voix").await.statut,
        StatusCode::FORBIDDEN
    );

    let r = b
        .appel(
            Method::POST,
            "/v1/me/conditions/accept",
            Some(&jm),
            Some(json!({"version": 1, "fingerprint": EMPREINTE_1})),
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    // Idempotent.
    let r = b
        .appel(
            Method::POST,
            "/v1/me/conditions/accept",
            Some(&jm),
            Some(json!({"version": 1, "fingerprint": EMPREINTE_1})),
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    let r = jeton_de_service(&b, &jm, "voix").await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);

    // La connexion elle-même n'est jamais bloquée : on doit pouvoir se connecter pour accepter.
    let moi = b
        .appel(Method::GET, "/v1/me/conditions", Some(&jm), None)
        .await;
    assert_eq!(moi.statut, StatusCode::OK, "{}", moi.brut);
    assert_eq!(moi.json["conditions"][0]["accepted"], true);

    let actions: Vec<String> = b.audit().into_iter().map(|e| e.action).collect();
    for attendu in [
        "conditions.publication",
        "jeton.refuse_conditions",
        "conditions.acceptation",
    ] {
        assert!(actions.iter().any(|a| a == attendu), "{attendu} absent");
    }
}

#[tokio::test]
async fn une_nouvelle_version_laisse_une_grace_puis_refuse_et_une_version_est_immuable() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let m = b.inscrire("m@exemple.fr", "membre", 2).await;
    let (a, jm) = (acces(&admin), acces(&m));
    publier(&b, &a, json!({"version": 1, "fingerprint": EMPREINTE_1})).await;
    b.appel(
        Method::POST,
        "/v1/me/conditions/accept",
        Some(&jm),
        Some(json!({"version": 1, "fingerprint": EMPREINTE_1})),
    )
    .await;

    let r = publier(
        &b,
        &a,
        json!({"version": 2, "fingerprint": EMPREINTE_2, "grace_secs": 3600}),
    )
    .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    // Republier le même numéro (même avec un autre texte) est refusé : une version est immuable.
    let r = publier(&b, &a, json!({"version": 2, "fingerprint": EMPREINTE_1})).await;
    assert_eq!(r.statut, StatusCode::PRECONDITION_FAILED, "{}", r.brut);
    assert_eq!(r.json["error"]["code"], "account.conditions_deja_publiees");
    // Pendant la grâce : accès ouvert, et la réponse le dit.
    let r = jeton_de_service(&b, &jm, "voix").await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert!(r.json["conditions_grace_until"].is_i64());
    // Après la grâce : refusé, sur la version 2.
    b.horloge.avancer_ms(3_601_000);
    let r = jeton_de_service(&b, &jm, "voix").await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN, "{}", r.brut);
    assert_eq!(r.json["version"], 2);
}

#[tokio::test]
async fn un_service_payant_exige_un_abonnement_actif_et_l_admin_le_pose_a_la_main() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc_complet(dir.path(), &[], &["voix"]);
    let admin = b.admin("root@exemple.fr", "root", 1).await;
    let m = b.inscrire("m@exemple.fr", "membre", 2).await;
    let (a, jm, id) = (acces(&admin), acces(&m), id_de(&m));

    let r = jeton_de_service(&b, &jm, "voix").await;
    assert_eq!(r.statut, StatusCode::PAYMENT_REQUIRED, "{}", r.brut);
    assert_eq!(r.json["error"]["code"], "account.abonnement_requis");
    // Un service gratuit reste ouvert.
    assert_eq!(
        jeton_de_service(&b, &jm, "atrium").await.statut,
        StatusCode::OK
    );

    let r = b
        .admin_appel(
            Method::PUT,
            &format!("/v1/admin/users/{id}/subscriptions/voix"),
            &jm,
            Some(json!({"state": "actif"})),
        )
        .await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);
    let r = b
        .admin_appel(
            Method::PUT,
            &format!("/v1/admin/users/{id}/subscriptions/voix"),
            &a,
            Some(json!({"state": "actif"})),
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(
        jeton_de_service(&b, &jm, "voix").await.statut,
        StatusCode::OK
    );

    // Impayé : refusé de nouveau.
    b.admin_appel(
        Method::PUT,
        &format!("/v1/admin/users/{id}/subscriptions/voix"),
        &a,
        Some(json!({"state": "impaye"})),
    )
    .await;
    assert_eq!(
        jeton_de_service(&b, &jm, "voix").await.statut,
        StatusCode::PAYMENT_REQUIRED
    );
    assert!(b.audit().iter().any(|e| e.action == "abonnement.pose"));
}

#[tokio::test]
async fn les_consentements_sont_refuses_par_defaut_et_ne_conditionnent_pas_l_acces() {
    let dir = tempfile::tempdir().unwrap();
    let b = banc(dir.path());
    let m = b.inscrire("m@exemple.fr", "membre", 2).await;
    let jm = acces(&m);

    let r = b
        .appel(Method::GET, "/v1/me/conditions", Some(&jm), None)
        .await;
    let consents = r.json["consents"].as_array().unwrap();
    assert_eq!(consents.len(), 3);
    assert!(consents.iter().all(|c| c["granted"] == false));

    // Refuser n'ôte pas l'accès.
    let r = b
        .appel(
            Method::PUT,
            "/v1/me/consents/analyse_usage",
            Some(&jm),
            Some(json!({"granted": false})),
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.brut);
    assert_eq!(
        jeton_de_service(&b, &jm, "voix").await.statut,
        StatusCode::OK
    );
    let r = b
        .appel(
            Method::PUT,
            "/v1/me/consents/analyse_usage",
            Some(&jm),
            Some(json!({"granted": true})),
        )
        .await;
    assert_eq!(r.json["granted"], true);
    let r = b
        .appel(Method::GET, "/v1/me/conditions", Some(&jm), None)
        .await;
    assert_eq!(r.json["consents"][0]["granted"], true);
    // Une finalité inconnue est refusée.
    let r = b
        .appel(
            Method::PUT,
            "/v1/me/consents/revente",
            Some(&jm),
            Some(json!({"granted": true})),
        )
        .await;
    assert_eq!(r.statut, StatusCode::NOT_FOUND);
}
