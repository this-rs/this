//! L'**annuaire des services** du compte : où une app trouve la voix, le LLM, la forge…
//!
//! L'app n'a aucune configuration locale : à la connexion, le service de comptes lui remet
//! les adresses des services auxquels CET utilisateur a droit. L'annuaire est réglé par
//! l'opérateur du serveur, jamais par l'utilisateur, et ne porte aucun secret.
//!
//! Le droit exigé découle de l'**audience** du jeton à demander ([`droit_requis`]) : il n'est
//! pas réglable, on ne peut donc pas ouvrir la forge sans `forge.build` par une erreur de
//! configuration. Une audience sans droit connu est refusée (fermé par défaut).
//!
//! La règle des adresses ([`valider_url`]) est la même au chargement (serveur) et à la
//! réception (client).

use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};

use crate::droits::Droit;

/// Les audiences qu'une entrée peut désigner, avec le rôle qui y donne droit.
const ACCES: &[(&str, &str)] = &[
    ("voix", "utiliser"),
    ("llm", "utiliser"),
    ("forge", "build"),
    ("atrium", "relais"),
];

/// Le droit exigé pour voir un service dont les jetons portent cette audience (`None` : aucune
/// entrée d'annuaire ne peut la désigner).
pub fn droit_requis(audience: &str) -> Option<Droit> {
    ACCES
        .iter()
        .find(|(a, _)| *a == audience)
        .and_then(|(a, r)| Droit::new(a, r).ok())
}

/// Ce qui cloche dans l'annuaire. Aucun message ne recopie l'adresse : une adresse fautive
/// peut contenir un mot de passe, qui finirait dans un journal.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErreurAnnuaire {
    #[error("adresse refusée : {0}")]
    Url(&'static str),
    #[error("identifiant de service invalide (1 à 32 caractères a-z, 0-9, _, -)")]
    Identifiant,
    #[error("service `{0}` déclaré deux fois")]
    Doublon(String),
    #[error("service `{0}` : audience inconnue, ou différente du service qu'il nomme")]
    Audience(String),
    #[error("service `{0}` : modèle par défaut vide")]
    ModeleVide(String),
    #[error("service `{service}` : adresse refusée : {raison}")]
    UrlDe {
        service: String,
        raison: &'static str,
    },
}

/// Valide l'adresse d'un service : `https://` partout, `http://` SEULEMENT vers la machine
/// elle-même (`localhost`, `127.0.0.1`, `[::1]`), ni identifiants, ni requête, ni fragment.
/// Rend l'adresse sans `/` final.
///
/// Liste blanche stricte : tout ce qui pourrait être lu différemment par un autre analyseur
/// d'URL (espace, `\`, `%` dans l'hôte, non-ASCII) est refusé.
pub fn valider_url(url: &str) -> Result<String, ErreurAnnuaire> {
    let refus = |raison| Err(ErreurAnnuaire::Url(raison));
    if !url.bytes().all(|o| o.is_ascii_graphic() && o != b'\\') {
        return refus("caractère interdit");
    }
    if url.contains('?') || url.contains('#') {
        return refus("paramètres et fragment interdits");
    }
    let Some((schema, reste)) = url.split_once("://") else {
        return refus("schéma absent");
    };
    let autorite = reste.split('/').next().unwrap_or_default();
    if autorite.contains('@') {
        return refus("identifiants interdits");
    }
    let (hote, port, boucle_v6) = if let Some(v6) = autorite.strip_prefix('[') {
        let Some((adresse, suite)) = v6.split_once(']') else {
            return refus("hôte invalide");
        };
        let Ok(ip) = adresse.parse::<Ipv6Addr>() else {
            return refus("hôte invalide");
        };
        let port = match suite.strip_prefix(':') {
            Some(p) => Some(p),
            None if suite.is_empty() => None,
            None => return refus("hôte invalide"),
        };
        (adresse, port, ip.is_loopback())
    } else {
        let (hote, port) = match autorite.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (autorite, None),
        };
        let admis = |o: u8| o.is_ascii_alphanumeric() || o == b'.' || o == b'-';
        if hote.is_empty() || hote.starts_with(['.', '-']) || !hote.bytes().all(admis) {
            return refus("hôte absent ou invalide");
        }
        (hote, port, false)
    };
    if let Some(p) = port
        && !(p.bytes().all(|o| o.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0))
    {
        return refus("port invalide");
    }
    let locale = boucle_v6 || hote.eq_ignore_ascii_case("localhost") || hote == "127.0.0.1";
    match schema.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if locale => {}
        "http" => return refus("http:// n'est admis que vers cette machine (localhost)"),
        _ => return refus("schéma non admis"),
    }
    Ok(url.trim_end_matches('/').to_string())
}

/// Une entrée de l'annuaire, telle que l'app la reçoit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntreeAnnuaire {
    /// Identifiant du service : `voix`, `llm`, `forge`…
    #[serde(rename = "id")]
    pub service: String,
    pub url: String,
    /// L'audience du jeton à demander (`POST /v1/me/service-token`).
    pub audience: String,
    /// Le modèle proposé par défaut (service LLM).
    #[serde(
        rename = "default_model",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub modele_defaut: Option<String>,
}

/// Une entrée telle que l'opérateur l'écrit.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConfigure {
    pub id: String,
    pub url: String,
    /// Par défaut : l'identifiant du service.
    #[serde(default)]
    pub audience: Option<String>,
    #[serde(default)]
    pub default_model: Option<String>,
}

/// L'annuaire validé de l'opérateur. Vide par défaut.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<ServiceConfigure>")]
pub struct Annuaire(Vec<EntreeAnnuaire>);

impl TryFrom<Vec<ServiceConfigure>> for Annuaire {
    type Error = ErreurAnnuaire;

    fn try_from(configures: Vec<ServiceConfigure>) -> Result<Self, ErreurAnnuaire> {
        let mut entrees: Vec<EntreeAnnuaire> = Vec::with_capacity(configures.len());
        for s in configures {
            let admis =
                |o: u8| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'_' || o == b'-';
            if s.id.is_empty() || s.id.len() > 32 || !s.id.bytes().all(admis) {
                return Err(ErreurAnnuaire::Identifiant);
            }
            if entrees.iter().any(|e| e.service == s.id) {
                return Err(ErreurAnnuaire::Doublon(s.id));
            }
            let audience = s.audience.unwrap_or_else(|| s.id.clone());
            // Un identifiant qui nomme un service (`forge`) porte forcément son audience, donc
            // son droit : `forge` avec l'audience `voix` ouvrirait la forge aux droits voix.
            if droit_requis(&audience).is_none()
                || (droit_requis(&s.id).is_some() && s.id != audience)
            {
                return Err(ErreurAnnuaire::Audience(s.id));
            }
            if s.default_model
                .as_deref()
                .is_some_and(|m| m.trim().is_empty())
            {
                return Err(ErreurAnnuaire::ModeleVide(s.id));
            }
            let url = match valider_url(&s.url) {
                Ok(u) => u,
                Err(ErreurAnnuaire::Url(raison)) => {
                    return Err(ErreurAnnuaire::UrlDe {
                        service: s.id,
                        raison,
                    });
                }
                Err(e) => return Err(e),
            };
            entrees.push(EntreeAnnuaire {
                service: s.id,
                url,
                audience,
                modele_defaut: s.default_model,
            });
        }
        Ok(Self(entrees))
    }
}

impl Annuaire {
    /// Les entrées auxquelles ces droits donnent accès, dans l'ordre de la configuration.
    pub fn pour(&self, droits: &[Droit]) -> Vec<&EntreeAnnuaire> {
        self.0
            .iter()
            .filter(|e| droit_requis(&e.audience).is_some_and(|d| droits.contains(&d)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configure(id: &str, url: &str, audience: Option<&str>) -> ServiceConfigure {
        ServiceConfigure {
            id: id.into(),
            url: url.into(),
            audience: audience.map(Into::into),
            default_model: None,
        }
    }

    #[test]
    fn adresses_admises_et_refusees() {
        for (saisie, rendue) in [
            ("https://voix.exemple.fr/", "https://voix.exemple.fr"),
            (
                "https://llm.exemple.fr:8443/v1",
                "https://llm.exemple.fr:8443/v1",
            ),
            ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("http://localhost/v1/", "http://localhost/v1"),
            ("http://[::1]:9", "http://[::1]:9"),
        ] {
            assert_eq!(valider_url(saisie).as_deref(), Ok(rendue), "{saisie}");
        }
        for refusee in [
            "http://voix.exemple.fr",
            "http://192.168.1.10:8787",
            "http://127.0.0.1.nip.io",
            "http://localhost.exemple.fr",
            "http://127.0.0.1\\@exemple.fr",
            "http://127.0.0.1:80@exemple.fr",
            "http://[::2]",
            "http://[::1]exemple.fr",
            "https://u:p@voix.exemple.fr",
            "https://voix.exemple.fr/?cle=1",
            "https://voix.exemple.fr/#x",
            "https://voix.exemple.fr:0",
            "https://voix.exemple.fr:abc",
            "https://voix exemple.fr",
            " https://voix.exemple.fr",
            "https://vo%69x.exemple.fr",
            "https://vöix.exemple.fr",
            "ftp://127.0.0.1",
            "voix.exemple.fr",
            "https://",
            "https:///chemin",
            "",
        ] {
            assert!(
                matches!(valider_url(refusee), Err(ErreurAnnuaire::Url(_))),
                "{refusee}"
            );
        }
    }

    #[test]
    fn chargement_refuse_l_incoherent() {
        let refus = |entrees: Vec<ServiceConfigure>| Annuaire::try_from(entrees).unwrap_err();
        let url = "https://s.exemple.fr";
        assert_eq!(
            refus(vec![configure("Voix", url, None)]),
            ErreurAnnuaire::Identifiant
        );
        assert_eq!(
            refus(vec![
                configure("voix", url, None),
                configure("voix", url, None)
            ]),
            ErreurAnnuaire::Doublon("voix".into())
        );
        // Audience du compte, audience inconnue, ou forge ouverte par un autre droit.
        for (id, audience) in [
            ("autre", Some("account")),
            ("autre", None),
            ("forge", Some("voix")),
        ] {
            assert_eq!(
                refus(vec![configure(id, url, audience)]),
                ErreurAnnuaire::Audience(id.into())
            );
        }
        let e = refus(vec![configure("llm", "https://u:secret@s.fr", None)]);
        assert!(matches!(e, ErreurAnnuaire::UrlDe { .. }), "{e:?}");
        assert!(!e.to_string().contains("secret"));
        let mut vide = configure("llm", url, None);
        vide.default_model = Some("  ".into());
        assert_eq!(refus(vec![vide]), ErreurAnnuaire::ModeleVide("llm".into()));
    }

    #[test]
    fn filtrage_par_droit() {
        let annuaire = Annuaire::try_from(vec![
            configure("voix", "https://v.exemple.fr", None),
            configure("llm", "https://l.exemple.fr", None),
            configure("forge", "https://f.exemple.fr", None),
            configure("voix-secours", "https://v2.exemple.fr", Some("voix")),
        ])
        .unwrap();
        let ids = |droits: &[&str]| -> Vec<String> {
            let droits: Vec<Droit> = droits.iter().map(|d| Droit::lire(d).unwrap()).collect();
            annuaire
                .pour(&droits)
                .iter()
                .map(|e| e.service.clone())
                .collect()
        };
        assert!(ids(&[]).is_empty());
        assert!(ids(&["account.admin", "account.membre", "voix.cloner"]).is_empty());
        assert_eq!(ids(&["voix.utiliser"]), ["voix", "voix-secours"]);
        assert_eq!(ids(&["llm.utiliser"]), ["llm"]);
        assert_eq!(ids(&["forge.build"]), ["forge"]);
        assert!(Annuaire::default().pour(&[Droit::membre()]).is_empty());
    }
}
