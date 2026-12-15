//! La configuration du serveur (YAML) et le chargement des secrets.
//!
//! Les secrets (poivre des codes, clé de signature) vivent dans des **fichiers hors dépôt**,
//! désignés par la configuration ; le serveur refuse de démarrer sans eux. Le sous-commande
//! `init-secrets` les génère.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use this_account::Annuaire;

/// Taille minimale du poivre, en octets.
pub const POIVRE_MIN_OCTETS: usize = 32;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigServeur {
    /// Adresse d'écoute.
    #[serde(default = "defaut_ecoute")]
    pub listen: String,
    /// Le store obrain des comptes (un répertoire, créé au besoin).
    pub data_dir: PathBuf,
    /// Fichier du poivre des codes de vérification (≥ 32 octets d'aléa). Hors dépôt.
    pub pepper_file: PathBuf,
    /// Clé privée Ed25519 de signature des jetons (PEM PKCS#8). Hors dépôt.
    pub signing_key_file: PathBuf,
    /// Clé publique correspondante (PEM).
    pub public_key_file: PathBuf,
    /// Émetteur (`iss`) des jetons.
    #[serde(default = "defaut_emetteur")]
    pub issuer: String,
    /// Canal de vérification. Seul `simulated` existe aujourd'hui.
    #[serde(default = "defaut_canal")]
    pub channel: String,
    /// Croire `X-Forwarded-For` (derrière Caddy). Faux par défaut : l'IP est celle de la
    /// socket.
    #[serde(default)]
    pub trust_forwarded_for: bool,
    #[serde(default = "defaut_acces")]
    pub access_ttl_secs: u64,
    #[serde(default = "defaut_refresh")]
    pub refresh_ttl_secs: u64,
    /// Indicatif utilisé quand un numéro est saisi sans `+` ni `country_code`. Aucun par
    /// défaut : jamais `+33` en dur.
    #[serde(default)]
    pub default_country_code: Option<u16>,
    /// Âge minimal d'inscription (la date de naissance devient alors obligatoire).
    #[serde(default)]
    pub minimum_age: Option<u8>,
    /// Les e-mails ou numéros (`+…`) des premiers administrateurs : le rôle leur est donné
    /// dès qu'ils ont prouvé cet identifiant. Vide par défaut.
    #[serde(default)]
    pub bootstrap_admins: Vec<String>,
    /// Les audiences de service qui exigent un abonnement actif. Vide par défaut : tout est
    /// gratuit tant qu'aucun paiement n'est branché.
    #[serde(default)]
    pub paid_services: Vec<String>,
    /// L'annuaire des services remis aux apps (`GET /v1/me/services`). Réglé par
    /// l'opérateur ; validé à la lecture (voir `this_account::annuaire`). Vide par défaut.
    #[serde(default)]
    pub services: Annuaire,
}

fn defaut_ecoute() -> String {
    "127.0.0.1:8787".into()
}
fn defaut_emetteur() -> String {
    "this-account".into()
}
fn defaut_canal() -> String {
    "simulated".into()
}
fn defaut_acces() -> u64 {
    900
}
fn defaut_refresh() -> u64 {
    30 * 24 * 3600
}

impl ConfigServeur {
    pub fn lire(chemin: &Path) -> Result<Self> {
        let texte = std::fs::read_to_string(chemin)
            .with_context(|| format!("lecture de {}", chemin.display()))?;
        let mut c: Self = this::descriptor::yaml::from_str(&texte)
            .map_err(|e| anyhow::anyhow!("configuration illisible ({}): {e}", chemin.display()))?;
        // Les chemins relatifs se lisent depuis le dossier de la configuration.
        let base = chemin.parent().unwrap_or_else(|| Path::new("."));
        for p in [
            &mut c.data_dir,
            &mut c.pepper_file,
            &mut c.signing_key_file,
            &mut c.public_key_file,
        ] {
            if p.is_relative() {
                *p = base.join(&*p);
            }
        }
        Ok(c)
    }
}

/// Les secrets chargés.
pub struct Secrets {
    pub poivre: Vec<u8>,
    pub cle_privee_pem: String,
    pub cle_publique_pem: String,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(******)")
    }
}

#[cfg(unix)]
fn avertir_si_lisible(chemin: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = std::fs::metadata(chemin)
        && m.permissions().mode() & 0o077 != 0
    {
        tracing::warn!(
            fichier = %chemin.display(),
            "secret lisible par d'autres utilisateurs : `chmod 600`"
        );
    }
}
#[cfg(not(unix))]
fn avertir_si_lisible(_: &Path) {}

impl Secrets {
    pub fn charger(c: &ConfigServeur) -> Result<Self> {
        let poivre = std::fs::read(&c.pepper_file)
            .with_context(|| format!("poivre introuvable : {}", c.pepper_file.display()))?;
        let poivre = {
            // Le poivre est stocké en hexadécimal par `init-secrets` ; un fichier binaire
            // brut est accepté tel quel.
            match std::str::from_utf8(&poivre)
                .ok()
                .and_then(|s| hex::decode(s.trim()).ok())
            {
                Some(d) => d,
                None => poivre,
            }
        };
        if poivre.len() < POIVRE_MIN_OCTETS {
            bail!(
                "poivre trop court ({} octets, {POIVRE_MIN_OCTETS} requis) : {}",
                poivre.len(),
                c.pepper_file.display()
            );
        }
        avertir_si_lisible(&c.pepper_file);
        avertir_si_lisible(&c.signing_key_file);
        let cle_privee_pem = std::fs::read_to_string(&c.signing_key_file).with_context(|| {
            format!(
                "clé de signature introuvable : {}",
                c.signing_key_file.display()
            )
        })?;
        let cle_publique_pem = std::fs::read_to_string(&c.public_key_file).with_context(|| {
            format!("clé publique introuvable : {}", c.public_key_file.display())
        })?;
        Ok(Self {
            poivre,
            cle_privee_pem,
            cle_publique_pem,
        })
    }
}

/// Génère poivre et paire Ed25519 dans `dossier` (jamais en écrasant). Fichiers en 0600.
pub fn initialiser_secrets(dossier: &Path) -> Result<()> {
    use ed25519_dalek::SigningKey;
    use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
    use ed25519_dalek::pkcs8::{EncodePrivateKey, EncodePublicKey};

    std::fs::create_dir_all(dossier)?;
    let poivre = dossier.join("pepper.hex");
    let privee = dossier.join("signing-key.pem");
    let publique = dossier.join("signing-key.pub.pem");
    for p in [&poivre, &privee, &publique] {
        if p.exists() {
            bail!("{} existe déjà : on n'écrase jamais un secret", p.display());
        }
    }
    let graine: [u8; 32] = crate::alea::octets(32).try_into().expect("32 octets");
    let cle = SigningKey::from_bytes(&graine);
    let ecrire = |chemin: &Path, contenu: &str| -> Result<()> {
        std::fs::write(chemin, contenu)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(chemin, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    };
    ecrire(
        &poivre,
        &hex::encode(crate::alea::octets(POIVRE_MIN_OCTETS)),
    )?;
    ecrire(
        &privee,
        cle.to_pkcs8_pem(LineEnding::LF)
            .map_err(|e| anyhow::anyhow!("encodage de la clé privée : {e}"))?
            .as_str(),
    )?;
    ecrire(
        &publique,
        &cle.verifying_key()
            .to_public_key_pem(LineEnding::LF)
            .map_err(|e| anyhow::anyhow!("encodage de la clé publique : {e}"))?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lire(services: &str) -> Result<ConfigServeur> {
        let dossier = tempfile::tempdir().unwrap();
        let chemin = dossier.path().join("config.yaml");
        std::fs::write(
            &chemin,
            format!(
                "data_dir: d\npepper_file: p\nsigning_key_file: k\npublic_key_file: q\n{services}"
            ),
        )
        .unwrap();
        ConfigServeur::lire(&chemin)
    }

    #[test]
    fn l_annuaire_est_vide_par_defaut_et_valide_a_la_lecture() {
        assert_eq!(lire("").unwrap().services, Annuaire::default());
        let c = lire(
            "services:\n  - id: llm\n    url: https://llm.exemple.fr/v1\n    default_model: m1\n",
        )
        .unwrap();
        assert_ne!(c.services, Annuaire::default());
        for faux in [
            "services:\n  - id: llm\n    url: http://llm.exemple.fr\n",
            "services:\n  - id: llm\n    url: https://u:motdepasse@llm.exemple.fr\n",
            "services:\n  - id: llm\n    url: https://llm.exemple.fr?k=1\n",
            "services:\n  - id: llm\n    url: https://llm.exemple.fr\n    api_key: x\n",
        ] {
            let e = lire(faux).unwrap_err().to_string();
            assert!(!e.contains("motdepasse"), "{e}");
        }
    }
}
