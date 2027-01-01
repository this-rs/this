//! Le raisonnement vérifié branché sur le graphe d'affirmations d'un store Obrain.
//!
//! Un store qui tient des affirmations, des observations et les arêtes qui les lient est
//! déjà une théorie : une affirmation ne tient pas sans celle dont elle dépend, une
//! observation en réfute une autre, une troisième en est une raison. [`Affirmations`] dit
//! au solveur comment lire ce store ; [`outil`] en fait l'outil `resolve_claims` du
//! harnais. À chaque appel il part des nœuds que l'appel nomme, suit les arêtes dans les
//! deux sens et ne lit rien d'autre : le temps d'un appel suit ce dont il parle, pas la
//! taille du store. [`outil_diagnostic`] est l'autre question : où le store, lu en entier,
//! ne tient pas debout.
//!
//! ```ignore
//! use this::raisonnement::{outil, Nomenclature};
//! let outils = Toolboxes::new().with(Rc::new(outil(store.clone(), Nomenclature::default())?));
//! ```
//!
//! Le modèle ne peut rien ajouter au certain : ce qu'il affirme est tenu pour une
//! supposition, et ce que le store tient ne lui cède jamais en premier. Un appel ne change
//! rien au store.
//!
//! [`Nomenclature`] nomme les labels et les arêtes. Sa valeur par défaut est la couche
//! conceptuelle telle qu'elle est écrite aujourd'hui : nœuds `Event`, `Evidence` et
//! `Claim` nommés par `name`, arêtes `DEPEND_DE`, `REFUTE` et `SOUTIENT`. Rien d'autre
//! n'est pris du store : un `statut` écrit sur une affirmation n'est jamais une prémisse.
use std::collections::BTreeSet;
use std::sync::Arc;

use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::Direction;
use obrain_core::graph::traits::{GraphStoreMut, TypesDemandes};
pub use this_inert_generator::resolve;
use this_inert_generator::resolve::graph::{self, Graph, Link, Standing};
use this_inert_generator::resolve::{AuditTool, ResolveTool, Theory};

use crate::storage::ObrainStore;

/// Comment le store écrit ses affirmations : les labels, la propriété qui nomme un nœud,
/// les arêtes qui portent une règle, et ce que coûte d'abandonner chaque chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nomenclature {
    /// La propriété qui nomme un nœud. Indexée par [`outil`], pour qu'un nom se trouve sans
    /// parcourir le store.
    pub nom: String,
    /// Les labels des faits : tenus pour connus, jamais abandonnés.
    pub faits: Vec<String>,
    /// Les labels des observations : connues quand `reproductible` vaut vrai, sinon tenues
    /// avec `confiance_observation`.
    pub observations: Vec<String>,
    pub reproductible: String,
    pub confiance_observation: u32,
    /// Les labels des affirmations : tenues avec `confiance_affirmation` jusqu'à ce
    /// qu'elles se heurtent à autre chose.
    pub affirmations: Vec<String>,
    pub confiance_affirmation: u32,
    /// L'arête « la première ne tient pas sans la seconde ».
    pub depend_de: String,
    /// L'arête « les deux ne tiennent pas ensemble ».
    pub refute: String,
    /// L'arête « la première est une raison de la seconde », abandonnée à
    /// `confiance_soutien` : une inférence que quelqu'un a tirée, la première à céder.
    pub soutient: String,
    pub confiance_soutien: u32,
    /// L'arête « la première remplace la seconde » : lue comme `refute` (les deux ne
    /// tiennent pas ensemble), le sens logique porté par l'arête disant laquelle cède.
    /// `None` : pas d'arête de remplacement dans ce store.
    pub remplace: Option<String>,
    /// La propriété de validité : un nœud fermé (`false`, `"non"`, `"false"`) n'est plus
    /// une affirmation, c'est de l'histoire. `None` : tout nœud lu est affirmé.
    pub valide: Option<String>,
    /// Relire aussi les nœuds fermés, pour auditer l'histoire telle qu'elle a été tenue.
    pub inclure_fermes: bool,
    /// La propriété qui gradue la confiance, et ce que vaut chaque niveau quand on
    /// l'abandonne. Vide : les coûts par label ci-dessus.
    pub confiance: Option<String>,
    pub niveaux_confiance: Vec<(String, u32)>,
    /// La propriété de preuve : quand elle est nommée, `reproductible` ne tient pour
    /// connu que si la preuve est écrite et non vide.
    pub preuve: Option<String>,
    /// La propriété de confiance d'une arête `soutient` (0..1) : son coût d'abandon est
    /// cette confiance fois cent, au lieu de `confiance_soutien`.
    pub confiance_arete: Option<String>,
}

impl Default for Nomenclature {
    fn default() -> Self {
        Nomenclature {
            nom: "name".into(),
            faits: vec!["Event".into()],
            observations: vec!["Evidence".into()],
            reproductible: "reproductible".into(),
            confiance_observation: 50,
            affirmations: vec!["Claim".into()],
            confiance_affirmation: 5,
            depend_de: "DEPEND_DE".into(),
            refute: "REFUTE".into(),
            soutient: "SOUTIENT".into(),
            confiance_soutien: 2,
            remplace: None,
            valide: None,
            inclure_fermes: false,
            confiance: None,
            niveaux_confiance: Vec::new(),
            preuve: None,
            confiance_arete: None,
        }
    }
}

impl Nomenclature {
    /// Le rhizome d'Elun tel qu'il est écrit : nœuds nommés par `cle`, les onze labels
    /// physiques lus comme des affirmations graduées par `confiance`
    /// (certain 50, observe 25, infere 5), `reproductible: "oui"` tenu pour connu
    /// seulement avec sa `preuve`, validité fermée par `valide: "non"`, arêtes
    /// `DEPEND_DE`/`REFUTE`/`SOUTIENT`/`REMPLACE`. `CONCERNE` et les autres arêtes
    /// associatives ne portent aucune règle et ne sont pas lues.
    pub fn rhizome() -> Self {
        let labels = [
            "Personne",
            "Projet",
            "Fait",
            "Preference",
            "Decision",
            "Episode",
            "Concept",
            "Lieu",
            "Engagement",
            "Outil",
            "Question",
        ];
        Nomenclature {
            nom: "cle".into(),
            faits: Vec::new(),
            observations: labels.iter().map(|l| l.to_string()).collect(),
            reproductible: "reproductible".into(),
            confiance_observation: 25,
            affirmations: Vec::new(),
            confiance_affirmation: 5,
            depend_de: "DEPEND_DE".into(),
            refute: "REFUTE".into(),
            soutient: "SOUTIENT".into(),
            confiance_soutien: 2,
            remplace: Some("REMPLACE".into()),
            valide: Some("valide".into()),
            inclure_fermes: false,
            confiance: Some("confiance".into()),
            niveaux_confiance: vec![
                ("certain".into(), 50),
                ("observe".into(), 25),
                ("infere".into(), 5),
            ],
            preuve: Some("preuve".into()),
            confiance_arete: Some("confidence".into()),
        }
    }
}

/// Le graphe d'affirmations d'un store, tel que le solveur le lit.
#[derive(Clone)]
pub struct Affirmations {
    store: Arc<ObrainStore>,
    nomenclature: Nomenclature,
    /// Les propriétés lues à chaque nœud ou arête, faites une fois.
    nom: PropertyKey,
    reproductible: PropertyKey,
    confiance_arete: Option<PropertyKey>,
}

impl Affirmations {
    pub fn new(store: Arc<ObrainStore>, nomenclature: Nomenclature) -> Self {
        Affirmations {
            nom: PropertyKey::new(nomenclature.nom.as_str()),
            reproductible: PropertyKey::new(nomenclature.reproductible.as_str()),
            confiance_arete: (nomenclature.confiance_arete.as_deref()).map(PropertyKey::new),
            store,
            nomenclature,
        }
    }

    /// Tous les nœuds du store qui portent une affirmation, une observation ou un fait.
    /// Pour lire la théorie entière ([`Affirmations::theorie`]) : cela parcourt le store.
    pub fn noeuds(&self) -> Vec<NodeId> {
        let n = &self.nomenclature;
        let labels = n.faits.iter().chain(&n.observations).chain(&n.affirmations);
        let store = self.store.db().store();
        labels
            .flat_map(|label| store.nodes_by_label(label))
            .collect()
    }

    /// La théorie de tout le store, pour un diagnostic d'ensemble.
    pub fn theorie(&self) -> Result<Theory, String> {
        graph::theory_of(self, self.noeuds())
    }

    /// La théorie de ce que ces noms atteignent, et le nombre de nœuds lus pour elle.
    pub fn theorie_autour(&self, noms: &BTreeSet<String>) -> Result<(Theory, usize), String> {
        graph::theory_around(self, noms)
    }

    fn lien(&self, verbe: &str, confiance: Option<f64>) -> Option<Link> {
        let n = &self.nomenclature;
        if verbe == n.depend_de {
            Some(Link::Requires)
        } else if verbe == n.refute || n.remplace.as_deref() == Some(verbe) {
            Some(Link::Excludes)
        } else if verbe == n.soutient {
            let cout = match (n.confiance_arete.as_ref(), confiance) {
                (Some(_), Some(c)) => (c.clamp(0.0, 1.0) * 100.0) as u32,
                _ => n.confiance_soutien,
            };
            Some(Link::Supports(cout))
        } else {
            None
        }
    }

    /// Les types d'arêtes qui portent une règle. `in_degree` et `excluding` les lisent
    /// d'ici : un type ajouté à [`Affirmations::lien`] s'ajoute ici aussi.
    fn verbes(&self) -> Vec<&str> {
        let n = &self.nomenclature;
        let verbes = [&n.depend_de, &n.refute, &n.soutient].map(String::as_str);
        verbes.into_iter().chain(n.remplace.as_deref()).collect()
    }

    /// Ceux qui disent que deux affirmations ne tiennent pas ensemble.
    fn excluants(&self) -> Vec<&str> {
        let verbes = self.verbes().into_iter();
        verbes
            .filter(|verbe| self.lien(verbe, None) == Some(Link::Excludes))
            .collect()
    }

    /// Les voisins d'un nœud par les arêtes qui portent une règle, dans un sens.
    fn voisins(&self, noeud: NodeId, sens: Direction) -> Vec<(NodeId, Link)> {
        let graphe = self.store.db().graph_store_mut();
        let aretes = graphe.edges_from(noeud, sens).into_iter();
        aretes
            .filter_map(|(autre, arete)| {
                let verbe = graphe.edge_type(arete)?;
                let confiance = self.confiance_arete.as_ref().and_then(|cle| {
                    let confiance = graphe.get_edge_property(arete, cle);
                    confiance.and_then(|v| v.as_float64())
                });
                Some((autre, self.lien(verbe.as_str(), confiance)?))
            })
            .collect()
    }
}

impl Graph for Affirmations {
    type Node = NodeId;

    fn named(&self, name: &str) -> Vec<NodeId> {
        let db = self.store.db();
        db.find_nodes_by_property(&self.nomenclature.nom, &Value::from(name))
    }

    fn claim(&self, node: NodeId) -> Option<(String, Standing)> {
        let n = &self.nomenclature;
        let graphe = self.store.db().graph_store_mut();
        let labels = graphe.get_node_labels(node)?;
        let porte = |de: &[String]| labels.iter().any(|l| de.iter().any(|d| d == l.as_str()));
        if !n.inclure_fermes
            && let Some(cle) = &n.valide
        {
            let ferme = graphe
                .get_node_property(node, &PropertyKey::new(cle.as_str()))
                .is_some_and(|v| {
                    v.as_bool() == Some(false) || matches!(v.as_str(), Some("non" | "false" | "no"))
                });
            if ferme {
                return None;
            }
        }
        let graduee = |defaut: u32| {
            n.confiance
                .as_ref()
                .and_then(|cle| graphe.get_node_property(node, &PropertyKey::new(cle.as_str())))
                .and_then(|v| v.as_str().map(str::to_string))
                .and_then(|niveau| {
                    n.niveaux_confiance
                        .iter()
                        .find(|(nom, _)| *nom == niveau)
                        .map(|(_, cout)| *cout)
                })
                .unwrap_or(defaut)
        };
        let tenue = if porte(&n.faits) {
            Standing::Known
        } else if porte(&n.observations) {
            let rejouable = graphe
                .get_node_property(node, &self.reproductible)
                .is_some_and(|v| {
                    v.as_bool() == Some(true)
                        || matches!(v.as_str(), Some("oui" | "vrai" | "true" | "yes"))
                });
            let prouve = match &n.preuve {
                None => true,
                Some(cle) => graphe
                    .get_node_property(node, &PropertyKey::new(cle.as_str()))
                    .is_some_and(|v| v.as_str().is_some_and(|p| !p.trim().is_empty())),
            };
            if rejouable && prouve {
                Standing::Known
            } else {
                Standing::Assumed(graduee(n.confiance_observation))
            }
        } else if porte(&n.affirmations) {
            Standing::Assumed(graduee(n.confiance_affirmation))
        } else {
            return None;
        };
        let nom = graphe.get_node_property(node, &self.nom)?;
        Some((nom.as_str()?.to_string(), tenue))
    }

    fn links_from(&self, node: NodeId) -> Vec<(NodeId, Link)> {
        self.voisins(node, Direction::Outgoing)
    }

    /// Les arêtes entrantes avec leur règle, lues du nœud lui-même : citer un fait dont
    /// partent mille arêtes ne les fait pas lire.
    fn links_to(&self, node: NodeId) -> Vec<(NodeId, Link)> {
        self.voisins(node, Direction::Incoming)
    }

    /// Les arêtes qui portent une règle et arrivent à un nœud, comptées sans les lire. Le
    /// store tient ce compte par type à l'écriture ; quand il ne s'y fie pas, rien n'est
    /// dit : compter en parcourant les arêtes coûterait, pour chaque fait cité, autant que
    /// de les lire.
    fn in_degree(&self, node: NodeId) -> Option<usize> {
        let graphe = self.store.db().graph_store_mut();
        let verbes = self.verbes().into_iter();
        verbes
            .map(|verbe| compte_entrant(&*graphe, node, verbe))
            .sum()
    }

    /// Ce qui réfute un nœud, trouvé sans lire les autres arêtes qui y arrivent. Quand il en
    /// arrive peu, mieux vaut les lire toutes d'un coup : rien n'est dit. Sinon, il n'y a
    /// rien à lire quand le store sait qu'aucune ne le réfute, et il suit la chaîne de ses
    /// arêtes en ne gardant que celles de ce type quand il y en a une.
    fn excluding(&self, node: NodeId) -> Option<Vec<NodeId>> {
        let graphe = self.store.db().graph_store_mut();
        if graphe.supports_typed_degree() && graphe.in_degree_by_type(node, None) <= PEU {
            return None;
        }
        let excluants = self.excluants();
        let comptes = excluants.iter().map(|v| compte_entrant(&*graphe, node, v));
        if comptes.sum::<Option<usize>>() == Some(0) {
            return Some(vec![]);
        }
        let types = TypesDemandes::new(excluants.iter().map(|v| v.to_string()).collect());
        let (aretes, _) = graphe.relations_retenues(node, Direction::Incoming, &types, None);
        // Le store tient pour le même deux types qui ne diffèrent que par la casse.
        let exclut = |arete| {
            let verbe = graphe.edge_type(arete);
            verbe.is_some_and(|verbe| excluants.contains(&verbe.as_str()))
        };
        let aretes = aretes.into_iter().filter(|&(_, arete)| exclut(arete));
        Some(aretes.map(|(autre, _)| autre).collect())
    }
}

/// Jusqu'à ce nombre d'arêtes entrantes, toutes les lire coûte moins que d'en chercher une.
const PEU: usize = 32;

/// Combien d'arêtes de ce type arrivent à un nœud, d'après ce que le store en tient ;
/// `None` quand il ne se fie pas à ce compte.
fn compte_entrant(graphe: &dyn GraphStoreMut, node: NodeId, verbe: &str) -> Option<usize> {
    let tenu = graphe.supports_typed_degree() && graphe.typed_degree_reliable(verbe);
    tenu.then(|| graphe.in_degree_by_type(node, Some(verbe)))
}

/// `resolve_claims` sur le graphe d'affirmations du store, prêt pour un `Toolboxes`.
///
/// La propriété qui nomme les nœuds est indexée si elle ne l'est pas : c'est ce qui permet
/// de partir d'un nom sans parcourir le store.
///
/// L'outil ne lit jamais tout le store : un appel qui ne nomme et n'énonce rien échoue en
/// le disant, au lieu de répondre sur rien. Pour savoir où le store ne tient pas debout,
/// [`outil_diagnostic`] le lit en entier, quand on le lui demande.
pub fn outil(store: Arc<ObrainStore>, nomenclature: Nomenclature) -> ResolveTool {
    if !store.db().has_property_index(&nomenclature.nom) {
        store.db().create_property_index(&nomenclature.nom);
    }
    let note = format!(
        "The host is a store of claims. Name them as the store does, by their `{}`: a call is \
         answered on what its names reach, and a call that names nothing is refused. What the \
         store holds as known cannot be given up; a claim it only assumes can.",
        nomenclature.nom
    );
    ResolveTool::over_graph(Affirmations::new(store, nomenclature)).with_note(note)
}

/// `audit_claims` sur le graphe d'affirmations du store, prêt pour un `Toolboxes` : où le
/// store ne tient pas debout.
///
/// [`outil`] répond sur ce qu'un appel nomme et ne regarde jamais le reste. Un fait tenu
/// pour certain et supposé faux ailleurs, deux faits qui s'excluent, une affirmation
/// réfutée et toujours supposée : rien de cela n'est montré à un appel qui nomme autre
/// chose. Celui-ci lit tout le store à chaque appel, le coupe en parties qui ne partagent
/// que ce qui est tenu pour certain, et montre chaque partie qui ne tient pas avec son
/// conflit et ce qu'il faut abandonner pour la réparer.
///
/// Son coût est celui du store, pas d'une question : il se demande par son nom, pas à
/// chaque appel.
///
/// Le store est coupé là où [`outil`] le coupe en suivant ses arêtes : à ce qu'il énonce
/// certain, et à ce qui ne tient pas à cause de cela. Une partie que le diagnostic nomme
/// est alors celle qu'un appel lit.
pub fn outil_diagnostic(store: Arc<ObrainStore>, nomenclature: Nomenclature) -> AuditTool {
    let affirmations = Affirmations::new(store, nomenclature);
    AuditTool::over_live(move || affirmations.theorie()).cut_as_read_by_edges()
}
