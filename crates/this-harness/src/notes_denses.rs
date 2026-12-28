//! Un appel borné par réveil. Le propriétaire du magasin valide l'identité de
//! la note, sa révision, le curseur et la génération avant de publier le résultat.
//! Aucun réseau, stockage, runtime ni mécanisme de planification imposé ici.
use crate::{Embed, EmbedError, EmbeddingModel, vectoriser, verifier_espace};
use fragments::{BudgetLot, Ecriture, Espace, Fragment, Lecture, decouper};
pub use obrain_dense_fragments as fragments;

pub struct LotNote {
    pub modele: EmbeddingModel,
    pub source: String,
    pub premier: usize,
    pub nombre: usize,
    pub ecriture: Ecriture,
}

pub fn espace(modele: &EmbeddingModel) -> Espace {
    Espace {
        modele: modele.nom.clone(),
        dimension: modele.dimension,
        revision: modele.revision.clone(),
    }
}

/// L'appelant charge l'en-tête et ses pages depuis une même vue. Le calcul
/// reprend le dernier préfixe validé. Un préfixe absent ou invalide repart de zéro.
/// Renvoyer None si cette version est déjà complète. La garde de calcul de fond
/// appartient à l'hôte et doit être consultée avant chaque appel au port.
pub async fn lot_note<'a>(
    port: &dyn Embed,
    texte: &str,
    entete: Option<&str>,
    page: impl Fn(usize) -> Option<&'a str>,
    avant: impl FnOnce() -> bool,
) -> Result<Option<LotNote>, EmbedError> {
    let modele = port.modele().cloned().ok_or(EmbedError::Unsupported)?;
    if modele.dimension == 0 {
        return Err(EmbedError::Invalide("dimension inconnue"));
    }
    if texte.trim().is_empty() {
        return Ok(None);
    }
    let espace = espace(&modele);
    let plan = decouper(texte);
    let lecture = entete
        .and_then(|m| Lecture::lire(m, page, texte, &espace, &plan))
        .unwrap_or_else(|| Lecture::nouvelle(texte, espace));
    let premier = lecture.manifeste.fragments.len();
    let source = lecture.manifeste.source.clone();
    if premier == plan.len() {
        return Ok(None);
    }
    let mut budget = BudgetLot::default();
    let textes = plan[premier..]
        .iter()
        .take_while(|p| budget.essayer(**p))
        .map(|p| texte[p.debut..p.fin].to_owned())
        .collect::<Vec<_>>();
    if !avant() {
        return Err(EmbedError::Failed("lot différé par l’hôte".into()));
    }
    // La garde de l’hôte peut avoir changé de fournisseur ou de révision.
    verifier_espace(&modele, port.modele().ok_or(EmbedError::Unsupported)?)?;
    let vs = vectoriser(port, &textes).await?;
    verifier_espace(&modele, port.modele().ok_or(EmbedError::Unsupported)?)?;
    let nouveaux = plan[premier..]
        .iter()
        .copied()
        .zip(vs)
        .map(|(plage, vecteur)| Fragment { plage, vecteur })
        .collect::<Vec<_>>();
    let ecriture = lecture
        .ajouter(&nouveaux, &plan)
        .map_err(EmbedError::Failed)?;
    Ok(Some(LotNote {
        modele,
        source,
        premier,
        nombre: nouveaux.len(),
        ecriture,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, collections::BTreeMap};
    struct Moteur {
        modele: EmbeddingModel,
        nb: Cell<usize>,
        invalide: bool,
    }
    #[async_trait::async_trait(?Send)]
    impl Embed for Moteur {
        fn modele(&self) -> Option<&EmbeddingModel> {
            Some(&self.modele)
        }
        async fn embed(&self, textes: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
            self.nb.set(self.nb.get() + 1);
            assert!(textes.len() <= 16 && textes.iter().map(String::len).sum::<usize>() <= 8192);
            if self.invalide {
                return Ok(vec![]);
            }
            Ok(textes
                .iter()
                .map(|t| {
                    if t.contains("ornithorynque") {
                        vec![0., 1.]
                    } else {
                        vec![1., 0.]
                    }
                })
                .collect())
        }
    }
    fn moteur() -> Moteur {
        Moteur {
            modele: EmbeddingModel {
                nom: "test".into(),
                dimension: 2,
                revision: Some("r1".into()),
            },
            nb: Cell::new(0),
            invalide: false,
        }
    }
    #[test]
    fn reprise_et_preuve_de_fin() {
        let p = moteur();
        let texte = format!("{}ornithorynque", "journal neutre ".repeat(3100));
        let mut pages = BTreeMap::<usize, String>::new();
        let mut entete = None::<String>;
        let mut fait = 0;
        for i in 0..100 {
            let r = futures::executor::block_on(lot_note(
                &p,
                &texte,
                entete.as_deref(),
                |j| pages.get(&j).map(String::as_str),
                || true,
            ))
            .unwrap();
            let Some(lot) = r else {
                assert_eq!(p.nb.get(), i);
                break;
            };
            assert_eq!(lot.premier, fait);
            assert_eq!(p.nb.get(), i + 1);
            fait += lot.nombre;
            for (j, b) in lot.ecriture.ajouts {
                assert!(pages.insert(j, b).is_none());
            }
            entete = Some(lot.ecriture.entete);
        }
        let plan = decouper(&texte);
        assert!(p.nb.get() > 1);
        assert_eq!(fait, plan.len());
        let l = Lecture::lire(
            &entete.unwrap(),
            |i| pages.get(&i).map(String::as_str),
            &texte,
            &espace(&p.modele),
            &plan,
        )
        .unwrap();
        assert_eq!(
            fragments::meilleur(&[0., 1.], &l.manifeste, &espace(&p.modele), &plan)
                .unwrap()
                .0
                .fin,
            texte.len()
        );
    }
    #[test]
    fn la_garde_change_de_revision_sans_changer_de_dimension() {
        struct Mobile {
            a: EmbeddingModel,
            b: EmbeddingModel,
            change: Cell<bool>,
        }
        #[async_trait::async_trait(?Send)]
        impl Embed for Mobile {
            fn modele(&self) -> Option<&EmbeddingModel> {
                Some(if self.change.get() { &self.b } else { &self.a })
            }
            async fn embed(&self, _: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
                panic!("le modèle a changé pendant la garde")
            }
        }
        let port = Mobile {
            a: moteur().modele,
            b: EmbeddingModel {
                revision: Some("r2".into()),
                ..moteur().modele
            },
            change: Cell::new(false),
        };
        let res = futures::executor::block_on(lot_note(
            &port,
            "note",
            None,
            |_| None,
            || {
                port.change.set(true);
                true
            },
        ));
        assert!(res.is_err());
    }
    #[test]
    fn garde_et_cardinalite() {
        let mut p = moteur();
        assert!(
            futures::executor::block_on(lot_note(&p, "note", None, |_| None, || false)).is_err()
        );
        assert_eq!(p.nb.get(), 0);
        p.invalide = true;
        assert!(matches!(
            futures::executor::block_on(lot_note(&p, "note", None, |_| None, || true)),
            Err(EmbedError::Lot {
                attendu: 1,
                recu: 0
            })
        ));
    }
}
