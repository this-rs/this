//! Le service MÉMOIRE du consommateur : mémoriser un fait, le corriger, le rappeler.
//!
//! ## Ce que ce module est, et ce qu'il n'est pas
//!
//! Il ne réimplémente AUCUN mécanisme cognitif : la formation, la révision et le rappel
//! restent dans Obrain. Ce module est le **service** qui appelle la MUTATION NATIVE du fait
//! (les clés `texte`/`projet`) par les primitives conditionnelles du substrat, et qui porte
//! les contrôles de périmètre.
//!
//! ## Deux couches distinctes, à ne pas confondre
//!
//! - le **fait durable** : un nœud `:Fait` dont `texte` et `projet` sont publiés par
//!   `capturer_precondition` / `preparer_transformation` (Strict) /
//!   `publier_si_precondition_intacte` / `resoudre_reference` — c'est ce module ;
//! - l'**engramme** : une trace formée par co-activation, avec son énergie — c'est
//!   `EngramManager`, et il se branchera par-dessus, pas à la place.
//!
//! ## Le discriminant de la référence
//!
//! La `ReferenceTentative` rendue par `creer`/`corriger` couvre les clés EFFECTIVEMENT
//! écrites (`texte`, `projet`), pas un `obs:*` d'un registre cognitif séparé. Une
//! publication `obs:*` réussie qui laisse `texte` inchangé n'est donc JAMAIS une
//! confirmation de la mutation du fait : la confirmation passe par la relecture de
//! `texte`/`projet`, et l'intégrité par `integrite()` de la résolution.

//! ## Création INSCRITE — NON livrée : prérequis natif nommé
//!
//! `creer` garde son texte d'origine : il crée le nœud `:Fait`, PUIS prépare et publie. Une
//! inscription ne peut donc pas précéder la visibilité d'une CRÉATION — à ce point la cible
//! existe déjà, et aucune référence n'existe encore.
//!
//! Ce qui manque au pin (`2cfff7c`) est une **préparation de création** :
//! `SubstrateStore::preparer_creation(labels, ecritures, mode) -> TransformationPrete`, dont
//! `reference_tentative().cible()` nomme un identifiant ALLOUÉ mais pas encore matérialisé, et
//! dont `publier_si_precondition_intacte` matérialise nœud + labels + propriétés en UNE
//! publication. Aujourd'hui : `Precondition` est opaque, construite uniquement par
//! `capturer_precondition(cible, ..)` sur un nœud EXISTANT, et `preparer_transformation` exige
//! `precondition.cible == cible` (store.rs:3254, 4240, 4269) — aucune variante « ressource
//! absente » n'existe.
//!
//! Tant que ce contrat n'existe pas, la création n'est PAS offerte avec attendu : `creer` reste
//! inchangé, et les témoins `prerequis_*` de `tests/h3_attendu_inscrit.rs` mesurent pourquoi —
//! un nœud nu rend la liste entière illisible ; et la cible d'une tentative abandonnée n'est pas
//! réservée (un AUTRE écrivain y publie légitimement), donc un retrait de label après coup serait
//! un `check-then-act` hors de l'autorité de publication.
//!
//! Livré par cette tranche : la **révision inscrite** (`corriger_inscrit`) et la **résolution
//! comparée** (`resoudre_verifie`), qui ne créent aucun nœud.

use std::sync::Arc;

use obrain_common::types::{NodeId, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_substrate::{EtatPropriete, IssuePublication, ModePublication, SubstrateStore};

// Réexport public : le CONSOMMATEUR (Atelier) a besoin de nommer ces types pour décoder
// une référence native (`from_bytes`) et résoudre après réouverture, sans dépendre
// d'`obrain-substrate` directement. La même identité de dépendance Obrain est conservée.
pub use obrain_substrate::{IntegriteTentative, ReferenceTentative, ResolutionTentative};

mod attendu;
pub use attendu::{
    AttenduTentative, DivergenceReference, ErreurAttendu, InscriptionAttendu, VerdictAttendu,
};

/// Le label des faits mémorisés.
pub const LABEL_FAIT: &str = ":Fait";
/// La propriété qui porte le texte du fait.
pub const PROP_TEXTE: &str = "texte";
/// La propriété qui porte le projet auquel le fait se rattache.
pub const PROP_PROJET: &str = "projet";

/// Une mutation du fait publiée par le contrat natif : le nœud, la référence de SA
/// mutation (les clés écrites), et l'intégrité des effets.
#[derive(Debug, Clone)]
pub struct FaitPublie {
    /// L'identifiant du nœud.
    pub id: u64,
    /// La référence de cette mutation (clés `texte`/`projet`). `None` si l'adaptateur ne
    /// sait pas la produire (tests, adaptateurs non natifs).
    pub reference: Option<ReferenceTentative>,
    /// L'intégrité des effets de la publication.
    pub integrite: IntegriteTentative,
}

/// L'échec d'une mutation, distingué par ce qu'il permet de décider — et doté du contexte
/// nécessaire à une résolution.
#[derive(Debug, Clone)]
pub enum ErreurStockage {
    /// Refus : AUCUNE PROPRIÉTÉ FACTUELLE n'a été publiée, et il n'y a pas d'indétermination.
    ///
    /// Ce n'est pas « zéro I/O » : le journal de l'hôte peut avoir enregistré un attendu avant
    /// de refuser, et l'internage des clés a eu lieu. Sur une RÉVISION, le texte antérieur est
    /// intact — c'est mesuré par `un_echec_d_inscription_interdit_la_publication_a_la_revision`.
    Refus(String),
    /// Indéterminé : erreur native, précondition en conflit, publication partielle. La
    /// résolution native décide d'une reprise.
    ///
    /// `id` et `reference` sont conservés dès qu'ils existent : un nœud créé (`id`) et une
    /// référence préparée (`reference`) ne sont PAS détruits par l'échec qui les suit —
    /// c'est ce qui permet au consommateur de retrouver la tentative exacte et de demander
    /// sa résolution, au lieu de republier aveuglément. Avant préparation, `reference` est
    /// `None` ; après, elle est conservée.
    AConfirmer {
        raison: String,
        /// L'identifiant du fait, si un nœud a été créé.
        id: Option<u64>,
        /// La référence de la mutation, si elle a été préparée.
        reference: Option<ReferenceTentative>,
    },
}

/// Le stockage des faits, que l'adaptateur natif implémente sur le store déjà ouvert.
///
/// Le trait ne porte PAS de canal d'erreur hors bande : chaque opération rend son propre
/// `Result`, et c'est ce `Result` — pas un drapeau global — qui attribue l'échec à
/// l'opération qui l'a produit, y compris sous concurrence.
pub trait StockageFait: Send + Sync {
    /// Crée un fait (`texte` + `projet`) et publie ses propriétés par le contrat natif.
    fn creer(&self, projet: &str, texte: &str) -> Result<FaitPublie, ErreurStockage>;
    /// Corrige le `texte` d'un fait, `projet` ÉPINGLÉ dans la précondition.
    fn corriger(
        &self,
        id: u64,
        projet_attendu: &str,
        texte: &str,
    ) -> Result<FaitPublie, ErreurStockage>;
    /// Corrige le `texte` d'un fait avec l'attendu remis à l'hôte AVANT la publication
    /// (`k` + `inscription`). `projet` est ÉPINGLÉ dans la précondition, comme `corriger`.
    ///
    /// Défaut : un stockage qui ne porte pas la révision inscrite REFUSE, sans appeler
    /// `corriger` en repli — aucune inscription n'a eu lieu et rien n'est publié.
    fn corriger_inscrit(
        &self,
        id: u64,
        projet_attendu: &str,
        texte: &str,
        k: u128,
        inscription: &dyn InscriptionAttendu,
    ) -> Result<FaitPublie, ErreurStockage> {
        let _ = (id, projet_attendu, texte, k, inscription);
        Err(ErreurStockage::Refus(
            "ce stockage n'implémente pas la révision inscrite".to_string(),
        ))
    }
    /// Relit un fait. `Ok(None)` = absent ; `Ok(Some)` = présent ; `Err` = erreur de lecture
    /// ou contenu non conforme. Une erreur de lecture ne doit JAMAIS être confondue avec
    /// « absent ».
    fn lire(&self, id: u64) -> Result<Option<(String, String)>, ErreurStockage>;
    /// Tous les faits du store : `(id, texte, projet)`. `Err` = lecture impossible ou
    /// incomplète — ne jamais rendre « aucun fait » sur une lecture en échec.
    fn lister(&self) -> Result<Vec<(u64, String, String)>, ErreurStockage>;
    /// Résout une référence conservée contre l'état courant du store.
    fn resoudre(
        &self,
        reference: &ReferenceTentative,
    ) -> Result<ResolutionTentative, ErreurStockage>;
}

/// L'adaptateur de production : les primitives conditionnelles du substrat, sur le
/// `SubstrateStore` déjà ouvert et partagé par l'application.
///
/// L'adaptateur n'ouvre PAS une seconde base et ne ferme PAS la base : la fermeture
/// appartient au propriétaire applicatif. Il ne fabrique pas de second registre
/// d'engagement : la référence est celle du substrat, pour cette mutation.
pub struct AdaptateurNatif {
    store: Arc<SubstrateStore>,
}

impl AdaptateurNatif {
    /// Un adaptateur sur un store déjà ouvert. L'appelant (l'application) le fournit par
    /// `ObrainStore::db().substrate_handle()`.
    pub fn nouveau(store: Arc<SubstrateStore>) -> Self {
        Self { store }
    }

    /// [`StockageFait::corriger`], avec l'attendu remis à l'hôte AVANT la publication. Le
    /// `texte` est écrit ; le `projet` est une précondition portée à part par l'attendu.
    pub fn corriger_inscrit(
        &self,
        id: u64,
        projet_attendu: &str,
        texte: &str,
        k: u128,
        inscription: &dyn InscriptionAttendu,
    ) -> Result<FaitPublie, ErreurStockage> {
        self.corriger_impl(id, projet_attendu, texte, Some((k, inscription)))
    }

    /// Résout la référence `recue` CONTRE l'attendu indépendant.
    ///
    /// 1. le domaine de l'attendu doit être celui de CE store ;
    /// 2. la référence reçue est comparée à l'attendue champ par champ (domaine, cible, auteur,
    ///    horloge, clés) — sans consulter le contenu ;
    /// 3. seulement alors, la référence ATTENDUE est résolue, et chaque effet doit être engagé
    ///    avec la valeur ET l'estampille de la tentative attendue.
    ///
    /// Une erreur de lecture native reste une erreur (`AConfirmer`) : elle n'est jamais
    /// convertie en absence, ni en divergence.
    ///
    /// **PORTÉE du verdict.** `Compatible` porte sur les EFFETS ÉCRITS par la tentative, et sur
    /// eux seuls. Une révision écrit `texte` ; `projet` n'y est qu'une PRÉCONDITION lue à la
    /// préparation. Un `projet` changé APRÈS coup, sans retoucher `texte`, laisse donc la
    /// révision `Compatible` — c'est cohérent avec ce que la tentative a réellement écrit, et
    /// c'est à L'HÔTE de revalider `projet`/périmètre depuis son slot fiable (K + tentative)
    /// avant d'admettre le fait. Aucune ACL, aucune autorité implicite n'est introduite ici.
    pub fn resoudre_verifie(
        &self,
        recue: &ReferenceTentative,
        attendu: &AttenduTentative,
    ) -> Result<VerdictAttendu, ErreurStockage> {
        if attendu.reference().domaine() != self.store.domaine_id() {
            return Ok(VerdictAttendu::ReferenceDivergente(
                DivergenceReference::DomaineEtranger,
            ));
        }
        if let Some(divergence) = attendu::comparer_references(recue, attendu.reference()) {
            return Ok(VerdictAttendu::ReferenceDivergente(divergence));
        }
        let resolution = self
            .store
            .resoudre_reference(attendu.reference())
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("résolution : {e}"),
                id: Some(attendu.reference().cible().0),
                reference: Some(recue.clone()),
            })?;
        Ok(attendu::verdict_depuis_resolution(attendu, &resolution))
    }

    /// L'inscription de l'attendu, entre la référence et la publication d'UNE préparation.
    fn inscrire_avant_publication(
        k: u128,
        reference: &ReferenceTentative,
        ecritures: &[(&str, Value)],
        preconditions: &[(&str, Value)],
        inscription: &dyn InscriptionAttendu,
    ) -> Result<(), ErreurStockage> {
        let normalise = |paires: &[(&str, Value)]| -> Vec<(String, Value)> {
            paires
                .iter()
                .map(|(cle, valeur)| (cle.to_string(), valeur.clone()))
                .collect()
        };
        let attendu = AttenduTentative::new(
            k,
            reference.clone(),
            normalise(ecritures),
            normalise(preconditions),
        )
        .map_err(|e| {
            ErreurStockage::Refus(format!(
                "attendu non constructible, aucune propriété factuelle n'est publiée : {e}"
            ))
        })?;
        inscription.inscrire(&attendu).map_err(|e| {
            ErreurStockage::Refus(format!(
                "inscription de l'attendu refusée, aucune propriété factuelle n'est publiée : {e}"
            ))
        })
    }

    fn corriger_impl(
        &self,
        id: u64,
        projet_attendu: &str,
        texte: &str,
        inscription: Option<(u128, &dyn InscriptionAttendu)>,
    ) -> Result<FaitPublie, ErreurStockage> {
        let cible = NodeId(id);
        let pre = self
            .store
            .capturer_precondition(cible, &[PROP_TEXTE, PROP_PROJET])
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("capture : {e}"),
                id: Some(id),
                reference: None,
            })?;
        // Le projet AUTORISÉ est comparé au projet CAPTURÉ par la précondition (même lecture).
        match pre.valeur_capturee(PROP_PROJET) {
            Some(v) if v.as_str() == Some(projet_attendu) => {}
            Some(_) => {
                return Err(ErreurStockage::Refus(format!(
                    "refusé : le fait {id} n'appartient pas au projet « {projet_attendu} »"
                )));
            }
            None => {
                return Err(ErreurStockage::Refus(format!(
                    "refusé : le fait {id} n'existe pas ou n'a pas de projet"
                )));
            }
        }
        let ecritures = [(PROP_TEXTE, Value::from(texte))];
        let prep = self
            .store
            .preparer_transformation(cible, &ecritures, &pre, ModePublication::Strict)
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("préparation : {e}"),
                id: Some(id),
                reference: None,
            })?;
        let reference = prep.reference_tentative();
        // Le projet est une PRÉCONDITION (lue, épinglée), pas un effet : l'attendu le dit à part.
        if let Some((k, inscription)) = inscription {
            let preconditions = [(PROP_PROJET, Value::from(projet_attendu))];
            Self::inscrire_avant_publication(
                k,
                &reference,
                &ecritures,
                &preconditions,
                inscription,
            )?;
        }
        let integrite = match self
            .store
            .publier_si_precondition_intacte(prep)
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("publication : {e}"),
                id: Some(id),
                reference: Some(reference.clone()),
            })? {
            IssuePublication::PublieIntegrale => IntegriteTentative::Integrale,
            IssuePublication::PubliePartielle => IntegriteTentative::Partielle,
            IssuePublication::ConflitPrecondition => {
                return Err(ErreurStockage::AConfirmer {
                    raison: "précondition en conflit".to_string(),
                    id: Some(id),
                    reference: Some(reference),
                });
            }
        };
        Ok(FaitPublie {
            id,
            reference: Some(reference),
            integrite,
        })
    }
}

impl StockageFait for AdaptateurNatif {
    fn creer(&self, projet: &str, texte: &str) -> Result<FaitPublie, ErreurStockage> {
        let cible = self.store.create_node(&[LABEL_FAIT]);
        let pre = self
            .store
            .capturer_precondition(cible, &[PROP_TEXTE, PROP_PROJET])
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("capture : {e}"),
                id: Some(cible.0),
                reference: None,
            })?;
        let prep = self
            .store
            .preparer_transformation(
                cible,
                &[
                    (PROP_TEXTE, Value::from(texte)),
                    (PROP_PROJET, Value::from(projet)),
                ],
                &pre,
                ModePublication::Strict,
            )
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("préparation : {e}"),
                id: Some(cible.0),
                reference: None,
            })?;
        // À partir d'ici, la référence existe : elle est conservée quel que soit l'échec.
        let reference = prep.reference_tentative();
        let integrite = match self
            .store
            .publier_si_precondition_intacte(prep)
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("publication : {e}"),
                id: Some(cible.0),
                reference: Some(reference.clone()),
            })? {
            IssuePublication::PublieIntegrale => IntegriteTentative::Integrale,
            IssuePublication::PubliePartielle => IntegriteTentative::Partielle,
            IssuePublication::ConflitPrecondition => {
                return Err(ErreurStockage::AConfirmer {
                    raison: "précondition en conflit : un autre écrivain a intercalé une écriture"
                        .to_string(),
                    id: Some(cible.0),
                    reference: Some(reference),
                });
            }
        };
        Ok(FaitPublie {
            id: cible.0,
            reference: Some(reference),
            integrite,
        })
    }

    fn corriger(
        &self,
        id: u64,
        projet_attendu: &str,
        texte: &str,
    ) -> Result<FaitPublie, ErreurStockage> {
        self.corriger_impl(id, projet_attendu, texte, None)
    }

    fn corriger_inscrit(
        &self,
        id: u64,
        projet_attendu: &str,
        texte: &str,
        k: u128,
        inscription: &dyn InscriptionAttendu,
    ) -> Result<FaitPublie, ErreurStockage> {
        // Le chemin intrinsèque existe déjà : même préparation native, AUCUNE seconde
        // implémentation. La syntaxe qualifiée évite la récursion du trait homonyme.
        AdaptateurNatif::corriger_inscrit(self, id, projet_attendu, texte, k, inscription)
    }

    fn lire(&self, id: u64) -> Result<Option<(String, String)>, ErreurStockage> {
        let cible = NodeId(id);
        let texte = match self
            .store
            .lire_etat_propriete(cible, PROP_TEXTE)
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("lecture de `texte` : {e}"),
                id: Some(id),
                reference: None,
            })? {
            EtatPropriete::Presente { valeur, .. } => match valeur.as_str() {
                Some(s) => s.to_string(),
                None => {
                    return Err(ErreurStockage::AConfirmer {
                        raison: format!("le fait {id} porte un `texte` non conforme"),
                        id: Some(id),
                        reference: None,
                    });
                }
            },
            EtatPropriete::RessourceInexistante
            | EtatPropriete::Absente
            | EtatPropriete::Supprimee(_) => return Ok(None),
        };
        let projet = match self
            .store
            .lire_etat_propriete(cible, PROP_PROJET)
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("lecture de `projet` : {e}"),
                id: Some(id),
                reference: None,
            })? {
            EtatPropriete::Presente { valeur, .. } => match valeur.as_str() {
                Some(s) => s.to_string(),
                None => {
                    return Err(ErreurStockage::AConfirmer {
                        raison: format!("le fait {id} porte un `projet` non textuel"),
                        id: Some(id),
                        reference: None,
                    });
                }
            },
            // `texte` est présent (lu plus haut) mais `projet` absent : fait non conforme.
            EtatPropriete::RessourceInexistante
            | EtatPropriete::Absente
            | EtatPropriete::Supprimee(_) => {
                return Err(ErreurStockage::AConfirmer {
                    raison: format!("le fait {id} a un `texte` mais pas de `projet`"),
                    id: Some(id),
                    reference: None,
                });
            }
        };
        Ok(Some((texte, projet)))
    }

    fn lister(&self) -> Result<Vec<(u64, String, String)>, ErreurStockage> {
        self.store
            .nodes_by_label(LABEL_FAIT)
            .into_iter()
            .map(|id| match self.lire(id.0)? {
                Some((t, p)) => Ok((id.0, t, p)),
                None => Err(ErreurStockage::AConfirmer {
                    raison: format!(
                        "le nœud {} est listé sous :Fait mais sa ressource a disparu",
                        id.0
                    ),
                    id: Some(id.0),
                    reference: None,
                }),
            })
            .collect()
    }

    fn resoudre(
        &self,
        reference: &ReferenceTentative,
    ) -> Result<ResolutionTentative, ErreurStockage> {
        self.store
            .resoudre_reference(reference)
            .map_err(|e| ErreurStockage::AConfirmer {
                raison: format!("résolution : {e}"),
                id: None,
                reference: Some(reference.clone()),
            })
    }
}

/// Le verdict d'une écriture. Ce que chaque état PROUVE :
///
/// - [`Resultat::Ecrit`] : publié avec effets **intégraux** ET relu (visibilité). La
///   référence de la mutation est rendue pour une éventuelle reprise. Cela ne prouve PAS
///   la durabilité (le `fsync` est l'affaire de `commit_wal`, pas de la publication).
/// - [`Resultat::AConfirmer`] : indéterminé (erreur native, publication partielle, ou
///   relecture non conforme). L'indétermination est conservée, AVEC l'identifiant et la
///   référence de la tentative quand ils existent.
/// - [`Resultat::Refuse`] : rien n'a été tenté (entrée vide, fait absent, autre projet).
#[derive(Debug, Clone)]
pub enum Resultat {
    Ecrit {
        /// L'identifiant du nœud.
        id: u64,
        /// La référence de la mutation, si l'adaptateur la produit.
        reference: Option<ReferenceTentative>,
    },
    AConfirmer {
        raison: String,
        /// L'identifiant du fait, si un nœud a été créé.
        id: Option<u64>,
        /// La référence de la mutation, si elle a été préparée.
        reference: Option<ReferenceTentative>,
    },
    Refuse {
        raison: String,
    },
}

impl Resultat {
    pub fn visible(&self) -> bool {
        matches!(self, Resultat::Ecrit { .. })
    }
}

/// Un fait rappelé, avec le score qui a servi à le classer.
#[derive(Clone, Debug, PartialEq)]
pub struct Rappel {
    pub id: u64,
    pub texte: String,
    pub score: f64,
}

/// Le service. Il ne possède pas le store : il l'emprunte, partagé.
pub struct Memoire {
    stockage: Arc<dyn StockageFait>,
}

impl Memoire {
    pub fn new(stockage: Arc<dyn StockageFait>) -> Self {
        Self { stockage }
    }

    fn a_confirmer(
        raison: impl Into<String>,
        id: Option<u64>,
        reference: Option<ReferenceTentative>,
    ) -> Resultat {
        Resultat::AConfirmer {
            raison: raison.into(),
            id,
            reference,
        }
    }

    /// Enregistre un fait fourni par la personne, et ne le DIT que s'il a été publié
    /// intégralement ET relu.
    pub fn memoriser(&self, projet: &str, texte: &str) -> Resultat {
        let texte = texte.trim();
        let projet = projet.trim();
        if texte.is_empty() {
            return Resultat::Refuse {
                raison: "refusé : un fait vide n'est pas un fait".to_string(),
            };
        }
        if projet.is_empty() {
            return Resultat::Refuse {
                raison: "refusé : un fait sans projet ne se range nulle part".to_string(),
            };
        }

        let publie = match self.stockage.creer(projet, texte) {
            Ok(p) => p,
            Err(ErreurStockage::Refus(raison)) => return Resultat::Refuse { raison },
            Err(ErreurStockage::AConfirmer {
                raison,
                id,
                reference,
            }) => return Self::a_confirmer(raison, id, reference),
        };

        if publie.integrite != IntegriteTentative::Integrale {
            return Self::a_confirmer(
                "publication partielle : tous les effets ne sont pas engagés",
                Some(publie.id),
                publie.reference,
            );
        }
        match self.stockage.lire(publie.id) {
            Ok(Some((t, p))) if t == texte && p == projet => Resultat::Ecrit {
                id: publie.id,
                reference: publie.reference,
            },
            Ok(Some(_)) => Self::a_confirmer(
                "le fait relu ne correspond pas à ce qui a été demandé",
                Some(publie.id),
                publie.reference,
            ),
            Ok(None) => Self::a_confirmer(
                "le fait écrit n'a pas été relu dans le store",
                Some(publie.id),
                publie.reference,
            ),
            Err(ErreurStockage::AConfirmer { raison, .. }) => {
                Self::a_confirmer(raison, Some(publie.id), publie.reference)
            }
            // Une mutation a déjà été tentée : un refus en relecture n'efface pas le contexte.
            Err(ErreurStockage::Refus(raison)) => {
                Self::a_confirmer(raison, Some(publie.id), publie.reference)
            }
        }
    }

    /// Applique une correction au fait `id`, dans le périmètre `projet`.
    pub fn reviser(&self, projet: &str, id: u64, texte: &str) -> Resultat {
        let texte = texte.trim();
        let projet = projet.trim();
        if texte.is_empty() {
            return Resultat::Refuse {
                raison: "refusé : une correction vide n'est pas une correction".to_string(),
            };
        }
        if projet.is_empty() {
            return Resultat::Refuse {
                raison: "refusé : une correction sans projet n'a pas de périmètre".to_string(),
            };
        }
        self.confirmer_revision(id, texte, projet, self.stockage.corriger(id, projet, texte))
    }

    /// [`Self::reviser`], avec l'attendu remis à l'hôte AVANT la publication.
    ///
    /// `k` est l'identité logique de l'hôte, portée telle quelle (jamais fabriquée ici) ;
    /// `inscription` est le port qui rend l'attendu durable chez l'hôte. Même validation,
    /// même périmètre, même relecture que `reviser` : seule la mutation de stockage diffère.
    pub fn reviser_inscrit(
        &self,
        projet: &str,
        id: u64,
        texte: &str,
        k: u128,
        inscription: &dyn InscriptionAttendu,
    ) -> Resultat {
        let texte = texte.trim();
        let projet = projet.trim();
        if texte.is_empty() {
            return Resultat::Refuse {
                raison: "refusé : une correction vide n'est pas une correction".to_string(),
            };
        }
        if projet.is_empty() {
            return Resultat::Refuse {
                raison: "refusé : une correction sans projet n'a pas de périmètre".to_string(),
            };
        }
        self.confirmer_revision(
            id,
            texte,
            projet,
            self.stockage
                .corriger_inscrit(id, projet, texte, k, inscription),
        )
    }

    /// Le chemin CONFIRMÉ commun aux révisions (avec ou sans inscription) : intégrité
    /// intégrale, puis relecture exacte. Une correction n'est annoncée `Ecrit` que si le
    /// fait relu porte le texte corrigé ET le projet attendu — jamais un identifiant brut
    /// promu en preuve.
    fn confirmer_revision(
        &self,
        id: u64,
        texte: &str,
        projet: &str,
        publie: Result<FaitPublie, ErreurStockage>,
    ) -> Resultat {
        let publie = match publie {
            Ok(p) => p,
            Err(ErreurStockage::Refus(raison)) => return Resultat::Refuse { raison },
            Err(ErreurStockage::AConfirmer {
                raison,
                id: fid,
                reference,
            }) => return Self::a_confirmer(raison, fid, reference),
        };
        if publie.integrite != IntegriteTentative::Integrale {
            return Self::a_confirmer("publication partielle", Some(publie.id), publie.reference);
        }
        match self.stockage.lire(id) {
            Ok(Some((t, p))) if t == texte && p == projet => Resultat::Ecrit {
                id,
                reference: publie.reference,
            },
            Ok(Some(_)) => Self::a_confirmer(
                "la relecture du fait ne montre pas la correction",
                Some(id),
                publie.reference,
            ),
            Ok(None) => Self::a_confirmer(
                "le fait corrigé n'a pas été relu",
                Some(id),
                publie.reference,
            ),
            Err(ErreurStockage::AConfirmer { raison, .. }) => {
                Self::a_confirmer(raison, Some(id), publie.reference)
            }
            Err(ErreurStockage::Refus(raison)) => {
                Self::a_confirmer(raison, Some(id), publie.reference)
            }
        }
    }

    /// Rappelle les faits du projet `projet` qui recouvrent la question, les mieux classés
    /// d'abord. Un projet vide ne rappelle rien (pas de périmètre implicite).
    ///
    /// `Err` = lecture impossible ou incomplète : un rappel ne doit jamais rendre « aucun
    /// souvenir » sur une lecture en échec.
    ///
    /// La résolution est LEXICALE (recouvrement de mots) : c'est le chemin minimal qui va
    /// d'une QUESTION à des INDICES — `recall(&[NodeId], k)` prend des identifiants, pas du
    /// texte. Le rappel COGNITIF natif se branche par-dessus, pas à la place.
    pub fn rappeler(
        &self,
        projet: &str,
        question: &str,
        k: usize,
    ) -> Result<Vec<Rappel>, ErreurStockage> {
        let mots = mots_de(question);
        let projet = projet.trim();
        if mots.is_empty() || k == 0 || projet.is_empty() {
            return Ok(Vec::new());
        }
        let mut rappels: Vec<Rappel> = self
            .stockage
            .lister()?
            .into_iter()
            .filter(|(_, _, p)| p == projet)
            .filter_map(|(id, texte, _)| {
                let score = recouvrement(&mots, &mots_de(&texte));
                if score > 0.0 {
                    Some(Rappel { id, texte, score })
                } else {
                    None
                }
            })
            .collect();
        rappels.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.id.cmp(&b.id))
        });
        rappels.truncate(k);
        Ok(rappels)
    }

    /// Tous les faits du store, `(id, texte, projet)`. `Err` = lecture impossible.
    pub fn faits(&self) -> Result<Vec<(u64, String, String)>, ErreurStockage> {
        self.stockage.lister()
    }

    /// Résout une référence conservée contre l'état courant du store. C'est le chemin de
    /// reprise après fermeture/réouverture : la référence rendue par `memoriser`/`reviser`
    /// est conservée par l'appelant, et résolue ici après réouverture.
    pub fn resoudre(
        &self,
        reference: &ReferenceTentative,
    ) -> Result<ResolutionTentative, ErreurStockage> {
        self.stockage.resoudre(reference)
    }
}

/// Les mots d'un texte : minuscules, alphanumériques, longueur ≥ 3, sans doublon.
fn mots_de(texte: &str) -> std::collections::BTreeSet<String> {
    texte
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|mot| mot.chars().count() >= 3)
        .map(str::to_string)
        .collect()
}

/// Le recouvrement : part des mots de la question présents dans le fait.
fn recouvrement(
    question: &std::collections::BTreeSet<String>,
    fait: &std::collections::BTreeSet<String>,
) -> f64 {
    if question.is_empty() {
        return 0.0;
    }
    let communs = question.intersection(fait).count();
    communs as f64 / question.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    struct StoreFaux {
        prochain: AtomicU64,
        faits: Mutex<Vec<(u64, String, String)>>,
        panne: AtomicBool,
        falsifie: AtomicBool,
        fantome: AtomicBool,
        lecture_en_panne: AtomicBool,
    }

    impl StoreFaux {
        fn neuf() -> Self {
            Self {
                prochain: AtomicU64::new(1),
                faits: Mutex::new(Vec::new()),
                panne: AtomicBool::new(false),
                falsifie: AtomicBool::new(false),
                fantome: AtomicBool::new(false),
                lecture_en_panne: AtomicBool::new(false),
            }
        }
        fn en_panne(&self, panne: bool) {
            self.panne.store(panne, Ordering::Relaxed);
        }
        fn falsifie(&self, falsifie: bool) {
            self.falsifie.store(falsifie, Ordering::Relaxed);
        }
        fn fantome(&self, fantome: bool) {
            self.fantome.store(fantome, Ordering::Relaxed);
        }
        fn lecture_en_panne(&self, panne: bool) {
            self.lecture_en_panne.store(panne, Ordering::Relaxed);
        }
    }

    impl StockageFait for StoreFaux {
        fn creer(&self, projet: &str, texte: &str) -> Result<FaitPublie, ErreurStockage> {
            let id = self.prochain.fetch_add(1, Ordering::Relaxed);
            if self.panne.load(Ordering::Relaxed) {
                return Err(ErreurStockage::AConfirmer {
                    raison: "disque plein".to_string(),
                    id: Some(id),
                    reference: None,
                });
            }
            if self.fantome.load(Ordering::Relaxed) {
                return Ok(FaitPublie {
                    id,
                    reference: None,
                    integrite: IntegriteTentative::Integrale,
                });
            }
            let ecrit = if self.falsifie.load(Ordering::Relaxed) {
                "autre chose".to_string()
            } else {
                texte.to_string()
            };
            self.faits
                .lock()
                .unwrap()
                .push((id, ecrit, projet.to_string()));
            Ok(FaitPublie {
                id,
                reference: None,
                integrite: IntegriteTentative::Integrale,
            })
        }

        fn corriger(
            &self,
            id: u64,
            projet_attendu: &str,
            texte: &str,
        ) -> Result<FaitPublie, ErreurStockage> {
            if self.panne.load(Ordering::Relaxed) {
                return Err(ErreurStockage::AConfirmer {
                    raison: "disque plein".to_string(),
                    id: Some(id),
                    reference: None,
                });
            }
            let mut faits = self.faits.lock().unwrap();
            let Some((_, _, projet_actuel)) = faits.iter().find(|(fid, _, _)| *fid == id) else {
                return Err(ErreurStockage::Refus(format!(
                    "refusé : le fait {id} n'existe pas ou n'a pas de projet"
                )));
            };
            if projet_actuel != projet_attendu {
                return Err(ErreurStockage::Refus(format!(
                    "refusé : le fait {id} n'appartient pas au projet « {projet_attendu} »"
                )));
            }
            for (fid, t, _) in faits.iter_mut() {
                if *fid == id {
                    *t = texte.to_string();
                }
            }
            Ok(FaitPublie {
                id,
                reference: None,
                integrite: IntegriteTentative::Integrale,
            })
        }

        fn corriger_inscrit(
            &self,
            id: u64,
            projet_attendu: &str,
            texte: &str,
            k: u128,
            inscription: &dyn InscriptionAttendu,
        ) -> Result<FaitPublie, ErreurStockage> {
            // Fixture de PANNE : en panne, ce store rend l'indétermination (comme `corriger`),
            // donc AVANT toute préparation (`reference = None`). Le DÉFAUT du trait — `Refus`
            // sur un backend non adapté — est exercé séparément par `SansRevisionInscrite`, qui
            // n'a AUCUN override de `corriger_inscrit`.
            let _ = (projet_attendu, texte, k, inscription);
            if self.panne.load(Ordering::Relaxed) {
                return Err(ErreurStockage::AConfirmer {
                    raison: "disque plein".to_string(),
                    id: Some(id),
                    reference: None,
                });
            }
            Err(ErreurStockage::Refus(
                "ce stockage n'implémente pas la révision inscrite".to_string(),
            ))
        }

        fn lire(&self, id: u64) -> Result<Option<(String, String)>, ErreurStockage> {
            if self.lecture_en_panne.load(Ordering::Relaxed) {
                return Err(ErreurStockage::AConfirmer {
                    raison: "lecture impossible".to_string(),
                    id: Some(id),
                    reference: None,
                });
            }
            Ok(self
                .faits
                .lock()
                .unwrap()
                .iter()
                .find(|(fid, _, _)| *fid == id)
                .map(|(_, t, p)| (t.clone(), p.clone())))
        }

        fn lister(&self) -> Result<Vec<(u64, String, String)>, ErreurStockage> {
            if self.lecture_en_panne.load(Ordering::Relaxed) {
                return Err(ErreurStockage::AConfirmer {
                    raison: "lecture impossible".to_string(),
                    id: None,
                    reference: None,
                });
            }
            Ok(self.faits.lock().unwrap().clone())
        }

        fn resoudre(
            &self,
            _reference: &ReferenceTentative,
        ) -> Result<ResolutionTentative, ErreurStockage> {
            Err(ErreurStockage::AConfirmer {
                raison: "résolution non implémentée dans le faux store".to_string(),
                id: None,
                reference: None,
            })
        }
    }

    /// Un backend qui DÉLÈGUE les méthodes historiques à `StoreFaux` mais n'implémente PAS
    /// `corriger_inscrit` : il hérite donc du DÉFAUT du trait (`Refus` explicite), sans override.
    /// C'est le cas « stockage non adapté » RÉEL — distinct d'une panne (qui rend, elle, une
    /// indétermination avant préparation).
    struct SansRevisionInscrite(Arc<StoreFaux>);

    impl StockageFait for SansRevisionInscrite {
        fn creer(&self, projet: &str, texte: &str) -> Result<FaitPublie, ErreurStockage> {
            self.0.creer(projet, texte)
        }
        fn corriger(
            &self,
            id: u64,
            projet_attendu: &str,
            texte: &str,
        ) -> Result<FaitPublie, ErreurStockage> {
            self.0.corriger(id, projet_attendu, texte)
        }
        fn lire(&self, id: u64) -> Result<Option<(String, String)>, ErreurStockage> {
            self.0.lire(id)
        }
        fn lister(&self) -> Result<Vec<(u64, String, String)>, ErreurStockage> {
            self.0.lister()
        }
        fn resoudre(
            &self,
            reference: &ReferenceTentative,
        ) -> Result<ResolutionTentative, ErreurStockage> {
            self.0.resoudre(reference)
        }
        // PAS de `corriger_inscrit` : le DÉFAUT du trait (`Refus`) est réellement exercé.
    }

    fn service() -> (Arc<StoreFaux>, Memoire) {
        let store = Arc::new(StoreFaux::neuf());
        let stockage: Arc<dyn StockageFait> = store.clone();
        let memoire = Memoire::new(stockage);
        (store, memoire)
    }

    #[test]
    fn memoriser_ecrit_relit_et_confirme() {
        let (_, memoire) = service();
        let verdict = memoire.memoriser("this-rs", "le déploiement passe par Caddy");
        assert!(verdict.visible(), "{verdict:?}");
        let faits = memoire.faits().unwrap();
        assert_eq!(faits.len(), 1);
        assert_eq!(faits[0].1, "le déploiement passe par Caddy");
        assert_eq!(faits[0].2, "this-rs", "le projet est attaché");
    }

    #[test]
    fn une_ecriture_ratee_n_est_jamais_annoncee_comme_enregistree() {
        let (store, memoire) = service();
        store.en_panne(true);
        let verdict = memoire.memoriser("this-rs", "un fait qui ne sera pas écrit");
        assert!(!verdict.visible(), "{verdict:?}");
        match verdict {
            Resultat::AConfirmer {
                raison,
                id,
                reference,
            } => {
                assert!(raison.contains("disque plein"), "{raison}");
                assert!(id.is_some(), "l'identifiant du nœud créé est conservé");
                assert!(reference.is_none(), "pas de référence avant préparation");
            }
            autre => panic!("attendu AConfirmer, mesuré {autre:?}"),
        }
        store.en_panne(false);
        assert!(
            memoire.faits().unwrap().is_empty(),
            "la panne n'a rien écrit"
        );
    }

    #[test]
    fn une_publication_obs_reussie_qui_laisse_le_texte_inchange_ne_confirme_pas() {
        let (store, memoire) = service();
        store.fantome(true);
        let verdict = memoire.memoriser("this-rs", "fait fantôme");
        assert!(!verdict.visible(), "{verdict:?}");
        assert!(memoire.faits().unwrap().is_empty(), "rien n'a été écrit");
    }

    #[test]
    fn une_relecture_qui_ne_correspond_pas_au_texte_n_est_pas_confirmee() {
        let (store, memoire) = service();
        store.falsifie(true);
        let verdict = memoire.memoriser("this-rs", "le fait que j'ai demandé");
        assert!(!verdict.visible(), "{verdict:?}");
        match verdict {
            Resultat::AConfirmer { raison, .. } => {
                assert!(raison.contains("ne correspond pas"), "{raison}")
            }
            autre => panic!("attendu AConfirmer, mesuré {autre:?}"),
        }
    }

    #[test]
    fn une_erreur_de_lecture_n_est_pas_un_resultat_aucun_souvenir() {
        // Une lecture en échec ne doit PAS produire « aucun souvenir » : le rappel signale
        // l'impossibilité de lire, au lieu de rendre silencieusement une liste vide.
        let (store, memoire) = service();
        store.lecture_en_panne(true);
        let resultat = memoire.rappeler("this-rs", "déploiement", 5);
        assert!(
            resultat.is_err(),
            "une lecture impossible doit être une erreur, mesuré {resultat:?}"
        );
    }

    #[test]
    fn reviser_change_la_version_courante_et_le_rappel_sert_la_corrigee() {
        let (_, memoire) = service();
        let Resultat::Ecrit { id, .. } = memoire.memoriser("this-rs", "le port est 8080") else {
            panic!("l'enregistrement doit réussir");
        };
        let verdict = memoire.reviser("this-rs", id, "le port est 9090");
        assert!(verdict.visible(), "{verdict:?}");

        let rappels = memoire
            .rappeler("this-rs", "quel est le port ?", 3)
            .unwrap();
        assert_eq!(rappels.len(), 1);
        assert_eq!(
            rappels[0].texte, "le port est 9090",
            "le rappel sert la correction"
        );
    }

    #[test]
    fn reviser_un_fait_absent_est_refuse_et_ne_cree_rien() {
        let (_, memoire) = service();
        let verdict = memoire.reviser("this-rs", 4242, "un texte");
        assert!(matches!(verdict, Resultat::Refuse { .. }), "{verdict:?}");
        assert!(memoire.faits().unwrap().is_empty());
    }

    #[test]
    fn une_question_sans_rapport_ne_rappelle_rien() {
        let (_, memoire) = service();
        memoire.memoriser("this-rs", "le déploiement passe par Caddy");
        assert!(
            memoire
                .rappeler("this-rs", "météo demain", 5)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn plusieurs_souvenirs_contribuent_et_sont_classees() {
        let (_, memoire) = service();
        memoire.memoriser("this-rs", "le déploiement passe par Caddy sur le port 443");
        memoire.memoriser("this-rs", "le déploiement est signé par Developer ID");
        memoire.memoriser("autre", "la recette de la tarte tatin");
        let rappels = memoire
            .rappeler("this-rs", "comment se passe le déploiement ?", 5)
            .unwrap();
        assert_eq!(rappels.len(), 2, "{rappels:?}");
        assert!(rappels.iter().all(|r| r.texte.contains("déploiement")));
        assert!(rappels[0].score >= rappels[1].score);
    }

    #[test]
    fn deux_projets_avec_des_faits_proches_ne_fuient_pas() {
        let (_, memoire) = service();
        memoire.memoriser("this-rs", "le déploiement passe par Caddy");
        memoire.memoriser("atelier", "le déploiement passe par Caddy et par la forge");

        let cote_this = memoire
            .rappeler("this-rs", "le déploiement passe par quoi ?", 5)
            .unwrap();
        let cote_atelier = memoire
            .rappeler("atelier", "le déploiement passe par quoi ?", 5)
            .unwrap();

        assert_eq!(cote_this.len(), 1, "{cote_this:?}");
        assert_eq!(cote_atelier.len(), 1, "{cote_atelier:?}");
        assert!(cote_this[0].texte.contains("Caddy") && !cote_this[0].texte.contains("forge"));
        assert!(cote_atelier[0].texte.contains("forge"));
    }

    #[test]
    fn un_projet_vide_ne_rappelle_rien_pas_tous_les_projets() {
        let (_, memoire) = service();
        memoire.memoriser("this-rs", "le déploiement passe par Caddy");
        assert!(
            memoire
                .rappeler("", "le déploiement", 5)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn une_correction_ne_change_pas_le_projet_du_fait() {
        let (_, memoire) = service();
        let Resultat::Ecrit { id, .. } = memoire.memoriser("this-rs", "le port est 8080") else {
            panic!("l'écriture doit réussir");
        };
        assert!(memoire.reviser("this-rs", id, "le port est 9090").visible());
        let faits = memoire.faits().unwrap();
        assert_eq!(faits[0].2, "this-rs", "le fait reste dans son projet");
        assert_eq!(faits[0].1, "le port est 9090");
    }

    #[test]
    fn une_correction_visant_un_autre_projet_est_refusee() {
        let (_, memoire) = service();
        let Resultat::Ecrit { id, .. } = memoire.memoriser("this-rs", "le port est 8080") else {
            panic!("l'écriture doit réussir");
        };
        let verdict = memoire.reviser("atelier", id, "le port est 1");
        assert!(matches!(verdict, Resultat::Refuse { .. }), "{verdict:?}");
        assert_eq!(
            memoire.faits().unwrap()[0].1,
            "le port est 8080",
            "rien n'a été corrigé"
        );
    }

    #[test]
    fn un_fait_vide_ou_sans_projet_est_refuse_avant_toute_ecriture() {
        let (store, memoire) = service();
        assert!(matches!(
            memoire.memoriser("this-rs", "   "),
            Resultat::Refuse { .. }
        ));
        assert!(matches!(
            memoire.memoriser("  ", "un fait"),
            Resultat::Refuse { .. }
        ));
        assert!(store.faits.lock().unwrap().is_empty(), "rien n'a été écrit");
    }

    /// L'identité logique de l'hôte, portée telle quelle par le service — jamais fabriquée ici.
    const K_TEST: u128 = 0xABCD_EF01_2345_6789_ABCD_EF01_2345_6789;

    /// L'hôte qui compte ses inscriptions, sans jamais les accepter comme preuve de mutation.
    struct InscriptionCompteur(AtomicU64);

    impl InscriptionCompteur {
        fn appels(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }
    }

    impl InscriptionAttendu for InscriptionCompteur {
        fn inscrire(&self, _attendu: &AttenduTentative) -> Result<(), String> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn reviser_inscrit_refuse_un_texte_vide_avant_toute_inscription() {
        let (store, memoire) = service();
        let Resultat::Ecrit { id, .. } = memoire.memoriser("this-rs", "le port est 8080") else {
            panic!("l'écriture doit réussir");
        };
        let compteur = InscriptionCompteur(AtomicU64::new(0));
        match memoire.reviser_inscrit("this-rs", id, "   ", K_TEST, &compteur) {
            Resultat::Refuse { raison } => assert!(raison.contains("correction vide"), "{raison}"),
            autre => panic!("attendu un refus de validation, mesuré {autre:?}"),
        }
        assert_eq!(
            compteur.appels(),
            0,
            "aucune inscription sur une entrée invalide"
        );
        assert_eq!(
            store.lire(id).expect("lu"),
            Some(("le port est 8080".to_string(), "this-rs".to_string())),
            "rien n'a bougé"
        );
    }

    #[test]
    fn reviser_inscrit_sur_un_stockage_non_adapte_refuse_sans_corriger_ni_inscrire() {
        // Le backend HÉRITE du défaut du trait : `SansRevisionInscrite` n'a AUCUN override de
        // `corriger_inscrit` — ce n'est donc PAS un override déguisé.
        let store = Arc::new(StoreFaux::neuf());
        let backend: Arc<dyn StockageFait> = Arc::new(SansRevisionInscrite(store.clone()));
        let memoire = Memoire::new(backend);
        let Resultat::Ecrit { id, .. } = memoire.memoriser("this-rs", "le port est 8080") else {
            panic!("l'écriture doit réussir");
        };
        let compteur = InscriptionCompteur(AtomicU64::new(0));
        match memoire.reviser_inscrit("this-rs", id, "le port est 9090", K_TEST, &compteur) {
            Resultat::Refuse { raison } => {
                assert!(raison.contains("révision inscrite"), "{raison}")
            }
            autre => panic!("attendu un refus du stockage non adapté, mesuré {autre:?}"),
        }
        assert_eq!(compteur.appels(), 0, "l'inscription n'a jamais été appelée");
        assert_eq!(
            store.lire(id).expect("lu"),
            Some(("le port est 8080".to_string(), "this-rs".to_string())),
            "le fait antérieur est intact : ni corriger, ni inscrire"
        );
    }

    #[test]
    fn reviser_inscrit_propage_l_indetermination_du_stockage_sans_inscrire() {
        let (store, memoire) = service();
        let Resultat::Ecrit { id, .. } = memoire.memoriser("this-rs", "le port est 8080") else {
            panic!("l'écriture doit réussir");
        };
        store.en_panne(true);
        let compteur = InscriptionCompteur(AtomicU64::new(0));
        match memoire.reviser_inscrit("this-rs", id, "le port est 9090", K_TEST, &compteur) {
            Resultat::AConfirmer {
                raison,
                id: fid,
                reference,
            } => {
                assert!(raison.contains("disque plein"), "{raison}");
                assert_eq!(fid, Some(id), "l'identifiant est conservé");
                assert!(reference.is_none(), "pas de référence avant préparation");
            }
            autre => panic!("attendu AConfirmer, mesuré {autre:?}"),
        }
        assert_eq!(compteur.appels(), 0, "l'inscription n'a jamais été appelée");
        store.en_panne(false);
        assert_eq!(
            store.lire(id).expect("lu"),
            Some(("le port est 8080".to_string(), "this-rs".to_string())),
            "le fait antérieur est intact"
        );
    }
}
