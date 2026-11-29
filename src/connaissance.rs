//! Les CONNAISSANCES COMPOSÉES du consommateur : une sous-connaissance référencée par
//! plusieurs chemins et rôles, relue après réouverture, projetée transitivement.
//!
//! ## Ce que ce module est, et ce qu'il n'est pas
//!
//! Une façade mince sur [`obrain_engine::composition::Composition`] (Obrain #416). Il
//! n'ajoute **aucun moteur, aucun registre d'identité, aucune autorité de réservation** :
//! l'identité d'entité est le `NodeId`, l'identité de définition est
//! [`KnowledgeSpec::structural_key`], toutes deux d'Obrain. Il ne fait que fixer, pour le
//! consommateur (Atelier), le contrat de ce qu'on peut **publier** et de ce qui est **refusé**.
//!
//! ## Le contrat
//!
//! - [`Connaissances::composer`] ne rend une connaissance qu'après l'avoir **relue** : la
//!   définition relue (`read_spec`) doit être exactement celle demandée, clé structurelle
//!   comprise. Une définition incomplète ou divergente n'est jamais publiée.
//! - Une construction interrompue (état `pending`) est **signalée**
//!   ([`ErreurComposition::Incomplete`]), jamais abandonnée automatiquement : ce module
//!   n'expose pas l'abandon.
//! - `construct` d'Obrain n'est ni transactionnel ni sérialisé entre appelants : deux
//!   `composer` concurrents d'une même définition ne sont pas garantis (limite d'Obrain, non
//!   masquée ici). L'appelant sérialise.
//! - La projection ([`Connaissances::feuilles`]) ne suit que les arêtes `member`/`child` ; un
//!   cycle, une référence absente ou une cible qui n'est pas une connaissance est refusé.

use std::collections::BTreeSet;

use obrain_common::types::NodeId;
use obrain_engine::composition::Composition;
pub use obrain_engine::composition::{ChildRef, KnowledgeSpec, Relation, ResolveError};

use crate::storage::ObrainStore;

/// Pourquoi une composition est refusée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErreurComposition {
    /// Une construction interrompue occupe la clé : jamais abandonnée automatiquement.
    Incomplete(NodeId),
    /// La définition relue diffère de celle demandée : non publiée.
    Divergente {
        id: NodeId,
        attendue: String,
        relue: String,
    },
    /// Refus nommé du moteur (cycle, référence absente, multiplicité nulle…).
    Moteur(ResolveError),
}

impl From<ResolveError> for ErreurComposition {
    fn from(e: ResolveError) -> Self {
        match e {
            ResolveError::IncompleteConstruction(id) => Self::Incomplete(id),
            autre => Self::Moteur(autre),
        }
    }
}

/// Une connaissance composée, relue et complète.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composee {
    pub id: NodeId,
    /// La clé structurelle (identité de la définition).
    pub cle: String,
}

/// L'accès du consommateur aux connaissances composées d'un magasin Obrain ouvert.
pub struct Connaissances<'a> {
    comp: Composition<'a>,
}

impl<'a> Connaissances<'a> {
    /// Sur le magasin déjà ouvert : aucun second moteur.
    pub fn sur(store: &'a ObrainStore) -> Self {
        Self {
            comp: Composition::new(store.db()),
        }
    }

    /// Compose (ou retrouve) la connaissance de cette définition, puis la RELIT : seule une
    /// définition relue identique est rendue. Deux définitions identiques → le même nœud.
    pub fn composer(&self, spec: &KnowledgeSpec) -> Result<Composee, ErreurComposition> {
        let id = self.comp.construct(spec)?;
        let relue = self.comp.read_spec(id)?;
        let (attendue, lue) = (spec.structural_key(), relue.structural_key());
        if &relue != spec || attendue != lue {
            return Err(ErreurComposition::Divergente {
                id,
                attendue,
                relue: lue,
            });
        }
        Ok(Composee { id, cle: attendue })
    }

    /// La définition DIRECTE, relue en lecture seule (rôles et multiplicités compris).
    pub fn definition(&self, id: NodeId) -> Result<KnowledgeSpec, ErreurComposition> {
        Ok(self.comp.read_spec(id)?)
    }

    /// Les participants feuilles, par résolution transitive des sous-connaissances.
    pub fn feuilles(&self, id: NodeId) -> Result<BTreeSet<NodeId>, ErreurComposition> {
        Ok(self.comp.resolve(id)?)
    }

    /// L'état de construction relu (`pending` / `complete`), distinct de l'identité.
    pub fn etat(&self, id: NodeId) -> Option<String> {
        self.comp.construction_state_of(id)
    }
}

// ── Le raccord du harnais : la LECTURE, jamais la publication ────────────────

/// Le préfixe par lequel une conversation cite une connaissance composée.
pub const PREFIXE_ID: &str = "#connaissance:";

/// L'id d'une connaissance, sous la forme qu'exige la grammaire de citation du
/// harnais (`#kind:` + 36 caractères hexa en `8-4-4-4-12` — `recall::is_uuid`).
///
/// L'encodage est une **bijection** sur `NodeId::as_u64()`, pas une identité : les
/// 16 chiffres hexa du `u64` occupent les trois premiers groupes (`8+4+4`), les deux
/// derniers sont nuls. Trois raisons de ne pas citer le nombre nu :
/// la grammaire du harnais le rejetterait comme malformé ; `engram:N` est un piège
/// d'analyse numérique du substrat ; et une forme à largeur fixe ne tronque jamais
/// l'identifiant, quel que soit l'`u64`.
pub fn id_de(id: NodeId) -> String {
    let n = id.as_u64();
    format!(
        "{PREFIXE_ID}{:08x}-{:04x}-{:04x}-0000-000000000000",
        (n >> 32) as u32,
        ((n >> 16) & 0xffff) as u16,
        (n & 0xffff) as u16
    )
}

/// La réciproque stricte de [`id_de`] : largeurs exactes, groupes nuls exigés.
/// Tout le reste rend `None` (un id d'une autre espèce n'est pas à nous).
pub fn id_vers_noeud(id: &str) -> Option<NodeId> {
    let u = id.strip_prefix(PREFIXE_ID)?;
    let parts: Vec<&str> = u.split('-').collect();
    if parts.len() != 5
        || [8, 4, 4].iter().zip(&parts).any(|(n, p)| p.len() != *n)
        || parts[3] != "0000"
        || parts[4] != "000000000000"
        || !parts[..3]
            .iter()
            .all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    let n = u64::from_str_radix(parts[0], 16).ok()? << 32
        | u64::from_str_radix(parts[1], 16).ok()? << 16
        | u64::from_str_radix(parts[2], 16).ok()?;
    Some(NodeId::new(n))
}

/// Le raccord au port de rappel du harnais
/// ([`Recall`](this_harness::Recall)) : ce que le cycle d'un tour consulte
/// quand une conversation cite `#connaissance:<n>`.
///
/// ## Lecture SEULE, par construction
///
/// Ce type n'expose que [`Connaissances::definition`], [`Connaissances::feuilles`]
/// et [`Connaissances::etat`] — les trois lectures. Il **ne compose jamais** :
/// `construct` d'Obrain ne promet ni atomicité ni sérialisation entre appelants
/// (cf. en-tête du module), donc publier depuis un tour rendrait une panne de
/// persistance indistinguable d'un refus cognitif, et deux tours concurrents
/// pourraient s'entrelacer sur la même clé. La composition reste un acte
/// explicite de l'hôte ([`Connaissances::composer`]), hors du cycle d'un tour.
pub struct RappelCompose<'a> {
    conn: Connaissances<'a>,
}

impl<'a> RappelCompose<'a> {
    /// Sur le magasin déjà ouvert : aucune autorité de graphe supplémentaire.
    pub fn sur(store: &'a ObrainStore) -> Self {
        Self {
            conn: Connaissances::sur(store),
        }
    }
}

#[async_trait::async_trait(?Send)]
impl this_harness::Recall for RappelCompose<'_> {
    async fn recall(&self, ids: &[String]) -> Vec<this_harness::Fact> {
        let mut faits = Vec::new();
        for id in ids {
            // Un id d'une autre espèce (`#note:…`) ne nous appartient pas : le
            // harnais le dira « introuvable », ce qui est exact.
            let Some(node) = id_vers_noeud(id) else {
                continue;
            };
            let Ok(def) = self.conn.definition(node) else {
                continue;
            };
            // Le refus de résolution n'est PAS « zéro feuille ». Un cycle, une
            // référence absente, une multiplicité nulle ou une construction encore
            // `pending` rendent la projection indisponible : servir un fait dirait
            // « connaissance lue, complète, sans participant », ce qui serait faux.
            // On ne sert rien ; le harnais la dira INTROUVABLE, ce qui est exact.
            let Ok(feuilles) = self.conn.feuilles(node) else {
                continue;
            };
            let feuilles = feuilles.len();
            let etat = self.conn.etat(node).unwrap_or_else(|| "inconnu".into());
            let roles: BTreeSet<&str> = def
                .children
                .keys()
                .filter_map(|c| c.role.as_deref())
                .collect();
            let roles = if roles.is_empty() {
                String::new()
            } else {
                format!(
                    " · rôles {}",
                    roles.iter().take(5).copied().collect::<Vec<_>>().join("/")
                )
            };
            faits.push(this_harness::Fact {
                id: id.clone(),
                kind: "connaissance".into(),
                fact: format!(
                    "connaissance composée · {} membre(s) · {} enfant(s) distincts en {} \
                     occurrence(s) · {} relation(s) · {} feuille(s) résolues · état {}{}",
                    def.members.len(),
                    def.children.len(),
                    def.children_total(),
                    def.relations_total(),
                    feuilles,
                    etat,
                    roles
                ),
                // La lecture n'est pas un événement daté : on dit ce qu'on sait.
                as_of: "lu à cette consultation".into(),
                source: "obrain".into(),
            });
        }
        faits
    }
}
