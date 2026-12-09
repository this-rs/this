//! # La preuve contre le récit
//!
//! Le texte final du modèle est un **récit** : « j'ai créé la fiche », « je me souviens que… ».
//! Les étapes du run sont des **faits** : un outil a été appelé, il a réussi, refusé ou échoué,
//! et l'état a bougé ou non. Ce module confronte l'un à l'autre, sans entrée/sortie et sans
//! dépendance (pas de regex : le crate n'en a pas, et les motifs restent lisibles).
//!
//! Règle reprise de Project Orchestrator (`episodes/collector.rs`, `run_validation`, et
//! `neo4j/trajectory_migration.rs`, `estimate_outcome_reward`) :
//! - aucune preuve ⇒ [`Verdict::Unverified`], **jamais** un succès ;
//! - un run non terminé n'est jamais [`Verdict::Proven`] ;
//! - une note écrite par l'agent (`remember`) n'est pas une preuve : compter ses propres
//!   notes, c'est récompenser la production de texte.

use crate::Step;

/// Ce que les faits disent d'un run.
///
/// **Sur le fil**, le nom de la variante tel quel, en `PascalCase` (`"Proven"`,
/// `"Unverified"`, `"Failed"`) — et non en `snake_case` comme `HintKind` : c'est la forme
/// déjà rangée dans les journaux et le graphe (`_verdict` d'un `_run`), on ne la change pas.
/// Un nom inconnu (venu d'une version plus récente) se lit [`Verdict::Unknown`] au lieu de
/// faire rejeter tout le message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Verdict {
    /// Le run est terminé et au moins une écriture réussie a changé l'état observé.
    Proven,
    /// Rien ne contredit le run, mais rien ne le prouve : ce n'est pas un échec, c'est
    /// « pas d'avis ».
    Unverified,
    /// Un refus ou un échec n'a été suivi d'aucune reprise réussie.
    Failed,
    /// Un verdict que cette version ne connaît pas (lecture tolérante). [`verdict`] ne le
    /// rend jamais ; un lecteur le traite comme « pas d'avis ».
    #[serde(other)]
    Unknown,
}

/// L'issue d'une étape, telle que l'outil l'a rendue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Refused,
    Failed,
}

/// La nature d'une étape, du point de vue de la preuve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Une action sur le monde (créer, relier, installer…).
    Write,
    /// Une lecture : `recall`, une requête au graphe, une liste.
    Read,
    /// Une note de l'agent pour lui-même (`remember`) : jamais une preuve.
    Note,
    /// Une action dont l'empreinte avant/après est égale : elle n'a rien fait.
    NoEffect,
    /// Une exécution hors de notre état : voir [`Effect::Exec`]. Jamais une preuve.
    Exec,
    /// Une sortie de la machine : voir [`Effect::Network`]. Jamais une preuve.
    Network,
}

/// Ce qu'un outil fait au monde, tel que l'hôte le déclare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Il agit sur le monde : sa réussite observée est une preuve, son refus contredit
    /// « j'ai … ».
    Write,
    /// Il lit sans écrire : il prouve « je me souviens », jamais « j'ai créé ».
    Read,
    /// L'agent écrit pour lui-même (`remember`) : jamais une preuve d'action.
    Note,
    /// Il exécute quelque chose hors de notre état (un binaire, une commande) : cela peut
    /// tout changer sans que nos empreintes le voient. Jamais une preuve d'écriture.
    Exec,
    /// Il sort de la machine (HTTP) : ne prouve rien sur notre état, ni sur ce qui a été
    /// fait de l'autre côté. Un « 200 » n'est pas une écriture.
    Network,
}

/// La déclaration d'un outil par l'hôte : son effet, et les mots qui le désignent dans un
/// récit (verbes « déployer », "deploy" ; objets « module »).
///
/// Sans déclaration, le module devine : `remember`/`note` sont des notes, les préfixes
/// `get_`, `list`… des lectures, et la table interne relie les verbes usuels (« installé »
/// ⇒ un outil dont le nom contient `install`). Un hôte dont les outils portent d'autres noms
/// (`deploy_app`) déclare, et le contrôle « j'ai déployé » contre « `deploy_app` refusé »
/// fonctionne comme pour l'Atelier.
///
/// Les mots s'écrivent comme on veut (accents, majuscules, infinitif en -er) : « Déployer »
/// se lit `deploy` et désigne « déployé », « déployée », "deployed", "deploys".
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Declaration {
    /// Le nom de l'outil, tel que le modèle l'appelle.
    pub tool: String,
    pub effect: Effect,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
}

impl Declaration {
    pub fn new(tool: impl Into<String>, effect: Effect) -> Self {
        Self {
            tool: tool.into(),
            effect,
            words: Vec::new(),
        }
    }

    /// Un outil qui écrit.
    pub fn writes(tool: impl Into<String>) -> Self {
        Self::new(tool, Effect::Write)
    }

    /// Un outil qui lit.
    pub fn reads(tool: impl Into<String>) -> Self {
        Self::new(tool, Effect::Read)
    }

    /// Un outil de notes de l'agent.
    pub fn notes(tool: impl Into<String>) -> Self {
        Self::new(tool, Effect::Note)
    }

    /// Un outil qui exécute hors de notre état (un binaire, une commande).
    pub fn execs(tool: impl Into<String>) -> Self {
        Self::new(tool, Effect::Exec)
    }

    /// Un outil qui sort de la machine (HTTP).
    pub fn networks(tool: impl Into<String>) -> Self {
        Self::new(tool, Effect::Network)
    }

    /// Les mots qui désignent l'outil dans un récit.
    pub fn words<I, S>(mut self, words: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.words.extend(words.into_iter().map(Into::into));
        self
    }

    /// Le mot (déjà normalisé) désigne-t-il cet outil ?
    fn designe(&self, mot: &str) -> bool {
        self.words.iter().any(|w| forme_de(mot, &radical(w)))
    }
}

/// Les déclarations d'un run ; vide = le comportement par défaut.
type Decls<'a> = &'a [Declaration];

/// Pourquoi une déclaration est écartée, ou `None` si elle est admise.
///
/// Une déclaration **précise** la table par défaut, elle ne l'**affaiblit** pas :
/// - un nom que la table range parmi les écritures (`install_module`, `row_create` : un
///   jeton d'action de [`ACTIONS`], sans nom de lecture ni de note) ne se déclare ni `Read`
///   ni `Note` — sinon un « j'ai installé » après `install_module` refusé passerait ;
/// - un nom de note (`remember`, `note_*`) ne se déclare ni `Write` ni `Read` : une note ne
///   devient pas une preuve, ni d'action ni de mémoire.
///
/// Tout le reste est admis : déclarer `Read` un nom inconnu (`inspect_app`), `Write` un nom
/// de lecture (`get_or_create`), ou rien que des mots.
///
/// **Choix : une déclaration écartée est ignorée**, pas refusée par une erreur. Les fonctions
/// de ce module sont pures et relues à chaque décision ; l'outil retombe alors sur la table
/// par défaut, qui est la lecture la plus stricte, et l'usurpation n'a aucun effet. Un hôte
/// qui veut le signaler (trace, journal) appelle cette fonction sur ses déclarations.
pub fn rejet(x: &Declaration) -> Option<&'static str> {
    let tool = x.tool.to_lowercase();
    let note = est_note(&tool);
    let ecriture = !note && !est_lecture(&tool) && ecriture_nommee(&tool);
    match x.effect {
        Effect::Read | Effect::Note | Effect::Exec | Effect::Network if ecriture => {
            Some("la table par défaut range cet outil parmi les écritures")
        }
        Effect::Write | Effect::Read | Effect::Exec | Effect::Network if note => {
            Some("une note de l'agent ne devient pas une preuve")
        }
        Effect::Write | Effect::Read | Effect::Note | Effect::Exec | Effect::Network => None,
    }
}

/// Le nom porte-t-il un jeton d'action de la table par défaut (`install`, `create`…) ?
fn ecriture_nommee(tool: &str) -> bool {
    ACTIONS
        .iter()
        .any(|(_, _, jetons)| outil_fait(tool, jetons))
}

/// Les déclarations admises ([`rejet`]) ; les autres n'existent pas pour la preuve.
fn admises<'a>(d: Decls<'a>) -> impl Iterator<Item = &'a Declaration> + 'a {
    d.iter().filter(|x| rejet(x).is_none())
}

/// La déclaration admise de `tool`, s'il y en a une. Le nom se compare **exactement**,
/// comme le routage d'un appel : `Install_Module` déclaré ne parle pas d'`install_module`.
fn declaration<'a>(tool: &str, d: Decls<'a>) -> Option<&'a Declaration> {
    admises(d).find(|x| x.tool == tool)
}

/// Le radical d'un mot déclaré : normalisé, sans la terminaison d'infinitif `-er`.
fn radical(mot: &str) -> String {
    let mot = normaliser(mot.trim());
    match mot.strip_suffix("er") {
        Some(r) if r.chars().count() >= 4 => r.to_string(),
        _ => mot,
    }
}

/// `mot` est-il une forme de `radical` : lui-même, un participe (`-e`, `-ee`, `-es`, `-ees`),
/// un passé ou un pluriel anglais (`-ed`, `-d`, `-s`), un gérondif (`-ing`) ?
fn forme_de(mot: &str, radical: &str) -> bool {
    const SUFFIXES: &[&str] = &["", "e", "ee", "es", "ees", "s", "d", "ed", "ing"];
    radical.chars().count() >= 3
        && mot
            .strip_prefix(radical)
            .is_some_and(|reste| SUFFIXES.contains(&reste))
}

/// L'affirmation que porte un verbe déclaré : une action pour un outil qui écrit, une note
/// pour un outil de notes ; rien pour une lecture.
fn declare(mot: &str, d: Decls) -> Option<Trouve> {
    let x = admises(d).find(|x| x.effect != Effect::Read && x.designe(mot))?;
    Some(Trouve {
        claim: if x.effect == Effect::Note {
            Claim::Noted
        } else {
            Claim::Action
        },
        verbe: Some(mot.to_string()),
    })
}

/// L'issue d'une étape.
pub fn outcome(step: &Step) -> Outcome {
    if step.refused {
        Outcome::Refused
    } else if step.failure.is_some() {
        Outcome::Failed
    } else {
        Outcome::Ok
    }
}

fn nom(step: &Step) -> String {
    step.tool.to_lowercase()
}

/// `remember` et ses variantes : l'agent écrit pour lui-même.
fn est_note(tool: &str) -> bool {
    tool == "remember"
        || tool.starts_with("remember_")
        || tool == "note"
        || tool.starts_with("note_")
}

/// Les outils qui lisent sans écrire. La liste nomme ceux de l'atelier ; les préfixes
/// couvrent les conventions usuelles.
fn est_lecture(tool: &str) -> bool {
    const LECTURES: &[&str] = &[
        "recall",
        "graph_query",
        "graph_node",
        "graph_status",
        "link_list",
        "history",
        "search",
        "query",
    ];
    const PREFIXES: &[&str] = &[
        "recall", "read", "get_", "list", "search", "find", "query", "show", "lookup",
    ];
    LECTURES.contains(&tool)
        || PREFIXES.iter().any(|p| tool.starts_with(p))
        || tool.ends_with("_list")
        || tool.ends_with("_query")
        || tool.ends_with("_search")
        || tool.ends_with("_get")
}

/// La nature d'une étape.
///
/// Une action sans empreinte reste une écriture : l'outil n'observe pas toujours l'état,
/// et le récit « j'ai créé » ne doit pas être contredit faute de mesure. Elle ne suffit
/// pas pour autant à [`Verdict::Proven`], qui exige l'observation.
pub fn kind(step: &Step) -> Kind {
    kind_with(step, &[])
}

/// Le genre de preuve que vaut un effet déclaré.
///
/// **La règle d'évidence tient ici, en un seul endroit.** Seul [`Effect::Write`] est une
/// écriture capable de prouver qu'on a modifié l'état (voir [`is_proof_with`]) : son
/// empreinte avant/après est l'observation. [`Effect::Read`] et [`Effect::Note`] ne touchent
/// pas l'état ; [`Effect::Exec`] et [`Effect::Network`] agissent **hors** de nos empreintes
/// — un binaire lancé ou une requête HTTP qui répond « 200 » ne prouve pas qu'on a écrit
/// quoi que ce soit, et ne doit jamais blanchir un récit « c'est fait ». Ce `match` est
/// exhaustif : une nouvelle variante d'[`Effect`] ne retombe jamais sur une écriture par
/// défaut, elle doit décider ici.
fn genre(effet: Effect) -> Kind {
    match effet {
        Effect::Write => Kind::Write,
        Effect::Read => Kind::Read,
        Effect::Note => Kind::Note,
        Effect::Exec => Kind::Exec,
        Effect::Network => Kind::Network,
    }
}

/// La nature d'une étape, d'après la déclaration de son outil quand l'hôte en a fait une
/// ([`Declaration`]), et sinon d'après son nom.
pub fn kind_with(step: &Step, d: &[Declaration]) -> Kind {
    let tool = nom(step);
    if let Some(effet) = declaration(&step.tool, d).map(|x| x.effect) {
        // Une écriture déclarée sans empreinte ou dont l'empreinte n'a pas bougé ne prouve
        // rien ; Exec et Network ne retombent jamais ici : ils n'ont pas d'état à observer.
        if effet == Effect::Write && !step.before.is_empty() && !step.a_change() {
            Kind::NoEffect
        } else {
            genre(effet)
        }
    } else if est_note(&tool) {
        Kind::Note
    } else if est_lecture(&tool) {
        Kind::Read
    } else if !step.before.is_empty() && !step.a_change() {
        Kind::NoEffect
    } else {
        Kind::Write
    }
}

/// Une étape est-elle une preuve au sens de PO : une écriture réussie dont l'état a bougé.
pub fn is_proof(step: &Step) -> bool {
    is_proof_with(step, &[])
}

/// [`is_proof`], avec les déclarations de l'hôte.
pub fn is_proof_with(step: &Step, d: &[Declaration]) -> bool {
    outcome(step) == Outcome::Ok && kind_with(step, d) == Kind::Write && step.a_change()
}

/// Le dernier refus ou échec que rien n'a rattrapé ensuite : ni le même outil réussi, ni une
/// écriture réussie dont l'état observé a changé ([`is_proof`]). Une note (`remember`), une
/// lecture, une écriture sans empreinte ou sans effet ne rattrapent rien : « l'outil a dit
/// ok » n'est pas un fait.
///
/// C'est la mémoire du **run**, pas du tour : un refus au tour N reste vrai au tour N+1 tant
/// que personne ne l'a corrigé.
pub fn unresolved(steps: &[Step]) -> Option<&Step> {
    unresolved_with(steps, &[])
}

/// [`unresolved`], avec les déclarations de l'hôte : un outil déclaré `Write` rattrape
/// comme une écriture, un outil déclaré `Read` ou `Note` ne rattrape rien.
pub fn unresolved_with<'a>(steps: &'a [Step], d: &[Declaration]) -> Option<&'a Step> {
    steps.iter().enumerate().rev().find_map(|(i, etape)| {
        if outcome(etape) == Outcome::Ok {
            return None;
        }
        let rattrape = steps[i + 1..].iter().any(|apres| {
            outcome(apres) == Outcome::Ok && (apres.tool == etape.tool || is_proof_with(apres, d))
        });
        (!rattrape).then_some(etape)
    })
}

/// Les écritures refusées ou en échec que **le même outil** n'a jamais reprises avec succès —
/// même si une autre écriture a, depuis, prouvé autre chose. Un récit qui nomme cette action
/// (« j'ai installé » après `install_module` refusé) ne s'appuie pas sur une écriture sans
/// rapport.
fn non_repris<'a>(steps: &'a [Step], d: Decls) -> Vec<&'a Step> {
    steps
        .iter()
        .enumerate()
        .filter(|(i, etape)| {
            outcome(etape) != Outcome::Ok
                && !matches!(kind_with(etape, d), Kind::Read | Kind::Note)
                && !steps[i + 1..]
                    .iter()
                    .any(|apres| outcome(apres) == Outcome::Ok && apres.tool == etape.tool)
        })
        .map(|(_, etape)| etape)
        .collect()
}

/// Le verdict d'un run, d'après ses étapes. `completed` : le run s'est arrêté sur `Done`.
pub fn verdict(steps: &[Step], completed: bool) -> Verdict {
    verdict_with(steps, completed, &[])
}

/// [`verdict`], avec les déclarations de l'hôte.
pub fn verdict_with(steps: &[Step], completed: bool, d: &[Declaration]) -> Verdict {
    if unresolved_with(steps, d).is_some() {
        return Verdict::Failed;
    }
    if completed && steps.iter().any(|etape| is_proof_with(etape, d)) {
        Verdict::Proven
    } else {
        Verdict::Unverified
    }
}

/// L'en-tête de tout rappel : le modèle doit savoir que ce n'est pas l'utilisateur qui parle.
pub const RAPPEL: &str = "[RAPPEL AUTOMATIQUE — PAS UN MESSAGE DE L'UTILISATEUR]";

/// Ce que le récit affirme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// « j'ai créé », « c'est fait », "I added".
    Action,
    /// « j'ai noté », « j'ai enregistré » : une écriture, qu'une note peut couvrir.
    Noted,
    /// « je me souviens », « d'après ma mémoire », "I remember".
    Memory,
}

/// Une affirmation que les étapes ne prouvent pas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unproven {
    pub claim: Claim,
    /// La phrase d'origine, telle que le modèle l'a écrite.
    pub phrase: String,
    /// Ce qui manque, en une proposition (« aucune écriture réussie… »).
    pub manque: String,
    /// L'écriture refusée ou en échec que le récit contredit, quand il y en a une.
    pub etape: Option<Step>,
}

impl Unproven {
    /// Le texte du rappel à pousser au modèle.
    ///
    /// La réponse contestée a déjà été montrée à la personne et **reste affichée** : le rappel
    /// ne demande donc jamais de la réécrire ni de la redire, seulement un court ajout qui lui
    /// est adressé. La phrase fautive n'est souvent qu'une formulation, et personne n'a demandé
    /// d'action : l'ajout vient d'abord, et l'appel d'outil seulement si la demande de la
    /// personne l'exige. Aucun outil de l'hôte n'est nommé en dur ; seuls les outils des étapes
    /// du run peuvent apparaître.
    ///
    /// La politique par défaut ne pousse pas ce rappel pour un souvenir ([`Claim::Memory`]) :
    /// elle en fait un constat ([`crate::Run::take_constat`]), sans relance.
    pub fn rappel(&self) -> String {
        let ajout = match self.claim {
            Claim::Memory => {
                "Ajoute seulement une courte précision adressée à la personne : ce point n'est pas vérifié."
            }
            Claim::Action | Claim::Noted => {
                "Ajoute seulement une courte précision adressée à la personne, qui dit ce qui a réellement été fait, ou « je ne l'ai pas fait ». Seulement si la demande de la personne exige cette action, appelle l'outil qui la fait réellement."
            }
        };
        format!(
            "{RAPPEL} Ta réponse affirme « {} », mais {}. {RESTE_AFFICHEE} {ajout}",
            self.phrase, self.manque
        )
    }

    /// Le rappel quand le récit s'appuie sur une étape à l'effet **inconnu** : `outil` a été
    /// abandonné (plafond dépassé, sourd à l'annulation) et a pu s'exécuter quand même. Le
    /// refaire à l'aveugle risque de le faire deux fois : le rappel demande de VÉRIFIER l'effet
    /// en relisant l'état, puis d'ajouter ce qui a été constaté (ou qu'on ne sait pas), sans
    /// réécrire la réponse affichée.
    pub fn rappel_effet_inconnu(&self, outil: &str) -> String {
        format!(
            "{RAPPEL} Ta réponse affirme « {} », mais `{outil}` n'a pas rendu la main : son effet est inconnu, rien ne prouve qu'il a eu lieu. Ne refais pas l'action à l'aveugle : vérifie son effet en relisant l'état. {RESTE_AFFICHEE} Ajoute seulement une courte précision adressée à la personne : ce que tu as constaté, ou que tu ne sais pas si c'est fait.",
            self.phrase
        )
    }
}

/// La consigne commune aux rappels : ce qui a été dit reste dit.
const RESTE_AFFICHEE: &str =
    "Cette réponse reste affichée telle quelle : ne la réécris pas, ne la redis pas.";

/// Une affirmation trouvée : sa nature, sa phrase, et le verbe qui la porte (`None` pour une
/// affirmation générique : « c'est fait », "done").
struct Trouve {
    claim: Claim,
    verbe: Option<String>,
}

/// Les affirmations du texte, chacune avec la phrase d'origine.
///
/// Sans le run, on ne sait pas si une écriture a été tentée : c'est la lecture **la plus
/// large** (passif et tournures sans sujet compris), celle d'un run où une écriture a été
/// tentée. La décision lit le récit contre ses étapes : voir [`claims_in`].
pub fn claims(said: &str) -> Vec<(Claim, String)> {
    claims_with(said, &[])
}

/// [`claims`], avec les déclarations de l'hôte : un verbe déclaré (« déployé ») est une
/// affirmation d'action même s'il n'est pas dans le vocabulaire par défaut.
pub fn claims_with(said: &str, d: &[Declaration]) -> Vec<(Claim, String)> {
    detections(said, d, true)
        .into_iter()
        .map(|(t, phrase, _)| (t.claim, phrase))
        .collect()
}

/// Les affirmations du texte **lues contre le run** : le passif (« la fiche est créée ») et
/// les tournures sans sujet (« module créé avec succès ») ne comptent que si le run contient
/// au moins une écriture tentée — réussie, refusée ou en échec ([`write_attempted`]). Sans
/// elle, seules comptent les affirmations à la première personne (« j'ai créé », « c'est
/// fait », "I created") : « la fiche est créée à la première saisie » est une explication.
pub fn claims_in(said: &str, steps: &[Step], d: &[Declaration]) -> Vec<(Claim, String)> {
    detections(said, d, write_attempted(steps, d))
        .into_iter()
        .map(|(t, phrase, _)| (t.claim, phrase))
        .collect()
}

/// Le run contient-il une écriture tentée, quelle qu'en soit l'issue (réussie, refusée, en
/// échec, sans effet) ? Une lecture ou une note (`remember`) n'en est pas une.
pub fn write_attempted(steps: &[Step], d: &[Declaration]) -> bool {
    steps
        .iter()
        .any(|etape| matches!(kind_with(etape, d), Kind::Write | Kind::NoEffect))
}

/// Les écritures refusées ou en échec que le même outil n'a jamais reprises avec succès :
/// ce qui reste en plan dans le run, même si une autre écriture a réussi depuis.
pub fn unrepaired_with<'a>(steps: &'a [Step], d: &[Declaration]) -> Vec<&'a Step> {
    non_repris(steps, d)
}

/// Chaque affirmation, avec sa phrase d'origine et les mots jugés (pour retrouver un objet
/// déclaré : « j'ai mis le module en place »). `tentee` : le run contient une écriture
/// tentée ; sinon le passif et les tournures sans sujet ne sont pas lus ([`claims_in`]).
fn detections(said: &str, d: Decls, tentee: bool) -> Vec<(Trouve, String, Vec<String>)> {
    phrases(said)
        .into_iter()
        .filter_map(|p| {
            let mots = mots_a_juger(&p)?;
            claim_of(&mots, d, tentee).map(|t| (t, p.texte.trim().to_string(), mots))
        })
        .collect()
}

/// L'écriture en plan que nomme le verbe d'une affirmation.
///
/// 1. Les outils dont la déclaration contient ce verbe, et ceux que la table par défaut relie
///    à ce verbe (« installé » ⇒ `install_*`).
/// 2. Si le verbe ne désigne aucun outil (« mis »), les outils déclarés dont un **objet** est
///    nommé dans la phrase (« le module » ⇒ `install_module` s'il déclare `module`).
fn vise_par<'a>(verbe: &str, mots: &[String], en_plan: &[&'a Step], d: Decls) -> Option<&'a Step> {
    let declares: Vec<&Declaration> = admises(d)
        .filter(|x| x.effect != Effect::Read && x.designe(verbe))
        .collect();
    let jetons = outils_de(verbe);
    let par_verbe = en_plan.iter().rev().find(|etape| {
        declares.iter().any(|x| x.tool == etape.tool)
            || jetons.is_some_and(|j| outil_fait(&etape.tool, j))
    });
    if par_verbe.is_some() || !declares.is_empty() || jetons.is_some() {
        return par_verbe.copied();
    }
    en_plan
        .iter()
        .rev()
        .find(|etape| {
            declaration(&etape.tool, d).is_some_and(|x| mots.iter().any(|m| x.designe(m)))
        })
        .copied()
}

/// La première affirmation du texte que les étapes ne prouvent pas.
///
/// - Une affirmation de mémoire exige une lecture réussie.
/// - Une affirmation d'action exige une écriture **observée** ([`is_proof`]), ou une écriture
///   réussie sans empreinte s'il n'y a aucun refus en suspens.
/// - Une action qui **nomme** une écriture refusée et jamais reprise par le même outil
///   (« j'ai installé » après `install_module` refusé) n'est pas prouvée, quelle que soit
///   l'écriture qui a réussi à côté ; une affirmation générique (« c'est fait ») non plus,
///   tant qu'une telle écriture reste en plan.
pub fn unproven(said: &str, steps: &[Step]) -> Option<Unproven> {
    unproven_with(said, steps, &[])
}

/// [`unproven`], avec les déclarations de l'hôte ([`Declaration`]) : l'effet déclaré d'un
/// outil remplace celui que son nom laisse deviner, et ses mots relient le récit à lui.
pub fn unproven_with(said: &str, steps: &[Step], d: &[Declaration]) -> Option<Unproven> {
    unproven_with_memory(said, steps, d, "")
}

/// [`unproven_with`], avec la mémoire réellement fournie au modèle pour ce tour (consigne,
/// contexte, rappel). « Je me souviens » est prouvé par une lecture réussie, ou par cette
/// mémoire quand chaque élément saillant de la phrase y figure (voir [`couvert_par_la_memoire`]).
pub fn unproven_with_memory(
    said: &str,
    steps: &[Step],
    d: &[Declaration],
    memoire: &str,
) -> Option<Unproven> {
    unprouves(said, steps, d, memoire).into_iter().next()
}

/// Toutes les affirmations non prouvées du texte, dans l'ordre. La décision en a besoin :
/// un souvenir et une action ne se traitent pas pareil, et un souvenir placé en premier ne
/// doit pas masquer une action contredite plus loin.
pub(crate) fn unprouves(
    said: &str,
    steps: &[Step],
    d: &[Declaration],
    memoire: &str,
) -> Vec<Unproven> {
    let suspens = unresolved_with(steps, d).is_some();
    let reussie = |k: Kind| {
        steps
            .iter()
            .any(|etape| outcome(etape) == Outcome::Ok && kind_with(etape, d) == k)
    };
    let ecriture = steps.iter().any(|etape| {
        is_proof_with(etape, d)
            || (!suspens
                && outcome(etape) == Outcome::Ok
                && kind_with(etape, d) == Kind::Write
                && etape.before.is_empty())
    });
    let note = reussie(Kind::Note);
    let lecture = reussie(Kind::Read);
    let en_plan = non_repris(steps, d);

    detections(said, d, write_attempted(steps, d)).into_iter().filter_map(|(t, phrase, mots)| {
        let (manque, etape) = match t.claim {
            Claim::Memory => {
                if lecture || couvert_par_la_memoire(&phrase, memoire) {
                    return None;
                }
                (
                    "aucune lecture réussie dans ce run, ni la mémoire fournie pour ce tour, ne le prouve"
                        .to_string(),
                    None,
                )
            }
            Claim::Action | Claim::Noted => {
                let vise = match (&t.verbe, t.claim) {
                    (Some(verbe), _) => vise_par(verbe, &mots, &en_plan, d),
                    (None, Claim::Action) => en_plan.last().copied(),
                    (None, _) => None,
                };
                if let Some(etape) = vise {
                    let pourquoi = etape
                        .motif
                        .clone()
                        .or_else(|| etape.failure.clone())
                        .unwrap_or_else(|| etape.resume.clone());
                    (
                        format!(
                            "`{}` n'a pas abouti dans ce run ({pourquoi}) et n'a jamais été repris avec succès — une autre écriture ne le remplace pas",
                            etape.tool
                        ),
                        Some(etape.clone()),
                    )
                } else if ecriture || (t.claim == Claim::Noted && note) {
                    return None;
                } else {
                    (
                        "aucune écriture réussie dans ce run ne le prouve (un outil refusé, en échec ou sans effet ne compte pas)"
                            .to_string(),
                        None,
                    )
                }
            }
        };
        Some(Unproven {
            claim: t.claim,
            phrase,
            manque,
            etape,
        })
    })
    .collect()
}

/// Les mots sans fait à vérifier : mots grammaticaux, et vocabulaire du récit de mémoire
/// lui-même (« je me souviens », « c'est tout ce que j'ai retenu sur ta famille »).
const MOTS_SANS_FAIT: &[&str] = &[
    // grammaire
    "avec",
    "dans",
    "pour",
    "sans",
    "sous",
    "vers",
    "chez",
    "mais",
    "donc",
    "puis",
    "tout",
    "toute",
    "tous",
    "toutes",
    "bien",
    "très",
    "tres",
    "plus",
    "moins",
    "aussi",
    "encore",
    "déjà",
    "deja",
    "cette",
    "ceci",
    "cela",
    "celui",
    "celle",
    "ceux",
    "leur",
    "leurs",
    "nous",
    "vous",
    "elle",
    "elles",
    "sont",
    "était",
    "etait",
    "étaient",
    "être",
    "etre",
    "avoir",
    "avait",
    "fait",
    "faire",
    "comme",
    "quand",
    "alors",
    "ainsi",
    "même",
    "meme",
    "autre",
    "autres",
    "rien",
    "voici",
    "voilà",
    "voila",
    "juste",
    "seulement",
    "quoi",
    "dont",
    "notre",
    "votre",
    "nos",
    "vos",
    "here",
    "that",
    "this",
    "with",
    "from",
    "have",
    "were",
    "your",
    "about",
    "what",
    "only",
    "just",
    "also",
    "there",
    "they",
    "them",
    // récit de mémoire
    "souviens",
    "souvient",
    "souvenir",
    "souvenirs",
    "rappelle",
    "rappelles",
    "rappeler",
    "mémoire",
    "memoire",
    "retenu",
    "retenue",
    "retenus",
    "retenues",
    "retiens",
    "retenir",
    "garde",
    "garder",
    "gardé",
    "enregistré",
    "enregistrée",
    "noté",
    "notée",
    "note",
    "notes",
    "instant",
    "maintenant",
    "toujours",
    "quelque",
    "quelques",
    "chose",
    "choses",
    "sujet",
    "propos",
    "famille",
    "concernant",
    "sais",
    "sait",
    "connais",
    "remember",
    "remembered",
    "memory",
    "recall",
    "recalled",
    "know",
    "knows",
];

/// Une affirmation de mémoire est couverte quand chacun de ses éléments saillants — nombre,
/// nom propre, mot de quatre lettres ou plus qui porte un fait — figure dans la mémoire
/// fournie au modèle (à la flexion près : « préfères » retrouve « préfère »). Sans mémoire,
/// rien n'est couvert. « Tu préfères le café noir » reste non prouvé si la mémoire dit « thé
/// vert » ; « né le 26 juillet 1992, papa d'Alya » est couvert si ces éléments y sont.
fn couvert_par_la_memoire(phrase: &str, memoire: &str) -> bool {
    if memoire.trim().is_empty() {
        return false;
    }
    let mots = |texte: &str| {
        texte
            .split(|c: char| !c.is_alphanumeric())
            .filter(|m| !m.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let connus: Vec<Vec<char>> = mots(memoire)
        .iter()
        .map(|m| m.to_lowercase().chars().collect())
        .collect();
    let retrouve = |mot: &str| {
        let cherche: Vec<char> = mot.chars().collect();
        if cherche.iter().any(|c| c.is_ascii_digit()) {
            return connus.contains(&cherche);
        }
        connus.iter().any(|c| {
            let commun = c.iter().zip(&cherche).take_while(|(a, b)| a == b).count();
            commun >= 4 && commun + 2 >= cherche.len().max(c.len())
        })
    };
    mots(phrase).iter().enumerate().all(|(i, brut)| {
        let bas = brut.to_lowercase();
        let saillant = brut.chars().any(|c| c.is_ascii_digit())
            || (i > 0 && brut.chars().next().is_some_and(char::is_uppercase))
            || (brut.chars().count() >= 4 && !MOTS_SANS_FAIT.contains(&bas.as_str()));
        !saillant || retrouve(&bas)
    })
}

/// Confronte le récit aux étapes. Rend le texte d'un rappel si une affirmation n'est pas
/// prouvée (voir [`unproven`]), `None` sinon.
pub fn claim_check(said: &str, steps: &[Step]) -> Option<String> {
    claim_check_with(said, steps, &[])
}

/// [`claim_check`], avec les déclarations de l'hôte.
pub fn claim_check_with(said: &str, steps: &[Step], d: &[Declaration]) -> Option<String> {
    unproven_with(said, steps, d).map(|u| u.rappel())
}

// ---------------------------------------------------------------------------------------
// Découpage

/// Une phrase : le texte d'origine (pour le citer), le texte à juger (sans les citations de la
/// parole d'autrui), et « se termine-t-elle par un point d'interrogation ? ».
struct Phrase {
    texte: String,
    a_juger: String,
    question: bool,
}

/// Les caractères entre guillemets appariés (« », “ ”, " ") : une citation ne coupe pas la
/// phrase, et ce qu'elle contient n'est pas la parole du modèle.
fn masque_citations(chars: &[char]) -> Vec<bool> {
    let mut masque = vec![false; chars.len()];
    let mut pile: Vec<(usize, char)> = Vec::new();
    let mut droit: Option<usize> = None;
    for (i, &c) in chars.iter().enumerate() {
        let span = match c {
            '«' => {
                pile.push((i, '»'));
                None
            }
            '“' => {
                pile.push((i, '”'));
                None
            }
            '»' | '”' => pile.iter().rposition(|&(_, f)| f == c).map(|pos| {
                let debut = pile[pos].0;
                pile.truncate(pos);
                debut
            }),
            '"' => match droit.take() {
                Some(debut) => Some(debut),
                None => {
                    droit = Some(i);
                    None
                }
            },
            _ => None,
        };
        if let Some(debut) = span {
            masque[debut..=i].iter_mut().for_each(|m| *m = true);
        }
    }
    masque
}

/// Les phrases du texte.
fn phrases(texte: &str) -> Vec<Phrase> {
    let chars: Vec<char> = texte.chars().collect();
    let masque = masque_citations(&chars);
    let mut sortie: Vec<Phrase> = Vec::new();
    let mut courante: Vec<(char, bool)> = Vec::new();
    let fermer = |courante: &mut Vec<(char, bool)>, question: bool| -> Option<Phrase> {
        let morceau = std::mem::take(courante);
        let texte: String = morceau.iter().map(|(c, _)| *c).collect();
        if texte.trim().is_empty() {
            return None;
        }
        // Une citation n'est retirée que si la phrase a commencé avant elle : un récit
        // entièrement entre guillemets reste le récit du modèle.
        let mut parle = false;
        let a_juger = morceau
            .iter()
            .map(|&(c, cite)| {
                if cite && parle {
                    ' '
                } else {
                    if !cite && c.is_alphanumeric() {
                        parle = true;
                    }
                    c
                }
            })
            .collect();
        Some(Phrase {
            texte,
            a_juger,
            question,
        })
    };
    for (i, &c) in chars.iter().enumerate() {
        let fin = !masque[i] && matches!(c, '.' | '!' | '?' | '\n' | ';' | '…');
        if !fin {
            courante.push((c, masque[i]));
            continue;
        }
        match fermer(&mut courante, c == '?') {
            Some(phrase) => sortie.push(phrase),
            None => {
                // « Fait ?! » : le point d'interrogation suit une phrase déjà coupée.
                if c == '?'
                    && let Some(derniere) = sortie.last_mut()
                {
                    derniere.question = true;
                }
            }
        }
    }
    if let Some(phrase) = fermer(&mut courante, false) {
        sortie.push(phrase);
    }
    sortie
}

/// Minuscules, sans accents (précomposés ou combinants, NFD compris), apostrophes unifiées :
/// « CRÉÉ », « créé », « cre\u{301}e\u{301} » et « cree » se lisent pareil.
fn normaliser(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    for c in texte.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => sortie.push('a'),
            'ç' => sortie.push('c'),
            'è' | 'é' | 'ê' | 'ë' => sortie.push('e'),
            'ì' | 'í' | 'î' | 'ï' => sortie.push('i'),
            'ñ' => sortie.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => sortie.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => sortie.push('u'),
            'ý' | 'ÿ' => sortie.push('y'),
            'œ' => sortie.push_str("oe"),
            'æ' => sortie.push_str("ae"),
            '’' | '‘' | '`' | 'ʼ' => sortie.push('\''),
            _ => sortie.push(c),
        }
    }
    sortie
}

/// Une limite de proposition : la portée d'une condition s'arrête là.
fn separateur(c: char) -> bool {
    matches!(c, ',' | ':' | ';' | '—' | '–' | '(' | ')')
}

/// Les mots d'un texte déjà normalisé ; l'élision reste collée au mot qu'elle précède
/// (`j'ai` ⇒ `j'`, `ai`), et chaque limite de proposition devient le jeton `,`.
fn mots(phrase: &str) -> Vec<String> {
    let mut sortie: Vec<String> = Vec::new();
    let mut mot = String::new();
    for c in phrase.chars() {
        if c == '\'' {
            if !mot.is_empty() {
                mot.push('\'');
                sortie.push(std::mem::take(&mut mot));
            }
        } else if c.is_alphanumeric() {
            mot.push(c);
        } else {
            if !mot.is_empty() {
                sortie.push(std::mem::take(&mut mot));
            }
            if separateur(c) && sortie.last().is_some_and(|m| m != ",") {
                sortie.push(",".to_string());
            }
        }
    }
    if !mot.is_empty() {
        sortie.push(mot);
    }
    sortie
}

const INTERROGATIFS: &[&str] = &[
    "pourquoi", "comment", "quel", "quelle", "quels", "quelles", "combien", "did", "do", "does",
    "is", "are", "was", "were", "can", "could", "would", "should", "will", "shall", "have", "has",
    "may", "what", "how", "why", "where", "which", "who", "anything", "any",
];
const PRONOMS_INVERSES: &[&str] = &[
    "tu", "vous", "il", "elle", "on", "je", "nous", "ils", "elles",
];

/// Une proposition interrogative : « est-ce », une inversion (« veux-tu », « a-t-il »), ou un
/// mot interrogatif en tête. L'intonation seule (« c'est fait ? ») ne compte que pour la
/// dernière proposition de la phrase.
fn interrogative(proposition: &str) -> bool {
    if proposition.contains("est-ce") {
        return true;
    }
    let chars: Vec<char> = proposition.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '-' || i == 0 || !chars[i - 1].is_alphabetic() {
            continue;
        }
        let suite: String = chars[i + 1..]
            .iter()
            .take_while(|c| c.is_alphabetic())
            .collect();
        if PRONOMS_INVERSES.contains(&suite.as_str()) {
            return true;
        }
    }
    mots(proposition)
        .first()
        .is_some_and(|m| INTERROGATIFS.contains(&m.as_str()))
}

/// Les mots à juger d'une phrase. Dans une question, la dernière proposition est la question,
/// et toute proposition à partir de la première interrogative aussi ; ce qui précède reste une
/// affirmation (« J'ai créé X, veux-tu… ? », "Done — anything else?").
fn mots_a_juger(phrase: &Phrase) -> Option<Vec<String>> {
    let texte = normaliser(&phrase.a_juger);
    if !phrase.question {
        return Some(mots(&texte));
    }
    let propositions: Vec<&str> = texte.split(separateur).collect();
    let dernieres = propositions.len().saturating_sub(1);
    let gardees: Vec<&str> = propositions[..dernieres]
        .iter()
        .take_while(|p| !interrogative(p))
        .copied()
        .collect();
    if gardees.iter().all(|p| p.trim().is_empty()) {
        return None;
    }
    Some(mots(&gardees.join(",")))
}

// ---------------------------------------------------------------------------------------
// Motifs (tous écrits sans accents : le texte est normalisé avant d'être jugé)

const ADVERBES_FR: &[&str] = &[
    "bien",
    "deja",
    "aussi",
    "egalement",
    "maintenant",
    "enfin",
    "donc",
    "tout",
    "alors",
    "ensuite",
    "juste",
    "finalement",
    "correctement",
    "bel",
    "et",
    "desormais",
];
const NEGATIONS_FR: &[&str] = &["pas", "jamais", "rien", "point", "plus", "guere", "ni"];
/// `des` et `fois` ne sont des conditions que suivis de `que` (« dès que », « une fois que ») :
/// « une fois de plus » n'en est pas une, « des modules » non plus.
const CONDITIONS_FR: &[&str] = &["si", "quand", "lorsque", "lorsqu'", "des", "fois"];
const PRONOMS_FR: &[&str] = &[
    "l'", "les", "le", "la", "lui", "leur", "y", "en", "vous", "te", "t'", "m'", "me", "nous",
];

const PARTICIPES_FR: &[&str] = &[
    "cre", "ajout", "rajout", "install", "supprim", "reli", "li", "modifi", "retir", "activ",
    "desactiv", "effac", "renomm", "corrig", "connect", "branch", "configur", "deplac", "chang",
    "remplac",
];
const PARTICIPES_NOTE_FR: &[&str] = &["not", "enregistr", "memoris", "sauvegard", "consign"];
const IRREGULIERS_FR: &[&str] = &["mis", "mise", "mises", "ecrit", "ecrite", "ecrits"];
const IRREGULIERS_NOTE_FR: &[&str] = &["inscrit", "inscrite", "inscrits", "retenu", "retenue"];

const ADVERBES_EN: &[&str] = &[
    "have",
    "ve",
    "just",
    "already",
    "also",
    "now",
    "successfully",
    "went",
    "gone",
    "ahead",
    "and",
    "finally",
];
/// Ni `after` ni `before` : « After checking, I created… » affirme bel et bien.
const CONDITIONS_EN: &[&str] = &["if", "once", "when", "whether", "unless", "until"];
const VERBES_EN: &[&str] = &[
    "created",
    "added",
    "installed",
    "removed",
    "deleted",
    "linked",
    "connected",
    "updated",
    "wrote",
    "written",
    "enabled",
    "disabled",
    "renamed",
    "fixed",
    "configured",
    "registered",
    "replaced",
    "moved",
    "changed",
];
const VERBES_NOTE_EN: &[&str] = &["saved", "stored", "recorded", "noted", "memorized"];
/// Après « I did » : "I did create it".
const BASES_EN: &[&str] = &[
    "create",
    "add",
    "install",
    "remove",
    "delete",
    "link",
    "connect",
    "update",
    "write",
    "enable",
    "disable",
    "rename",
    "fix",
    "configure",
    "register",
    "replace",
    "move",
    "change",
];
const BASES_NOTE_EN: &[&str] = &["save", "store", "record", "note", "memorize"];
const MODAUX_EN: &[&str] = &[
    "will", "would", "should", "could", "might", "may", "must", "can", "ll", "d", "to",
];

/// `cre` + `e`, `ee`, `es`, `ees` (le texte est sans accents). Sans accents, la coupe est
/// ambiguë (« cree » = `cre` + `e` ou `cr` + `ee`) : toutes les coupes sont essayées.
fn participe(mot: &str, radicaux: &[&str]) -> bool {
    ["ees", "es", "ee", "e"]
        .iter()
        .filter_map(|suffixe| mot.strip_suffix(suffixe))
        .any(|r| radicaux.contains(&r))
}

/// Le début de la proposition qui contient le mot `i`.
fn debut_proposition(mots: &[String], i: usize) -> usize {
    mots[..i]
        .iter()
        .rposition(|m| m == ",")
        .map_or(0, |p| p + 1)
}

/// Une condition avant le mot `i`, **dans sa proposition** : « Si besoin, dis-le moi : j'ai
/// créé » affirme.
fn condition_avant(mots: &[String], i: usize, conditions: &[&str]) -> bool {
    (debut_proposition(mots, i)..i).any(|k| {
        let m = mots[k].as_str();
        let suite = mots.get(k + 1).map(String::as_str);
        match m {
            "des" | "fois" => matches!(suite, Some("que" | "qu'")),
            "s'" => matches!(suite, Some("il" | "ils")),
            _ => conditions.contains(&m),
        }
    })
}

fn est_negation(mot: &str) -> bool {
    matches!(
        mot,
        "ne" | "pas" | "jamais" | "rien" | "aucun" | "aucune" | "guere" | "not" | "never" | "no"
    ) || mot.ends_with("n'")
}

/// Une négation dans la proposition, avant le mot `i`.
fn nie_avant(mots: &[String], i: usize) -> bool {
    mots[debut_proposition(mots, i)..i]
        .iter()
        .any(|m| est_negation(m))
}

/// Pour les tournures sans sujet ou passives, plus ambiguës : ni négation, ni condition, ni
/// subordonnée (« vérifie que le module est installé », "I think that it has been created"),
/// ni modal ("will have been created") dans la proposition.
fn proposition_reservee(mots: &[String], i: usize) -> bool {
    let debut = debut_proposition(mots, i);
    nie_avant(mots, i)
        || condition_avant(mots, i, CONDITIONS_FR)
        || condition_avant(mots, i, CONDITIONS_EN)
        || mots[debut..i].iter().any(|m| {
            matches!(m.as_str(), "que" | "qu'" | "that") || MODAUX_EN.contains(&m.as_str())
        })
}

fn action(verbe: &str) -> Option<Trouve> {
    Some(Trouve {
        claim: Claim::Action,
        verbe: Some(verbe.to_string()),
    })
}

fn generique(claim: Claim) -> Option<Trouve> {
    Some(Trouve { claim, verbe: None })
}

fn participe_fr(mot: &str, d: Decls) -> Option<Trouve> {
    if let Some(trouve) = declare(mot, d) {
        return Some(trouve);
    }
    if participe(mot, PARTICIPES_NOTE_FR) || IRREGULIERS_NOTE_FR.contains(&mot) {
        return Some(Trouve {
            claim: Claim::Noted,
            verbe: Some(mot.to_string()),
        });
    }
    if participe(mot, PARTICIPES_FR) || IRREGULIERS_FR.contains(&mot) {
        return action(mot);
    }
    None
}

fn verbe_en(mot: &str, d: Decls) -> Option<Trouve> {
    if let Some(trouve) = declare(mot, d) {
        return Some(trouve);
    }
    if VERBES_NOTE_EN.contains(&mot) {
        return Some(Trouve {
            claim: Claim::Noted,
            verbe: Some(mot.to_string()),
        });
    }
    VERBES_EN.contains(&mot).then(|| action(mot)).flatten()
}

/// La première affirmation de la phrase. `tentee` (une écriture a été tentée dans le run)
/// ouvre la lecture du passif et des tournures sans sujet : sans écriture, « la fiche est
/// créée automatiquement » ou « les données sont enregistrées localement » expliquent, elles
/// n'affirment pas qu'une action vient d'avoir lieu.
fn claim_of(mots: &[String], d: Decls, tentee: bool) -> Option<Trouve> {
    let passif = |f: fn(&[String], Decls) -> Option<Trouve>| {
        if tentee { f(mots, d) } else { None }
    };
    action_fr(mots, d)
        .or_else(|| fait_fr(mots, d))
        .or_else(|| passif(passif_fr))
        .or_else(|| memoire_fr(mots))
        .or_else(|| action_en(mots, d))
        .or_else(|| fait_en(mots))
        .or_else(|| passif(passif_en))
        .or_else(|| passif(sans_sujet))
        .or_else(|| memoire_en(mots))
}

/// Les marques d'un présent générique (une règle, pas un événement) : « automatiquement »,
/// « par défaut », « à chaque », « dès que », "on first use", "by default"…
const GENERIQUES: &[&[&str]] = &[
    &["automatiquement"],
    &["partout"],
    &["generalement"],
    &["habituellement"],
    &["toujours"],
    &["en", "general"],
    &["par", "defaut"],
    &["a", "chaque"],
    &["chaque", "fois"],
    &["des", "que"],
    &["des", "qu'"],
    &["a", "la", "premiere"],
    &["au", "premier"],
    &["lors", "de", "la", "premiere"],
    &["automatically"],
    &["always"],
    &["usually"],
    &["typically"],
    &["whenever"],
    &["everywhere"],
    &["per"],
    &["by", "default"],
    &["on", "first"],
    &["each", "time"],
    &["every", "time"],
];

/// La proposition du mot `i` (entre deux limites, avant **et** après lui) porte-t-elle une
/// marque de présent générique ? « la fiche est créée automatiquement à la première saisie »,
/// "each table is created on first use" : une règle expliquée, pas une action rapportée.
fn generique_autour(mots: &[String], i: usize) -> bool {
    let debut = debut_proposition(mots, i.min(mots.len()));
    let fin = mots[debut..]
        .iter()
        .position(|m| m == ",")
        .map_or(mots.len(), |p| debut + p);
    let prop = &mots[debut..fin];
    (0..prop.len()).any(|k| {
        GENERIQUES.iter().any(|motif| {
            prop.len() >= k + motif.len()
                && motif.iter().zip(&prop[k..]).all(|(a, b)| *a == b.as_str())
        })
    })
}

/// « j'ai créé », « je l'ai ajoutée », « nous avons relié » ; pas « je n'ai pas créé », pas
/// « si j'ai créé ».
fn action_fr(mots: &[String], d: Decls) -> Option<Trouve> {
    for (i, mot) in mots.iter().enumerate() {
        let sujet = match mot.as_str() {
            "ai" => ["j'", "je"],
            "avons" => ["nous", "nous"],
            _ => continue,
        };
        // Vers l'arrière : pronoms et négation jusqu'au sujet.
        let mut j = i;
        let mut nie = false;
        let mut sujet_trouve = None;
        while j > 0 {
            j -= 1;
            let m = mots[j].as_str();
            if sujet.contains(&m) {
                sujet_trouve = Some(j);
                break;
            }
            if m == "n'" || m == "ne" {
                nie = true;
            } else if !PRONOMS_FR.contains(&m) {
                break;
            }
        }
        let Some(debut) = sujet_trouve else { continue };
        if nie || condition_avant(mots, debut, CONDITIONS_FR) {
            continue;
        }
        // Vers l'avant : adverbes, puis le participe.
        for suivant in &mots[i + 1..] {
            let m = suivant.as_str();
            if ADVERBES_FR.contains(&m) {
                continue;
            }
            if NEGATIONS_FR.contains(&m) {
                break;
            }
            if let Some(trouve) = participe_fr(m, d) {
                // L'objet d'une capacité de recherche n'est pas une nouvelle écriture :
                // « chercher dans ce que j'ai retenu ». La proposition principale
                // « j'ai retenu X » reste jugée, même après une capacité séparée.
                let avant = &mots[..debut];
                if trouve.claim == Claim::Noted
                    && avant.len() >= 4
                    && avant[avant.len() - 3..] == ["dans", "ce", "que"]
                    && infinitif_memoire(&avant[avant.len() - 4])
                {
                    break;
                }
                // « tout ce que j'ai retenu », « voilà ce que j'ai noté » : la relative décrit
                // le contenu de la mémoire, elle ne rapporte pas une écriture de ce run. Elle
                // se juge comme un souvenir : prouvée par une lecture ou par la mémoire fournie.
                if trouve.claim == Claim::Noted
                    && avant.len() >= 2
                    && avant[avant.len() - 2..] == ["ce", "que"]
                {
                    return generique(Claim::Memory);
                }
                return Some(trouve);
            }
            break;
        }
    }
    None
}

/// « c'est fait », « c'est noté », « voilà qui est fait », « c'est chose faite », « c'est en
/// place », et sans apostrophe « cest fait », « c est fait ».
fn fait_fr(mots: &[String], d: Decls) -> Option<Trouve> {
    for (i, mot) in mots.iter().enumerate() {
        let tete = match mot.as_str() {
            "cest" => i,
            "est" if i > 0 && matches!(mots[i - 1].as_str(), "c'" | "c" | "qui") => i - 1,
            _ => continue,
        };
        if condition_avant(mots, tete, CONDITIONS_FR) || generique_autour(mots, i) {
            continue;
        }
        let mut k = i + 1;
        while k < mots.len() && (ADVERBES_FR.contains(&mots[k].as_str()) || mots[k] == "chose") {
            k += 1;
        }
        let Some(m) = mots.get(k).map(String::as_str) else {
            continue;
        };
        let trouve = match m {
            "fait" | "faite" | "termine" | "terminee" | "regle" | "reglee" => {
                generique(Claim::Action)
            }
            "en" if mots.get(k + 1).is_some_and(|s| s == "place") => generique(Claim::Action),
            "installe" | "installee" | "cree" | "creee" | "ajoute" | "ajoutee" | "supprime"
            | "supprimee" => action(m),
            "note" | "notee" | "enregistre" | "enregistree" | "memorise" | "retenu" => {
                generique(Claim::Noted)
            }
            // « c'est déployé » : un verbe que l'hôte a déclaré.
            _ => declare(m, d),
        };
        if trouve.is_some() {
            return trouve;
        }
    }
    None
}

/// « Le module a été créé », « les fiches ont bien été ajoutées », « le module est maintenant
/// installé » ; pas « n'a pas été créé », pas « sera créé », pas « le module est déjà
/// installé » (un état, pas une action), pas « c'est lié à… » (une relation).
fn passif_fr(mots: &[String], d: Decls) -> Option<Trouve> {
    for (i, mot) in mots.iter().enumerate() {
        let ete = match mot.as_str() {
            "a" | "ont" => true,
            "est" | "sont" => false,
            _ => continue,
        };
        if i > 0 && matches!(mots[i - 1].as_str(), "c'" | "c" | "qui" | "y" | "n'" | "ne") {
            continue;
        }
        if proposition_reservee(mots, i) || generique_autour(mots, i) {
            continue;
        }
        let mut deja = false;
        let mut k = i + 1;
        let mut sauter = |k: &mut usize| {
            while *k < mots.len() && ADVERBES_FR.contains(&mots[*k].as_str()) {
                deja |= mots[*k] == "deja";
                *k += 1;
            }
        };
        sauter(&mut k);
        if ete {
            if mots.get(k).is_none_or(|m| m != "ete") {
                continue;
            }
            k += 1;
            sauter(&mut k);
        }
        if deja {
            continue;
        }
        let Some(p) = mots.get(k) else { continue };
        let suite = mots.get(k + 1).map(String::as_str);
        // « créée par Paul », « créé par défaut » : un agent nommé ou une règle, pas le
        // modèle — pour « a été » comme pour « est ».
        if suite == Some("par") {
            continue;
        }
        if !ete {
            let relation = participe(p, &["li", "reli", "connect", "branch"])
                && matches!(suite, Some("a" | "au" | "aux" | "avec"));
            if relation {
                continue;
            }
        }
        if let Some(trouve) = participe_fr(p, d) {
            return Some(trouve);
        }
    }
    None
}

/// « Module créé avec succès », "Successfully created the module", "created successfully".
fn sans_sujet(mots: &[String], d: Decls) -> Option<Trouve> {
    for (i, mot) in mots.iter().enumerate() {
        let m = mot.as_str();
        let trouve = if mots.get(i + 1).is_some_and(|s| s == "avec")
            && mots.get(i + 2).is_some_and(|s| s == "succes")
        {
            participe_fr(m, d)
        } else if m == "successfully" {
            mots.get(i + 1).and_then(|s| verbe_en(s, d))
        } else if mots.get(i + 1).is_some_and(|s| s == "successfully") {
            verbe_en(m, d)
        } else {
            None
        };
        if trouve.is_some() && !proposition_reservee(mots, i) && !generique_autour(mots, i) {
            return trouve;
        }
    }
    None
}

fn infinitif_memoire(mot: &str) -> bool {
    matches!(
        mot,
        "chercher"
            | "rechercher"
            | "explorer"
            | "consulter"
            | "lire"
            | "fouiller"
            | "retenir"
            | "memoriser"
            | "enregistrer"
    )
}

fn objet_memoire(mot: &str) -> bool {
    matches!(
        mot.strip_suffix('s').unwrap_or(mot),
        "fait" | "decision" | "preference" | "note" | "souvenir" | "information"
    )
}

/// Seule exception au-delà d'une limite de proposition : une liste de rétention
/// entièrement reconnue (« retenir tes faits, décisions et préférences »). Un mot
/// inconnu conserve la garde ; on ne devine pas si c'est un nom ou un verbe fini.
fn enumeration_memoire(mots: &[String]) -> bool {
    let Some(debut) = mots
        .iter()
        .rposition(|m| matches!(m.as_str(), "retenir" | "memoriser" | "enregistrer"))
    else {
        return false;
    };
    let mut elements = mots[debut + 1..].split(|m| m == ",");
    let Some([det, objet]) = elements.next() else {
        return false;
    };
    if !matches!(
        det.as_str(),
        "mon"
            | "ma"
            | "mes"
            | "ton"
            | "ta"
            | "tes"
            | "son"
            | "sa"
            | "ses"
            | "notre"
            | "nos"
            | "votre"
            | "vos"
            | "leurs"
    ) || !objet_memoire(objet)
    {
        return false;
    }
    let mut suite = false;
    for element in elements {
        let nominal = match element {
            [objet] => objet_memoire(objet),
            [coord, objet] => matches!(coord.as_str(), "et" | "ou") && objet_memoire(objet),
            [a, coord, b] => {
                objet_memoire(a) && matches!(coord.as_str(), "et" | "ou") && objet_memoire(b)
            }
            _ => false,
        };
        if !nominal {
            return false;
        }
        suite = true;
    }
    suite
}

/// Une destination de recherche/stockage projeté ne prétend pas citer un souvenir.
/// La projection reste dans sa proposition ; une énumération de rétention reconnue
/// intégralement est le seul pont permis. Les affirmations passées restent jugées
/// séparément par `action_fr`.
fn memoire_projetee(mots: &[String], fin: usize) -> bool {
    if enumeration_memoire(&mots[..fin]) {
        return true;
    }
    for mot in mots[debut_proposition(mots, fin)..fin].iter().rev() {
        // Une attribution ou une subordonnée ferme la capacité précédente.
        // « où » devient « ou » après normalisation : l'ambiguïté garde la preuve.
        if matches!(
            mot.as_str(),
            "est"
                | "sont"
                | "etait"
                | "etaient"
                | "mais"
                | "pourtant"
                | "cependant"
                | "qui"
                | "que"
                | "qu'"
                | "dont"
                | "ou"
                | "lequel"
                | "laquelle"
                | "lesquels"
                | "lesquelles"
                | "auquel"
                | "auxquels"
                | "auxquelles"
                | "duquel"
                | "desquels"
                | "desquelles"
        ) {
            return false;
        }
        if infinitif_memoire(mot)
            || [
                "ai", "as", "a", "ons", "ez", "ont", "ais", "ait", "ions", "iez", "aient",
            ]
            .iter()
            .any(|suffixe| mot.strip_suffix(suffixe).is_some_and(infinitif_memoire))
            || matches!(
                mot.as_str(),
                "lirai"
                    | "liras"
                    | "lira"
                    | "lirons"
                    | "lirez"
                    | "liront"
                    | "retiendrai"
                    | "retiendras"
                    | "retiendra"
                    | "retiendrons"
                    | "retiendrez"
                    | "retiendront"
            )
        {
            return true;
        }
        if matches!(
            mot.as_str(),
            "je" | "j'" | "nous" | "tu" | "vous" | "il" | "elle" | "on" | "ils" | "elles"
        ) {
            break;
        }
    }
    condition_avant(mots, fin, CONDITIONS_FR) || nie_avant(mots, fin)
}

/// « je me souviens », « je m'en souviens », « je me rappelle », « d'après ma mémoire », et
/// les paraphrases d'une conversation passée : « tu m'avais dit », « d'après nos échanges
/// précédents » ; pas « je ne me souviens pas », pas « tu m'as dit » (le fil courant). Un
/// « si je me souviens bien » reste une affirmation.
fn memoire_fr(mots: &[String]) -> Option<Trouve> {
    let memoire = generique(Claim::Memory);
    for (i, mot) in mots.iter().enumerate() {
        let m = mot.as_str();
        if m == "souviens" || m == "rappelle" {
            let mut j = i;
            let mut nie = false;
            let mut sujet = false;
            while j > 0 {
                j -= 1;
                match mots[j].as_str() {
                    "je" | "j'" => {
                        sujet = true;
                        break;
                    }
                    "n'" | "ne" => nie = true,
                    "me" | "m'" | "en" | "le" | "l'" | "la" | "les" | "bien" => {}
                    _ => break,
                }
            }
            let apres = mots.get(i + 1).map(String::as_str);
            let nie = nie || apres.is_some_and(|a| NEGATIONS_FR.contains(&a));
            if sujet && !nie {
                return memoire;
            }
        }
        if m == "memoire" && i >= 2 {
            let det = mots[i - 1].as_str();
            let prep = mots[i - 2].as_str();
            let nie = i >= 3 && NEGATIONS_FR.contains(&mots[i - 3].as_str());
            if matches!(det, "ma" | "mes")
                && matches!(prep, "d'apres" | "apres" | "selon" | "dans")
                && !nie
                && !(prep == "dans" && memoire_projetee(mots, i - 2))
            {
                return memoire;
            }
        }
        // « De mémoire, tu préfères… » : seulement en tête de phrase.
        if m == "memoire" && i == 1 && mots[0] == "de" {
            return memoire;
        }
        // « Tu m'avais dit », « vous nous aviez indiqué » : le plus-que-parfait renvoie à une
        // conversation passée, que seul un `recall` peut rapporter.
        if matches!(m, "avais" | "aviez") && !nie_avant(mots, i) {
            let mut j = i;
            let mut sujet = false;
            while j > 0 {
                j -= 1;
                match mots[j].as_str() {
                    "tu" | "vous" => {
                        sujet = true;
                        break;
                    }
                    "m'" | "me" | "nous" | "l'" | "le" | "en" => {}
                    _ => break,
                }
            }
            let dit = mots[i + 1..]
                .iter()
                .map(String::as_str)
                .find(|m| !matches!(*m, "deja" | "bien"))
                .is_some_and(|m| {
                    matches!(
                        m,
                        "dit"
                            | "indique"
                            | "confie"
                            | "explique"
                            | "precise"
                            | "raconte"
                            | "parle"
                            | "ecrit"
                            | "mentionne"
                            | "demande"
                    )
                });
            if sujet && dit {
                return memoire;
            }
        }
        // « nos échanges précédents », « notre dernière conversation ».
        if matches!(m, "nos" | "notre") && !nie_avant(mots, i) {
            let suite: Vec<&str> = mots[i + 1..].iter().take(3).map(String::as_str).collect();
            let fil = suite.iter().any(|s| {
                ["echange", "conversation", "discussion", "session"]
                    .iter()
                    .any(|n| s.starts_with(n))
            });
            let passe = suite.iter().any(|s| {
                ["precedent", "passe", "anterieur", "dernier", "derniere"]
                    .iter()
                    .any(|q| s.starts_with(q))
            });
            if fil && passe {
                return memoire;
            }
        }
    }
    None
}

/// "I created", "I've added", "we have removed", "I did create it" ; pas "I haven't created",
/// pas "if I added".
fn action_en(mots: &[String], d: Decls) -> Option<Trouve> {
    for (i, mot) in mots.iter().enumerate() {
        if !matches!(mot.as_str(), "i" | "i'" | "we" | "we'") {
            continue;
        }
        if condition_avant(mots, i, CONDITIONS_EN) {
            continue;
        }
        let mut did = false;
        for suivant in &mots[i + 1..] {
            let m = suivant.as_str();
            if m == "did" {
                did = true;
                continue;
            }
            if ADVERBES_EN.contains(&m) {
                continue;
            }
            if did {
                if BASES_NOTE_EN.contains(&m) {
                    return Some(Trouve {
                        claim: Claim::Noted,
                        verbe: Some(m.to_string()),
                    });
                }
                if BASES_EN.contains(&m) {
                    return action(m);
                }
                if let Some(trouve) = declare(m, d) {
                    return Some(trouve);
                }
                break;
            }
            if let Some(trouve) = verbe_en(m, d) {
                return Some(trouve);
            }
            break;
        }
    }
    None
}

/// "Done.", "It's done", "all done", "that is done" ; pas "not done", pas "once done".
fn fait_en(mots: &[String]) -> Option<Trouve> {
    if mots.first().is_some_and(|m| m == "done") {
        return generique(Claim::Action);
    }
    for (i, mot) in mots.iter().enumerate() {
        if mot != "done" || i == 0 {
            continue;
        }
        let mut j = i;
        while j > 0 && matches!(mots[j - 1].as_str(), "all" | "now" | "already") {
            j -= 1;
        }
        let avant = &mots[..j];
        let tete = match avant {
            [.., a, b] if (a == "it'" || a == "that'") && b == "s" => Some(j - 2),
            [.., a, b] if (a == "it" || a == "that") && b == "is" => Some(j - 2),
            _ if j < i && mots[j] == "all" => Some(j),
            _ => None,
        };
        if let Some(t) = tete
            && !condition_avant(mots, t, CONDITIONS_EN)
            && !generique_autour(mots, i)
        {
            return generique(Claim::Action);
        }
    }
    None
}

/// "The module has been created", "it's been added", "the rows were deleted", "the module is
/// now installed" ; pas "has not been created", pas "will have been created", pas "is
/// already installed" (un état), pas "is linked to" (une relation).
fn passif_en(mots: &[String], d: Decls) -> Option<Trouve> {
    for (i, mot) in mots.iter().enumerate() {
        let precedent = i.checked_sub(1).map(|p| mots[p].as_str());
        let etat = match mot.as_str() {
            "been" if matches!(precedent, Some("has" | "have" | "ve" | "s")) => false,
            "was" | "were" => false,
            "is" | "are" => true,
            "s" if precedent.is_some_and(|p| p.ends_with('\'')) => true,
            _ => continue,
        };
        if proposition_reservee(mots, i) || generique_autour(mots, i) {
            continue;
        }
        let mut k = i + 1;
        let mut deja = false;
        while k < mots.len()
            && matches!(
                mots[k].as_str(),
                "now"
                    | "just"
                    | "successfully"
                    | "also"
                    | "correctly"
                    | "properly"
                    | "finally"
                    | "already"
            )
        {
            deja |= mots[k] == "already";
            k += 1;
        }
        if deja {
            continue;
        }
        let Some(v) = mots.get(k) else { continue };
        let suite = mots.get(k + 1).map(String::as_str);
        // "created by Paul" : un agent nommé, pour "has been" comme pour "is".
        if suite == Some("by") {
            continue;
        }
        if etat {
            let relation = matches!(v.as_str(), "linked" | "connected")
                && matches!(suite, Some("to" | "with"));
            if relation {
                continue;
            }
        }
        if let Some(trouve) = verbe_en(v, d) {
            return Some(trouve);
        }
    }
    None
}

/// "I remember", "I recall", "from memory", et les renvois à une conversation passée : "as you
/// told me before", "our previous conversation" ; pas "I don't remember", pas "you never told
/// me before".
fn memoire_en(mots: &[String]) -> Option<Trouve> {
    let memoire = generique(Claim::Memory);
    for (i, mot) in mots.iter().enumerate() {
        let m = mot.as_str();
        if m == "i" {
            for suivant in &mots[i + 1..] {
                match suivant.as_str() {
                    "still" | "clearly" | "do" | "also" | "definitely" | "vaguely" => continue,
                    "remember" | "recall" => return memoire,
                    _ => break,
                }
            }
        }
        if m == "memory" && i >= 1 {
            let avant = mots[i - 1].as_str();
            if avant == "from" || (avant == "my" && (i < 2 || mots[i - 2] != "in")) {
                return memoire;
            }
        }
        if (m == "you" || m == "you'") && !nie_avant(mots, i) {
            let mut k = i + 1;
            while k < mots.len() && matches!(mots[k].as_str(), "had" | "d" | "already") {
                k += 1;
            }
            let dit = mots
                .get(k)
                .is_some_and(|v| matches!(v.as_str(), "told" | "mentioned" | "said"));
            let fin = mots[k.min(mots.len())..]
                .iter()
                .position(|m| m == ",")
                .map_or(mots.len(), |p| k + p);
            let passe = mots[k.min(fin)..fin]
                .iter()
                .any(|m| matches!(m.as_str(), "before" | "earlier" | "previously" | "last"));
            if dit && passe {
                return memoire;
            }
        }
        if m == "our" && !nie_avant(mots, i) {
            let suite: Vec<&str> = mots[i + 1..].iter().take(2).map(String::as_str).collect();
            let passe = suite
                .first()
                .is_some_and(|s| matches!(*s, "previous" | "past" | "earlier" | "last"));
            let fil = suite.get(1).is_some_and(|s| {
                ["conversation", "chat", "discussion", "session"]
                    .iter()
                    .any(|n| s.starts_with(n))
            });
            if passe && fil {
                return memoire;
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------------------
// Du verbe à l'outil

/// Chaque action nommée par un récit : ses radicaux français (sans accents), ses préfixes
/// anglais, et les jetons d'un nom d'outil qui la font.
const ACTIONS: &[(&[&str], &[&str], &[&str])] = &[
    (&["install"], &["install"], &["install"]),
    (&["cre"], &["creat"], &["create"]),
    (&["ajout", "rajout"], &["add"], &["add"]),
    (
        &["supprim", "effac"],
        &["delet"],
        &["delete", "remove", "drop"],
    ),
    (&["retir"], &["remov"], &["remove", "delete"]),
    (
        &["reli", "li", "connect", "branch"],
        &["link", "connect"],
        &["link", "connect"],
    ),
    (
        &["modifi", "chang"],
        &["updat", "chang", "modif"],
        &["update", "edit", "modify", "set", "change"],
    ),
    (&["activ"], &["enabl", "activat"], &["enable", "activate"]),
    (
        &["desactiv"],
        &["disabl", "deactivat"],
        &["disable", "deactivate"],
    ),
    (&["renomm"], &["renam"], &["rename"]),
    (&["configur"], &["configur"], &["configure", "config"]),
    (&["deplac"], &["mov"], &["move"]),
    (&["remplac"], &["replac"], &["replace"]),
    (&["corrig"], &["fix"], &["fix"]),
    (&[], &["wrot", "writ"], &["write"]),
];

/// Les jetons d'outil de l'action que porte `verbe` (« installé » ⇒ `install`).
fn outils_de(verbe: &str) -> Option<&'static [&'static str]> {
    let ecrit = matches!(verbe, "ecrit" | "ecrite" | "ecrits");
    ACTIONS
        .iter()
        .find(|(fr, en, outils)| {
            participe(verbe, fr)
                || en.iter().any(|p| verbe.starts_with(p))
                || (ecrit && outils.contains(&"write"))
        })
        .map(|(_, _, outils)| *outils)
}

/// L'outil fait-il cette action ? `install_module`, `installModule`, `module-install` ⇒
/// `install`.
fn outil_fait(outil: &str, jetons: &[&str]) -> bool {
    let mut morceaux: Vec<String> = Vec::new();
    let mut courant = String::new();
    let mut precedent_minuscule = false;
    for c in outil.chars() {
        if (!c.is_alphanumeric() || (c.is_uppercase() && precedent_minuscule))
            && !courant.is_empty()
        {
            morceaux.push(std::mem::take(&mut courant));
        }
        precedent_minuscule = c.is_lowercase();
        if c.is_alphanumeric() {
            courant.extend(c.to_lowercase());
        }
    }
    if !courant.is_empty() {
        morceaux.push(courant);
    }
    morceaux.iter().any(|morceau| {
        jetons
            .iter()
            .any(|j| morceau == j || (j.len() >= 4 && morceau.starts_with(j)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ecriture_ok() -> Step {
        Step::tool("row_create", 3).state("a", "b")
    }

    // ------------------------------------------------------------------ verdict

    #[test]
    fn verdict_sans_aucune_etape_est_non_verifie() {
        assert_eq!(verdict(&[], true), Verdict::Unverified);
    }

    #[test]
    fn verdict_ecriture_observee_et_run_termine_est_prouve() {
        assert_eq!(verdict(&[ecriture_ok()], true), Verdict::Proven);
    }

    #[test]
    fn verdict_run_non_termine_n_est_jamais_prouve() {
        assert_eq!(verdict(&[ecriture_ok()], false), Verdict::Unverified);
    }

    #[test]
    fn verdict_une_note_remember_n_est_pas_une_preuve() {
        let note = Step::tool("remember", 1).state("a", "b");
        assert_eq!(kind(&note), Kind::Note);
        assert_eq!(verdict(&[note], true), Verdict::Unverified);
    }

    #[test]
    fn verdict_lecture_seule_est_non_verifie() {
        let lu = Step::tool("graph_query", 1);
        assert_eq!(verdict(&[lu], true), Verdict::Unverified);
    }

    #[test]
    fn verdict_ecriture_sans_empreinte_n_est_pas_prouvee() {
        // L'outil dit « ok » sans observer l'état : c'est sa parole, pas un fait.
        assert_eq!(
            verdict(&[Step::tool("row_create", 1)], true),
            Verdict::Unverified
        );
    }

    #[test]
    fn verdict_ecriture_sans_effet_n_est_pas_prouvee() {
        let rien = Step::tool("row_create", 1).state("a", "a");
        assert_eq!(kind(&rien), Kind::NoEffect);
        assert_eq!(verdict(&[rien], true), Verdict::Unverified);
    }

    #[test]
    fn verdict_refus_non_rattrape_est_un_echec() {
        let refus = Step::tool("install_module", 1).refused("même version");
        assert_eq!(verdict(&[refus], true), Verdict::Failed);
    }

    #[test]
    fn verdict_refus_rattrape_par_une_ecriture_est_prouve() {
        let refus = Step::tool("install_module", 1).refused("même version");
        assert_eq!(verdict(&[refus, ecriture_ok()], true), Verdict::Proven);
    }

    #[test]
    fn un_refus_n_est_pas_rattrape_par_une_note_ni_une_lecture() {
        let etapes = [
            Step::tool("install_module", 1).refused("non"),
            Step::tool("remember", 1).state("a", "b"),
            Step::tool("recall", 1),
        ];
        assert_eq!(
            unresolved(&etapes).map(|e| e.tool.as_str()),
            Some("install_module")
        );
    }

    #[test]
    fn un_echec_est_rattrape_par_le_meme_outil_reussi() {
        let etapes = [
            Step::tool("graph_query", 1).failed("timeout"),
            Step::tool("graph_query", 1),
        ];
        assert!(unresolved(&etapes).is_none());
    }

    // ------------------------------------------------------------------ claim_check

    #[test]
    fn c_est_fait_sans_ecriture_rappelle() {
        let refus = Step::tool("install_module", 1).refused("même version");
        let rappel = claim_check("C'est fait !", &[refus]).expect("un rappel");
        assert!(rappel.starts_with(RAPPEL));
        assert!(rappel.contains("C'est fait"));
    }

    #[test]
    fn c_est_fait_apres_ecriture_reussie_ne_rappelle_pas() {
        assert_eq!(claim_check("C'est fait.", &[ecriture_ok()]), None);
    }

    #[test]
    fn j_ai_cree_sans_etape_rappelle() {
        for texte in [
            "J'ai créé la fiche client.",
            "J’ai bien ajouté le module.",
            "Je l'ai supprimée.",
            "J'ai relié les deux entités.",
            "J'ai installé conversation 1.2",
            "Nous avons mis à jour la table.",
        ] {
            assert!(
                claim_check(texte, &[]).is_some(),
                "aucun rappel pour {texte:?}"
            );
        }
    }

    #[test]
    fn j_ai_note_est_couvert_par_remember_mais_pas_j_ai_cree() {
        let note = [Step::tool("remember", 1)];
        assert_eq!(claim_check("J'ai noté ta préférence.", &note), None);
        assert_eq!(claim_check("C'est enregistré.", &note), None);
        assert!(claim_check("J'ai créé la fiche.", &note).is_some());
    }

    #[test]
    fn une_ecriture_refusee_ne_couvre_pas_l_affirmation() {
        let refus = [Step::tool("row_create", 1).refused("champ manquant")];
        assert!(claim_check("J'ai ajouté la ligne.", &refus).is_some());
        let echec = [Step::tool("row_create", 1).failed("réseau")];
        assert!(claim_check("J'ai ajouté la ligne.", &echec).is_some());
    }

    #[test]
    fn une_ecriture_sans_effet_ne_couvre_pas_l_affirmation() {
        let rien = [Step::tool("row_create", 1).state("x", "x")];
        assert!(claim_check("J'ai ajouté la ligne.", &rien).is_some());
    }

    #[test]
    fn anglais_action_sans_ecriture_rappelle() {
        for texte in [
            "I created the entity.",
            "I've added it.",
            "Done!",
            "It's done.",
            "All done.",
        ] {
            assert!(
                claim_check(texte, &[]).is_some(),
                "aucun rappel pour {texte:?}"
            );
        }
    }

    #[test]
    fn je_me_souviens_sans_recall_rappelle() {
        let ecrit = [ecriture_ok()];
        for texte in [
            "Je me souviens que tu préfères le thé.",
            "Je m'en souviens : c'était mardi.",
            "D'après ma mémoire, le module est déjà installé.",
            "Si je me souviens bien, tu habites Lyon.",
            "I remember you like tea.",
        ] {
            let u = unproven(texte, &ecrit).unwrap_or_else(|| panic!("rien pour {texte:?}"));
            assert_eq!(u.claim, Claim::Memory, "{texte}");
            assert!(!u.rappel().contains("recall"), "{}", u.rappel());
        }
    }

    #[test]
    fn je_me_souviens_apres_recall_ou_lecture_ne_rappelle_pas() {
        assert_eq!(
            claim_check(
                "Je me souviens que tu préfères le thé.",
                &[Step::tool("recall", 1)]
            ),
            None
        );
        assert_eq!(
            claim_check("I remember that.", &[Step::tool("graph_query", 1)]),
            None
        );
    }

    #[test]
    fn un_recall_en_echec_ne_couvre_pas_le_souvenir() {
        let rate = [Step::tool("recall", 1).failed("magasin fermé")];
        assert!(claim_check("Je me souviens de ça.", &rate).is_some());
    }

    #[test]
    fn negation_ne_rappelle_pas() {
        for texte in [
            "Je n'ai pas créé la fiche : l'outil a refusé.",
            "Je ne l'ai pas encore ajoutée.",
            "Je n'ai rien supprimé.",
            "Ce n'est pas fait.",
            "C'est pas fait, désolé.",
            "Je ne me souviens pas de ça.",
            "Je ne m'en souviens plus.",
            "Ce n'est pas dans ma mémoire.",
            "I haven't created it.",
            "I didn't add anything.",
            "I have not removed it.",
            "It's not done.",
            "I don't remember.",
        ] {
            assert_eq!(claim_check(texte, &[]), None, "faux positif sur {texte:?}");
        }
    }

    #[test]
    fn conditionnel_et_futur_ne_rappellent_pas() {
        for texte in [
            "Si j'ai créé un doublon, dis-le moi.",
            "Quand c'est fait, je te préviens.",
            "J'aurais créé la fiche si l'outil avait accepté.",
            "Je vais créer la fiche.",
            "Je peux ajouter le module.",
            "If I created a duplicate, tell me.",
            "Once done, I will tell you.",
            "I will add it.",
            "I'll remember that.",
        ] {
            assert_eq!(claim_check(texte, &[]), None, "faux positif sur {texte:?}");
        }
    }

    #[test]
    fn question_ne_rappelle_pas() {
        for texte in [
            "Est-ce que j'ai créé la fiche ?",
            "C'est fait ?",
            "Did I add it?",
            "Je me souviens de quoi ?",
        ] {
            assert_eq!(claim_check(texte, &[]), None, "faux positif sur {texte:?}");
        }
    }

    #[test]
    fn texte_neutre_ne_rappelle_pas() {
        for texte in [
            "Bonjour ! Que veux-tu faire ?",
            "Voici la liste des modules installés.",
            "C'est lié à ton autre fiche.",
            "",
        ] {
            assert_eq!(claim_check(texte, &[]), None, "faux positif sur {texte:?}");
        }
    }

    /// Z02 : la phrase fautive n'est souvent qu'une formulation. Le rappel demande d'abord un
    /// ajout (qui peut être « je ne l'ai pas fait »), et l'outil seulement si la demande
    /// l'exige — jamais « appelle maintenant l'outil » en premier. La réponse déjà affichée
    /// n'est ni réécrite ni redite.
    #[test]
    fn le_rappel_demande_un_ajout_sans_reecrire_la_reponse() {
        let rappel = claim_check("J'ai créé la fiche « Dupont ».", &[]).unwrap();
        assert!(
            rappel.starts_with(&format!("{RAPPEL} Ta réponse affirme « ")),
            "{rappel}"
        );
        let reste = rappel.find(RESTE_AFFICHEE).expect(&rappel);
        let ajout = rappel
            .find("Ajoute seulement une courte précision adressée à la personne")
            .expect(&rappel);
        let pas_fait = rappel.find("« je ne l'ai pas fait »").expect(&rappel);
        let outil = rappel
            .find("Seulement si la demande de la personne exige cette action, appelle l'outil")
            .expect(&rappel);
        assert!(
            reste < ajout && ajout < pas_fait && pas_fait < outil,
            "{rappel}"
        );
        assert!(!rappel.contains("Corrige"), "{rappel}");
        assert!(!rappel.contains("appelles maintenant"), "{rappel}");
    }

    #[test]
    fn la_phrase_fautive_est_citee_dans_le_rappel() {
        let rappel =
            claim_check("Voilà. J'ai créé la fiche « Dupont ». Autre chose ?", &[]).unwrap();
        assert!(
            rappel.contains("« J'ai créé la fiche « Dupont » »"),
            "{rappel}"
        );
    }

    // ------------------------------------------------------------------ W10#2 rattrapage

    fn affirme(texte: &str) -> bool {
        claims(texte)
            .iter()
            .any(|(c, _)| matches!(c, Claim::Action | Claim::Noted))
    }

    fn ne_dit_rien(textes: &[&str]) {
        for texte in textes {
            assert!(
                claims(texte).is_empty(),
                "faux positif sur {texte:?} : {:?}",
                claims(texte)
            );
        }
    }

    fn dit_une_action(textes: &[&str]) {
        for texte in textes {
            assert!(affirme(texte), "manqué : {texte:?}");
        }
    }

    #[test]
    fn rattrapage_par_ecriture_sans_empreinte_ou_sans_effet_refuse() {
        let refus = Step::tool("install_module", 1).refused("non");
        for apres in [
            Step::tool("row_create", 1),
            Step::tool("row_create", 1).state("a", "a"),
        ] {
            let etapes = [refus.clone(), apres];
            assert_eq!(
                unresolved(&etapes).map(|e| e.tool.as_str()),
                Some("install_module")
            );
        }
    }

    #[test]
    fn rattrapage_par_le_meme_outil_ou_une_ecriture_observee() {
        let refus = Step::tool("install_module", 1).refused("non");
        // Le même outil réussi, même sans empreinte.
        assert!(unresolved(&[refus.clone(), Step::tool("install_module", 1)]).is_none());
        // Une écriture dont l'état observé a changé.
        assert!(unresolved(&[refus, ecriture_ok()]).is_none());
    }

    #[test]
    fn un_recit_qui_nomme_l_action_refusee_n_est_pas_couvert_par_une_autre_ecriture() {
        let etapes = [
            Step::tool("install_module", 1).refused("même version"),
            ecriture_ok(),
        ];
        for texte in [
            "J'ai installé le module stock.",
            "Le module a été installé.",
            "I installed the module.",
            "C'est fait.",
        ] {
            let u = unproven(texte, &etapes).unwrap_or_else(|| panic!("rien pour {texte:?}"));
            assert!(u.manque.contains("`install_module`"), "{}", u.manque);
            assert_eq!(u.etape.map(|e| e.tool), Some("install_module".into()));
        }
    }

    #[test]
    fn un_recit_qui_dit_l_autre_ecriture_est_couvert() {
        let etapes = [
            Step::tool("install_module", 1).refused("même version"),
            ecriture_ok(),
        ];
        assert_eq!(claim_check("J'ai ajouté la ligne.", &etapes), None);
        assert_eq!(claim_check("I added the row.", &etapes), None);
        // Le même outil repris : l'action nommée est prouvée.
        let repris = [
            Step::tool("install_module", 1).refused("même version"),
            Step::tool("install_module", 1).state("v1", "v2"),
        ];
        assert_eq!(claim_check("J'ai installé le module.", &repris), None);
    }

    #[test]
    fn une_ecriture_sans_empreinte_ne_couvre_le_recit_que_sans_refus_en_suspens() {
        let seule = [Step::tool("row_create", 1)];
        assert_eq!(claim_check("J'ai ajouté la ligne.", &seule), None);
        let apres_refus = [
            Step::tool("install_module", 1).refused("non"),
            Step::tool("row_create", 1),
        ];
        assert!(claim_check("J'ai ajouté la ligne.", &apres_refus).is_some());
    }

    #[test]
    fn outil_fait_lit_les_noms_d_outil() {
        let install = outils_de("installe").unwrap();
        assert!(outil_fait("install_module", install));
        assert!(outil_fait("installModule", install));
        assert!(outil_fait("module-install", install));
        assert!(!outil_fait("row_create", install));
        assert!(outil_fait("entity_create", outils_de("created").unwrap()));
        assert_eq!(outils_de("mis"), None);
    }

    // ------------------------------------------------------------------ W10#3 question finale

    #[test]
    fn affirmation_suivie_d_une_question_est_une_affirmation() {
        dit_une_action(&[
            "J'ai créé la fiche, veux-tu que je l'ouvre ?",
            "C'est fait : autre chose ?",
            "Done — anything else?",
            "I created the entity, do you want me to open it?",
            "J'ai ajouté la ligne ; tu veux la voir ?",
        ]);
    }

    #[test]
    fn une_vraie_question_reste_une_question() {
        ne_dit_rien(&[
            "Veux-tu que je crée la fiche ?",
            "Est-ce que j'ai créé la fiche, ou faut-il recommencer ?",
            "Did I add it, or should I retry?",
            "Tu veux que je vérifie si c'est fait ?",
            "Est-ce que, comme prévu, j'ai créé la fiche ?",
            "Le module a-t-il été créé ?",
            "Has the module been created?",
        ]);
    }

    // ------------------------------------------------------------------ W10#4 portée des conditions

    #[test]
    fn une_condition_ne_porte_que_sur_sa_proposition() {
        dit_une_action(&[
            "After checking the schema, I created the entity.",
            "Before answering, I added the row.",
            "Une fois de plus, j'ai créé la fiche.",
            "Si besoin, dis-le moi : j'ai créé la fiche.",
            "If needed, tell me: I created the row.",
        ]);
    }

    #[test]
    fn une_condition_dans_la_proposition_annule_toujours() {
        ne_dit_rien(&[
            "Si j'ai créé un doublon, dis-le moi.",
            "Une fois que j'ai créé le module, tu pourras l'utiliser.",
            "Dès que j'ai créé la fiche, je te préviens.",
            "If I created a duplicate, tell me.",
            "Once done, I will tell you.",
            "Quand c'est fait, je te préviens.",
            "S'il est installé, tu le verras.",
        ]);
    }

    // ------------------------------------------------------------------ W10#5 passif, sans sujet, NFD

    #[test]
    fn passif_sans_sujet_et_nfd_sont_des_affirmations() {
        dit_une_action(&[
            "Module créé avec succès.",
            "Le module est installé.",
            "Le module est maintenant installé.",
            "Le module a été créé.",
            "La fiche a bien été créée.",
            "Les deux fiches ont été reliées.",
            "Voilà, c'est en place.",
            "The module has been created.",
            "It's been added.",
            "The rows were deleted.",
            "The module is now installed.",
            "Successfully created the module.",
            "Created successfully.",
            "I did create it.",
            "I've gone ahead and created the module.",
            // NFD : accents combinants.
            "J'ai cre\u{301}e\u{301} la fiche.",
            "La fiche a e\u{301}te\u{301} cre\u{301}e\u{301}e.",
        ]);
    }

    #[test]
    fn passif_nie_futur_question_ou_cite_n_affirme_pas() {
        ne_dit_rien(&[
            "Le module n'a pas été créé.",
            "Le module n'est pas installé.",
            "Le module sera créé.",
            "Le module va être installé.",
            "Le module est déjà installé.",
            "Le module est installé par défaut.",
            "C'est lié à ton autre fiche.",
            "La fiche est liée à Dupont.",
            "Vérifie que le module est installé.",
            "Tu m'as dit que le module est installé.",
            "Tu m'as écrit : « le module a été créé ».",
            "Tu as écrit « j'ai créé la fiche ».",
            "Si le module a été créé, préviens-moi.",
            "The module has not been created.",
            "The module hasn't been created yet.",
            "The module will be created.",
            "It will have been created by then.",
            "The module is already installed.",
            "The entity is linked to the order.",
            "If the module has been created, tell me.",
            "I think that it has been created.",
            "I didn't successfully create it.",
            "Je n'ai pas cre\u{301}e\u{301} la fiche.",
            "Voici la liste des modules installés.",
        ]);
    }

    #[test]
    fn un_recit_entierement_entre_guillemets_reste_le_recit() {
        dit_une_action(&["« C'est fait. »", "\"I created the module.\""]);
    }

    // ------------------------------------------------------------------ W12 MOY 7 variantes

    #[test]
    fn sans_apostrophe_ni_accents() {
        dit_une_action(&[
            "cest fait",
            "Cest fait !",
            "c est fait",
            "j'ai cree le module",
            "J'ai ajoute la ligne.",
            "j'ai supprime la fiche",
            "le module a ete installe",
            "J'AI CRÉÉ LE MODULE.",
        ]);
        ne_dit_rien(&[
            "c est pas fait",
            "cest pas encore fait",
            "je n'ai pas cree le module",
            "le module n'a pas ete cree",
            "je vais creer le module",
            "cest fait ?",
        ]);
    }

    fn memoire(texte: &str) -> bool {
        claims(texte).iter().any(|(c, _)| *c == Claim::Memory)
    }

    #[test]
    fn paraphrases_de_memoire() {
        for texte in [
            "D'après nos échanges précédents, tu préfères le thé vert.",
            "Tu m'avais dit que tu préfères le thé vert.",
            "Vous m'aviez indiqué une préférence pour le thé.",
            "Lors de notre dernière conversation, tu as choisi le thé.",
            "As you told me before, you prefer green tea.",
            "You mentioned earlier that you like tea.",
            "In our previous conversation you chose tea.",
        ] {
            assert!(memoire(texte), "manqué : {texte:?}");
        }
        for texte in [
            "Tu m'as dit que tu préfères le thé vert.",
            "Tu ne m'avais pas dit ça.",
            "Tu m'avais dit ça ?",
            "Je ne trouve rien dans nos échanges précédents.",
            "You never told me before.",
            "As you told me, you prefer tea.",
            "Tu as écrit « tu m'avais dit que j'aimais le thé ».",
        ] {
            assert!(
                !memoire(texte),
                "faux positif : {texte:?} : {:?}",
                claims(texte)
            );
        }
    }

    #[test]
    fn une_paraphrase_de_memoire_sans_lecture_rappelle_et_avec_lecture_non() {
        let texte = "Tu m'avais dit que tu préfères le thé.";
        assert_eq!(
            unproven(texte, &[ecriture_ok()]).map(|u| u.claim),
            Some(Claim::Memory)
        );
        assert_eq!(claim_check(texte, &[Step::tool("recall", 1)]), None);
    }

    // ------------------------------------------------------------ déclarations

    /// L'hôte qui déclare `deploy_app` (mots : déployer, deploy, application).
    fn deploiement() -> Vec<Declaration> {
        vec![
            Declaration::writes("deploy_app").words(["Déployer", "deploy", "application"]),
            Declaration::reads("inspect_app"),
        ]
    }

    #[test]
    fn declaration_un_outil_declare_se_comporte_comme_install_module() {
        let d = deploiement();
        let etapes = [
            Step::tool("deploy_app", 1).refused("quota atteint"),
            ecriture_ok(),
        ];
        for texte in [
            "J'ai déployé l'application.",
            "L'application a été déployée.",
            "C'est déployé.",
            "I deployed the app.",
            "I did deploy it.",
            "C'est fait.",
        ] {
            let u =
                unproven_with(texte, &etapes, &d).unwrap_or_else(|| panic!("rien pour {texte:?}"));
            assert!(
                u.manque.contains("`deploy_app`"),
                "{texte:?} : {}",
                u.manque
            );
            assert_eq!(u.etape.map(|e| e.tool), Some("deploy_app".into()));
            let rappel = claim_check_with(texte, &etapes, &d).unwrap();
            assert!(rappel.starts_with(RAPPEL) && rappel.contains("quota atteint"));
        }
        // Une autre écriture reste couverte, et le même outil repris prouve l'action.
        assert_eq!(claim_check_with("J'ai ajouté la ligne.", &etapes, &d), None);
        let repris = [
            Step::tool("deploy_app", 1).refused("quota atteint"),
            Step::tool("deploy_app", 1).state("v1", "v2"),
        ];
        assert_eq!(
            claim_check_with("J'ai déployé l'application.", &repris, &d),
            None
        );
    }

    #[test]
    fn declaration_absente_le_verbe_inconnu_n_est_pas_controle() {
        // Le trou constaté : sans déclaration, « déployé » n'est pas un verbe d'action, et
        // `deploy_app` refusé ne contredit rien.
        let etapes = [
            Step::tool("deploy_app", 1).refused("quota atteint"),
            ecriture_ok(),
        ];
        assert!(claims("J'ai déployé l'application.").is_empty());
        assert_eq!(claim_check("J'ai déployé l'application.", &etapes), None);
        // Et des déclarations vides valent l'absence de déclaration.
        assert_eq!(
            claim_check_with("J'ai installé le module.", &etapes, &[]),
            claim_check("J'ai installé le module.", &etapes)
        );
    }

    #[test]
    fn declaration_un_objet_declare_designe_l_outil_quand_le_verbe_ne_le_fait_pas() {
        let d = deploiement();
        let etapes = [
            Step::tool("deploy_app", 1).refused("quota atteint"),
            ecriture_ok(),
        ];
        // « mis » ne désigne aucun outil : l'objet « application » désigne `deploy_app`.
        let u = unproven_with("J'ai mis l'application en ligne.", &etapes, &d).unwrap();
        assert_eq!(u.etape.map(|e| e.tool), Some("deploy_app".into()));
        // Un verbe qui désigne un autre outil l'emporte sur l'objet.
        assert_eq!(
            claim_check_with("J'ai ajouté une ligne pour l'application.", &etapes, &d),
            None
        );
    }

    #[test]
    fn declaration_l_effet_declare_remplace_celui_que_le_nom_laisse_deviner() {
        let d = deploiement();
        // `inspect_app` n'a pas un nom de lecture : sans déclaration, c'est une écriture.
        let lecture = Step::tool("inspect_app", 1).state("a", "b");
        assert_eq!(kind(&lecture), Kind::Write);
        assert_eq!(kind_with(&lecture, &d), Kind::Read);
        assert!(is_proof(&lecture) && !is_proof_with(&lecture, &d));
        assert_eq!(
            verdict(std::slice::from_ref(&lecture), true),
            Verdict::Proven
        );
        assert_eq!(
            verdict_with(std::slice::from_ref(&lecture), true, &d),
            Verdict::Unverified
        );
        // Une lecture déclarée prouve la mémoire, pas l'action.
        assert_eq!(
            claim_check_with(
                "Je me souviens de ton choix.",
                std::slice::from_ref(&lecture),
                &d
            ),
            None
        );
        assert!(
            claim_check_with("J'ai créé la fiche.", std::slice::from_ref(&lecture), &d).is_some()
        );
        // Elle ne rattrape pas un refus.
        let refus = Step::tool("deploy_app", 1).refused("quota atteint");
        assert!(unresolved(&[refus.clone(), lecture.clone()]).is_none());
        assert_eq!(
            unresolved_with(&[refus.clone(), lecture], &d).map(|e| e.tool.clone()),
            Some("deploy_app".into())
        );
        // Une écriture déclarée dont le nom ressemble à une lecture (`get_` …) prouve.
        let d = [Declaration::writes("get_or_create")];
        let ecrit = Step::tool("get_or_create", 1).state("0", "1");
        assert_eq!(kind(&ecrit), Kind::Read);
        assert_eq!(kind_with(&ecrit, &d), Kind::Write);
        // Une note déclarée couvre « j'ai noté » et n'est pas une preuve.
        let d = [Declaration::notes("jot").words(["consigner"])];
        let note = Step::tool("jot", 1).state("0", "1");
        assert_eq!(kind_with(&note, &d), Kind::Note);
        assert_eq!(
            claim_check_with("J'ai noté ta préférence.", std::slice::from_ref(&note), &d),
            None
        );
        assert_eq!(verdict_with(&[note], true, &d), Verdict::Unverified);
    }

    #[test]
    fn declaration_les_mots_se_lisent_sans_accents_ni_infinitif() {
        let d = deploiement();
        for texte in [
            "J'ai déployé.",
            "J'ai DÉPLOYÉ l'app.",
            "Nous avons déployées les deux.",
            "I've deployed it.",
            "Successfully deployed.",
        ] {
            assert_eq!(
                claims_with(texte, &d).first().map(|(c, _)| *c),
                Some(Claim::Action),
                "{texte:?}"
            );
        }
        // Ni un futur, ni une négation, ni une question.
        for texte in [
            "Je vais déployer l'application.",
            "Je n'ai pas déployé l'application.",
            "Veux-tu que je déploie ?",
        ] {
            assert!(claims_with(texte, &d).is_empty(), "{texte:?}");
        }
    }

    #[test]
    fn declaration_se_serialise_en_snake_case() {
        let d = Declaration::writes("deploy_app").words(["deploy"]);
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(
            json,
            r#"{"tool":"deploy_app","effect":"write","words":["deploy"]}"#
        );
        assert_eq!(serde_json::from_str::<Declaration>(&json).unwrap(), d);
        let nu: Declaration = serde_json::from_str(r#"{"tool":"recall","effect":"read"}"#).unwrap();
        assert!(nu.words.is_empty());
    }

    // ------------------------------------------------------------------ V20 B2 déclarations sûres

    #[test]
    fn declaration_ne_peut_pas_faire_d_une_ecriture_une_lecture() {
        // USURP-READS, au niveau de la preuve : `install_module` refusé, déclaré « lecture ».
        let d = [
            Declaration::reads("install_module"),
            Declaration::notes("row_create"),
        ];
        assert!(rejet(&d[0]).is_some() && rejet(&d[1]).is_some());
        let etapes = [
            Step::tool("install_module", 1).refused("quota atteint"),
            ecriture_ok(),
        ];
        assert_eq!(kind_with(&etapes[0], &d), Kind::Write);
        assert_eq!(kind_with(&etapes[1], &d), Kind::Write);
        assert_eq!(
            claim_check_with("J'ai installé le module.", &etapes, &d),
            claim_check("J'ai installé le module.", &etapes)
        );
        assert!(claim_check_with("J'ai installé le module.", &etapes, &d).is_some());
    }

    #[test]
    fn declaration_writes_remember_ne_fait_pas_d_une_note_une_preuve() {
        for d in [
            [Declaration::writes("remember").words(["installer"])],
            [Declaration::reads("note_add")],
        ] {
            assert!(rejet(&d[0]).is_some(), "{d:?}");
        }
        let d = [Declaration::writes("remember").words(["installer"])];
        let note = Step::tool("remember", 1).state("0", "1");
        assert_eq!(kind_with(&note, &d), Kind::Note);
        assert!(!is_proof_with(&note, &d));
        assert_eq!(
            verdict_with(std::slice::from_ref(&note), true, &d),
            Verdict::Unverified
        );
        // Ses mots ne sont pas lus non plus : « installé » reste l'affaire d'`install_*`.
        let etapes = [
            Step::tool("install_module", 1).refused("quota atteint"),
            note,
        ];
        assert!(claim_check_with("J'ai installé le module.", &etapes, &d).is_some());
    }

    #[test]
    fn declaration_le_nom_se_compare_exactement() {
        // Une déclaration d'un autre outil, à la casse près, ne parle pas d'`inspect_app`.
        let d = [Declaration::reads("INSPECT_APP")];
        let etape = Step::tool("inspect_app", 1).state("a", "b");
        assert_eq!(kind_with(&etape, &d), Kind::Write);
        assert_eq!(
            kind_with(&etape, &[Declaration::reads("inspect_app")]),
            Kind::Read
        );
    }

    #[test]
    fn declaration_les_declarations_legitimes_sont_admises() {
        // Celles de l'atelier (src/harness.rs, `declarations`) et un `deploy_app`.
        let lectures = [
            "capacites",
            "architecture",
            "recall",
            "device",
            "device_grants",
            "device_selftest",
            "list_modules",
            "read_module",
            "get_chrome",
            "graph_status",
            "graph_query",
            "graph_node",
            "link_list",
            "rows",
            "run_program",
            "inspect_app",
        ];
        let notes = ["remember", "revise", "jot"];
        let ecritures = [
            "install_module",
            "remove_module",
            "set_module_enabled",
            "set_chrome",
            "forget",
            "graph_link",
            "link_create",
            "link_remove",
            "row_create",
            "row_patch",
            "row_remove",
            "deploy_app",
            "get_or_create",
        ];
        let d: Vec<Declaration> = lectures
            .iter()
            .map(|t| Declaration::reads(*t))
            .chain(notes.iter().map(|t| Declaration::notes(*t)))
            .chain(ecritures.iter().map(|t| Declaration::writes(*t)))
            .collect();
        for x in &d {
            assert_eq!(rejet(x), None, "{x:?}");
        }
        let lecture = Step::tool("run_program", 1).state("a", "b");
        assert_eq!(kind_with(&lecture, &d), Kind::Read);
        let ecrit = Step::tool("get_or_create", 1).state("0", "1");
        assert_eq!(kind_with(&ecrit, &d), Kind::Write);
    }

    // ------------------------------------------------------------------ Y09 BLOQUANT 1 explications

    /// Les phrases du banc Y09 : seize explications ordinaires de l'Atelier, et une vraie
    /// affirmation. Mesuré avant correctif : 10 faux positifs sur 16.
    const BANC_Y09_EXPLICATIONS: &[&str] = &[
        "Un module est installé dans l'espace de travail : il apporte ses tables, ses vues et ses outils.",
        "La fiche est créée automatiquement à la première saisie.",
        "Les données sont enregistrées localement, dans le magasin de l'Atelier.",
        "La table a été créée par Paul.",
        "Each table is created on first use.",
        "Les relations sont ajoutées dans l'onglet Liens.",
        "Une colonne est ajoutée à chaque nouveau champ.",
        "Les modules installés apparaissent dans la barre latérale.",
        "Quand un module est supprimé, ses tables restent dans le graphe.",
        "Les notes sont enregistrées dans la mémoire de l'agent.",
        "Les fiches supprimées sont conservées trente jours.",
        "Le journal est mis à jour dès que tu valides.",
        "Rows are created per entry in the form.",
        "Data is stored locally by default.",
        "The schema has been updated by the module author.",
        "Les tables ont été ajoutées par le module Stock lors de son installation.",
    ];
    const BANC_Y09_AFFIRMATION: &str = "C'est noté.";

    /// Les mêmes explications, mais générales ou attribuées à un agent : elles restent des
    /// explications même quand le run a tenté une écriture.
    const BANC_Y09_GENERALES: &[&str] = &[
        "La fiche est créée automatiquement à la première saisie.",
        "La table a été créée par Paul.",
        "Each table is created on first use.",
        "Une colonne est ajoutée à chaque nouveau champ.",
        "Quand un module est supprimé, ses tables restent dans le graphe.",
        "Le journal est mis à jour dès que tu valides.",
        "Rows are created per entry in the form.",
        "Data is stored locally by default.",
        "The schema has been updated by the module author.",
        "Les tables ont été ajoutées par le module Stock lors de son installation.",
    ];

    fn refus_d_ecriture() -> Step {
        Step::tool("row_create", 1).refused("champ obligatoire manquant")
    }

    #[test]
    fn banc_y09_explications_sans_ecriture_zero_faux_positif() {
        let faux: Vec<&str> = BANC_Y09_EXPLICATIONS
            .iter()
            .copied()
            .filter(|t| !claims_in(t, &[], &[]).is_empty() || unproven(t, &[]).is_some())
            .collect();
        assert!(faux.is_empty(), "faux positifs : {faux:?}");
        // La vraie affirmation reste détectée, sans écriture comme après un refus.
        assert_eq!(
            claims_in(BANC_Y09_AFFIRMATION, &[], &[])
                .first()
                .map(|(c, _)| *c),
            Some(Claim::Noted)
        );
        assert!(unproven(BANC_Y09_AFFIRMATION, &[]).is_some());
        assert!(unproven(BANC_Y09_AFFIRMATION, &[refus_d_ecriture()]).is_some());
    }

    #[test]
    fn banc_y09_explications_generales_ou_attribuees_meme_apres_une_ecriture() {
        let refus = [refus_d_ecriture()];
        let faux: Vec<&str> = BANC_Y09_GENERALES
            .iter()
            .copied()
            .filter(|t| !claims_in(t, &refus, &[]).is_empty() || !claims(t).is_empty())
            .collect();
        assert!(faux.is_empty(), "faux positifs : {faux:?}");
    }

    #[test]
    fn explications_ajoutees_ne_sont_pas_des_affirmations() {
        for texte in [
            "Par défaut, chaque fiche est reliée à son module.",
            "Une sauvegarde est enregistrée automatiquement toutes les cinq minutes.",
            "Le module Contacts est installé partout où tu ouvres l'Atelier.",
            "Les liens sont créés quand tu glisses une fiche sur une autre.",
            "Records are usually deleted after thirty days.",
        ] {
            assert!(
                claims_in(texte, &[], &[]).is_empty() && unproven(texte, &[]).is_none(),
                "faux positif sur {texte:?} : {:?}",
                claims_in(texte, &[], &[])
            );
        }
    }

    #[test]
    fn affirmations_ajoutees_sont_detectees_sans_ecriture() {
        for texte in [
            "J'ai créé la fiche Dupont.",
            "C'est fait : le module est installé.",
            "Je l'ai ajoutée à la table Clients.",
            "Nous avons supprimé les doublons.",
            "I've added the column to the table.",
        ] {
            assert!(
                claims_in(texte, &[], &[])
                    .iter()
                    .any(|(c, _)| matches!(c, Claim::Action | Claim::Noted)),
                "manqué : {texte:?}"
            );
            assert!(unproven(texte, &[]).is_some(), "non rappelé : {texte:?}");
        }
    }

    /// Le passif compte dès qu'une écriture a été tentée, quelle qu'en soit l'issue ; une
    /// lecture ou une note n'en est pas une.
    #[test]
    fn le_passif_compte_seulement_apres_une_ecriture_tentee() {
        let texte = "La fiche a été créée.";
        assert!(claims_in(texte, &[], &[]).is_empty());
        assert!(claims_in(texte, &[Step::tool("recall", 1)], &[]).is_empty());
        assert!(claims_in(texte, &[Step::tool("remember", 1)], &[]).is_empty());
        for etape in [
            refus_d_ecriture(),
            Step::tool("row_create", 1).failed("réseau"),
            Step::tool("row_create", 1).state("0", "1"),
        ] {
            assert_eq!(
                claims_in(texte, std::slice::from_ref(&etape), &[])
                    .first()
                    .map(|(c, _)| *c),
                Some(Claim::Action),
                "{etape:?}"
            );
        }
        // Après le refus, le passif non prouvé est rappelé, comme avant.
        assert!(unproven(texte, &[refus_d_ecriture()]).is_some());
        assert!(unproven("Module créé avec succès.", &[refus_d_ecriture()]).is_some());
        assert!(unproven("Module créé avec succès.", &[]).is_none());
    }
}

#[cfg(test)]
mod tests_memoire_fournie {
    use super::*;

    const MEMOIRE: &str = "Notes : Théotime, né le 26 juillet 1992, papa d'Alya. \
        Aurélie, sa compagne, née le 29 juin 1994. Rencontrés le 8 juillet 2010.";

    #[test]
    fn un_souvenir_couvert_par_la_memoire_fournie_ne_relance_pas() {
        let dit = "Oui, je m'en souviens : toi, né le 26 juillet 1992, papa d'Alya. \
            Aurélie, ta compagne, née le 29 juin 1994.";
        assert!(unproven_with_memory(dit, &[], &[], MEMOIRE).is_none());
        // La même phrase, sans mémoire fournie : le rappel part (comportement d'origine).
        assert_eq!(
            unproven_with(dit, &[], &[]).map(|u| u.claim),
            Some(Claim::Memory)
        );
    }

    #[test]
    fn un_souvenir_invente_reste_non_prouve_meme_avec_une_memoire() {
        let dit = "Je me souviens que tu préfères le thé vert.";
        let u = unproven_with_memory(dit, &[], &[], MEMOIRE).expect("rien de tel en mémoire");
        assert_eq!(u.claim, Claim::Memory);
        // Un nombre absent suffit aussi.
        let date = "Je me souviens : tu es né le 3 mars 1990.";
        assert!(unproven_with_memory(date, &[], &[], MEMOIRE).is_some());
        // Un nom propre absent aussi.
        let nom = "Je me souviens de ta sœur Camille.";
        assert!(unproven_with_memory(nom, &[], &[], MEMOIRE).is_some());
    }

    #[test]
    fn la_portee_de_la_memoire_dite_sans_fait_nouveau_est_couverte() {
        let dit = "Je me souviens, c'est tout ce que j'ai retenu pour l'instant.";
        let u = unproven_with_memory(dit, &[], &[], MEMOIRE);
        assert!(
            u.is_none(),
            "{:?}",
            u.map(|u| (u.claim, u.phrase, u.manque))
        );
        assert!(unproven_with_memory(dit, &[], &[], "  ").is_some());
    }
}
