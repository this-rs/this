//! **T3 — observations durables : la couture du consommateur.**
//!
//! Ce module ne définit AUCUNE règle cognitive. Il nomme une fois pour toutes les
//! types du registre `SubstrateAtomicEventLedger` (crate `obrain-cognitive`,
//! commit épinglé `c00d221b`) que `this-rs` consomme, et expose LE point de
//! construction qui manquait : `ObrainStore` → registre durable.
//!
//! # Pourquoi une couture, et pas un `use` dans un test
//!
//! La feature `obrain-cognitive` de ce manifeste est un **alias de compatibilité**
//! (`obrain-cognitive = ["obrain"]`) : elle n'apporte aucun crate. Sans ce module,
//! `SubstrateAtomicEventLedger` n'est nommable nulle part dans le crate, et une
//! dépendance qui n'est nommée que dans `tests/` est, pour `cargo`, une dépendance
//! inutilisée. La couture est donc l'endroit où l'export est *réellement* consommé.
//!
//! # Les quatre grandeurs, à ne jamais confondre
//!
//! | grandeur | type | ce qu'elle identifie | ce qu'elle n'est PAS |
//! |---|---|---|---|
//! | **clé de routage** | `String` (`TurnSignature::arm_key()` ou `CLASSE_INCONNUE`) | la FAMILLE DE BRAS lue par le scoreur | une identité : deux tours sans connaissance partagent `repr.unknown` |
//! | **classe cognitive** | `Option<LearnedClass>` | une connaissance CONSTITUÉE (prototype enregistré) | une clé de lecture : `None` est un état de plein droit |
//! | **identité d'attribution** | `Decision::class_key() -> Option<String>` | la classe à laquelle une observation est imputée | la clé lue : elle vaut `None` dès qu'aucune connaissance n'est constituée |
//! | **identité logique d'observation** | [`ObservationId`] (`[u8; 16]`) | l'ÉVÉNEMENT d'observation, indépendant de son contenu | une tentative : un rejeu portant le même `ObservationId` est la MÊME observation |
//!
//! # Ce que le registre garantit, et ce qu'il ne garantit pas
//!
//! Garanti (relu dans `observation_substrate.rs` au SHA épinglé) : identité,
//! définition, révision attendue, état résultant et effet sont écrits dans **une
//! seule bascule** sur UN nœud substrat ; un rejeu de la même identité ne
//! réapplique rien ; un conflit d'identité et un conflit de révision sont deux
//! issues DISTINCTES ; `resolve_on`/`abandon_on` tranchent un état indéterminé.
//!
//! Non garanti : l'atomicité multi-ressources (une application = un nœud) ; les
//! FORMATIONS sur une ressource qui n'est pas un `NodeId` (`apply_formation` du
//! trait est explicitement hors portée, voir la limite 3 du fichier amont) ; la
//! durabilité est celle de la publication native, pas un `fsync` propre.
//!
//! # Domaine d'autorité — ce que `K` est, et ce que `K` n'est pas
//!
//! `ObservationId` est l'identité **canonique dans son domaine d'autorité**.
//! `K` (`u128`) en est la REPRÉSENTATION : il ne porte pas le domaine. Les quatre
//! faits ci-dessous sont MESURÉS au SHA épinglé dans
//! `tests/t3_identite_domaine.rs`, pas déduits :
//!
//! * le registre **durable** déduplique **par ressource** : le même `K` sur une
//!   seconde ressource rend `Applied` une seconde fois ;
//! * le registre **volatil** de référence déduplique **par identité seule** : le
//!   même `K` sur une seconde ressource est refusé (`AlreadyApplied`, ou
//!   `IdentityConflict` si la charge diffère). Les deux DIVERGENT sur ce cas ;
//! * c'est le DURABLE qui est la référence : il ne prétend pas savoir ce qu'il ne
//!   sait pas, et il n'invente pas de conflit ;
//! * donc `K` adresse **une** ressource dans **un** domaine. Réutiliser `K`
//!   ailleurs est une violation de contrat que le registre durable **ne détecte
//!   pas** — d'où la condition ci-dessous, qui n'est PAS encore satisfaite.
//!
//! # Statut de l'autorité de `K` — NON QUALIFIÉE (audit G)
//!
//! **Rien, dans ce contrat, ne suppose qu'une identité durable de `K` est déjà
//! qualifiée.** Le seul producteur existant, `AutoriteK`, est un **compteur sur
//! chemin de fichier** : ni domaine d'autorité, ni verrou d'allocation atomique.
//! Cette couture ne fabrique donc aucune identité — [`observation_identity`] est
//! un pur encodage — et n'alloue rien. Quand UNE implémentation corrigée de `K`
//! sera fournie, elle sera consommée ici ; d'ici là, aucune valeur reçue n'est
//! présentée comme durable.
//!
//! Deux domaines sont DISTINCTS et leur liaison contractuelle **reste à établir** :
//! * le **domaine d'autorité LOGIQUE** des observations — celui dans lequel
//!   `ObservationId` est canonique ;
//! * le **domaine backend PHYSIQUE** Obrain (le magasin auquel un
//!   [`ObservationLedger`] est lié par [`ObservationLedger::from_store`]).
//!
//! `from_store` lie un registre à UN magasin, mais il ne déduit pas le domaine
//! logique de ce magasin, et `observation_identity` ne rattache `K` à aucun
//! backend. Ce module ne crée ni autorité concurrente ni registre cognitif : il
//! nomme des types et encode, c'est tout.
//!
//! La RESSOURCE n'appartient pas à `K` : elle est l'ADRESSAGE. [`resource_of_node`]
//! encode un identifiant de nœud ; il ne participe pas à l'identité.
//!
//! Corollaire **non tranché** par cette vague : la correspondance `K → ressource`
//! doit elle-même être durable et rejouable. Si un essai recrée un nœud après un
//! crash survenu avant l'application, le même `K` s'appliquera sur deux ressources
//! — exactement le cas mesuré. On ne peut pas dériver la ressource de `K` (le
//! magasin alloue les identifiants), et tenir un index `K → ressource` serait un
//! SECOND registre, ce que la consigne interdit. Le choix appartient à l'autorité
//! de domaine, avec le contrat T3.
//!
//! # L'identité logique est FOURNIE, jamais devinée
//!
//! [`observation_identity`] convertit un `u128` fourni par l'appelant. Ce module
//! ne fabrique aucun identifiant : ni `pid` + compteur (réutilisable, non
//! persistant, donc pas une preuve d'unicité), ni troncature d'un identifiant plus
//! large, ni second registre d'allocation. L'allocation et sa persistance durable
//! appartiennent à l'autorité qui possède le `u128` — et l'écriture de l'identité
//! est déjà atomique avec celle de l'effet dans `apply_event`, donc « persistée
//! avant publication » par construction.

use std::sync::Arc;

use crate::storage::obrain::ObrainStore;

pub use obrain_cognitive::engram::{
    AbandonOutcome, AtomicEventLedger, CognitiveObservationAdapter, InMemoryAtomicEventLedger,
    LedgerOutcome, ObservationDefinition, ObservationId, ObservationOutcome, ResolvedState,
    ResultingState, SourceRevision, SubstrateAtomicEventLedger,
};

/// Le registre durable, construit sur le substrat d'un magasin obrain.
///
/// Un seul registre par magasin : il n'y a pas de second registre à tenir
/// synchronisé (c'était le défaut des séquences « lire puis écrire » : la
/// déduplication par relecture n'est pas atomique).
pub struct ObservationLedger {
    ledger: Arc<SubstrateAtomicEventLedger>,
}

impl ObservationLedger {
    /// Construit le registre sur le substrat de `store`.
    ///
    /// Refus **nommé** quand le magasin n'expose pas de substrat : un registre
    /// « en mémoire » présenté comme durable serait exactement le mensonge que
    /// `InMemoryAtomicEventLedger` documente.
    pub fn from_store(store: &ObrainStore) -> Result<Self, String> {
        let substrate = store.db().substrate_handle().ok_or_else(|| {
            "ce magasin obrain n'expose pas de substrat : l'observation durable exige \
             l'autorité transactionnelle native (capturer_precondition / \
             preparer_transformation / publier_si_precondition_intacte)"
                .to_string()
        })?;
        Ok(Self {
            ledger: Arc::new(SubstrateAtomicEventLedger::new(substrate)),
        })
    }

    /// La primitive générique (octets opaques) — pour un appelant qui sérialise
    /// lui-même ses concepts.
    pub fn ledger(&self) -> &SubstrateAtomicEventLedger {
        &self.ledger
    }

    /// L'adaptateur cognitif : sérialise `ObservationId` / `ObservationDefinition`
    /// / `ResultingState` et interprète les issues.
    pub fn adapter(&self) -> CognitiveObservationAdapter<Arc<SubstrateAtomicEventLedger>> {
        CognitiveObservationAdapter::new(Arc::clone(&self.ledger))
    }

    /// La révision courante de la ressource.
    pub fn revision(&self, resource: &[u8]) -> Result<u64, String> {
        self.ledger.resource_revision(resource)
    }
}

/// L'identité logique d'observation, à partir du `u128` que l'appelant possède.
///
/// C'est un **encodage**, pas une allocation, et **pas une preuve d'unicité** :
/// voir « Domaine d'autorité » ci-dessus. La correspondance avec le `K` de la
/// réconciliation est directe (même largeur, même convention big-endian) : deux
/// grandeurs distinctes, un seul espace de valeurs, aucun texte intermédiaire.
///
/// `K` n'est **pas encore une identité durable qualifiée** (audit G : `AutoriteK`
/// est un compteur sur chemin de fichier, sans domaine ni verrou atomique). Cette
/// fonction n'en est pas une : c'est un encodage pur, aucun état, aucune
/// allocation. Sous la condition qu'une autorité de `K` qualifiée fournisse la
/// valeur, alors `K` est unique **dans ce domaine** ; ce domaine n'est pas dans la
/// valeur. Le même `K` sur une autre ressource n'est pas un rejeu : c'est une
/// seconde observation, et le registre durable l'appliquera.
pub fn observation_identity(k: u128) -> ObservationId {
    ObservationId::from_u128(k)
}

/// L'identifiant de RESSOURCE attendu par le registre pour un nœud substrat :
/// 8 octets big-endian. Le registre refuse toute autre longueur par un nom
/// précis (`decoder_cible`) — on ne devine donc pas, on encode ici.
pub fn resource_of_node(node: u64) -> [u8; 8] {
    node.to_be_bytes()
}
