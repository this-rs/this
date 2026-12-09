//! Le canal qui porte le code de vérification jusqu'à la personne.
//!
//! [`CanalVerification`] est la seule couture : un vrai fournisseur SMS ou un envoi d'email
//! se branchent derrière sans rien changer d'autre (décision 5f7bb465). Pour l'instant, un
//! seul canal existe : [`CanalSimule`].
//!
//! # Le canal simulé
//!
//! Aucun SMS ne part. Le code reste **aléatoire** (tiré par le domaine avec l'aléa du
//! système), il n'est **jamais** renvoyé dans une réponse HTTP, et il n'est lisible que par
//! deux voies réservées à l'opérateur :
//! - le journal du serveur (cible `this_account_server::canal::simule`), identifiant masqué ;
//! - [`ConsoleCodes`], interface **interne** au processus, lue par une seule route :
//!   `GET /v1/admin/verification-codes` (rôle admin, lecture auditée, identifiant masqué).
//!
//! Le code en clair n'est jamais persisté : obrain ne garde que son haché poivré.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use this_account::{CodeClair, IdentifiantNormalise, Instant};

/// Envoie un code à une personne.
pub trait CanalVerification: Send + Sync {
    /// Le nom du canal (journal, audit).
    fn nom(&self) -> &'static str;
    /// Remet `code` au titulaire de `identifiant`. Une erreur n'est pas renvoyée telle quelle
    /// au client (la réponse de `/auth/start` ne dépend pas du canal).
    fn envoyer(
        &self,
        identifiant: &IdentifiantNormalise,
        code: &CodeClair,
        maintenant: Instant,
    ) -> anyhow::Result<()>;
    /// La console qui lit les codes de ce canal, s'il en a une (le canal simulé). Un vrai
    /// fournisseur n'en a pas : le code ne sort que vers la personne.
    fn console(&self) -> Option<ConsoleCodes> {
        None
    }
}

/// Le dernier code émis pour un identifiant, tel que l'opérateur peut le lire.
#[derive(Clone, PartialEq, Eq)]
pub struct CodeEmis {
    pub code: String,
    pub emis_le: Instant,
}

impl std::fmt::Debug for CodeEmis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeEmis")
            .field("code", &"******")
            .field("emis_le", &self.emis_le)
            .finish()
    }
}

/// Lecture des codes simulés, pour la console d'administration. Interface interne au
/// processus : la tenir, c'est être l'opérateur.
#[derive(Clone, Default)]
pub struct ConsoleCodes(Arc<Mutex<HashMap<String, (IdentifiantNormalise, CodeEmis)>>>);

impl ConsoleCodes {
    /// Le dernier code émis pour cet identifiant (normalisé), s'il y en a un.
    pub fn dernier_code(&self, identifiant: &IdentifiantNormalise) -> Option<CodeEmis> {
        self.0
            .lock()
            .ok()
            .and_then(|m| m.get(identifiant.valeur()).map(|(_, c)| c.clone()))
    }

    /// Le dernier code de chaque identifiant (la route admin filtre ceux encore en cours).
    pub fn tous(&self) -> Vec<(IdentifiantNormalise, CodeEmis)> {
        let mut v: Vec<_> = self
            .0
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        v.sort_by_key(|(_, c)| std::cmp::Reverse(c.emis_le));
        v
    }

    fn noter(&self, identifiant: &IdentifiantNormalise, code: &CodeClair, maintenant: Instant) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(
                identifiant.valeur().to_string(),
                (
                    identifiant.clone(),
                    CodeEmis {
                        code: code.as_str().to_string(),
                        emis_le: maintenant,
                    },
                ),
            );
        }
    }
}

/// Le canal simulé : le code va au journal de l'opérateur et à la [`ConsoleCodes`].
#[derive(Clone, Default)]
pub struct CanalSimule {
    console: ConsoleCodes,
}

impl CanalSimule {
    pub fn new() -> Self {
        Self::default()
    }

    /// La console qui lit les codes de ce canal.
    pub fn console(&self) -> ConsoleCodes {
        self.console.clone()
    }
}

impl CanalVerification for CanalSimule {
    fn nom(&self) -> &'static str {
        "simule"
    }

    fn console(&self) -> Option<ConsoleCodes> {
        Some(self.console.clone())
    }

    fn envoyer(
        &self,
        identifiant: &IdentifiantNormalise,
        code: &CodeClair,
        maintenant: Instant,
    ) -> anyhow::Result<()> {
        self.console.noter(identifiant, code, maintenant);
        tracing::warn!(
            target: "this_account_server::canal::simule",
            identifiant = %masquer(identifiant.valeur()),
            code = code.as_str(),
            "SMS SIMULÉ : aucun message envoyé ; code à relayer par l'opérateur"
        );
        Ok(())
    }
}

/// Masque un identifiant pour le journal : `+33612345678` → `+33******78`,
/// `theo@exemple.fr` → `th***@exemple.fr`. Le journal ne porte jamais un numéro en clair.
pub fn masquer(valeur: &str) -> String {
    if let Some((local, domaine)) = valeur.split_once('@') {
        let debut: String = local.chars().take(2).collect();
        return format!("{debut}***@{domaine}");
    }
    let chiffres: Vec<char> = valeur.chars().collect();
    if chiffres.len() <= 5 {
        return "***".into();
    }
    let debut: String = chiffres[..3].iter().collect();
    let fin: String = chiffres[chiffres.len() - 2..].iter().collect();
    format!("{debut}******{fin}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masquage() {
        assert_eq!(masquer("+33612345678"), "+33******78");
        assert_eq!(masquer("theo@exemple.fr"), "th***@exemple.fr");
        assert!(
            !format!(
                "{:?}",
                CodeEmis {
                    code: "123456".into(),
                    emis_le: Instant(0)
                }
            )
            .contains("123456")
        );
    }
}
