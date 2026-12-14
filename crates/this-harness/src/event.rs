//! Ce que le harnais raconte pendant qu'il travaille.
//!
//! Un harnais qui ne rend que le texte final oblige l'interface à deviner :
//! elle ne sait pas si le modèle réfléchit, s'il attend un outil, ou s'il a
//! fini. Ces événements sont la seule chose que l'interface doit savoir lire —
//! et ils suffisent : chaque bulle, chaque étape, chaque état affiché en
//! dérive.
//!
//! Les noms suivent Project Orchestrator (`stream_delta`, `tool_use`,
//! `tool_result`, `result`, `pending_queue`) : deux harnais qui nomment
//! différemment la même chose se traduisent une fois de trop.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use this_agent::Stop;
use this_agent::evidence::Verdict;

/// Un message écrit par l'utilisateur pendant qu'un tour tourne.
///
/// Il est **tenu**, pas perdu : il part à la frontière du tour suivant. C'est
/// la moitié de la bidirectionnalité ; l'autre moitié est `interrupt`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub id: u64,
    pub text: String,
    /// Date de mise en file, en millisecondes epoch.
    pub at_ms: f64,
    /// Les images jointes : elles attendent avec le texte, et partent avec lui.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::wire::ImagePart>,
}

/// Ce qu'un travail LANCÉ rend quand il finit, par la voie [`crate::Handle::notify`].
///
/// Ce n'est pas une parole de l'utilisateur, et ce n'est pas une consigne : c'est un
/// rapport, que le harnais range dans le fil comme message **synthétique**, enfermé
/// dans un conteneur non fiable. Il n'entre que sous un `ticket` que le run attend
/// ([`crate::Handle::expect_notice`]) : un texte externe non sollicité est refusé.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// Le ticket sous lequel le travail a été lancé. À usage unique.
    pub ticket: String,
    /// D'où vient le rapport (`shell`, `delegate`…). Dit, jamais interprété.
    pub source: String,
    /// Le rapport lui-même : une donnée, bornée et cloisonnée avant d'atteindre le modèle.
    pub text: String,
}

impl Notice {
    pub fn new(
        ticket: impl Into<String>,
        source: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            ticket: ticket.into(),
            source: source.into(),
            text: text.into(),
        }
    }
}

/// Ce que [`crate::Handle::notify`] a fait d'une notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notified {
    /// Un objectif est ouvert : elle entre à la frontière du prochain tour du modèle.
    Admise,
    /// Aucun objectif ouvert : elle est tenue, et ouvrira le sien à la reprise.
    Tenue,
    /// Ticket inconnu (jamais attendu, ou déjà consommé), ou file pleine : rien n'entre.
    Refusee,
}

/// Ce qui sort du harnais, dans l'ordre où ça arrive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
/// Non exhaustif : un nouveau genre d'événement est un ajout, pas une rupture —
/// un consommateur qui fait un `match` garde un bras `_`.
#[non_exhaustive]
pub enum Event {
    /// Un message tenu vient d'entrer dans la conversation.
    User { text: String },
    /// Une parole est ajoutée au contexte de l'objectif déjà ouvert, à la
    /// frontière entre le travail conservé et le prochain appel modèle.
    Steered {
        message: Pending,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<crate::ConversationMessage>,
    },
    /// Le rapport d'un travail lancé vient d'entrer dans le fil, sous son ticket
    /// ([`crate::Handle::notify`]). Ce n'est pas l'utilisateur qui parle : l'interface
    /// le rend comme un retour de travail, jamais comme une bulle de parole.
    Notified {
        message: Pending,
        ticket: String,
        source: String,
    },
    /// Origine d'une parole entrée par l'API conversationnelle, émise juste avant
    /// son événement User.
    ConversationUser { source: crate::ConversationMessage },
    /// Bloc de mémoire qui part dans la requête validée de ce tour.
    ConversationMemoryContext { text: Option<String> },
    /// La file d'attente, en entier, à chaque changement.
    ///
    /// Toujours la liste complète, jamais un delta : une interface qui reçoit
    /// des diffs doit les rejouer, et se trompe dès qu'un message est déplacé.
    Pending {
        messages: Vec<crate::event::Pending>,
    },
    /// Une consigne interne du harnais (relance après un refus, après un
    /// silence). Ce n'est pas l'utilisateur qui parle : l'interface la rend
    /// discrètement, ou pas du tout.
    ///
    /// `kind` dit de quel genre elle est : l'interface n'a pas à le deviner
    /// d'après le texte. Absent d'un ancien message, `null`, ou d'un genre inconnu, il
    /// vaut [`HintKind::Other`].
    Hint {
        text: String,
        #[serde(default, deserialize_with = "kind_or_other")]
        kind: HintKind,
    },
    /// Un **constat** de la garde : le modèle a affirmé quelque chose que rien dans le run ne
    /// prouve. Aujourd'hui seuls les souvenirs (« je me souviens que… ») le produisent.
    ///
    /// Contrat pour l'hôte :
    /// - c'est une observation attribuée à la garde, à afficher **à côté** de la parole, jamais
    ///   à sa place : le texte dit reste affiché, lu et gardé tel quel ;
    /// - ce n'est pas une relance : rien n'est ajouté au fil du modèle, aucun tour de plus
    ///   n'est demandé, et l'arrêt comme le verdict de [`Event::Stopped`] ne changent pas ;
    /// - il est émis après le [`Event::Spoke`] du tour concerné et avant la suite (tour
    ///   suivant ou [`Event::Stopped`]), au plus une fois par tour : la première phrase.
    ///
    /// Distinct de [`HintKind::Claim`] exprès. Additif : une version qui ne le connaît pas le
    /// lit [`Event::Unknown`] (ou le conserve avec [`EventWire`]).
    Unverified {
        /// La phrase telle que le modèle l'a écrite.
        phrase: String,
        /// Ce qui manque pour la prouver, en une proposition.
        reason: String,
    },
    /// Un tour commence.
    Turn { index: u32 },
    /// Un morceau de texte du modèle. S'accumule dans le tour courant.
    ///
    /// Jamais vide : un `delta("")` du transport est un signe de vie (appel d'outil ou
    /// raisonnement en cours) qui réarme la garde de silence sans rien afficher.
    Delta { text: String },
    /// Le modèle demande un outil.
    ToolUse {
        id: String,
        tool: String,
        input: Value,
    },
    /// L'outil a répondu.
    ToolResult {
        id: String,
        tool: String,
        text: String,
        /// L'outil a refusé — ce n'est pas la même chose qu'une erreur.
        refused: bool,
        /// L'outil a échoué (il a planté, ou n'a pas pu faire ce qu'on lui demandait). Distinct
        /// d'un refus : une décision se contourne, une erreur se corrige.
        #[serde(default)]
        failed: bool,
        /// La cause de l'échec (`Outcome::failed`), pour que l'interface dise
        /// *pourquoi* au lieu d'afficher un simple « échec ».
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failure: Option<String>,
        /// L'état n'a pas bougé : une action qui ne change rien n'est pas un
        /// progrès, et la boucle doit le voir.
        unchanged: bool,
        /// Empreintes de l'état avant et après l'appel (`Outcome::before` /
        /// `Outcome::after`) — vides quand l'outil n'observe rien.
        #[serde(default)]
        before: String,
        #[serde(default)]
        after: String,
        ms: u64,
    },
    /// Le texte définitif du tour (il remplace les deltas accumulés).
    Spoke { text: String },
    /// La requête a été ramenée sous le budget de contexte, et voici ce qui n'y
    /// est plus. Un tour qui oublie doit le dire : un fil coupé en silence se lit
    /// comme un modèle qui a perdu la mémoire, et personne ne peut le distinguer
    /// d'une hallucination.
    Trimmed {
        /// Messages retirés de la requête.
        messages: usize,
        /// Jetons estimés retirés.
        tokens: usize,
        /// Le fil gardé dépasse quand même le budget : le dernier message
        /// utilisateur ou une consigne système ne se coupent pas.
        over_budget: bool,
        /// De combien, en jetons estimés.
        excess: usize,
        /// Parmi les messages retirés, les ÉTAPES D'OUTIL du tour en cours (appel du
        /// modèle + ses résultats), c'est-à-dire ce que le modèle a lui-même fait depuis
        /// la dernière question de la personne. Retirées ici, elles ne sont remplacées
        /// par aucun extrait : si la compaction avait réussi, [`Event::Compacted`] serait
        /// parti à leur place. Un chiffre non nul veut dire « le modèle ne voit plus une
        /// partie de son propre travail » : à journaliser, jamais à ignorer.
        #[serde(default)]
        steps: usize,
    },
    /// Des messages anciens ont été **résumés** au lieu d'être jetés : un seul
    /// message les remplace dans le fil (et dans le transcript du harnais).
    ///
    /// Distinct de [`Event::Trimmed`] parce que ce n'est pas le même oubli : ici
    /// l'essentiel est gardé, sous forme de résumé écrit par le compacteur — donc
    /// résumé *avec perte*, et à lire comme tel. Additif : un client qui ne connaît
    /// pas ce type l'ignore.
    Compacted {
        /// Messages anciens remplacés par le résumé.
        messages: usize,
        /// Jetons estimés de ce qui a été remplacé.
        tokens: usize,
        /// Jetons estimés du résumé qui le remplace (toujours ≤ `tokens`).
        summary_tokens: usize,
    },
    /// Le routeur (mode Auto) a dit sur quelle paire ce message **devrait** partir,
    /// et pourquoi.
    ///
    /// C'est ce que le routeur a décidé, pas ce que le moteur a servi : la paire
    /// n'est réellement servie que si le transport l'honore
    /// ([`crate::Transport::honors_route`]) ; sinon `advisory` vaut `true`.
    ///
    /// Le modèle que le moteur déclare AVOIR servi (#288). Émis à chaque réponse qui en nomme
    /// un, avec OU sans routeur : c'est un fait sur le moteur, pas une sortie du routeur. Il
    /// reste identique entre les deux modes (contrat de `mode_auto`). Distinct du modèle demandé.
    Served {
        /// Le nom tel que le moteur le déclare.
        served: String,
    },
    /// L'usage réel que le moteur a DÉCLARÉ pour ce tour (prompt et complétion). Mesuré par le
    /// moteur, jamais une estimation du harnais ([`crate::estimate_tokens`] reste à part) :
    /// un transport qui ne mesure rien — ou un moteur qui ne déclare rien — n'émet pas cet
    /// événement. Son absence n'est pas zéro (#288).
    Usage {
        /// Jetons du prompt, comptés par le moteur.
        prompt_tokens: u64,
        /// Jetons de la complétion, comptés par le moteur.
        completion_tokens: u64,
    },
    /// Émis une fois par message tenu, **seulement** quand un routeur est branché
    /// (`Harness::with_router`) : sans routeur, aucun événement de plus. Additif :
    /// un client qui ne connaît pas ce type l'ignore.
    Routed {
        /// L'instance de fournisseur.
        provider: String,
        /// Le modèle ; absent quand le transport garde son défaut. Jamais `auto`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// La paire a changé par rapport au message précédent.
        ///
        /// Exception, le repli de quota (`why: quota_fallback`) : `changed` vaut toujours
        /// `true` et dit « ce tour repart sur une AUTRE paire que celle qui vient de refuser »,
        /// pas « l'état du routeur a changé » — le repli n'écrit rien dans le routeur (ni paire
        /// en vigueur, ni décision, ni compteur de tours) ; le message suivant repart de l'état
        /// d'avant.
        changed: bool,
        /// Code stable de la raison (`routed`, `kept`, `single_candidate`,
        /// `no_candidate`, `recorded_only`, `pinned`, `manual`, `not_routed`,
        /// `exploration_never_moves`, `under_margin`, `superseded`, `timed_out`).
        why: String,
        /// Le motif lisible de la décision, quand il y en a eu une.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
        /// Le mode de la conversation (`primary`, `mixed`, `full`), quand elle en a demandé un.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        /// La décision est **consultative** : le transport ne déclare pas honorer la
        /// paire ([`crate::Transport::honors_route`] faux), il sert son modèle à lui.
        /// Une interface ne doit alors pas afficher « servi par telle paire » : le choix
        /// n'ouvre rien chez le routeur, et la fin du tour n'est pas rendue à
        /// l'apprentissage. Absent : faux.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        advisory: bool,
    },
    /// Un événement d'un **run enfant** (délégation). L'interface le rend comme une carte
    /// repliable, jamais comme un événement du parent. L'enfant est un run entier, avec son
    /// propre flux d'événements ; le parent ne le voit que par cette enveloppe.
    ///
    /// Additif : un client qui ne connaît pas ce type l'ignore ([`Event::Unknown`]).
    Child {
        /// L'identifiant du run enfant (même format que `Stopped::text` n'est pas un run_id :
        /// l'identité vient du `Recorder`).
        run_id: String,
        /// Le brief qui a lancé la délégation.
        brief: String,
        /// L'événement intérieur, sérialisé en JSON brut : un client ancien le garde opaque,
        /// un client récent le désérialise. `Box` pour ne pas rendre `Event` récursif en taille.
        event: Box<Event>,
    },
    /// Le run s'est arrêté, et il dit pourquoi.
    /// L'agent a demandé un outil déclaré mais SANS aucun grant : la personne doit répondre
    /// (#286). L'appel est refusé pour ce tour ; une réponse vaut pour les appels suivants.
    PermissionRequest { id: u64, tool: String },
    /// La personne a répondu à une demande de permission (#286).
    PermissionAnswered {
        id: u64,
        tool: String,
        granted: bool,
    },
    Stopped {
        stop: Stop,
        /// Le dernier texte que le modèle a écrit.
        text: String,
        turns: u32,
        ms: u64,
        /// Code de panne du transport, quand l'arrêt vient d'une panne.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        /// Ce que les faits du run disent de lui (`Run::verdict`) : prouvé, non
        /// vérifié ou échec. Absent d'un ancien message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verdict: Option<Verdict>,
    },
    /// Un événement écrit par un hôte plus récent, dont le `type` n'est pas connu
    /// de cette version.
    ///
    /// Décision #286, §3 « La décision d'enveloppe / Comportement face à un
    /// événement futur » : conserver (jamais ignorer en silence, jamais refuser
    /// nommément). `#[serde(other)]` fait retomber ici tout `type` inconnu, de
    /// sorte qu'un hôte ancien face à un cœur plus récent ne casse pas la lecture.
    ///
    /// Variante **unitaire** : `#[serde(other)]` ne porte pas le payload brut, il
    /// signale seulement « ceci existait et n'est pas reconnu » — le `type`
    /// d'origine n'est donc pas conservé, contrairement à `HintKind::Other`.
    #[serde(other)]
    Unknown,
}

/// Le genre d'un [`Event::Hint`].
///
/// `#[non_exhaustive]` : la liste GRANDIT (deux genres ajoutés en novembre 2026). Un
/// consommateur doit garder un bras `_` ; sans cet attribut, chaque ajout cassait la
/// compilation des `match` exhaustifs en aval (mesuré sur l'Atelier, `vue_preuves.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HintKind {
    /// Le rappel de la décision : une **action** annoncée n'est pas prouvée par les étapes
    /// (en-tête `evidence::RAPPEL`) — refusée, en échec, jamais tentée, ou d'effet inconnu.
    /// Un souvenir non prouvé n'en produit pas : voir [`Event::Unverified`].
    ///
    /// Le rappel demande au modèle un court **ajout**. L'hôte ne retire ni ne remplace la
    /// réponse déjà montrée : le texte du tour suivant vient après elle. Il ne la redit pas,
    /// donc le `text` de [`Event::Stopped`] (le dernier texte écrit) n'est alors que l'ajout.
    Claim,
    /// Une panne passagère du transport : le tour est rejoué.
    Retry,
    /// Le tour est interrompu : silence du flux, ou transport qui ne rend pas
    /// la main après l'annulation.
    Interrupted,
    /// La relance après un refus ou un échec d'outil.
    Refused,
    /// Toute autre consigne (action sans effet, tour muet…), et tout genre
    /// inconnu d'un message plus récent.
    /// Un pas de journal (étape ou arrêt) a été ABANDONNÉ : l'enregistreur a paniqué ou a
    /// dépassé son délai (#284). Le run continue (le journal reste best-effort) ; ce signal
    /// dit seulement que le journal n'est pas complet.
    Unrecorded,
    /// Une citation de la réponse finale n'a jamais été lue directement dans un
    /// résultat d'outil (#290). Le texte n'est pas modifié : c'est un signalement.
    Unseen,
    #[default]
    #[serde(other)]
    Other,
}

/// `"kind": null` vaut [`HintKind::Other`], comme un genre absent : un client qui
/// écrit `null` pour « pas de genre » ne doit pas faire rejeter tout l'événement.
fn kind_or_other<'de, D>(deserializer: D) -> Result<HintKind, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<HintKind>::deserialize(deserializer)?.unwrap_or_default())
}

impl Event {
    /// Un nom stable, pour les journaux et les tests.
    pub fn name(&self) -> &'static str {
        match self {
            Self::User { .. } => "user",
            Self::Steered { .. } => "steered",
            Self::Notified { .. } => "notified",
            Self::ConversationUser { .. } => "conversation_user",
            Self::ConversationMemoryContext { .. } => "conversation_memory_context",
            Self::Pending { .. } => "pending",
            Self::Hint { .. } => "hint",
            Self::Unverified { .. } => "unverified",
            Self::Turn { .. } => "turn",
            Self::Delta { .. } => "delta",
            Self::ToolUse { .. } => "tool_use",
            Self::ToolResult { .. } => "tool_result",
            Self::Spoke { .. } => "spoke",
            Self::Trimmed { .. } => "trimmed",
            Self::Compacted { .. } => "compacted",
            Self::Routed { .. } => "routed",
            Self::Served { .. } => "served",
            Self::Usage { .. } => "usage",
            Self::PermissionRequest { .. } => "permission_request",
            Self::PermissionAnswered { .. } => "permission_answered",
            Self::Child { .. } => "child",
            Self::Stopped { .. } => "stopped",
            Self::Unknown => "unknown",
        }
    }
}

/// Les `type` que cette version sait décoder.
///
/// C'est la contrepartie de [`Event::name`] : un type absent d'ici est rangé en
/// [`UnknownEvent`] au lieu d'être refusé. Un test fait l'aller-retour sur une
/// instance de **chaque** variante — une variante ajoutée sans son nom ici ne
/// peut donc pas passer.
const TYPES_CONNUS: &[&str] = &[
    "user",
    "steered",
    "notified",
    "conversation_user",
    "conversation_memory_context",
    "pending",
    "hint",
    "unverified",
    "turn",
    "delta",
    "tool_use",
    "tool_result",
    "spoke",
    "trimmed",
    "compacted",
    "served",
    "usage",
    "routed",
    "permission_request",
    "permission_answered",
    "child",
    "stopped",
];

/// Un événement écrit par une version **plus récente** : son `type` n'est pas
/// connu ici, et rien n'est inventé — ni succès, ni fin, ni autorisation.
#[derive(Clone, Debug, PartialEq)]
pub struct UnknownEvent {
    /// Le `type` d'origine, tel que le fil le portait.
    pub type_name: String,
    /// Le JSON d'origine, relu en `serde_json::Value` : une vue d'**inspection**, **avec perte**.
    /// `Value` accepte et arrondit un entier au-delà de `u64`/`i64` (mesuré : `18446744073709551617`
    /// → `1.8446744073709552e+19`), réécrit les nombres et, selon les features `serde_json`
    /// unifiées dans le binaire, peut trier les clés. Pour relayer le texte EXACT d'un inconnu,
    /// passer par [`EventJson`].
    pub raw: Value,
}

/// Un événement lu sur le fil : connu, décodé **strictement**, ou d'une version
/// future, **conservé tel quel**.
///
/// C'est la décision §3 de `docs/harnais-contrat-evenements.md` : lire dans
/// `Value`, dispatcher sur `type`, ranger l'inconnu avec son payload brut.
/// `serde_json::from_str::<Event>` seul ne peut pas le faire : `#[serde(other)]`
/// exige une variante **unitaire**, donc `Event::Unknown` ne porte ni le `type`
/// d'origine ni le payload, et un hôte qui relaie un inconnu le ré-écrirait en
/// `{"type":"Unknown"}` — l'information serait perdue en chemin.
///
/// Ce que ce type ne fait **pas** : il n'invente ni `seq`, ni curseur, ni
/// `session_id` (décision §3 : l'identité et le curseur viennent de l'hôte, une
/// seconde numérotation serait une seconde source de vérité).
#[derive(Clone, Debug, PartialEq)]
pub enum EventWire {
    /// Un `type` connu, décodé strictement : un payload incomplet est une
    /// **erreur**, jamais un inconnu.
    Known(Event),
    /// Un `type` inconnu, conservé avec son payload.
    Unknown(UnknownEvent),
}

impl EventWire {
    /// L'événement connu, quand il l'est.
    pub fn known(&self) -> Option<&Event> {
        match self {
            Self::Known(event) => Some(event),
            Self::Unknown(_) => None,
        }
    }

    /// Prend l'événement connu, et rend l'inconnu au besoin.
    pub fn into_known(self) -> Result<Event, UnknownEvent> {
        match self {
            Self::Known(event) => Ok(event),
            Self::Unknown(inconnu) => Err(inconnu),
        }
    }
}

impl Serialize for EventWire {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            // Un inconnu repart par sa vue `Value` : avec son `type` et ses champs, jamais
            // `{"type":"Unknown"}`, mais avec la perte de `UnknownEvent::raw` (nombres, clés).
            // Le texte exact d'un inconnu ne sort que par `EventJson::to_json`.
            Self::Unknown(inconnu) => inconnu.raw.serialize(serializer),
            Self::Known(event) => event.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for EventWire {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(deserializer)?;
        // Sans `type` textuel, l'événement n'est ni connu ni futur : il est
        // illisible, et le dire vaut mieux que le ranger quelque part.
        let Some(type_name) = raw.get("type").and_then(Value::as_str).map(str::to_owned) else {
            return Err(serde::de::Error::custom(
                "événement sans `type` textuel : ni connu, ni futur — illisible",
            ));
        };
        if !TYPES_CONNUS.contains(&type_name.as_str()) {
            return Ok(Self::Unknown(UnknownEvent { type_name, raw }));
        }
        // Type connu : décodage strict. Un payload incomplet est une ERREUR —
        // le ranger en inconnu inventerait un succès et effacerait le défaut.
        serde_json::from_value::<Event>(raw)
            .map(Self::Known)
            .map_err(serde::de::Error::custom)
    }
}

/// Un événement lu depuis son **texte JSON**, avec relais **exact** d'un type inconnu.
///
/// Enveloppe **distincte** de [`EventWire`] et de serde, à internes privés : rien n'y est
/// mutable, le texte relayé ne peut donc pas diverger de ce qui a été validé, et aucun
/// constructeur public n'accepte un JSON invalide. [`UnknownEvent`] et [`EventWire`] sont
/// inchangés (champs publics, vue `Value`).
///
/// Ce que `parse` garantit : le texte est lu **en entier** par `serde_json::Value` d'abord — ce
/// que `Value` refuse (surrogate UTF-16 isolé, profondeur excessive, zéro initial, caractères
/// après l'objet, et `1e400` hors de `f64` sauf feature `arbitrary_precision` unifiée) est
/// **refusé** nommément, pour ne jamais relayer un texte qu'un autre lecteur serde refuserait.
/// L'événement doit être un **objet** portant **un seul** `type` **textuel**. Un type connu est
/// décodé strictement en [`Event`] (un payload incomplet est une erreur, et un champ ajouté par
/// une version future est **perdu** au relais : `Event` ne connaît pas ce champ). Un type inconnu
/// garde ses **octets reçus**, espaces qui l'entourent compris : `to_json` les rend tels quels.
///
/// **Égalité** (`PartialEq` dérivé) : celle des valeurs retenues. Pour un inconnu, elle porte sur le
/// **texte reçu**, espaces compris — deux événements de même `Value` écrits différemment ne sont
/// pas égaux, ce qui est voulu pour un relais exact. Pour un connu, sur l'`Event` décodé.
///
/// Ce que `parse` ne garantit **pas** : la taille (l'hôte borne ce qu'il lit) ; et la vue
/// `Value` ([`Self::to_wire`]) est **avec perte** — `Value` accepte et arrondit un entier au-delà
/// de `u64`/`i64` (mesuré : `18446744073709551617` → `1.8446744073709552e+19`). Seul `to_json`
/// est exact.
#[derive(Clone, Debug, PartialEq)]
pub struct EventJson {
    value: EventJsonValue,
}

#[derive(Clone, Debug, PartialEq)]
enum EventJsonValue {
    Known(Event),
    Unknown { type_name: String, json: String },
}

impl EventJson {
    /// Lit un événement depuis son texte JSON (voir le contrat du type).
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        // Lecture complète et stricte : c'est elle qui refuse ce qu'un autre lecteur refuserait.
        // Un événement est un OBJET : c'est `TypeName` (ci-dessous, par `deserialize_map`) qui
        // refuse une séquence ou un scalaire — là où un `struct` serde accepterait `["futur"]`.
        let _: Value = serde_json::from_str(json)?;
        // Le `type` seul, sans décoder les autres valeurs ; dupliqué ou non textuel : refusé.
        let TypeName(type_name) = serde_json::from_str(json)?;
        let value = if TYPES_CONNUS.contains(&type_name.as_str()) {
            EventJsonValue::Known(serde_json::from_str(json)?)
        } else {
            EventJsonValue::Unknown {
                type_name,
                json: json.to_owned(),
            }
        };
        Ok(Self { value })
    }

    /// L'événement connu, si le type est compris par cette version.
    pub fn known(&self) -> Option<&Event> {
        match &self.value {
            EventJsonValue::Known(event) => Some(event),
            EventJsonValue::Unknown { .. } => None,
        }
    }

    /// Le type inconnu, s'il s'agit d'un événement d'une version future.
    pub fn unknown_type(&self) -> Option<&str> {
        match &self.value {
            EventJsonValue::Known(_) => None,
            EventJsonValue::Unknown { type_name, .. } => Some(type_name),
        }
    }

    /// Le JSON à relayer : les octets reçus pour un type inconnu, la forme sérialisée pour un
    /// type connu.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        match &self.value {
            EventJsonValue::Known(event) => serde_json::to_string(event),
            EventJsonValue::Unknown { json, .. } => Ok(json.clone()),
        }
    }

    /// La vue [`EventWire`] (via `Value`), pour l'**inspection** : **avec perte** sur les nombres
    /// hors de `u64`/`i64`/`f64` exact et sur l'ordre des clés. Jamais pour relayer.
    pub fn to_wire(&self) -> Result<EventWire, serde_json::Error> {
        match &self.value {
            EventJsonValue::Known(event) => Ok(EventWire::Known(event.clone())),
            EventJsonValue::Unknown { json, .. } => serde_json::from_str(json),
        }
    }
}

/// Le `type` d'un objet d'événement, lu seul : les autres valeurs sont ignorées sans être
/// décodées ; un `type` absent, dupliqué ou non textuel est une erreur ; une séquence est refusée
/// par `deserialize_map`.
struct TypeName(String);

impl<'de> Deserialize<'de> for TypeName {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = TypeName;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("un objet d'événement avec un seul `type` textuel")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<TypeName, A::Error> {
                let mut name = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == "type" {
                        if name.is_some() {
                            return Err(serde::de::Error::duplicate_field("type"));
                        }
                        name = Some(map.next_value::<String>()?);
                    } else {
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                name.map(TypeName)
                    .ok_or_else(|| serde::de::Error::missing_field("type"))
            }
        }
        d.deserialize_map(Visitor)
    }
}

/// L'état du harnais, sérialisable : ce qu'il faut pour reprendre après une
/// fermeture d'app.
///
/// La file d'attente en fait partie : un message tapé juste avant que
/// l'application soit suspendue ne doit pas disparaître avec la page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
/// Un état de conversation à reprendre après une fermeture.
///
/// **Il n'est PAS authentifié par construction** : c'est un type désérialisable,
/// un fichier importé, une autre personne ou un pair réseau peut l'avoir forgé.
/// C'est pourquoi la reprise est **conservatrice par défaut** (`restore` ne rend
/// rien preuve) et que la confiance est explicite (`restore_trusted`).
pub struct Snapshot {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub transcript: Vec<crate::wire::Message>,
    #[serde(default)]
    pub pending: Vec<Pending>,
    /// Les outils dont le consentement a été RETIRÉ au moment de la sauvegarde (#287). Un
    /// snapshot ne porte que des révocations, jamais des octrois : restaurer ne peut rien
    /// accorder. Absent (vide) dans les snapshots d'avant ce champ, qui restent lisibles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked: Vec<String>,
}

/// La version du format de [`Snapshot`] que ce harnais sait relire.
///
/// Écrite par `Handle::snapshot`, relue par `Handle::restore` — qui refuse une
/// version inconnue au lieu d'appliquer un état qu'il ne comprend pas. Le jour
/// où le format change, c'est **ici et ici seulement** que la version se déclare ;
/// `restore` décide alors quoi faire des versions plus anciennes.
pub const SNAPSHOT_VERSION: u32 = 1;

fn one() -> u32 {
    SNAPSHOT_VERSION
}

impl Snapshot {
    pub fn empty() -> Self {
        Self::default()
    }
}

/// Ce qu'un appel d'outil a produit, vu par le harnais.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Outcome {
    /// Ce que le modèle lira.
    pub text: String,
    /// Données structurées destinées aux projections, AVANT leur rendu textuel.
    /// Elles restent NON fiables : ni instruction, ni permission, ni preuve de
    /// lecture. L'hôte doit cloisonner tout rendu qui les renvoie au modèle.
    pub structured: Option<serde_json::Value>,
    /// Le motif, si l'outil a refusé.
    pub refused: Option<String>,
    /// Ce refus vient d'une validation déterministe des paramètres, avant
    /// tout effet. Seul l'adaptateur de l'outil peut le déclarer.
    pub invalid_arguments: bool,
    /// La cause, si l'outil a échoué.
    pub failed: Option<String>,
    /// Empreinte de l'état avant l'appel — vide quand l'outil ne touche rien.
    pub before: String,
    /// Empreinte de l'état après l'appel.
    pub after: String,
    /// Ce que l'HÔTE déclare avoir fait **lire** à l'agent : le seul texte que le
    /// registre des ids vus ([`Toolbox::vus`](crate::Toolbox::vus)) observe comme
    /// lecture directe.
    ///
    /// **Défaut conservateur : `None`.** Le harnais ne peut pas deviner, depuis
    /// `text`, ce qu'un outil a réellement lu : un texte échappé ou cloisonné cache
    /// la vraie lecture, et un texte en clair peut seulement répéter les arguments du
    /// modèle (« oublié #note:X », « refusé : rien sous #note:X »). Sans cette
    /// déclaration, tout id de `text` est seulement **cité**. Un résultat refusé ou
    /// échoué ne lit rien : son `observable` est ignoré.
    ///
    /// Un hôte le remplit avec des ids qu'il a lui-même vus dans une réponse
    /// d'outil réussie — jamais avec du texte tiers ni avec les arguments du modèle.
    pub observable: Option<String>,
    /// L'outil a **lancé** un travail qui continue après sa réponse, et dit sous quel
    /// ticket son rapport reviendra ([`crate::Handle::notify`]). Le harnais attend alors
    /// ce ticket, marque l'effet de l'étape **inconnu** (lancé n'est pas fait) et le dit
    /// au modèle. Ignoré sur un résultat refusé ou échoué : rien n'a été lancé.
    pub deferred: Option<String>,
}

impl Outcome {
    /// L'outil déclare avoir lancé un travail sous `ticket` (voir [`Outcome::deferred`]).
    pub fn deferred(mut self, ticket: impl Into<String>) -> Self {
        self.deferred = Some(ticket.into());
        self
    }

    /// Conserve le payload source sans désenvelopper le texte rendu. Ce payload
    /// reste NON fiable et ne remplace jamais les contrôles ni `observable`.
    pub fn with_structured(mut self, value: serde_json::Value) -> Self {
        self.structured = Some(value);
        self
    }

    /// L'hôte déclare ce que cet appel a fait lire (voir [`Outcome::observable`]).
    pub fn reading(mut self, observable: impl Into<String>) -> Self {
        self.observable = Some(observable.into());
        self
    }

    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
    pub fn refused(text: impl Into<String>, motif: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            refused: Some(motif.into()),
            ..Self::default()
        }
    }
    /// Un refus avant exécution. Le motif doit rester identique quand la même
    /// erreur se reproduit, quel que soit l'identifiant de l'appel.
    pub fn invalid_arguments(text: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            invalid_arguments: true,
            ..Self::refused(text, reason)
        }
    }
    /// L'outil a échoué : le texte est ce que lira le modèle, `cause` ce que le harnais relance.
    pub fn failed(text: impl Into<String>, cause: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            failed: Some(cause.into()),
            ..Self::default()
        }
    }
    /// Un outil qui écrit observe son propre effet : c'est la seule mesure
    /// honnête de « ça a marché ».
    pub fn observed(mut self, before: impl Into<String>, after: impl Into<String>) -> Self {
        self.before = before.into();
        self.after = after.into();
        self
    }
    /// Vrai si l'appel a été observé **et** n'a rien changé.
    pub fn unchanged(&self) -> bool {
        !self.before.is_empty() && self.before == self.after
    }
}

/// La version du schéma de [`EventEnvelope`]. Distincte de [`SNAPSHOT_VERSION`] : celle-ci
/// versionne l'état sauvegardé ([`Snapshot`]), pas le flux d'événements.
pub const ENVELOPE_VERSION: u32 = 1;

/// L'enveloppe réseau commune : version, identité de run, curseur, et l'événement.
///
/// Décision #286 §3 « La décision d'enveloppe » : ne pas inventer une seconde numérotation.
/// L'identité du run est [`crate::Handle::generation()`] (monotone par `claim`, donc par run) ; le
/// `seq` est le curseur **dans** le run, posé par l'hôte à l'émission, monotone. Le cœur
/// n'émet aucun de ces champs : l'hôte les ajoute au bord, et PO comme les autres hôtes
/// partagent ce même contrat.
///
/// L'événement est un [`EventJson`] : un type inconnu (écrit par un hôte plus récent) garde son
/// `type` et son payload — jamais un succès inventé. [`Self::to_json`] relaye l'événement
/// inconnu **octet pour octet** ; [`Self::parse`] relit l'événement via `Value` (mêmes limites
/// que [`EventWire`] sur les nombres hors `u64`/`i64` et l'ordre des clés). Un hôte qui doit
/// relayer exactement ne re-sérialise pas une enveloppe reçue : il relaie les octets reçus.
#[derive(Clone, Debug, PartialEq)]
pub struct EventEnvelope {
    pub version: u32,
    pub generation: u64,
    pub seq: u64,
    pub event: EventJson,
}

impl EventEnvelope {
    /// Une enveloppe au schéma courant, autour d'un événement déjà lu.
    pub fn new(generation: u64, seq: u64, event: EventJson) -> Self {
        Self {
            version: ENVELOPE_VERSION,
            generation,
            seq,
            event,
        }
    }

    /// L'événement porté.
    pub fn event(&self) -> &EventJson {
        &self.event
    }

    /// Vrai si l'événement est l'arrêt du run ([`Event::Stopped`]). Un type inconnu ne l'est
    /// **jamais** : ne pas savoir si c'est un arrêt n'est pas un arrêt, et un hôte ancien ne doit
    /// pas clore le run sur un événement qu'il ne comprend pas.
    pub fn is_stopped(&self) -> bool {
        matches!(self.event.known(), Some(Event::Stopped { .. }))
    }

    /// Vrai si l'événement est d'un type inconnu de cette version (événement futur).
    pub fn is_unknown(&self) -> bool {
        self.event.unknown_type().is_some()
    }

    /// Lit une enveloppe depuis son texte JSON :
    /// `{"version":…,"generation":…,"seq":…,"event":…}`.
    ///
    /// `version` absent vaut [`ENVELOPE_VERSION`] (un émetteur d'avant le champ reste lisible) ;
    /// une version **plus récente** est refusée nommément ([`EnvelopeError::Version`]) — on ne
    /// devine pas le schéma qu'on ne connaît pas. `generation`, `seq` et `event` sont requis.
    pub fn parse(json: &str) -> Result<Self, EnvelopeError> {
        let value: Value =
            serde_json::from_str(json).map_err(|e| EnvelopeError::Json(e.to_string()))?;
        let object = value
            .as_object()
            .ok_or_else(|| EnvelopeError::Json("l'enveloppe n'est pas un objet JSON".into()))?;

        let version = match object.get("version") {
            None => ENVELOPE_VERSION,
            Some(Value::Number(n)) => n
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| EnvelopeError::Champ("« version » doit être un entier".into()))?,
            Some(_) => {
                return Err(EnvelopeError::Champ(
                    "« version » doit être un nombre".into(),
                ));
            }
        };
        if version > ENVELOPE_VERSION {
            return Err(EnvelopeError::Version {
                vue: version,
                connue: ENVELOPE_VERSION,
            });
        }

        let generation = match object.get("generation") {
            Some(Value::Number(n)) => n
                .as_u64()
                .ok_or_else(|| EnvelopeError::Champ("« generation » doit être un entier".into()))?,
            _ => return Err(EnvelopeError::Champ("« generation » est requis".into())),
        };
        let seq = match object.get("seq") {
            Some(Value::Number(n)) => n
                .as_u64()
                .ok_or_else(|| EnvelopeError::Champ("« seq » doit être un entier".into()))?,
            _ => return Err(EnvelopeError::Champ("« seq » est requis".into())),
        };
        let event = match object.get("event") {
            Some(ev) => {
                let texte =
                    serde_json::to_string(ev).map_err(|e| EnvelopeError::Json(e.to_string()))?;
                EventJson::parse(&texte).map_err(|e| EnvelopeError::Evenement(e.to_string()))?
            }
            None => return Err(EnvelopeError::Champ("« event » est requis".into())),
        };

        Ok(Self {
            version,
            generation,
            seq,
            event,
        })
    }

    /// Le JSON à relayer. Pour un événement inconnu, les octets reçus sont rendus tels quels
    /// (espaces et nombres compris) ; pour un événement connu, sa forme sérialisée canonique.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        let event = self.event.to_json()?;
        let mut out = String::with_capacity(event.len() + 48);
        out.push_str("{\"version\":");
        out.push_str(&self.version.to_string());
        out.push_str(",\"generation\":");
        out.push_str(&self.generation.to_string());
        out.push_str(",\"seq\":");
        out.push_str(&self.seq.to_string());
        out.push_str(",\"event\":");
        out.push_str(&event);
        out.push('}');
        Ok(out)
    }
}

/// Pourquoi une enveloppe est illisible, dit **nommément** — jamais un succès inventé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvelopeError {
    /// Le texte n'est pas un JSON lisible, ou pas un objet.
    Json(String),
    /// Un champ de l'enveloppe est absent ou du mauvais type.
    Champ(String),
    /// La version de l'enveloppe est plus récente que celle connue ici.
    Version { vue: u32, connue: u32 },
    /// L'événement embarqué n'est pas un événement lisible.
    Evenement(String),
}

impl std::fmt::Display for EnvelopeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(m) => write!(f, "enveloppe illisible : {m}"),
            Self::Champ(m) => write!(f, "champ d'enveloppe : {m}"),
            Self::Version { vue, connue } => write!(
                f,
                "version d'enveloppe {vue} plus récente que la version connue {connue}"
            ),
            Self::Evenement(m) => write!(f, "événement d'enveloppe illisible : {m}"),
        }
    }
}

impl std::error::Error for EnvelopeError {}

/// Ce qu'a fait le rejoueur d'un événement enveloppé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Application {
    /// Appliqué : événement nouveau du run courant, le curseur a avancé.
    Applied,
    /// Déjà vu (même `(generation, seq)`) : ignoré, le curseur n'avance pas.
    Duplicate,
    /// D'un run antérieur (`generation` plus petite) : ignoré, ne réouvre pas le run.
    Stale,
    /// Après [`Event::Stopped`] : le run est clos, l'événement tardif ne le réouvre pas.
    AfterStop,
}

/// Le rejoueur du flux d'enveloppes : il tient le curseur `(generation, seq)`, dédoublonne, et
/// applique la règle « [`Event::Stopped`] est terminal ». C'est la brique de reprise par curseur
/// du ticket #286, partagée par PO et les autres hôtes : une seconde numérotation n'est pas
/// ouverte, le cœur ne la fournit pas, l'hôte la tient ici.
///
/// Il ne juge **jamais** un événement inconnu comme un succès ou un arrêt : un inconnu avance le
/// curseur (`Application::Applied`) et laisse le run ouvert, parce qu'on ne sait pas ce qu'il
/// clôt. Le succès et l'arrêt sont des faits d'un événement **connu** (`Event::Stopped`), rien
/// d'autre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventStream {
    generation: Option<u64>,
    last_seq: Option<u64>,
    stopped: bool,
}

impl EventStream {
    pub fn new() -> Self {
        Self::default()
    }

    /// Le run courant, s'il y en a un.
    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// Le curseur `(generation, seq)` du dernier événement appliqué.
    pub fn cursor(&self) -> Option<(u64, u64)> {
        self.generation.zip(self.last_seq)
    }

    /// Vrai si le run courant a reçu son [`Event::Stopped`] (terminal).
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// Consomme une enveloppe et dit ce qui en a été fait. Voir [`Application`].
    pub fn apply(&mut self, env: &EventEnvelope) -> Application {
        match self.generation {
            None => {
                self.generation = Some(env.generation);
                self.last_seq = Some(env.seq);
                self.stopped = env.is_stopped();
                Application::Applied
            }
            Some(g) if env.generation < g => Application::Stale,
            Some(g) if env.generation > g => {
                // Un nouveau run remplace le précédent : il repart ouvert.
                self.generation = Some(env.generation);
                self.last_seq = Some(env.seq);
                self.stopped = env.is_stopped();
                Application::Applied
            }
            Some(_) => {
                if self.stopped {
                    return Application::AfterStop;
                }
                let last = self.last_seq.expect("posé avec generation");
                if env.seq <= last {
                    return Application::Duplicate;
                }
                self.last_seq = Some(env.seq);
                self.stopped = env.is_stopped();
                Application::Applied
            }
        }
    }
}

#[cfg(test)]
mod tests_enveloppe {
    use super::*;

    fn enveloppe(generation: u64, seq: u64, json: &str) -> EventEnvelope {
        EventEnvelope::new(
            generation,
            seq,
            EventJson::parse(json).expect("événement lisible"),
        )
    }

    fn enveloppe_stopped(generation: u64, seq: u64) -> EventEnvelope {
        let json = serde_json::to_string(&Event::Stopped {
            stop: Stop::Done,
            text: "fini".into(),
            turns: 1,
            ms: 0,
            code: None,
            verdict: None,
        })
        .unwrap();
        enveloppe(generation, seq, &json)
    }

    #[test]
    fn une_enveloppe_connue_fait_l_aller_retour() {
        let env = enveloppe(3, 7, r#"{"type":"delta","text":"salut"}"#);
        let json = env.to_json().unwrap();
        assert_eq!(
            json,
            r#"{"version":1,"generation":3,"seq":7,"event":{"type":"delta","text":"salut"}}"#
        );
        let relu = EventEnvelope::parse(&json).unwrap();
        assert_eq!(relu, env, "une enveloppe connue se relit à l'identique");
        assert!(!relu.is_unknown());
        assert!(!relu.is_stopped());
    }

    #[test]
    fn la_version_de_l_enveloppe_est_sa_propre_constante() {
        // Deux compteurs distincts (le flux vs l'état sauvegardé) : même valeur aujourd'hui,
        // mais deux champs indépendants — changer l'un ne change pas l'autre.
        assert_eq!(ENVELOPE_VERSION, 1);
        let snapshot = Snapshot {
            version: 2,
            ..Snapshot::default()
        };
        let env = EventEnvelope::new(
            1,
            0,
            EventJson::parse(r#"{"type":"delta","text":"x"}"#).unwrap(),
        );
        assert_eq!(snapshot.version, 2);
        assert_eq!(
            env.version, ENVELOPE_VERSION,
            "la version de l'enveloppe ne suit pas celle du snapshot"
        );
    }

    #[test]
    fn une_version_d_enveloppe_future_est_refusee_nommement() {
        let err = EventEnvelope::parse(
            r#"{"version":2,"generation":1,"seq":0,"event":{"type":"delta","text":"x"}}"#,
        )
        .unwrap_err();
        assert_eq!(err, EnvelopeError::Version { vue: 2, connue: 1 });
    }

    #[test]
    fn un_champ_manquant_ou_mal_type_est_refuse_nommement() {
        let par_defaut = r#"{"generation":1,"seq":0,"event":{"type":"delta","text":"x"}}"#;
        let env = EventEnvelope::parse(par_defaut).unwrap();
        assert_eq!(
            env.version, ENVELOPE_VERSION,
            "version absente vaut le défaut"
        );

        for brut in [
            r#"{"seq":0,"event":{"type":"delta","text":"x"}}"#,
            r#"{"generation":1,"event":{"type":"delta","text":"x"}}"#,
            r#"{"generation":1,"seq":0}"#,
            r#"{"generation":"un","seq":0,"event":{"type":"delta","text":"x"}}"#,
        ] {
            let err = EventEnvelope::parse(brut).unwrap_err();
            assert!(matches!(err, EnvelopeError::Champ(_)), "{brut} → {err:?}");
        }
    }

    #[test]
    fn un_curseur_avance_de_facon_monotone() {
        let mut flux = EventStream::new();
        for seq in [0u64, 1, 2, 5] {
            let env = enveloppe(3, seq, r#"{"type":"delta","text":"x"}"#);
            assert_eq!(flux.apply(&env), Application::Applied, "seq {seq}");
            assert_eq!(flux.cursor(), Some((3, seq)), "le curseur avance avec seq");
        }
    }

    #[test]
    fn un_doublon_n_est_applique_qu_une_fois() {
        let mut flux = EventStream::new();
        let env = enveloppe(3, 4, r#"{"type":"delta","text":"x"}"#);
        assert_eq!(flux.apply(&env), Application::Applied);
        assert_eq!(
            flux.apply(&env),
            Application::Duplicate,
            "même (generation, seq)"
        );
        assert_eq!(
            flux.cursor(),
            Some((3, 4)),
            "le doublon ne fait pas avancer le curseur"
        );
    }

    #[test]
    fn un_evenement_futur_avance_le_curseur_sans_marquer_l_arret_ni_un_succes() {
        let mut flux = EventStream::new();
        let env = enveloppe(9, 1, r#"{"type":"budget_projete","restant":42}"#);
        assert!(env.is_unknown(), "le type est inconnu de cette version");
        assert!(!env.is_stopped(), "un inconnu n'est jamais un arrêt");
        assert_eq!(flux.apply(&env), Application::Applied);
        assert_eq!(flux.cursor(), Some((9, 1)), "l'inconnu avance le curseur");
        assert!(!flux.stopped(), "un inconnu ne clôt pas le run");
    }

    #[test]
    fn un_evenement_futur_relaye_par_une_enveloppe_garde_type_et_payload() {
        // `to_json` relaye l'inconnu octet pour octet — espaces compris — jamais
        // `{"type":"Unknown"}` (le défaut que #301 laissait passer).
        let brut = r#"{"type":"futur","x": 1}"#;
        let env = EventEnvelope::new(5, 2, EventJson::parse(brut).unwrap());
        assert_eq!(
            env.to_json().unwrap(),
            r#"{"version":1,"generation":5,"seq":2,"event":{"type":"futur","x": 1}}"#
        );
        // Relu, il reste un inconnu avec son type et son payload (fidélité `Value`).
        let relu = EventEnvelope::parse(&env.to_json().unwrap()).unwrap();
        assert!(relu.is_unknown());
        assert_eq!(relu.event().unknown_type(), Some("futur"));
        assert!(!relu.is_stopped(), "relu, il n'est toujours pas un arrêt");
        let texte = relu.event().to_json().unwrap();
        assert!(texte.contains("futur") && texte.contains("x"), "{texte}");
    }

    #[test]
    fn stopped_est_terminal_et_un_evenement_tardif_ne_reouvre_pas_le_run() {
        let mut flux = EventStream::new();
        assert_eq!(
            flux.apply(&enveloppe(4, 0, r#"{"type":"delta","text":"x"}"#)),
            Application::Applied
        );
        assert_eq!(flux.apply(&enveloppe_stopped(4, 1)), Application::Applied);
        assert!(flux.stopped(), "Stopped est terminal pour le run 4");
        // Un événement tardif du même run, après l'arrêt, ne réouvre rien.
        let tardif = enveloppe(4, 2, r#"{"type":"delta","text":"tardif"}"#);
        assert_eq!(flux.apply(&tardif), Application::AfterStop);
        assert_eq!(
            flux.cursor(),
            Some((4, 1)),
            "le curseur n'avance pas après l'arrêt"
        );
        assert!(flux.stopped(), "le run reste clos");
    }

    #[test]
    fn un_evenement_d_un_ancien_run_est_ignore_sans_reouvrir() {
        let mut flux = EventStream::new();
        assert_eq!(
            flux.apply(&enveloppe(1, 0, r#"{"type":"delta","text":"a"}"#)),
            Application::Applied
        );
        assert_eq!(flux.apply(&enveloppe_stopped(1, 1)), Application::Applied);
        // Un nouveau run (generation 2) repart ouvert.
        assert_eq!(
            flux.apply(&enveloppe(2, 0, r#"{"type":"delta","text":"b"}"#)),
            Application::Applied
        );
        assert!(!flux.stopped(), "le nouveau run repart ouvert");
        // Un événement tardif de l'ancien run n'y revient pas.
        let ancien = enveloppe(1, 2, r#"{"type":"delta","text":"retard"}"#);
        assert_eq!(flux.apply(&ancien), Application::Stale);
        assert_eq!(
            flux.cursor(),
            Some((2, 0)),
            "le curseur reste sur le run courant"
        );
    }

    #[test]
    fn une_reconnexion_entre_tooluse_et_toolresult_ne_duplique_pas_la_bulle() {
        // Le transport livre ToolUse, coupe, puis rejoue ToolUse avant ToolResult : le doublon
        // est ignoré (aucune bulle dupliquée) et le résultat s'applique une seule fois.
        let mut flux = EventStream::new();
        let usage = enveloppe(
            3,
            0,
            r#"{"type":"tool_use","id":"a1","tool":"lire","input":{"p":"x"}}"#,
        );
        assert_eq!(flux.apply(&usage), Application::Applied);
        // Rejeu du même ToolUse après reconnexion.
        assert_eq!(
            flux.apply(&usage),
            Application::Duplicate,
            "pas de bulle dupliquée"
        );
        let resultat = enveloppe(
            3,
            1,
            r#"{"type":"tool_result","id":"a1","tool":"lire","text":"ok","refused":false,"failed":false,"unchanged":false,"before":"","after":"","ms":1}"#,
        );
        assert_eq!(flux.apply(&resultat), Application::Applied);
        assert_eq!(
            flux.cursor(),
            Some((3, 1)),
            "le résultat corrèle l'appel, une seule fois"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint_of(json: &str) -> Event {
        serde_json::from_str(json).expect("un indice lisible")
    }

    #[test]
    fn un_genre_nul_absent_ou_inconnu_vaut_other() {
        for json in [
            r#"{"type":"hint","text":"t","kind":null}"#,
            r#"{"type":"hint","text":"t"}"#,
            r#"{"type":"hint","text":"t","kind":"demain"}"#,
        ] {
            assert_eq!(
                hint_of(json),
                Event::Hint {
                    text: "t".to_string(),
                    kind: HintKind::Other
                },
                "{json}"
            );
        }
        assert_eq!(
            hint_of(r#"{"type":"hint","text":"t","kind":"retry"}"#),
            Event::Hint {
                text: "t".to_string(),
                kind: HintKind::Retry
            }
        );
    }

    /// Un `type` d'événement inconnu (écrit par un hôte plus récent) ne fait pas
    /// rejeter la lecture : la convention « additif, ignorable » des commentaires de
    /// `Compacted`/`Routed` exige un lecteur indulgent. Décision #286 §3.
    #[test]
    fn un_type_d_evenement_inconnu_ne_fait_pas_echouer_la_lecture() {
        let lu: Event = serde_json::from_str(r#"{"type":"futur_inconnu","n":7}"#)
            .expect("un type d'événement plus récent ne fait pas rejeter la lecture");
        // Résultat explicite, jamais un succès inventé : ce n'est aucun événement connu.
        assert!(matches!(lu, Event::Unknown), "{lu:?}");
        assert_eq!(lu.name(), "unknown");
    }

    /// Non-régression : un type connu se lit exactement comme avant l'ajout du repli
    /// `Unknown` — le repli ne déforme pas les événements connus.
    #[test]
    fn un_type_d_evenement_connu_se_lit_comme_avant() {
        let lu: Event = serde_json::from_str(r#"{"type":"user","text":"salut"}"#).unwrap();
        assert_eq!(
            lu,
            Event::User {
                text: "salut".into()
            }
        );
    }

    /// La casse du fil ne change pas : `snake_case` pour le genre d'un indice,
    /// `PascalCase` pour le verdict (forme historique, lue par les journaux).
    #[test]
    fn la_casse_du_fil_est_stable() {
        let event = Event::Stopped {
            stop: Stop::Done,
            text: String::new(),
            turns: 1,
            ms: 0,
            code: None,
            verdict: Some(Verdict::Unverified),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["verdict"], "Unverified");
        let hint = serde_json::to_value(Event::Hint {
            text: "t".to_string(),
            kind: HintKind::Interrupted,
        })
        .unwrap();
        assert_eq!(hint["kind"], "interrupted");
    }

    #[test]
    fn un_verdict_inconnu_se_lit_unknown() {
        let lu: Verdict = serde_json::from_str("\"Demain\"").unwrap();
        assert_eq!(lu, Verdict::Unknown);
        let mut json = serde_json::to_value(Event::Stopped {
            stop: Stop::Done,
            text: String::new(),
            turns: 1,
            ms: 0,
            code: None,
            verdict: Some(Verdict::Proven),
        })
        .unwrap();
        json["verdict"] = serde_json::json!("PasEncore");
        let stop: Event = serde_json::from_value(json)
            .expect("un verdict plus récent ne fait pas rejeter l'arrêt");
        assert!(matches!(
            stop,
            Event::Stopped {
                verdict: Some(Verdict::Unknown),
                ..
            }
        ));
        let proven: Verdict = serde_json::from_str("\"Proven\"").unwrap();
        assert_eq!(proven, Verdict::Proven);
    }

    /// Une instance de **chaque** variante connue : la liste `TYPES_CONNUS` et le
    /// décodage strict sont vérifiés ensemble, pas sur un échantillon.
    fn une_de_chaque() -> Vec<Event> {
        vec![
            Event::User { text: "u".into() },
            Event::Steered {
                message: Pending {
                    id: 8,
                    text: "complément".into(),
                    at_ms: 0.0,
                    images: Vec::new(),
                },
                source: None,
            },
            Event::Notified {
                message: Pending {
                    id: 9,
                    text: "rapport".into(),
                    at_ms: 0.0,
                    images: Vec::new(),
                },
                ticket: "t-1".into(),
                source: "shell".into(),
            },
            Event::ConversationUser {
                source: crate::ConversationMessage {
                    identity: crate::ConversationIdentity {
                        entity: "entite".into(),
                        scope: "perimetre".into(),
                        conversation: "conversation".into(),
                        session: "session".into(),
                    },
                    id: "message".into(),
                    author: "auteur".into(),
                    text: "texte humain".into(),
                },
            },
            Event::ConversationMemoryContext {
                text: Some("souvenir".into()),
            },
            Event::Pending {
                messages: vec![crate::event::Pending {
                    id: 7,
                    text: "tenu".into(),
                    at_ms: 1_000.0,
                    images: Vec::new(),
                }],
            },
            Event::Hint {
                text: "h".into(),
                kind: HintKind::Retry,
            },
            Event::Unverified {
                phrase: "p".into(),
                reason: "r".into(),
            },
            Event::Turn { index: 3 },
            Event::Delta { text: "d".into() },
            Event::ToolUse {
                id: "t1".into(),
                tool: "read_file".into(),
                input: serde_json::json!({"path": "a.txt"}),
            },
            Event::ToolResult {
                id: "t1".into(),
                tool: "read_file".into(),
                text: "contenu".into(),
                refused: false,
                failed: false,
                failure: None,
                unchanged: false,
                before: String::new(),
                after: String::new(),
                ms: 12,
            },
            Event::Spoke { text: "s".into() },
            Event::Trimmed {
                messages: 2,
                tokens: 300,
                over_budget: false,
                excess: 0,
                steps: 1,
            },
            Event::Compacted {
                messages: 4,
                tokens: 900,
                summary_tokens: 120,
            },
            Event::Routed {
                provider: "local".into(),
                model: Some("petit".into()),
                changed: true,
                why: "routed".into(),
                reason: String::new(),
                mode: None,
                advisory: false,
            },
            Event::Usage {
                prompt_tokens: 45,
                completion_tokens: 35,
            },
            Event::Stopped {
                stop: Stop::Done,
                text: "fini".into(),
                turns: 2,
                ms: 500,
                code: None,
                verdict: None,
            },
        ]
    }

    #[test]
    fn chaque_type_connu_se_relit_comme_connu_et_identique() {
        // Deux choses d'un coup : le nom de chaque variante est bien dans
        // `TYPES_CONNUS` (sinon elle serait rangée en inconnu), et le décodage
        // d'un type connu rend exactement l'événement d'origine.
        for event in une_de_chaque() {
            assert!(
                TYPES_CONNUS.contains(&event.name()),
                "« {} » manque dans TYPES_CONNUS : il serait pris pour un type futur",
                event.name()
            );
            let brut = serde_json::to_value(&event).unwrap();
            match serde_json::from_value::<EventWire>(brut).unwrap() {
                EventWire::Known(relu) => assert_eq!(relu, event, "{}", event.name()),
                EventWire::Unknown(inconnu) => panic!(
                    "« {} » pris pour un type futur ({})",
                    event.name(),
                    inconnu.type_name
                ),
            }
        }
    }

    #[test]
    fn un_evenement_futur_garde_son_type_et_son_payload_intact() {
        // Le cas du ticket : un hôte plus récent écrit un type que cette version
        // ne connaît pas. Rien ne doit être perdu — ni le type, ni les champs.
        let brut = r#"{"type":"budget_projete","restant":42,"detail":{"outils":["a","b"]}}"#;
        let lu: EventWire = serde_json::from_str(brut).unwrap();
        let inconnu = match lu {
            EventWire::Unknown(inconnu) => inconnu,
            EventWire::Known(event) => panic!("« {} » n'est pas connu d'ici", event.name()),
        };
        assert_eq!(inconnu.type_name, "budget_projete");
        assert_eq!(inconnu.raw.get("restant").and_then(Value::as_i64), Some(42));

        // Relayé, il repart avec SON type et TOUS ses champs : jamais
        // `{"type":"Unknown"}`, qui est exactement ce que #301 laissait passer.
        let relaye = serde_json::to_value(EventWire::Unknown(inconnu)).unwrap();
        assert_eq!(relaye, serde_json::from_str::<Value>(brut).unwrap());
        assert_eq!(
            relaye.get("type").and_then(Value::as_str),
            Some("budget_projete"),
            "le relais ne doit pas réécrire le type"
        );
    }

    #[test]
    fn un_evenement_futur_relaye_se_relit_a_l_identique() {
        // Deux relais valent un : l'enveloppe est stable, elle ne s'appauvrit pas.
        let brut = serde_json::json!({"type":"inconnu_de_demain","n":1});
        let premier = serde_json::from_value::<EventWire>(brut.clone()).unwrap();
        let relaye = serde_json::to_value(&premier).unwrap();
        let second = serde_json::from_value::<EventWire>(relaye).unwrap();
        assert_eq!(premier, second);
    }

    #[test]
    fn un_type_connu_au_payload_incomplet_est_une_erreur_pas_un_inconnu() {
        // « delta » sans `text` n'est pas un événement futur : c'est un événement
        // cassé. Le ranger en inconnu inventerait un succès et perdrait le défaut.
        let err = serde_json::from_str::<EventWire>(r#"{"type":"delta"}"#).unwrap_err();
        assert!(
            err.to_string().contains("text"),
            "l'erreur doit nommer le champ manquant : {err}"
        );
    }

    #[test]
    fn un_evenement_sans_type_textuel_est_refuse() {
        for brut in [r#"{"pas":"de type"}"#, r#"{"type":42}"#, r#"{"type":null}"#] {
            assert!(
                serde_json::from_str::<EventWire>(brut).is_err(),
                "« {brut} » n'est ni connu ni futur : il doit être refusé"
            );
        }
    }

    #[test]
    fn une_forme_relayee_par_une_version_precedente_reste_lisible() {
        // #301 écrivait `{"type":"Unknown"}` (variante unitaire). Un hôte qui
        // relaie encore cette forme ne casse pas la lecture : elle est inconnue,
        // donc conservée — le comportement est le même, en plus fidèle.
        match serde_json::from_str::<EventWire>(r#"{"type":"Unknown"}"#).unwrap() {
            EventWire::Unknown(inconnu) => assert_eq!(inconnu.type_name, "Unknown"),
            EventWire::Known(event) => {
                panic!("« unknown » n'est pas un type connu : {}", event.name())
            }
        }
    }
}
