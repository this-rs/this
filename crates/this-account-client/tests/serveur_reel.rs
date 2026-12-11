//! Le client contre un VRAI `this-account-server` lancé dans le processus de test, sur un
//! port local : routeur du framework, STS Ed25519, store obrain sur disque.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::Request;
use axum::middleware::Next;
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
use ed25519_dalek::pkcs8::{EncodePrivateKey, EncodePublicKey};
use serde_json::{Value, json};
use this_account::annuaire::ServiceConfigure;
use this_account::droits::Droit;
use this_account::store::{StoreAppareils, StoreComptes};
use this_account::{Annuaire, CleAppareil, IdentifiantNormalise, Plateforme};
use this_account_client::{
    AttenteMemoire, ClientCompte, ConfigClient, ErreurCompte, EtapeParcours, EtatCompte, Horloge,
    SessionMemoire, StockageAttente, StockageSession,
};
use this_account_server::canal::ConsoleCodes;
use this_account_server::limite::Regles;
use this_account_server::store_obrain::StoreObrain;
use this_account_server::{HorlogeServeur, Parametres, Reglages, Service, assembler, canal_simule};
use tokio::task::JoinHandle;
use tracing_subscriber::fmt::MakeWriter;

const ISSUER: &str = "this-account-test";

// ── Le banc : un vrai serveur ─────────────────────────────────────────────────────────

struct Serveur {
    url: String,
    console: ConsoleCodes,
    service: Arc<Service>,
    refreshs: Arc<AtomicUsize>,
    tache: JoinHandle<()>,
    _dossier: tempfile::TempDir,
}

impl Drop for Serveur {
    fn drop(&mut self) {
        self.tache.abort();
    }
}

async fn serveur() -> Serveur {
    serveur_avec(Annuaire::default()).await
}

async fn serveur_avec(annuaire: Annuaire) -> Serveur {
    serveur_complet(annuaire, HorlogeServeur::systeme()).await
}

/// L'heure système, avancée du nombre de secondes que le test choisit.
#[derive(Clone, Default)]
struct HorlogeAvancee(Arc<AtomicI64>);

impl this_account::Horloge for HorlogeAvancee {
    fn maintenant(&self) -> this_account::Instant {
        let decalage = self.0.load(Ordering::SeqCst) * 1000;
        this_account::Instant(chrono::Utc::now().timestamp_millis() + decalage)
    }
}

async fn serveur_complet(annuaire: Annuaire, horloge: HorlogeServeur) -> Serveur {
    let _ = journal();
    let dossier = tempfile::tempdir().unwrap();
    let k = SigningKey::from_bytes(&[7u8; 32]);
    let (canal, console) = canal_simule();
    let a = assembler(Parametres {
        store: StoreObrain::ouvrir(&dossier.path().join("comptes.obrain")).unwrap(),
        poivre: vec![9u8; 32],
        cle_privee_pem: k.to_pkcs8_pem(LineEnding::LF).unwrap().to_string(),
        cle_publique_pem: k.verifying_key().to_public_key_pem(LineEnding::LF).unwrap(),
        issuer: ISSUER.into(),
        access_ttl_secs: 900,
        refresh_ttl_secs: 3600,
        canal,
        horloge,
        regles: Regles {
            renvoi_ms: 0,
            ..Regles::default()
        },
        reglages: Reglages::default(),
        age_minimal: None,
        annuaire,
    })
    .unwrap();
    let refreshs = Arc::new(AtomicUsize::new(0));
    let compteur = refreshs.clone();
    let router = a.router.clone().layer(axum::middleware::from_fn(
        move |req: Request, next: Next| {
            let compteur = compteur.clone();
            async move {
                if req.uri().path() == "/auth/refresh" {
                    compteur.fetch_add(1, Ordering::SeqCst);
                }
                next.run(req).await
            }
        },
    ));
    let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", ecoute.local_addr().unwrap());
    let tache = tokio::spawn(async move {
        axum::serve(
            ecoute,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Serveur {
        url,
        console,
        service: a.service,
        refreshs,
        tache,
        _dossier: dossier,
    }
}

/// Une URL où personne n'écoute.
async fn url_morte() -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    drop(l);
    url
}

// ── Le client de test ─────────────────────────────────────────────────────────────────

struct HorlogeTest(AtomicI64);

impl HorlogeTest {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(chrono::Utc::now().timestamp_millis())))
    }
    fn avancer_s(&self, s: i64) {
        self.0.fetch_add(s * 1000, Ordering::SeqCst);
    }
}

impl Horloge for HorlogeTest {
    fn maintenant_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Une session mémoire dont le test garde une poignée (pour la lire ou l'abîmer).
#[derive(Clone, Default)]
struct Partage(Arc<SessionMemoire>);

impl StockageSession for Partage {
    fn lire(&self) -> Result<Option<Vec<u8>>, this_account_client::ErreurStockage> {
        self.0.lire()
    }
    fn ecrire(&self, o: &[u8]) -> Result<(), this_account_client::ErreurStockage> {
        self.0.ecrire(o)
    }
    fn effacer(&self) -> Result<(), this_account_client::ErreurStockage> {
        self.0.effacer()
    }
}

impl Partage {
    fn champ(&self, nom: &str) -> String {
        let o = self.lire().unwrap().expect("session");
        let v: Value = serde_json::from_slice(&o).unwrap();
        v[nom].as_str().unwrap().to_string()
    }
    /// Remplace le jeton d'accès par une valeur que le serveur refusera (401).
    fn abimer_acces(&self) {
        let o = self.lire().unwrap().expect("session");
        let mut v: Value = serde_json::from_slice(&o).unwrap();
        v["access_token"] = json!("abime.abime.abime");
        self.ecrire(&serde_json::to_vec(&v).unwrap()).unwrap();
    }
}

/// La file hors ligne partagée entre deux clients : même appareil, « redémarrage » simulé.
#[derive(Clone, Default)]
struct PartageAttente(Arc<AttenteMemoire>);

impl StockageAttente for PartageAttente {
    fn lire(&self) -> Result<Option<Vec<u8>>, this_account_client::ErreurStockage> {
        self.0.lire()
    }
    fn ecrire(&self, o: &[u8]) -> Result<(), this_account_client::ErreurStockage> {
        self.0.ecrire(o)
    }
    fn effacer(&self) -> Result<(), this_account_client::ErreurStockage> {
        self.0.effacer()
    }
}

struct Appareil {
    cle: [u8; 32],
    stockage: Partage,
    horloge: Arc<HorlogeTest>,
}

impl Appareil {
    fn new(graine: u8) -> Self {
        Self {
            cle: SigningKey::from_bytes(&[graine; 32])
                .verifying_key()
                .to_bytes(),
            stockage: Partage::default(),
            horloge: HorlogeTest::new(),
        }
    }

    fn client(&self, url: &str) -> ClientCompte {
        ClientCompte::avec_horloge(
            ConfigClient::new(url, self.cle, "Mac de test", Plateforme::Macos),
            Box::new(self.stockage.clone()),
            self.horloge.clone(),
        )
        .unwrap()
    }
}

/// Inscription complète d'un nouveau compte.
async fn inscrire(c: &ClientCompte, s: &Serveur, email: &str, pseudo: &str) -> EtatCompte {
    let e = c.demarrer(email, None).await.unwrap();
    assert!(matches!(e.parcours, EtapeParcours::CodeEnvoye { .. }));
    let code = code(s, email);
    let e = c.verifier(&code).await.unwrap();
    assert_eq!(e.parcours, EtapeParcours::InscriptionRequise);
    assert!(!e.connecte);
    c.inscrire(pseudo, None).await.unwrap()
}

/// Connexion d'un compte existant.
async fn connecter(c: &ClientCompte, s: &Serveur, email: &str) -> EtatCompte {
    c.demarrer(email, None).await.unwrap();
    c.verifier(&code(s, email)).await.unwrap()
}

fn code(s: &Serveur, email: &str) -> String {
    s.console
        .dernier_code(&IdentifiantNormalise::email(email).unwrap())
        .expect("code émis")
        .code
}

// ── Les tests ─────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn l_appareil_enregistre_porte_la_cle_fournie_par_l_appelant() {
    let s = serveur().await;
    let a = Appareil::new(21);
    let c = a.client(&s.url);
    let e = inscrire(&c, &s, "alice@exemple.fr", "alice").await;
    assert!(e.connecte);
    assert_eq!(e.pseudo.as_deref(), Some("alice"));

    let cle_hex = hex::encode(a.cle);
    assert_eq!(e.appareils.len(), 1);
    assert_eq!(e.appareils[0].cle_publique, cle_hex);
    assert!(e.appareils[0].courant);
    // Et c'est bien cette clé que le serveur a gardée, sous l'id dérivé de la clé.
    let cle = CleAppareil::depuis_octets(a.cle).unwrap();
    let stocke = s
        .service
        .comptes
        .store()
        .appareil(&cle.appareil_id())
        .unwrap()
        .expect("appareil connu du serveur");
    assert_eq!(stocke.cle.hex(), cle_hex);
    assert_eq!(
        a.stockage.champ("appareil_id"),
        cle.appareil_id().to_string()
    );
}

#[tokio::test]
async fn reconnexion_sur_un_second_appareil_retrouve_le_meme_compte() {
    let s = serveur().await;
    let mac = Appareil::new(31);
    inscrire(&mac.client(&s.url), &s, "bob@exemple.fr", "bob").await;

    let iphone = Appareil::new(32);
    let c = ClientCompte::new(
        ConfigClient::new(&s.url, iphone.cle, "iPhone", Plateforme::Ios),
        Box::new(iphone.stockage.clone()),
    )
    .unwrap();
    let e = connecter(&c, &s, "bob@exemple.fr").await;
    assert!(e.connecte);
    assert_eq!(e.pseudo.as_deref(), Some("bob"));
    assert_eq!(e.appareils.len(), 2);
}

#[tokio::test]
async fn acces_expire_le_refresh_est_transparent() {
    let s = serveur().await;
    let a = Appareil::new(41);
    let c = a.client(&s.url);
    inscrire(&c, &s, "carole@exemple.fr", "carole").await;
    let avant = a.stockage.champ("access_token");
    assert_eq!(s.refreshs.load(Ordering::SeqCst), 0);

    // Le jeton d'accès expire (16 min plus tard, TTL serveur 15 min).
    a.horloge.avancer_s(16 * 60);
    let moi = c
        .moi()
        .await
        .expect("l'appel réussit sans que l'appelant le sache");
    assert_eq!(moi["account"]["username"], "carole");
    assert_eq!(
        s.refreshs.load(Ordering::SeqCst),
        1,
        "un refresh, avant l'appel"
    );
    assert_ne!(a.stockage.champ("access_token"), avant);
}

#[tokio::test]
async fn un_401_declenche_un_refresh_puis_rejoue_la_requete() {
    let s = serveur().await;
    let a = Appareil::new(51);
    let c = a.client(&s.url);
    inscrire(&c, &s, "denis@exemple.fr", "denis").await;

    a.stockage.abimer_acces();
    let moi = c.moi().await.expect("401 → refresh → rejeu");
    assert_eq!(moi["account"]["username"], "denis");
    assert_eq!(s.refreshs.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn des_401_concurrents_ne_font_qu_un_seul_refresh() {
    let s = serveur().await;
    let a = Appareil::new(61);
    let c = Arc::new(a.client(&s.url));
    inscrire(&c, &s, "eve@exemple.fr", "eve").await;

    a.stockage.abimer_acces();
    let mut taches = Vec::new();
    for _ in 0..12 {
        let c = c.clone();
        taches.push(tokio::spawn(async move { c.moi().await }));
    }
    for t in taches {
        let r = t.await.unwrap();
        assert!(r.is_ok(), "chaque appel réussit : {r:?}");
    }
    // Un refresh rejoué aurait révoqué la famille : un seul passage est la preuve.
    assert_eq!(s.refreshs.load(Ordering::SeqCst), 1);
    // Et la session est toujours bonne.
    assert!(c.moi().await.is_ok());
    assert!(c.etat_local().unwrap().connecte);
}

#[tokio::test]
async fn refresh_revoque_etat_deconnecte_propre() {
    let s = serveur().await;
    let a = Appareil::new(71);
    let c = a.client(&s.url);
    inscrire(&c, &s, "fred@exemple.fr", "fred").await;
    c.profil_lire().await.unwrap();

    // Le serveur révoque les sessions de l'appareil (famille de refresh).
    let compte = s
        .service
        .comptes
        .store()
        .appareil(&CleAppareil::depuis_octets(a.cle).unwrap().appareil_id())
        .unwrap()
        .unwrap()
        .compte;
    let id = CleAppareil::depuis_octets(a.cle).unwrap().appareil_id();
    s.service.emetteur.revoquer_appareil(compte, &id).unwrap();

    a.horloge.avancer_s(16 * 60);
    let e = c.valider_au_premier_plan().await;
    assert!(!e.connecte);
    assert_eq!(e.pseudo, None);
    assert!(e.appareils.is_empty());
    assert_eq!(e.profil, None, "rien du compte ne reste en mémoire");
    assert!(a.stockage.lire().unwrap().is_none(), "session effacée");
    // Un appel suivant dit « non connecté », sans réseau ni panique.
    assert!(matches!(c.moi().await, Err(ErreurCompte::NonConnecte)));
}

#[tokio::test]
async fn refresh_revoque_sur_401_meme_resultat() {
    let s = serveur().await;
    let a = Appareil::new(72);
    let c = a.client(&s.url);
    inscrire(&c, &s, "gina@exemple.fr", "gina").await;
    let id = CleAppareil::depuis_octets(a.cle).unwrap().appareil_id();
    let compte = s
        .service
        .comptes
        .store()
        .appareil(&id)
        .unwrap()
        .unwrap()
        .compte;
    s.service.emetteur.revoquer_appareil(compte, &id).unwrap();

    a.stockage.abimer_acces();
    assert!(matches!(c.moi().await, Err(ErreurCompte::SessionRevoquee)));
    assert!(!c.etat_local().unwrap().connecte);
    assert!(a.stockage.lire().unwrap().is_none());
}

#[tokio::test]
async fn serveur_injoignable_la_session_est_conservee() {
    let s = serveur().await;
    let a = Appareil::new(81);
    let c = a.client(&s.url);
    inscrire(&c, &s, "hugo@exemple.fr", "hugo").await;
    let avant = a.stockage.lire().unwrap().unwrap();

    // Même appareil, même trousseau, mais le serveur ne répond plus.
    let morte = a.client(&url_morte().await);
    a.horloge.avancer_s(16 * 60); // le refresh serait nécessaire
    let e = morte.valider_au_premier_plan().await;
    assert!(e.connecte, "injoignable ≠ déconnecté");
    assert_eq!(e.pseudo.as_deref(), Some("hugo"));
    assert!(e.hors_ligne);
    assert_eq!(
        a.stockage.lire().unwrap().unwrap(),
        avant,
        "session intacte"
    );
    assert!(matches!(
        morte.moi().await,
        Err(ErreurCompte::Injoignable(_))
    ));

    // Le serveur revient (autre client, même session) : tout reprend.
    let e = c.valider_au_premier_plan().await;
    assert!(e.connecte && !e.hors_ligne);
}

#[tokio::test]
async fn la_deconnexion_revoque_cote_serveur_puis_efface_tout() {
    let s = serveur().await;
    let a = Appareil::new(91);
    let c = a.client(&s.url);
    inscrire(&c, &s, "iris@exemple.fr", "iris").await;
    c.profil_lire().await.unwrap();
    let refresh = a.stockage.champ("refresh_token");

    let e = c.deconnecter().await;
    assert!(!e.connecte && e.profil.is_none() && e.appareils.is_empty());
    assert!(a.stockage.lire().unwrap().is_none());

    // Le refresh de l'appareil est mort côté serveur, pas seulement oublié ici.
    let rep = reqwest::Client::new()
        .post(format!("{}/auth/refresh", s.url))
        .json(&json!({ "refresh_token": refresh }))
        .send()
        .await
        .unwrap();
    assert_eq!(rep.status(), 401);
}

#[tokio::test]
async fn la_deconnexion_hors_ligne_efface_quand_meme_l_etat_local() {
    let s = serveur().await;
    let a = Appareil::new(92);
    inscrire(&a.client(&s.url), &s, "jean@exemple.fr", "jean").await;
    let morte = a.client(&url_morte().await);
    let e = morte.deconnecter().await;
    assert!(!e.connecte);
    assert!(a.stockage.lire().unwrap().is_none());
}

#[tokio::test]
async fn jeton_de_service_pour_la_coquille_et_audience_refusee() {
    let s = serveur().await;
    let a = Appareil::new(101);
    let c = a.client(&s.url);
    inscrire(&c, &s, "kim@exemple.fr", "kim").await;

    let j = c.jeton_service("voix").await.unwrap();
    assert_eq!(j.audience, "voix");
    assert!(j.en_tete_authorization().starts_with("Bearer ey"));
    // Le jeton « voix » n'est pas celui de la session « account ».
    assert_ne!(j.valeur(), a.stockage.champ("access_token"));
    // Mis en cache : pas de seconde émission tant qu'il est valide.
    let j2 = c.jeton_service("voix").await.unwrap();
    assert_eq!(j.valeur(), j2.valeur());
    c.invalider_jeton_service(&j);
    let nouveau = c.jeton_service("voix").await.unwrap();
    assert!(
        j.valeur() != nouveau.valeur(),
        "une nouvelle émission est attendue"
    );
    c.invalider_jeton_service(&j);
    let toujours_nouveau = c.jeton_service("voix").await.unwrap();
    assert!(
        nouveau.valeur() == toujours_nouveau.valeur(),
        "un ancien refus ne purge pas le nouveau jeton"
    );
    // Audience non prise en charge : erreur du serveur, session intacte.
    let e = c.jeton_service("forge").await.unwrap_err();
    assert!(
        matches!(e, ErreurCompte::Serveur { statut: 422, .. }),
        "{e:?}"
    );
    assert!(c.etat_local().unwrap().connecte);
}

#[tokio::test]
async fn profil_ecriture_optimiste_et_conflit() {
    let s = serveur().await;
    let a = Appareil::new(111);
    let c = a.client(&s.url);
    inscrire(&c, &s, "lea@exemple.fr", "lea").await;

    let e = c.profil_lire().await.unwrap();
    assert!(e.connecte);
    let mut profil = e
        .profil
        .clone()
        .unwrap_or_else(|| serde_json::to_value(this_account::Profil::default()).unwrap());
    profil["voix"]["lecture_auto"] = json!(true);
    let e = c.profil_ecrire(profil, None).await.unwrap();
    assert_eq!(e.profil.as_ref().unwrap()["voix"]["lecture_auto"], true);
    let revision = e.profil_revision.expect("révision après écriture");
    // Une écriture sur une révision périmée est refusée, sans rien écraser.
    let mut autre = e.profil.clone().unwrap();
    autre["voix"]["lecture_auto"] = json!(false);
    let conflit = c.profil_ecrire(autre, Some(revision + 5)).await;
    let Err(ErreurCompte::Serveur { statut, code, .. }) = conflit else {
        panic!("conflit attendu : {conflit:?}");
    };
    assert_eq!(statut, 409);
    assert_eq!(code, "account.conflit_version");
    assert_eq!(
        c.profil_lire().await.unwrap().profil.unwrap()["voix"]["lecture_auto"],
        true
    );
}

#[tokio::test]
async fn pseudo_pris_et_disponibilite() {
    let s = serveur().await;
    let a = Appareil::new(121);
    let c = a.client(&s.url);
    assert!(c.pseudo_disponible("marc").await.unwrap());
    inscrire(&c, &s, "marc@exemple.fr", "marc").await;
    assert!(!c.pseudo_disponible("Marc").await.unwrap());
}

#[tokio::test]
async fn code_incorrect_rend_une_erreur_de_page_sans_secret() {
    let s = serveur().await;
    let a = Appareil::new(131);
    let c = a.client(&s.url);
    c.demarrer("nina@exemple.fr", None).await.unwrap();
    let vrai = code(&s, "nina@exemple.fr");
    let faux = if vrai == "000000" { "111111" } else { "000000" };
    let e = c.verifier(faux).await.unwrap_err().pour_la_page();
    assert_eq!(e.code, "account.code_incorrect");
    assert_eq!(e.essais_restants, Some(4));
}

// ── Aucun jeton ne sort ───────────────────────────────────────────────────────────────

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Capture {
        self.clone()
    }
}

/// Le journal global du binaire de test, installé une seule fois.
fn journal() -> Capture {
    static J: std::sync::OnceLock<Capture> = std::sync::OnceLock::new();
    J.get_or_init(|| {
        let c = Capture::default();
        tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_writer(c.clone())
                .with_ansi(false)
                .finish(),
        )
        .expect("un seul abonné global dans ce binaire");
        c
    })
    .clone()
}

#[tokio::test]
async fn aucun_jeton_dans_l_etat_les_erreurs_ni_les_logs() {
    // Tout ce que le processus journalise (client, serveur, hyper, reqwest) au niveau TRACE,
    // pour TOUS les tests de ce binaire : le journal est global (voir `journal()`).
    let capture = journal();

    let s = serveur().await;
    let a = Appareil::new(141);
    let c = a.client(&s.url);

    let vus = std::cell::RefCell::new(Vec::<String>::new());
    let noter = |e: &EtatCompte| vus.borrow_mut().push(serde_json::to_string(e).unwrap());

    c.demarrer("omar@exemple.fr", None).await.unwrap();
    noter(&c.etat_local().unwrap());
    let ticket_vu = {
        let e = c.verifier(&code(&s, "omar@exemple.fr")).await.unwrap();
        noter(&e);
        e
    };
    assert_eq!(ticket_vu.parcours, EtapeParcours::InscriptionRequise);
    let e = c.inscrire("omar", None).await.unwrap();
    noter(&e);
    noter(&c.profil_lire().await.unwrap());
    c.appareils().await.unwrap();
    noter(&c.etat_local().unwrap());
    a.horloge.avancer_s(16 * 60);
    noter(&c.valider_au_premier_plan().await);
    let service = c.jeton_service("atrium").await.unwrap();
    // Les erreurs montrées à la page.
    let err = c.jeton_service("forge").await.unwrap_err().pour_la_page();
    vus.borrow_mut().push(serde_json::to_string(&err).unwrap());

    // Les secrets réellement en jeu.
    let secrets = [
        a.stockage.champ("access_token"),
        a.stockage.champ("refresh_token"),
        service.valeur().to_string(),
    ];
    c.moi().await.unwrap();
    noter(&c.etat_local().unwrap());
    // Un second appareil se connecte aussi, puis le premier se déconnecte.
    noter(&c.deconnecter().await);

    let journal = String::from_utf8_lossy(&capture.0.lock().unwrap()).to_string();
    assert!(
        journal.len() > 500,
        "journal trop court ({})",
        journal.len()
    );
    for secret in &secrets {
        assert!(secret.len() > 20);
        for vu in vus.borrow().iter() {
            assert!(!vu.contains(secret.as_str()), "jeton dans {vu}");
        }
        assert!(
            !journal.contains(secret.as_str()),
            "un jeton apparaît dans les logs"
        );
        // Ni le Debug du jeton de service.
        assert!(!format!("{service:?}").contains(secret.as_str()));
    }
    // La charge utile d'un JWT (parties 1 et 2) ne doit pas non plus fuiter seule.
    for secret in &secrets {
        if let Some(charge) = secret.split('.').nth(1) {
            assert!(!journal.contains(charge), "charge de JWT dans les logs");
        }
    }
    // Les champs de l'état de la page : liste fermée.
    let e: Value = serde_json::from_str(&vus.borrow()[0]).unwrap();
    let mut cles: Vec<_> = e.as_object().unwrap().keys().cloned().collect();
    cles.sort();
    assert_eq!(
        cles,
        [
            "appareils",
            "connecte",
            "hors_ligne",
            "identifiants",
            "identites",
            "parcours",
            "profil",
            "profil_conflit",
            "profil_revision",
            "pseudo"
        ]
    );
}

#[tokio::test]
async fn l_ecran_compte_lit_les_identifiants_et_revoque_un_autre_appareil() {
    let s = serveur().await;
    let mac = Appareil::new(61);
    let cm = mac.client(&s.url);
    inscrire(&cm, &s, "claire@exemple.fr", "claire").await;
    let iphone = Appareil::new(62);
    let ci = iphone.client(&s.url);
    connecter(&ci, &s, "claire@exemple.fr").await;

    cm.moi().await.unwrap();
    let e = cm.etat_local().unwrap();
    assert_eq!(e.identifiants.len(), 1);
    assert_eq!(e.identifiants[0].kind, "email");
    assert_eq!(e.identifiants[0].valeur, "claire@exemple.fr");
    assert!(e.identites.is_empty());

    // Le Mac révoque l'iPhone : la session de l'iPhone meurt, le Mac reste connecté.
    let appareils = cm.appareils().await.unwrap();
    let autre = appareils.iter().find(|a| !a.courant).unwrap().id.clone();
    let e = cm.revoquer_appareil(&autre).await.unwrap();
    assert!(e.connecte);
    assert!(
        e.appareils
            .iter()
            .any(|a| a.id == autre && a.revoque_le.is_some())
    );
    iphone.horloge.avancer_s(3600);
    assert!(matches!(
        ci.moi().await,
        Err(ErreurCompte::SessionRevoquee) | Err(ErreurCompte::Serveur { .. })
    ));

    // Révoquer l'appareil courant = se déconnecter.
    let courant = cm
        .appareils()
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.courant)
        .unwrap()
        .id;
    let e = cm.revoquer_appareil(&courant).await.unwrap();
    assert!(!e.connecte);
}

#[tokio::test]
async fn renvoyer_puis_abandonner_le_parcours() {
    let s = serveur().await;
    let a = Appareil::new(63);
    let c = a.client(&s.url);
    assert!(matches!(c.renvoyer().await, Err(ErreurCompte::Parcours(_))));
    c.demarrer("dora@exemple.fr", None).await.unwrap();
    let premier = code(&s, "dora@exemple.fr");
    let e = c.renvoyer().await.unwrap();
    assert!(matches!(e.parcours, EtapeParcours::CodeEnvoye { .. }));
    // Le nouveau code remplace l'ancien.
    let second = code(&s, "dora@exemple.fr");
    let _ = premier;
    let e = c.abandonner_parcours().unwrap();
    assert_eq!(e.parcours, EtapeParcours::Aucune);
    assert!(matches!(
        c.verifier(&second).await,
        Err(ErreurCompte::Parcours(_))
    ));
}

// ── La file hors ligne du profil ──────────────────────────────────────────────────────

fn profil_avec(lecture_auto: bool) -> Value {
    let mut p = serde_json::to_value(this_account::Profil::default()).unwrap();
    p["voix"]["lecture_auto"] = json!(lecture_auto);
    p
}

#[tokio::test]
async fn modification_hors_ligne_mise_en_file_puis_rejouee_au_retour() {
    let s = serveur().await;
    let a = Appareil::new(131);
    let c = a.client(&s.url);
    inscrire(&c, &s, "ines@exemple.fr", "ines").await;

    // Hors réseau : la modification est gardée, pas perdue, et la page le sait.
    let file = PartageAttente::default();
    let hors = a
        .client(&url_morte().await)
        .avec_attente(Box::new(file.clone()));
    let e = hors.profil_ecrire(profil_avec(true), None).await.unwrap();
    assert!(e.hors_ligne && e.connecte);
    assert_eq!(
        e.profil_attente.as_ref().unwrap()["voix"]["lecture_auto"],
        true
    );
    assert!(!e.profil_conflit);

    // Le retour du réseau (autre client, même session et même file) : elle part.
    let retour = a.client(&s.url).avec_attente(Box::new(file.clone()));
    let e = retour.valider_au_premier_plan().await;
    assert!(e.profil_attente.is_none(), "file vidée après envoi");
    assert_eq!(e.profil.as_ref().unwrap()["voix"]["lecture_auto"], true);
    assert!(file.lire().unwrap().is_none());
}

#[tokio::test]
async fn conflit_hors_ligne_ne_ranger_rien_et_se_tranche() {
    let s = serveur().await;
    let a = Appareil::new(141);
    let c = a.client(&s.url);
    inscrire(&c, &s, "jules@exemple.fr", "jules").await;
    // Le serveur a déjà un profil (révision connue).
    c.profil_ecrire(profil_avec(true), None).await.unwrap();

    // Hors ligne et sans cache : la modification part sans révision de base.
    let file = PartageAttente::default();
    let hors = a
        .client(&url_morte().await)
        .avec_attente(Box::new(file.clone()));
    hors.profil_ecrire(profil_avec(false), None).await.unwrap();

    // Au retour, le serveur refuse (version plus récente) : rien n'est écrasé.
    let retour = a.client(&s.url).avec_attente(Box::new(file.clone()));
    let e = retour.valider_au_premier_plan().await;
    assert!(e.profil_conflit, "conflit signalé");
    assert_eq!(
        e.profil_attente.as_ref().unwrap()["voix"]["lecture_auto"],
        false
    );
    assert_eq!(
        retour.profil_lire().await.unwrap().profil.unwrap()["voix"]["lecture_auto"],
        true,
        "le serveur n'a pas été écrasé"
    );

    // Une nouvelle écriture ne contourne pas le conflit.
    let refus = retour.profil_ecrire(profil_avec(false), None).await;
    assert!(matches!(
        refus,
        Err(ErreurCompte::Serveur { statut: 409, .. })
    ));

    // Garder la modification de la personne : elle se réécrit sur la version actuelle.
    let e = retour.resoudre_conflit(true).await.unwrap();
    assert!(e.profil_attente.is_none() && !e.profil_conflit);
    assert_eq!(e.profil.unwrap()["voix"]["lecture_auto"], false);
    assert!(file.lire().unwrap().is_none());
}

#[tokio::test]
async fn conflit_abandonne_garde_le_serveur() {
    let s = serveur().await;
    let a = Appareil::new(151);
    let c = a.client(&s.url);
    inscrire(&c, &s, "kim@exemple.fr", "kim").await;
    c.profil_ecrire(profil_avec(true), None).await.unwrap();

    let file = PartageAttente::default();
    a.client(&url_morte().await)
        .avec_attente(Box::new(file.clone()))
        .profil_ecrire(profil_avec(false), None)
        .await
        .unwrap();
    let retour = a.client(&s.url).avec_attente(Box::new(file.clone()));
    retour.valider_au_premier_plan().await;

    let e = retour.resoudre_conflit(false).await.unwrap();
    assert!(e.profil_attente.is_none() && !e.profil_conflit);
    assert_eq!(e.profil.unwrap()["voix"]["lecture_auto"], true);
    // Sans conflit à trancher, la décision n'a pas de sens : erreur nommée, pas de silence.
    assert!(matches!(
        retour.resoudre_conflit(true).await,
        Err(ErreurCompte::Attente(_))
    ));
}

#[tokio::test]
async fn l_annuaire_fait_l_aller_retour() {
    let annuaire = Annuaire::try_from(vec![ServiceConfigure {
        id: "llm".into(),
        url: "https://llm.exemple.fr/v1".into(),
        audience: None,
        default_model: Some("modele-1".into()),
    }])
    .unwrap();
    let s = serveur_avec(annuaire).await;
    let a = Appareil::new(77);
    let c = a.client(&s.url);
    assert!(matches!(
        c.services().await.unwrap_err(),
        ErreurCompte::NonConnecte
    ));
    inscrire(&c, &s, "lea@exemple.fr", "lea").await;
    assert!(c.services().await.unwrap().is_empty());

    let compte = s
        .service
        .comptes
        .store()
        .compte_par_pseudo("lea")
        .unwrap()
        .expect("compte");
    s.service
        .droits
        .accorder(compte.id, &Droit::lire("llm.utiliser").unwrap())
        .unwrap();
    // Jeton d'accès périmé : l'annuaire se lit après rafraîchissement, comme les autres.
    a.horloge.avancer_s(16 * 60);
    let services = c.services().await.unwrap();
    assert_eq!(s.refreshs.load(Ordering::SeqCst), 1);
    assert_eq!(services.len(), 1);
    assert_eq!(services[0].service, "llm");
    assert_eq!(services[0].url, "https://llm.exemple.fr/v1");
    assert_eq!(services[0].modele_defaut.as_deref(), Some("modele-1"));
    let jeton = c.jeton_service(&services[0].audience).await.unwrap();
    assert_eq!(jeton.audience, "llm");
}

// ── Administration ────────────────────────────────────────────────────────────────────

/// Accorde `account.admin` au compte de cet appareil (ce que fait la CLI du serveur).
fn promouvoir(s: &Serveur, a: &Appareil) {
    let id = this_account::CompteId(a.stockage.champ("compte_id").parse().unwrap());
    s.service.droits.accorder(id, &Droit::admin()).unwrap();
}

#[tokio::test]
async fn l_admin_voit_les_comptes_accorde_et_retire_un_droit() {
    let s = serveur().await;
    let mac = Appareil::new(71);
    let admin = mac.client(&s.url);
    inscrire(&admin, &s, "chef@exemple.fr", "chef").await;
    let autre = Appareil::new(72);
    inscrire(&autre.client(&s.url), &s, "invite@exemple.fr", "invite").await;

    // Sans le rôle : refusé, et la session reste ouverte.
    let e = admin.admin_comptes("", 0, 50).await.unwrap_err();
    assert!(
        matches!(&e, ErreurCompte::Serveur { statut: 403, .. }),
        "{e}"
    );
    assert!(admin.etat_local().unwrap().connecte);

    promouvoir(&s, &mac);
    let page = admin.admin_comptes("invite", 0, 50).await.unwrap();
    assert_eq!(page["total"], 1);
    let id = page["users"][0]["id"].as_str().unwrap().to_string();

    let r = admin
        .admin_droit_accorder(&id, "llm.utiliser")
        .await
        .unwrap();
    assert_eq!(r["changed"], true);
    let fiche = admin.admin_compte(&id).await.unwrap();
    let droits = fiche["account"]["rights"].as_array().unwrap().clone();
    assert!(droits.contains(&json!("llm.utiliser")), "{droits:?}");
    assert_eq!(fiche["devices"].as_array().unwrap().len(), 1);

    let r = admin
        .admin_droit_retirer(&id, "llm.utiliser")
        .await
        .unwrap();
    assert_eq!(r["changed"], true);

    // Le journal porte les deux gestes, le plus récent d'abord.
    let j = admin.admin_journal(Some(&id), 0, 50).await.unwrap();
    assert_eq!(j["entries"][0]["action"], "admin.droit.retire");

    let cat = admin.admin_catalogue().await.unwrap();
    assert!(cat["services"].as_array().unwrap().len() >= 4);
    let inv = admin
        .admin_invitation_creer(&["voix.utiliser".into()], Some(3600), Some("famille"))
        .await
        .unwrap();
    assert!(inv["secret"].as_str().unwrap().starts_with("inv_"));
    let liste = admin.admin_invitations().await.unwrap();
    assert_eq!(liste["invitations"].as_array().unwrap().len(), 1);
    let id_inv = inv["invitation"]["id"].as_str().unwrap();
    admin.admin_invitation_expirer(id_inv).await.unwrap();
}

#[tokio::test]
async fn verification_trop_ancienne_redemande_un_code_sans_deconnecter() {
    let horloge = HorlogeAvancee::default();
    let s = serveur_complet(
        Annuaire::default(),
        HorlogeServeur::injectee(Arc::new(horloge.clone())),
    )
    .await;
    let mac = Appareil::new(73);
    let admin = mac.client(&s.url);
    inscrire(&admin, &s, "chef2@exemple.fr", "chef2").await;
    promouvoir(&s, &mac);
    let autre = Appareil::new(74);
    inscrire(&autre.client(&s.url), &s, "cible@exemple.fr", "cible").await;
    let id = autre.stockage.champ("compte_id");

    horloge.0.store(11 * 60, Ordering::SeqCst);
    let e = admin.admin_suspendre(&id).await.unwrap_err();
    assert!(
        matches!(&e, ErreurCompte::Serveur { code, .. } if code == "account.reauth_requise"),
        "{e}"
    );
    assert!(
        admin.etat_local().unwrap().connecte,
        "la session reste ouverte"
    );
    assert_eq!(s.refreshs.load(Ordering::SeqCst), 0);

    connecter(&admin, &s, "chef2@exemple.fr").await;
    admin.admin_suspendre(&id).await.expect("code frais");
}
