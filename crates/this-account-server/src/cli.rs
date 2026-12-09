//! Les sous-commandes d'administration du binaire : **l'amorçage du premier admin**.
//!
//! Le premier admin ne peut pas s'obtenir par l'API (`/v1/admin/*` exige déjà un admin) :
//! il s'accorde en ligne de commande, par quelqu'un qui a la main sur la machine et sur le
//! dossier de données.
//!
//! ```text
//! # 1. Le compte existe : la personne s'est inscrite (téléphone + code).
//! # 2. Serveur ARRÊTÉ (le store obrain est ouvert en verrou exclusif) :
//! this-account-server admin grant  <config.yaml> --pseudo <pseudo> [--right account.admin]
//! this-account-server admin revoke <config.yaml> --pseudo <pseudo> [--right account.admin]
//! this-account-server admin rights <config.yaml> --pseudo <pseudo>
//! # 3. Redémarrer le serveur. Le rôle est porté par les jetons au prochain refresh ; pour
//! #    un geste sensible, l'admin se reconnecte (ré-authentification récente, 10 min).
//! ```
//!
//! `--right` vaut `account.admin` par défaut ; tout droit du catalogue est accepté. Chaque
//! commande écrit une entrée d'audit (`cli.droit.accorde` / `cli.droit.retire`, avant/après,
//! `par: "cli"`). Un pseudo inconnu est refusé : la commande ne crée aucun compte.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::json;
use this_account::droits::Droit;
use this_account::regles::normaliser_pseudo;
use this_account::store::StoreComptes;
use this_account::{Horloge, Instant};

use crate::HorlogeServeur;
use crate::config::ConfigServeur;
use crate::droits::Droits;
use crate::store_obrain::{NouvelleEntree, StoreObrain};

/// Ce que fait la commande.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Geste {
    Accorder,
    Retirer,
    Lister,
}

/// Exécute `admin <geste>` sur le store de `config`. Rend la phrase à afficher.
pub fn droit_en_ligne_de_commande(
    config: &Path,
    pseudo: &str,
    droit: &str,
    geste: Geste,
) -> Result<String> {
    let config = ConfigServeur::lire(config)?;
    let store = StoreObrain::ouvrir(&config.data_dir.join("comptes.obrain")).context(
        "ouverture du store des comptes (le serveur tourne-t-il encore ? il tient le verrou)",
    )?;
    appliquer(
        &store,
        &HorlogeServeur::systeme().maintenant(),
        pseudo,
        droit,
        geste,
    )
}

fn appliquer(
    store: &StoreObrain,
    maintenant: &Instant,
    pseudo: &str,
    droit: &str,
    geste: Geste,
) -> Result<String> {
    let pseudo = normaliser_pseudo(pseudo).map_err(|e| anyhow::anyhow!("pseudo : {e}"))?;
    let compte = store
        .compte_par_pseudo(&pseudo)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_context(|| {
            format!("aucun compte de pseudo `{pseudo}` (il doit d'abord s'inscrire)")
        })?;
    let droit = Droit::lire(droit).map_err(|e| anyhow::anyhow!("{droit} : {e}"))?;
    let droits = Droits::new(store.obrain());
    let avant = droits.de(compte.id).map_err(|e| anyhow::anyhow!("{e}"))?;
    let noms = |v: &[Droit]| v.iter().map(Droit::nom).collect::<Vec<_>>();
    let (action, changed) = match geste {
        Geste::Lister => return Ok(format!("{pseudo} : {}", noms(&avant).join(", "))),
        Geste::Accorder => (
            "cli.droit.accorde",
            droits
                .accorder(compte.id, &droit)
                .map_err(|e| anyhow::anyhow!("{e}"))?,
        ),
        Geste::Retirer => (
            "cli.droit.retire",
            droits
                .retirer(compte.id, &droit)
                .map_err(|e| anyhow::anyhow!("{e}"))?,
        ),
    };
    let apres = droits.de(compte.id).map_err(|e| anyhow::anyhow!("{e}"))?;
    store
        .journaliser(
            NouvelleEntree {
                action: action.into(),
                compte: Some(compte.id),
                details: json!({
                    "par": "cli",
                    "droit": droit.nom(),
                    "avant": noms(&avant),
                    "apres": noms(&apres),
                }),
                ..Default::default()
            },
            *maintenant,
        )
        .map_err(|e| anyhow::anyhow!("audit : {e}"))?;
    Ok(format!(
        "{pseudo} : {} {}{} ; droits : {}",
        droit,
        if geste == Geste::Accorder {
            "accordé"
        } else {
            "retiré"
        },
        if changed { "" } else { " (déjà le cas)" },
        noms(&apres).join(", "),
    ))
}

/// Lit `--pseudo` et `--right` dans les arguments qui suivent le fichier de configuration.
pub fn lire_options(args: &[&str]) -> Result<(String, String)> {
    let (mut pseudo, mut droit) = (None, String::from("account.admin"));
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match *a {
            "--pseudo" => pseudo = it.next().map(|s| s.to_string()),
            "--right" => droit = it.next().map(|s| s.to_string()).unwrap_or_default(),
            autre => bail!("option inconnue : {autre}"),
        }
    }
    Ok((pseudo.context("--pseudo <pseudo> est requis")?, droit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        assert_eq!(
            lire_options(&["--pseudo", "theo"]).unwrap(),
            ("theo".into(), "account.admin".into())
        );
        assert_eq!(
            lire_options(&["--right", "voix.cloner", "--pseudo", "a"]).unwrap(),
            ("a".into(), "voix.cloner".into())
        );
        assert!(lire_options(&[]).is_err());
        assert!(lire_options(&["--pseudo", "a", "--bof"]).is_err());
    }
}
