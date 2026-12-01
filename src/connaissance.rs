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
//!   comprise. Une définition incomplète ou divergente n'est jamais rendue.
//! - Une construction interrompue (état `pending`) est **signalée**
//!   ([`ErreurComposition::Incomplete`]), jamais abandonnée automatiquement : ce module
//!   n'expose pas l'abandon.
//! - `construct` d'Obrain n'est ni transactionnel ni sérialisé entre appelants : deux
//!   `composer` concurrents d'une même définition ne sont pas garantis (limite d'Obrain, non
//!   masquée ici). L'appelant sérialise.
//! - La projection ([`Connaissances::feuilles`]) ne suit que les arêtes `member`/`child` ; un
//!   cycle, une référence absente ou une cible qui n'est pas une connaissance est refusé.
//! - La COMPLÉTUDE STRUCTURELLE est vérifiée, transitivement : la connaissance et toutes ses
//!   sous-connaissances doivent porter le marqueur `complete`. Un parent publié qui
//!   référence un enfant `pending` est refusé, et le composant fautif est nommé.
//!
//! ## Limites, nommées plutôt que masquées
//!
//! - **Le port n'est pas une ACL.** Il ne juge que la COMPLÉTUDE STRUCTURELLE. Les droits
//!   sur la racine et sur les références appartiennent à l'autorité de l'hôte (Atelier).
//! - **`complete` est un état STRUCTUREL, pas une durabilité.** Le marqueur dit que toutes
//!   les arêtes ont été posées, rien de plus. Un échec d'`append` WAL sur un magasin
//!   INSCRIPTIBLE peut laisser une définition marquée `complete` lisible EN MÉMOIRE : la
//!   façade ne peut pas distinguer « écrite » de « écrite et durable ». Ce qui est refusé
//!   ici est ce qui est CONSTATABLE — magasin non écrivable, structure non complète,
//!   composant non complet. La durabilité après échec d'écriture demande une primitive
//!   amont (verdict de publication par nœud, contre-épreuve native f741) ; ce module ne la
//!   revendique pas et ne doit pas être lu comme la certifiant.
//! - **« Aucun refus ne mute » n'est PAS une garantie générale.** Ce qui est prouvé ici est
//!   que les refus de CE module n'écrivent rien : le pré-contrôle des descendants et le
//!   refus d'un magasin non écrivable précèdent `construct`, et les lectures
//!   (`definition`, `feuilles`, rappel) n'écrivent jamais. En amont, `construct` natif peut
//!   créer des nœuds avant d'échouer sur une référence absente, et `migrate_encoding` peut
//!   muter un `pending` legacy avant de refuser. Ces cas-là ne sont pas couverts.

use std::collections::BTreeSet;

use obrain_common::types::NodeId;
use obrain_engine::composition::Composition;
pub use obrain_engine::composition::{ChildRef, KnowledgeSpec, Relation, ResolveError};

use crate::storage::ObrainStore;

/// Pourquoi une composition est refusée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErreurComposition {
    /// Une connaissance de la structure n'est pas publiée : construction interrompue
    /// (`IncompleteConstruction`) ou descendant resté `pending` (`NotPublished`). Le nœud
    /// fautif est nommé — c'est à l'hôte de décider s'il peut le divulguer.
    Incomplete(NodeId),
    /// La définition relue diffère de celle demandée : elle n'est pas rendue.
    Divergente {
        id: NodeId,
        attendue: String,
        relue: String,
    },
    /// Refus nommé du moteur (cycle, référence absente, multiplicité nulle…).
    Moteur(ResolveError),
    /// Le magasin n'est pas ÉCRIVABLE : les écritures de `construct` ne seraient pas
    /// persistées, et la relecture porterait sur l'état EN MÉMOIRE. Rien n'est écrit.
    NonEcrivable,
}

impl From<ResolveError> for ErreurComposition {
    fn from(e: ResolveError) -> Self {
        match e {
            ResolveError::IncompleteConstruction(id) => Self::Incomplete(id),
            // Depuis Obrain #469, c'est `resolve` qui refuse un DESCENDANT `pending`
            // (`NotPublished`), avant la vérification de complétude de la façade. C'est le
            // même fait que `IncompleteConstruction` — une structure qui n'est pas publiée,
            // avec le nœud fautif — donc le même variant : laisser filer un `Moteur(...)`
            // obligerait chaque consommateur à connaître un détail du moteur pour nommer le
            // nœud, et faisait tomber `feuilles` dans le refus uniforme du premier d'entre
            // eux (Atelier, `consultation_composition`).
            ResolveError::NotPublished(id) => Self::Incomplete(id),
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
    store: &'a ObrainStore,
    comp: Composition<'a>,
}

impl<'a> Connaissances<'a> {
    /// Sur le magasin déjà ouvert : aucun second moteur.
    pub fn sur(store: &'a ObrainStore) -> Self {
        Self {
            store,
            comp: Composition::new(store.db()),
        }
    }

    /// Compose (ou retrouve) la connaissance de cette définition, puis la RELIT : seule une
    /// définition relue identique est rendue. Deux définitions identiques → le même nœud.
    pub fn composer(&self, spec: &KnowledgeSpec) -> Result<Composee, ErreurComposition> {
        // La relecture ci-dessous prouve que le MOTEUR tient la définition, pas qu'elle
        // est DURABLE : `construct` ne rend aucune erreur d'écriture (`create_node` du
        // substrat rend un identifiant brut), et `read_spec` relit l'état EN MÉMOIRE.
        // Sur un magasin non écrivable, `composer` rendrait donc une composition jamais
        // publiée, que `RappelCompose` servirait ensuite comme un fait. On refuse avant.
        // Une multiplicité nulle est une erreur de la DÉFINITION, pas du graphe : elle se
        // dit avant tout parcours, dans le même ordre que `construct`.
        if spec.children.values().any(|&n| n == 0) || spec.relations.values().any(|&n| n == 0) {
            return Err(ErreurComposition::Moteur(ResolveError::InvalidMultiplicity));
        }
        if self.store.is_read_only() {
            return Err(ErreurComposition::NonEcrivable);
        }
        // Les sous-connaissances FOURNIES sont vérifiées AVANT d'écrire quoi que ce soit :
        // composer un parent qui référence une structure inachevée produirait une
        // connaissance dont la projection n'est pas exposable — et aurait déjà écrit.
        for enfant in spec.children.keys() {
            self.verifier_complete(enfant.target)?;
        }
        let id = self.comp.construct(spec)?;
        // `construct` RÉUTILISE un nœud lisible trouvé par sa clé : un `pending` cohérent
        // (toutes ses arêtes écrites, marqueur manquant) est rendu tel quel, sans être
        // complété. Sans ce garde, `composer` rendrait un `Composee` pour une connaissance
        // que `construct` n'a jamais publiée.
        if self.etat(id).as_deref() != Some(ETAT_COMPLET) {
            return Err(ErreurComposition::Incomplete(id));
        }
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
    ///
    /// Une connaissance dont la structure n'est pas COMPLÈTE est refusée
    /// ([`ErreurComposition::Incomplete`]).
    /// `read_spec` et `resolve` peuvent réussir sur une construction `pending` — la
    /// dernière arête est écrite AVANT le marqueur `complete` — et exposer sa projection
    /// reviendrait à publier ce que `construct` n'a jamais publié. Un nœud sans marqueur
    /// d'état n'est pas servi non plus : sa complétude n'est pas constatée.
    pub fn feuilles(&self, id: NodeId) -> Result<BTreeSet<NodeId>, ErreurComposition> {
        // `resolve` d'ABORD : il nomme les refus qu'il sait voir (cycle, référence
        // absente, cible non-connaissance) — la vérification de complétude passerait
        // devant eux avec un motif moins précis.
        let feuilles = self.comp.resolve(id)?;
        // PUIS la complétude, transitive : c'est ce que `resolve` ne voit pas
        // (`pending` d'un composant, clé divergente d'un enfant).
        self.verifier_complete(id)?;
        Ok(feuilles)
    }

    /// La connaissance et TOUTES ses sous-connaissances (transitivement) sont-elles
    /// complètes ? Un parent `complete` peut référencer un enfant `pending`, et `resolve`
    /// le traverse sans le dire : vérifier la seule racine ne suffirait pas.
    fn verifier_complete(&self, id: NodeId) -> Result<(), ErreurComposition> {
        let mut vus = BTreeSet::new();
        let mut pile = vec![id];
        while let Some(courant) = pile.pop() {
            if !vus.insert(courant) {
                continue; // cycle : déjà visité, `resolve` le refusera de son côté
            }
            match self.definition(courant) {
                Ok(def) => {
                    for enfant in def.children.keys() {
                        pile.push(enfant.target);
                    }
                }
                // TOUT refus de LECTURE est propagé, sans spécialiser un motif : `read_spec`
                // contrôle des choses que la DFS de `resolve` ne contrôle pas (clé persistée
                // divergente, rôle de sous-connaissance non textuel, …). Sauter le nœud
                // masquerait ses descendants, et un `pending` pourrait être servi.
                //
                // Deux motifs font exception, parce qu'ils ne disent pas « incomplet » mais
                // « ce n'est pas une connaissance » : `resolve` les nomme déjà (il tourne
                // AVANT dans `feuilles`), et `construct` les nomme dans le pré-contrôle de
                // `composer`. On les laisse passer SANS le contrôle d'état, pour ne pas les
                // convertir en `Incomplete`.
                Err(ErreurComposition::Moteur(
                    ResolveError::RootMissing(_) | ResolveError::RootNotKnowledge(_),
                )) => continue,
                Err(refus) => return Err(refus),
            }
            if self.etat(courant).as_deref() != Some(ETAT_COMPLET) {
                return Err(ErreurComposition::Incomplete(courant));
            }
        }
        Ok(())
    }

    /// L'état de construction relu (`pending` / `complete`), distinct de l'identité.
    pub fn etat(&self, id: NodeId) -> Option<String> {
        self.comp.construction_state_of(id)
    }
}

// ── Le raccord du harnais : la LECTURE, jamais l'écriture ────────────────────

/// Le marqueur d'une construction **STRUCTURELLEMENT COMPLÈTE** : `construct` l'écrit
/// en dernier, une fois toutes ses arêtes posées. C'est un état de la STRUCTURE, pas une
/// preuve de durabilité : un échec d'écriture peut laisser ce marqueur lisible en mémoire,
/// et le pin `459e3c02` n'offre aucun verdict de publication par `NodeId`. Ce que ce
/// module certifie est donc « la structure est complète », jamais « c'est durable ».
pub const ETAT_COMPLET: &str = "complete";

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
            // Une connaissance n'est un FAIT que si sa structure est COMPLÈTE. `read_spec` et
            // `resolve` réussissent sur une construction `pending` dès que la dernière
            // arête est écrite, avant le marqueur `complete` : sans ce garde, le port
            // servirait ce que `construct` n'a jamais publié.
            //
            // Le port n'est PAS une ACL : il ne juge que la COMPLÉTUDE STRUCTURELLE. Les
            // droits sur la racine et les références relèvent de l'hôte (Atelier).
            if self.conn.etat(node).as_deref() != Some(ETAT_COMPLET) {
                continue;
            }
            // Le refus de résolution n'est PAS « zéro feuille ». Un cycle, une référence
            // absente ou une multiplicité nulle rendent la projection indisponible : servir
            // un fait dirait « connaissance lue, complète, sans participant », ce qui serait
            // faux. On ne sert rien ; le harnais la dira INTROUVABLE, ce qui est exact.
            let Ok(feuilles) = self.conn.feuilles(node) else {
                continue;
            };
            let feuilles = feuilles.len();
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
                     occurrence(s) · {} relation(s) · {} feuille(s) résolues · structure complète{}",
                    def.members.len(),
                    def.children.len(),
                    def.children_total(),
                    def.relations_total(),
                    feuilles,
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
