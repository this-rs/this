//! Les premiers administrateurs, désignés par la configuration (`bootstrap_admins`).
//!
//! La liste porte des **identifiants** (e-mail ou téléphone), jamais des pseudos : un pseudo
//! se réserve par le premier venu, un identifiant demande la preuve par code. Le rôle est
//! donné au démarrage aux comptes qui existent déjà, puis à chaque preuve d'identité
//! (connexion, inscription). La configuration fait foi : retirer le rôle par l'API à un
//! compte encore listé ne tient que jusqu'à sa prochaine connexion.
//!
//! Avec le canal simulé, quiconque lit le journal du serveur lit les codes : la preuve ne
//! vaut que ce que vaut l'accès à ce journal.

use anyhow::{Context, Result};
use serde_json::json;
use this_account::droits::Droit;
use this_account::store::StoreComptes;
use this_account::{Compte, IdentifiantNormalise, Indicatif};

use crate::Service;
use crate::api::auditer;
use crate::store_obrain::NouvelleEntree;

/// Normalise la liste de la configuration ; une entrée illisible refuse le démarrage.
pub(crate) fn lire(
    saisies: &[String],
    indicatif_defaut: Option<u16>,
) -> Result<Vec<IdentifiantNormalise>> {
    saisies
        .iter()
        .map(|s| {
            let s = s.trim();
            let id = if s.contains('@') {
                IdentifiantNormalise::email(s)
            } else {
                // `+…` fait foi : l'indicatif passé est alors ignoré par la normalisation.
                let indicatif = match indicatif_defaut {
                    Some(n) => Indicatif::new(n),
                    None if s.starts_with('+') || s.starts_with("00") => Indicatif::new(1),
                    None => Err(this_account::Erreur::IndicatifInvalide),
                };
                indicatif.and_then(|i| IdentifiantNormalise::telephone(i, s))
            };
            id.map_err(|e| anyhow::anyhow!("{e}"))
                .with_context(|| format!("bootstrap_admins : « {s} » n'est pas un identifiant"))
        })
        .collect()
}

/// Donne `account.admin` à ce compte s'il détient un identifiant listé.
pub(crate) fn nommer_si_prevu(service: &Service, compte: &Compte) -> this_account::Resultat<()> {
    if service.admins_initiaux.is_empty()
        || !compte.est_actif()
        || service.droits.est_admin(compte.id)
    {
        return Ok(());
    }
    let liste = service.comptes.store().identifiants_du_compte(compte.id)?;
    if !liste
        .iter()
        .any(|i| service.admins_initiaux.contains(&i.valeur))
    {
        return Ok(());
    }
    service.droits.accorder(compte.id, &Droit::admin())?;
    auditer(
        service,
        NouvelleEntree {
            action: "config.droit.accorde".into(),
            compte: Some(compte.id),
            details: json!({ "droit": Droit::admin().nom(), "par": "bootstrap_admins" }),
            ..Default::default()
        },
    );
    tracing::info!(compte = %compte.id, "administrateur désigné par la configuration");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn un(s: &str, indicatif: Option<u16>) -> Result<Vec<IdentifiantNormalise>> {
        lire(&[s.to_string()], indicatif)
    }

    #[test]
    fn la_liste_se_normalise_ou_refuse_le_demarrage() {
        assert_eq!(un(" A@B.fr ", None).unwrap()[0].valeur(), "a@b.fr");
        assert_eq!(
            un("+33 6 12 34 56 78", None).unwrap()[0].valeur(),
            "+33612345678"
        );
        assert_eq!(
            un("06 12 34 56 78", Some(33)).unwrap()[0].valeur(),
            "+33612345678"
        );
        // Sans indicatif configuré, un numéro national n'est pas devinable.
        assert!(un("0612345678", None).is_err());
        assert!(un("theo", None).is_err());
    }
}
