//! Le parcours d'inscription/connexion, en machine d'états déclarée : desktop et mobile
//! rendent la même chose parce qu'ils lisent la même machine.
//!
//! ```text
//! bienvenue → identifiant → code ─┬─(compte existant)──────────────────────────────▶ fin
//!                                 └─(nouveau)→ pseudo → naissance → rattachement
//!                                                         → préférences → fin
//! ```
//!
//! La machine ne parle à aucun serveur : la vue lui transmet l'issue de chaque geste
//! (par exemple `CodeVerifie { compte_existant }`) et lit l'étape suivante. Une transition
//! non déclarée rend [`Erreur::TransitionInvalide`] et ne change rien.

use crate::{Erreur, Resultat};
use serde::{Deserialize, Serialize};

/// Une étape du parcours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Etape {
    Bienvenue,
    Identifiant,
    Code,
    Pseudo,
    Naissance,
    Rattachement,
    Preferences,
    Fin,
}

impl Etape {
    /// Les étapes, dans l'ordre du parcours complet (nouveau compte).
    pub const TOUTES: [Etape; 8] = [
        Etape::Bienvenue,
        Etape::Identifiant,
        Etape::Code,
        Etape::Pseudo,
        Etape::Naissance,
        Etape::Rattachement,
        Etape::Preferences,
        Etape::Fin,
    ];

    /// Code stable (nom de vue, clé i18n `account.etape.<code>`).
    pub fn code(self) -> &'static str {
        match self {
            Etape::Bienvenue => "bienvenue",
            Etape::Identifiant => "identifiant",
            Etape::Code => "code",
            Etape::Pseudo => "pseudo",
            Etape::Naissance => "naissance",
            Etape::Rattachement => "rattachement",
            Etape::Preferences => "preferences",
            Etape::Fin => "fin",
        }
    }

    /// Rang dans le parcours complet (0..=7), pour une barre de progression.
    pub fn rang(self) -> usize {
        Self::TOUTES.iter().position(|e| *e == self).unwrap_or(0)
    }
}

/// Ce que la vue signale à la machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Evenement {
    Commencer,
    /// Le serveur a accepté l'identifiant et émis un challenge.
    IdentifiantSoumis,
    /// Le code est vérifié ; `compte_existant` dit si l'identifiant avait déjà un compte.
    CodeVerifie {
        compte_existant: bool,
    },
    /// Le pseudo choisi est valide et libre (vérifié côté serveur).
    PseudoChoisi,
    NaissanceSaisie,
    /// Passer la date de naissance (refusé si elle est obligatoire).
    NaissancePassee,
    RattachementFait,
    RattachementPasse,
    PreferencesFaites,
    /// Revenir à l'étape précédente, quand c'est permis.
    Retour,
}

/// L'état du parcours, sérialisable (la vue le garde, le recharge, le transmet).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parcours {
    etape: Etape,
    naissance_obligatoire: bool,
    /// Vrai une fois le code vérifié pour un compte existant (connexion).
    #[serde(default)]
    connexion: bool,
}

impl Parcours {
    /// Un parcours neuf, à l'étape `bienvenue`. `naissance_obligatoire` vient de la config
    /// du serveur (âge minimal fixé).
    pub fn nouveau(naissance_obligatoire: bool) -> Self {
        Self {
            etape: Etape::Bienvenue,
            naissance_obligatoire,
            connexion: false,
        }
    }

    pub fn etape(&self) -> Etape {
        self.etape
    }

    pub fn est_termine(&self) -> bool {
        self.etape == Etape::Fin
    }

    /// Vrai si le parcours a mené à un compte existant (connexion, pas inscription).
    pub fn est_connexion(&self) -> bool {
        self.connexion
    }

    /// L'étape où mènerait `ev`, sans rien changer.
    pub fn suivante(&self, ev: Evenement) -> Resultat<Etape> {
        use Etape as E;
        use Evenement as V;
        let cible = match (self.etape, ev) {
            (E::Bienvenue, V::Commencer) => E::Identifiant,
            (E::Identifiant, V::IdentifiantSoumis) => E::Code,
            (
                E::Code,
                V::CodeVerifie {
                    compte_existant: true,
                },
            ) => E::Fin,
            (
                E::Code,
                V::CodeVerifie {
                    compte_existant: false,
                },
            ) => E::Pseudo,
            (E::Pseudo, V::PseudoChoisi) => E::Naissance,
            (E::Naissance, V::NaissanceSaisie) => E::Rattachement,
            (E::Naissance, V::NaissancePassee) if !self.naissance_obligatoire => E::Rattachement,
            (E::Rattachement, V::RattachementFait | V::RattachementPasse) => E::Preferences,
            (E::Preferences, V::PreferencesFaites) => E::Fin,
            // Retours permis : avant le code (changer d'identifiant), de la naissance au
            // pseudo, des préférences au rattachement. Jamais vers `code` une fois vérifié,
            // jamais en deçà de `rattachement` (le compte est créé en quittant `naissance` :
            // pseudo et naissance partent ensemble à l'inscription), jamais depuis `fin`.
            (E::Identifiant, V::Retour) => E::Bienvenue,
            (E::Code, V::Retour) => E::Identifiant,
            (E::Naissance, V::Retour) => E::Pseudo,
            (E::Preferences, V::Retour) => E::Rattachement,
            _ => return Err(Erreur::TransitionInvalide),
        };
        Ok(cible)
    }

    /// Applique `ev` et rend la nouvelle étape.
    pub fn avancer(&mut self, ev: Evenement) -> Resultat<Etape> {
        let cible = self.suivante(ev)?;
        if matches!(
            ev,
            Evenement::CodeVerifie {
                compte_existant: true
            }
        ) {
            self.connexion = true;
        }
        self.etape = cible;
        Ok(cible)
    }

    /// Les événements acceptés à l'étape courante (les boutons que la vue peut montrer).
    pub fn evenements_permis(&self) -> Vec<Evenement> {
        const CANDIDATS: [Evenement; 11] = [
            Evenement::Commencer,
            Evenement::IdentifiantSoumis,
            Evenement::CodeVerifie {
                compte_existant: true,
            },
            Evenement::CodeVerifie {
                compte_existant: false,
            },
            Evenement::PseudoChoisi,
            Evenement::NaissanceSaisie,
            Evenement::NaissancePassee,
            Evenement::RattachementFait,
            Evenement::RattachementPasse,
            Evenement::PreferencesFaites,
            Evenement::Retour,
        ];
        CANDIDATS
            .into_iter()
            .filter(|e| self.suivante(*e).is_ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Evenement as V;

    #[test]
    fn parcours_complet_d_inscription() {
        let mut p = Parcours::nouveau(false);
        let suite = [
            V::Commencer,
            V::IdentifiantSoumis,
            V::CodeVerifie {
                compte_existant: false,
            },
            V::PseudoChoisi,
            V::NaissanceSaisie,
            V::RattachementPasse,
            V::PreferencesFaites,
        ];
        let mut vues = vec![p.etape()];
        for ev in suite {
            vues.push(p.avancer(ev).unwrap());
        }
        assert_eq!(vues, Etape::TOUTES);
        assert!(p.est_termine());
        assert!(!p.est_connexion());
    }

    #[test]
    fn compte_existant_saute_de_code_a_fin() {
        let mut p = Parcours::nouveau(false);
        p.avancer(V::Commencer).unwrap();
        p.avancer(V::IdentifiantSoumis).unwrap();
        assert_eq!(
            p.avancer(V::CodeVerifie {
                compte_existant: true
            }),
            Ok(Etape::Fin)
        );
        assert!(p.est_connexion());
        assert_eq!(p.evenements_permis(), vec![]);
    }

    #[test]
    fn transitions_refusees_sans_effet() {
        let mut p = Parcours::nouveau(true);
        assert_eq!(p.avancer(V::PseudoChoisi), Err(Erreur::TransitionInvalide));
        assert_eq!(p.etape(), Etape::Bienvenue);
        p.avancer(V::Commencer).unwrap();
        p.avancer(V::IdentifiantSoumis).unwrap();
        p.avancer(V::CodeVerifie {
            compte_existant: false,
        })
        .unwrap();
        // Pas de retour vers le code une fois vérifié.
        assert_eq!(p.avancer(V::Retour), Err(Erreur::TransitionInvalide));
        p.avancer(V::PseudoChoisi).unwrap();
        // Naissance obligatoire : impossible de passer.
        assert_eq!(
            p.avancer(V::NaissancePassee),
            Err(Erreur::TransitionInvalide)
        );
        assert_eq!(p.etape(), Etape::Naissance);
        p.avancer(V::NaissanceSaisie).unwrap();
        // Le compte est créé : pas de retour vers naissance ni pseudo.
        assert_eq!(p.avancer(V::Retour), Err(Erreur::TransitionInvalide));
        assert_eq!(p.etape(), Etape::Rattachement);
    }

    #[test]
    fn retours_permis_et_naissance_facultative() {
        let mut p = Parcours::nouveau(false);
        p.avancer(V::Commencer).unwrap();
        p.avancer(V::IdentifiantSoumis).unwrap();
        assert_eq!(p.avancer(V::Retour), Ok(Etape::Identifiant));
        p.avancer(V::IdentifiantSoumis).unwrap();
        p.avancer(V::CodeVerifie {
            compte_existant: false,
        })
        .unwrap();
        p.avancer(V::PseudoChoisi).unwrap();
        assert_eq!(
            p.evenements_permis(),
            vec![V::NaissanceSaisie, V::NaissancePassee, V::Retour]
        );
        assert_eq!(p.avancer(V::Retour), Ok(Etape::Pseudo));
        p.avancer(V::PseudoChoisi).unwrap();
        assert_eq!(p.avancer(V::NaissancePassee), Ok(Etape::Rattachement));
        p.avancer(V::RattachementFait).unwrap();
        assert_eq!(p.avancer(V::Retour), Ok(Etape::Rattachement));
    }

    #[test]
    fn serialisable_pour_la_vue() {
        let mut p = Parcours::nouveau(true);
        p.avancer(V::Commencer).unwrap();
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"identifiant\""));
        assert_eq!(serde_json::from_str::<Parcours>(&json).unwrap(), p);
        let ev: Evenement =
            serde_json::from_str(r#"{"type":"code_verifie","compte_existant":true}"#).unwrap();
        assert_eq!(
            ev,
            V::CodeVerifie {
                compte_existant: true
            }
        );
        assert_eq!(Etape::Preferences.rang(), 6);
    }
}
