//! Le profil d'un compte : réglages portés par le compte et partagés par ses appareils.
//!
//! Schéma **versionné** (`version`), deux sections typées :
//! - `voix` : profils par locuteur (repris de `atelier/src/voix_profils.rs`, `ProfilVoix`),
//!   délais d'écoute (`atelier/src/voix_delais.rs`), lecture automatique, URL du service ;
//! - `forge` : URL, empreinte de la clé serveur épinglée, préférences de build.
//!
//! **Aucun secret** : ni jeton, ni mot de passe, ni session, ni email. Les jetons de
//! service sont émis à la demande par le STS (aud=voix, aud=forge) et restent au trousseau
//! de la coquille. Le schéma refuse tout champ inconnu, et un champ au nom de secret est
//! refusé avec [`Erreur::ProfilContientSecret`]. Restent par appareil, hors profil :
//! empreintes vocales et choix du micro.

use crate::{Erreur, Resultat};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// La version courante du schéma.
pub const VERSION_SCHEMA: u32 = 1;

/// Fragments de noms de champ qui désignent un secret : refusés partout dans le profil.
const NOMS_SECRETS: [&str; 11] = [
    "jeton",
    "token",
    "secret",
    "password",
    "mot_de_passe",
    "motdepasse",
    "session",
    "bearer",
    "cookie",
    "api_key",
    "credential",
];

// --- Voix (repris de voix_profils.rs / voix_delais.rs) ----------------------------------

pub const LOCUTEUR_AGENT: &str = "agent";
pub const LANGUE_DEFAUT: &str = "fr-FR";
pub const VITESSE_MIN: f32 = 0.5;
pub const VITESSE_MAX: f32 = 2.0;
pub const HAUTEUR_MIN: f32 = 0.0;
pub const HAUTEUR_MAX: f32 = 2.0;
pub const FIN_DE_PHRASE_MIN_MS: u32 = 500;
pub const FIN_DE_PHRASE_MAX_MS: u32 = 3_000;
pub const FIN_DE_PHRASE_DEFAUT_MS: u32 = 2_000;

fn langue_defaut() -> String {
    LANGUE_DEFAUT.to_string()
}

fn un() -> f32 {
    1.0
}

fn fin_defaut() -> u32 {
    FIN_DE_PHRASE_DEFAUT_MS
}

/// Comment un locuteur parle (`ProfilVoix` de l'Atelier, mêmes noms et mêmes défauts).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilVoix {
    /// La voix choisie (`SpeechSynthesisVoice.voiceURI`). `None` : attribution automatique.
    #[serde(default)]
    pub voice_uri: Option<String>,
    #[serde(default = "langue_defaut")]
    pub lang: String,
    #[serde(default = "un")]
    pub rate: f32,
    #[serde(default = "un")]
    pub pitch: f32,
    #[serde(default)]
    pub expression: String,
    /// Le registre demandé au service (`calme`, `chuchote`…). `None` : le registre par
    /// défaut du service. Un registre qui n'est pas un identifiant court est retiré par
    /// [`ProfilVoix::borne`], jamais deviné (même règle que l'Atelier).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registre: Option<String>,
}

impl Default for ProfilVoix {
    fn default() -> Self {
        Self {
            voice_uri: None,
            lang: langue_defaut(),
            rate: 1.0,
            pitch: 1.0,
            expression: String::new(),
            registre: None,
        }
    }
}

/// Un registre : un identifiant court en minuscules (lettres, `_`, `-`), jamais une phrase.
fn registre_valide(r: &str) -> bool {
    !r.is_empty()
        && r.len() <= REGISTRE_MAX_OCTETS
        && r.bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-')
}

/// Longueur maximale d'un registre, en octets.
pub const REGISTRE_MAX_OCTETS: usize = 32;

impl ProfilVoix {
    /// Ramène vitesse et hauteur dans leurs bornes ; une valeur non finie redevient 1.
    pub fn borne(mut self) -> Self {
        self.rate = borner(self.rate, VITESSE_MIN, VITESSE_MAX);
        self.pitch = borner(self.pitch, HAUTEUR_MIN, HAUTEUR_MAX);
        if self.lang.trim().is_empty() {
            self.lang = langue_defaut();
        }
        if self
            .voice_uri
            .as_deref()
            .is_some_and(|u| u.trim().is_empty())
        {
            self.voice_uri = None;
        }
        self.expression = self.expression.trim().chars().take(240).collect();
        self.registre = self
            .registre
            .take()
            .map(|r| r.trim().to_string())
            .filter(|r| registre_valide(r));
        self
    }
}

fn borner(valeur: f32, min: f32, max: f32) -> f32 {
    if valeur.is_finite() {
        valeur.clamp(min, max)
    } else {
        1.0_f32.clamp(min, max)
    }
}

/// Tous les profils de voix (`Profils` de l'Atelier).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilsVoix {
    #[serde(default)]
    pub defaut: ProfilVoix,
    /// Les profils réglés à la main, par identité de locuteur.
    #[serde(default)]
    pub locuteurs: BTreeMap<String, ProfilVoix>,
    /// Les locuteurs déjà entendus, dans l'ordre de leur première apparition.
    #[serde(default)]
    pub connus: Vec<String>,
}

/// L'arrêt de l'écoute après inactivité (`Inactivite` de l'Atelier).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Inactivite {
    S30,
    M1,
    #[default]
    M5,
    M15,
    Jamais,
}

impl Inactivite {
    /// Le délai en millisecondes ; `None` pour « jamais ».
    pub fn ms(self) -> Option<u64> {
        match self {
            Self::S30 => Some(30_000),
            Self::M1 => Some(60_000),
            Self::M5 => Some(300_000),
            Self::M15 => Some(900_000),
            Self::Jamais => None,
        }
    }
}

/// Les délais de l'écoute (`Delais` de l'Atelier).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delais {
    #[serde(default)]
    pub inactivite: Inactivite,
    /// Le silence total avant envoi, borné à `500..=3000` ms.
    #[serde(default = "fin_defaut")]
    pub fin_de_phrase_ms: u32,
}

impl Default for Delais {
    fn default() -> Self {
        Self {
            inactivite: Inactivite::default(),
            fin_de_phrase_ms: FIN_DE_PHRASE_DEFAUT_MS,
        }
    }
}

/// Section `voix` du profil.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionVoix {
    #[serde(default)]
    pub profils: ProfilsVoix,
    #[serde(default)]
    pub delais: Delais,
    #[serde(default)]
    pub lecture_auto: bool,
    /// L'adresse du service voix (http/https, sans identifiants ni paramètres).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_service: Option<String>,
}

// --- Forge ---------------------------------------------------------------------------

/// Section `forge` du profil. La session forge n'y est pas : le jeton aud=forge vient du
/// STS. L'email non plus : il est un identifiant du compte, pas un réglage.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionForge {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Empreinte de la clé serveur épinglée (hexadécimal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empreinte_cle_serveur: Option<String>,
    /// Préférences de build, libres mais jamais secrètes (nom de clé contrôlé).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preferences_build: BTreeMap<String, String>,
}

// --- Profil --------------------------------------------------------------------------

/// Le profil d'un compte.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profil {
    pub version: u32,
    #[serde(default)]
    pub voix: SectionVoix,
    #[serde(default)]
    pub forge: SectionForge,
}

impl Default for Profil {
    fn default() -> Self {
        Self {
            version: VERSION_SCHEMA,
            voix: SectionVoix::default(),
            forge: SectionForge::default(),
        }
    }
}

impl Profil {
    /// Lit un profil sérialisé : contrôle des secrets, migration vers [`VERSION_SCHEMA`],
    /// lecture typée stricte, puis [`Profil::normaliser`].
    pub fn depuis_json(json: &str) -> Resultat<Self> {
        let valeur: Value =
            serde_json::from_str(json).map_err(|e| Erreur::ProfilIllisible(e.to_string()))?;
        Self::depuis_valeur(valeur)
    }

    pub fn depuis_valeur(valeur: Value) -> Resultat<Self> {
        refuser_secrets(&valeur)?;
        let valeur = migrer(valeur)?;
        let profil: Profil =
            serde_json::from_value(valeur).map_err(|e| Erreur::ProfilIllisible(e.to_string()))?;
        profil.normaliser()
    }

    pub fn vers_json(&self) -> String {
        serde_json::to_string(self).expect("un profil se sérialise toujours")
    }

    /// Borne les réglages voix et valide les URL. Refuse un profil d'une autre version.
    pub fn normaliser(mut self) -> Resultat<Self> {
        if self.version != VERSION_SCHEMA {
            return Err(Erreur::ProfilVersionInconnue(self.version));
        }
        let v = &mut self.voix;
        v.profils.defaut = v.profils.defaut.clone().borne();
        for p in v.profils.locuteurs.values_mut() {
            *p = p.clone().borne();
        }
        v.delais.fin_de_phrase_ms = v
            .delais
            .fin_de_phrase_ms
            .clamp(FIN_DE_PHRASE_MIN_MS, FIN_DE_PHRASE_MAX_MS);
        v.url_service = valider_url(v.url_service.take())?;
        self.forge.url = valider_url(self.forge.url.take())?;
        if let Some(e) = &self.forge.empreinte_cle_serveur
            && (e.is_empty() || !e.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(Erreur::ProfilIllisible(
                "empreinte de clé non hexadécimale".into(),
            ));
        }
        for cle in self.forge.preferences_build.keys() {
            if ressemble_a_un_secret(cle) {
                return Err(Erreur::ProfilContientSecret(cle.clone()));
            }
        }
        Ok(self)
    }
}

/// Migration de schéma : chaque version connue est amenée à la suivante, jusqu'à la
/// courante. Seule la v1 existe aujourd'hui ; une version future est refusée (un client
/// ancien ne réécrit jamais un profil qu'il ne comprend pas).
fn migrer(valeur: Value) -> Resultat<Value> {
    let version = valeur
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| Erreur::ProfilIllisible("version absente".into()))?;
    let version = u32::try_from(version).map_err(|_| Erreur::ProfilVersionInconnue(u32::MAX))?;
    match version {
        VERSION_SCHEMA => Ok(valeur),
        autre => Err(Erreur::ProfilVersionInconnue(autre)),
    }
}

fn ressemble_a_un_secret(nom: &str) -> bool {
    let n = nom.to_ascii_lowercase().replace('-', "_");
    NOMS_SECRETS.iter().any(|s| n.contains(s))
}

/// Parcourt les noms de champ des objets (sauf les clés de `locuteurs`, qui sont des
/// identités de locuteur, pas des champs).
fn refuser_secrets(valeur: &Value) -> Resultat<()> {
    fn visiter(v: &Value, sous_locuteurs: bool) -> Resultat<()> {
        match v {
            Value::Object(m) => {
                for (k, enfant) in m {
                    if !sous_locuteurs && ressemble_a_un_secret(k) {
                        return Err(Erreur::ProfilContientSecret(k.clone()));
                    }
                    visiter(enfant, k == "locuteurs")?;
                }
                Ok(())
            }
            Value::Array(a) => a.iter().try_for_each(|e| visiter(e, false)),
            _ => Ok(()),
        }
    }
    visiter(valeur, false)
}

/// Une URL de service : `http://` ou `https://`, hôte non vide, sans identifiants
/// (`user:pass@`), sans paramètres ni fragment (un jeton s'y glisserait). Vide = absente.
fn valider_url(url: Option<String>) -> Resultat<Option<String>> {
    let Some(url) = url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()) else {
        return Ok(None);
    };
    let reste = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| Erreur::ProfilIllisible("URL non http(s)".into()))?;
    let hote = reste.split('/').next().unwrap_or("");
    if hote.is_empty() || hote.contains('@') {
        return Err(Erreur::ProfilContientSecret("url".into()));
    }
    if url.contains('?') || url.contains('#') || url.chars().any(char::is_whitespace) {
        return Err(Erreur::ProfilContientSecret("url".into()));
    }
    Ok(Some(url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aller_retour_et_version() {
        let mut p = Profil::default();
        p.voix.profils.locuteurs.insert(
            LOCUTEUR_AGENT.into(),
            ProfilVoix {
                rate: 1.4,
                ..ProfilVoix::default()
            },
        );
        p.voix.delais.inactivite = Inactivite::M15;
        p.voix.lecture_auto = true;
        p.voix.url_service = Some("https://voix.oneway.cloud".into());
        p.forge.url = Some("https://forge.example".into());
        p.forge.empreinte_cle_serveur = Some("ab12cd".into());
        p.forge
            .preferences_build
            .insert("cible".into(), "aarch64-apple-ios".into());
        let relu = Profil::depuis_json(&p.vers_json()).unwrap();
        assert_eq!(relu, p);
        assert_eq!(relu.version, VERSION_SCHEMA);
    }

    #[test]
    fn champs_voix_compatibles_avec_l_atelier() {
        // Le JSON rangé par voix_profils.rs / voix_delais.rs se lit tel quel dans la section.
        let voix = json!({
            "profils": {
                "defaut": {"voice_uri": null, "lang": "fr-FR", "rate": 1.0, "pitch": 1.0, "expression": ""},
                "locuteurs": {"token": {"lang": "en-US", "rate": 9.0}},
                "connus": ["token", "agent"]
            },
            "delais": {"inactivite": "jamais", "fin_de_phrase_ms": 100}
        });
        let p = Profil::depuis_valeur(json!({"version": 1, "voix": voix})).unwrap();
        // Un locuteur nommé « token » n'est pas un champ secret ; ses valeurs sont bornées.
        assert_eq!(p.voix.profils.locuteurs["token"].rate, VITESSE_MAX);
        assert_eq!(p.voix.delais.fin_de_phrase_ms, FIN_DE_PHRASE_MIN_MS);
        assert_eq!(p.voix.delais.inactivite.ms(), None);
    }

    #[test]
    fn le_registre_de_l_atelier_passe_le_schema() {
        // Le `ProfilVoix` de l'Atelier porte `registre` : le schéma strict doit l'accepter,
        // sinon la synchro du profil refuserait tout réglage fait avec un registre.
        let voix = json!({
            "profils": {
                "defaut": {"lang": "fr-FR", "rate": 1.0, "pitch": 1.0, "expression": "", "registre": "chuchote"},
                "locuteurs": {
                    "agent": {"lang": "fr-FR", "rate": 1.0, "pitch": 1.0, "expression": "", "registre": "Pas Un Registre !"}
                },
                "connus": ["agent"]
            }
        });
        let p = Profil::depuis_valeur(json!({"version": 1, "voix": voix})).unwrap();
        assert_eq!(p.voix.profils.defaut.registre.as_deref(), Some("chuchote"));
        // Un registre qui n'est pas un identifiant court est retiré, pas deviné.
        assert_eq!(p.voix.profils.locuteurs["agent"].registre, None);
        // Un registre absent reste absent à l'écriture (pas de `"registre": null`).
        let relu = Profil::depuis_json(&p.vers_json()).unwrap();
        assert_eq!(relu, p);
        assert!(
            !serde_json::to_string(&Profil::default())
                .unwrap()
                .contains("registre")
        );
    }

    #[test]
    fn aucun_jeton_dans_le_profil() {
        for v in [
            json!({"version": 1, "voix": {"jeton": "x"}}),
            json!({"version": 1, "forge": {"session_token": "x"}}),
            json!({"version": 1, "access_token": "x"}),
            json!({"version": 1, "forge": {"preferences_build": {"api_key": "x"}}}),
        ] {
            assert!(
                matches!(
                    Profil::depuis_valeur(v.clone()),
                    Err(Erreur::ProfilContientSecret(_))
                ),
                "{v}"
            );
        }
        for url in [
            "https://moi:pass@voix.example",
            "https://voix.example/?token=abc",
        ] {
            let v = json!({"version": 1, "voix": {"url_service": url}});
            assert!(matches!(
                Profil::depuis_valeur(v),
                Err(Erreur::ProfilContientSecret(_))
            ));
        }
    }

    #[test]
    fn champ_inconnu_et_version_refuses() {
        assert!(matches!(
            Profil::depuis_valeur(json!({"version": 1, "forge": {"email": "a@b.fr"}})),
            Err(Erreur::ProfilIllisible(_))
        ));
        assert_eq!(
            Profil::depuis_valeur(json!({"version": 2})),
            Err(Erreur::ProfilVersionInconnue(2))
        );
        assert!(matches!(
            Profil::depuis_valeur(json!({"voix": {}})),
            Err(Erreur::ProfilIllisible(_))
        ));
        assert!(matches!(
            Profil::depuis_valeur(json!({"version": 1, "voix": {"url_service": "ftp://x"}})),
            Err(Erreur::ProfilIllisible(_))
        ));
    }
}
