//! Candidate moves describe the purpose of each contribution to the reply.
//! Surface text only enters the optimization as a repetition penalty.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Slot {
    Opening,
    Register,
    Pace,
    Support,
    Account,
    Persona,
    Next,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Move {
    Thanks,
    Hello,
    Address,
    Brief,
    NoPrompt,
    Develop,
    AskAgain,
    Listen,
    ListenOnly,
    Accept,
    End,
    PauseHere,
    MarkChange,
    Recognize,
    Quote,
    Concern,
    Achievement,
    Hard,
    Uncertainty,
    NameDetail,
    Contrast,
    Recall,
    Summarize,
    Check,
    BoundedAdvice,
    PersonalLimits,
    Availability,
    Repair,
    Yield,
    MakeRoom,
    Explore,
    AskOutcome,
    AskFeeling,
    AskConcern,
    AskPriority,
    AskDetail,
    HearMore,
    Prompt,
    AskStep,
    StartSmall,
    LetChoose,
    LightTopic,
    AskAbout,
    AskTrace,
    AskDoubt,
}
use Move::*;

// Some replies can serve the same purpose. They may not be combined merely
// because both are valuable. Other moves depend on a specific first move.
pub(super) fn compatible(a: Move, b: Move) -> bool {
    !matches!(
        (a, b),
        (Listen, HearMore | MakeRoom)
            | (Recognize, MakeRoom)
            | (Concern, AskConcern)
            | (Quote, AskAbout | AskTrace | AskDoubt)
            | (Quote, AskDetail)
            | (NameDetail, AskDetail)
            | (BoundedAdvice, AskStep)
            | (Uncertainty, AskOutcome)
            | (Hard, AskOutcome)
    )
}

pub(super) fn requires(m: Move) -> Option<&'static [Move]> {
    match m {
        AskAbout | AskTrace | AskDoubt => Some(&[Hard, Recognize, Concern, Uncertainty]),
        AskOutcome => Some(&[Quote, Recognize, Achievement]),
        Check => Some(&[Quote, Contrast, NameDetail, Summarize]),
        AskConcern => Some(&[Quote, Hard, Recognize, Contrast, NameDetail]),
        _ => None,
    }
}

// Render only a complete nominal complement. The first-person possessor is
// the only word whose person changes. Neither the noun nor its modifiers
// come from a guessed association.
fn topic(f: &Frame<'_>) -> Option<String> {
    let n = f.focus()?;
    let span = f.span(n);
    let ts = tokens(span);
    let head = ts.iter().position(|t| {
        matches!(
            t.word.as_str(),
            "mon" | "ma" | "mes" | "un" | "une" | "le" | "la" | "les"
        )
    })?;
    let tail = &ts[head + 1..];
    if tail.is_empty()
        || tail.len() > 6
        || tail.iter().any(|t| {
            matches!(
                t.word.as_str(),
                "moi"
                    | "je"
                    | "j"
                    | "mon"
                    | "ma"
                    | "mes"
                    | "me"
                    | "nous"
                    | "qui"
                    | "que"
                    | "qu"
                    | "pour"
                    | "a"
                    | "dans"
                    | "sur"
                    | "sous"
                    | "est"
                    | "devoir"
                    | "dois"
                    | "le"
                    | "la"
                    | "les"
                    | "pas"
            )
        })
    {
        return None;
    }
    if n.kind.scene() == Some(Loss)
        && !matches!(
            tail[0].word.as_str(),
            "cles"
                | "cle"
                | "clefs"
                | "lunettes"
                | "portefeuille"
                | "portemonnaie"
                | "portable"
                | "telephone"
                | "carnet"
                | "sac"
                | "dossier"
                | "badge"
                | "montre"
                | "billet"
                | "carte"
                | "passeport"
                | "stylo"
                | "document"
                | "livre"
        )
    {
        return None;
    }
    let det = match ts[head].word.as_str() {
        "mon" | "ma" | "mes" if f.formal() => {
            if ts[head].word == "mes" {
                "vos"
            } else {
                "votre"
            }
        }
        "mon" => "ton",
        "ma" => "ta",
        "mes" => "tes",
        "une" => "cette",
        "un" => {
            if tail[0].word.starts_with(['a', 'e', 'i', 'o', 'u', 'h']) {
                "cet"
            } else {
                "ce"
            }
        }
        x => x,
    };
    Some(format!("{det} {}", &span[tail[0].lo..]))
}

pub(super) fn propose(f: &Frame<'_>) -> Vec<OptionMove> {
    let mut options = Vec::new();
    let mut put = |slot, action, score, reason| {
        options.push(OptionMove {
            slot,
            action,
            score,
            reason,
        })
    };
    if f.conflict() {
        put(Slot::Opening, Repair, 10, "incompatible_requests");
        return options;
    }
    let is = |scene| f.scene(scene);
    let has = |k| f.has(k);
    let close = f.nodes.iter().any(|n| n.kind.closed());
    let contact = has(Kind::PersonaState) || has(Kind::Available) || is(Reciprocal);
    let unsure = is(Undecided) || is(Uncertain);
    let support = is(Support) || f.thread.listening.is_some() && !is(Advice);
    let new_topic = is(NewTopic) || is(Chat);
    let brief = f.short();
    let focus = f.focus();
    let negative = has(Kind::UserNegative) || is(Worry) || is(Setback) || is(Loss);
    let positive = has(Kind::UserPositive) || is(Relief) || is(Milestone);
    let mut prompt = is(InviteQuestion);
    if has(Kind::Greeting) {
        put(Slot::Opening, Hello, 7, "greeting");
    } else if has(Kind::Gratitude) && !has(Kind::Decline) {
        put(Slot::Opening, Thanks, 6, "explicit_gratitude");
    }
    if is(Formal) || is(Informal) || is(AddressQuery) || has(Kind::Formal) || has(Kind::Informal) {
        put(Slot::Register, Address, 8, "address_choice");
    }
    if is(Shorten) || has(Kind::Brief) {
        put(Slot::Pace, Brief, 7, "brevity");
    } else if is(Expand) {
        put(Slot::Pace, Develop, 7, "detail_requested");
    }
    if is(Silence) || has(Kind::NoQuestions) {
        put(Slot::Support, NoPrompt, 9, "suppress_questions");
    } else if is(Support) {
        put(Slot::Support, ListenOnly, 12, "explicit_listening");
    } else if is(InviteQuestion) {
        put(Slot::Support, AskAgain, 6, "questions_welcome");
    }
    if is(Revisit) {
        put(Slot::Account, Recall, 12, "prior_report");
    } else if is(Advice) {
        put(
            Slot::Account,
            BoundedAdvice,
            12,
            "explicit_suggestion_request",
        );
    } else if is(Reflection) {
        put(Slot::Account, Summarize, 11, "request_for_reaction");
    } else if is(Disagree) {
        put(Slot::Account, Accept, 12, "correction_no_assumption");
        prompt = true;
    } else if focus.is_some() && !is(Pause) && !has(Kind::Decline) {
        put(
            Slot::Account,
            Quote,
            if brief { 3 } else { 9 },
            "verbatim_account",
        );
        put(
            Slot::Account,
            Recognize,
            if brief { 12 } else { 4 },
            "speaker_disclosure",
        );
        if negative && !positive {
            put(Slot::Account, Hard, 7, "negative_report");
            if is(Worry) {
                put(Slot::Account, Concern, 10, "explicit_worry");
            }
        }
        if is(Milestone) && !negative {
            put(Slot::Account, Achievement, 12, "achievement_report");
        }
        if is(Uncertain) {
            put(Slot::Account, Uncertainty, 11, "stated_uncertainty");
        }
        if is(Detail) || is(Reason) {
            put(Slot::Account, NameDetail, 13, "answer_to_previous_prompt");
        }
        if f.nodes.iter().filter(|n| n.kind.account()).count() > 1
            && f.nodes
                .iter()
                .filter(|n| n.kind.account())
                .map(|n| n.hi - n.lo)
                .sum::<usize>()
                < 230
        {
            put(Slot::Account, Contrast, 15, "coexisting_statements");
        }
    } else if is(Undecided) {
        put(Slot::Account, Uncertainty, 10, "no_answer_yet");
        put(Slot::Account, AskAgain, 6, "accept_uncertainty");
    } else if new_topic {
        put(Slot::Account, MarkChange, 8, "casual_exchange");
    } else if is(Confirm) || has(Kind::Acknowledge) || has(Kind::Invite) {
        put(Slot::Account, Listen, 8, "invited_to_continue");
        prompt = true;
    }
    if is(Persona)
        || has(Kind::Experience)
        || (contact && (f.prior().is_some_and(|m| m.kind.scene().is_some()) || focus.is_some()))
    {
        put(Slot::Persona, PersonalLimits, 12, "no_personal_experience");
    } else if contact {
        put(Slot::Persona, Availability, 10, "availability");
    }
    if close && !is(NewTopic) {
        if is(Close) || has(Kind::Farewell) {
            put(Slot::Next, End, 14, "closing");
        } else {
            put(Slot::Next, PauseHere, 14, "declined");
        }
        return options;
    }
    let already_prompted = f.thread.prompt.is_some() && f.prior().is_some();
    let yield_score = if brief || is(Revisit) || contact || is(Persona) || is(Advice) {
        15
    } else if already_prompted && !prompt && !new_topic {
        8
    } else {
        3
    };
    put(Slot::Next, Yield, yield_score, "yield_without_question");
    if support || f.no_question() {
        if support && !is(Support) && focus.is_some() {
            put(Slot::Next, MakeRoom, 9, "leave_space");
        }
        return options;
    }
    if is(Reflection) {
        put(Slot::Next, Check, 11, "verify_interpretation");
    }
    if prompt || new_topic {
        put(Slot::Next, Prompt, 13, "question_invited");
        if new_topic || f.prior().is_none() {
            put(Slot::Next, LightTopic, 14, "new_topic");
        }
    }
    if topic(f).is_some() && !brief && !contact && !is(Advice) && !is(Reflection) && !is(Revisit) {
        if is(Loss) {
            put(Slot::Next, AskTrace, 19, "misplaced_belonging");
        }
        if is(Worry) {
            put(Slot::Next, AskDoubt, 17, "reported_concern_topic");
        }
        if is(Scene::Event) {
            put(Slot::Next, AskAbout, 17, "narrated_topic");
        }
    }
    if unsure {
        put(Slot::Next, StartSmall, 12, "reduce_pressure");
        put(Slot::Next, LetChoose, 9, "allow_uncertainty");
    } else if focus.is_some() {
        put(Slot::Next, AskFeeling, 7, "ask_without_assuming");
        put(Slot::Next, HearMore, 6, "optional_elaboration");
        put(Slot::Next, Explore, 6, "what_stands_out");
        if is(Scene::Event) || is(Milestone) {
            put(Slot::Next, AskOutcome, 10, "rest_of_account");
        }
        if is(Detail) || is(Reason) {
            put(Slot::Next, AskDetail, 9, "answer_context");
        }
        if is(Upcoming) {
            put(Slot::Next, AskPriority, 11, "prospective");
        }
        if negative {
            put(Slot::Next, AskConcern, 11, "explore_difficulty");
            put(Slot::Next, MakeRoom, 9, "no_pressure");
            put(Slot::Next, AskStep, 8, "support_or_solution");
        }
    }
    options
}

impl Move {
    pub(super) fn say(self, f: &Frame<'_>) -> Option<String> {
        let form = |tu, vous| if f.formal() { vous } else { tu };
        let focus = || f.focus().map(|n| f.span(n));
        let reference = || focus().or_else(|| f.prior().map(|m| m.source));
        let line = match self {
            Thanks => "Avec plaisir.",
            Hello => {
                if f.formal() {
                    "Bonjour !"
                } else {
                    "Salut !"
                }
            }
            Address => form("D’accord, je te tutoie.", "Bien sûr, je vous vouvoie."),
            Brief => "D’accord, je ferai court.",
            Develop => "Je peux détailler davantage mes réponses.",
            NoPrompt => "D’accord, je ne poserai pas de questions.",
            AskAgain => "D’accord.",
            Listen => form("Je t’écoute.", "Je vous écoute."),
            ListenOnly => form(
                "Je t’écoute, sans chercher à te donner de conseils.",
                "Je vous écoute, sans chercher à vous donner de conseils.",
            ),
            Accept => "D’accord, j’ai mal compris.",
            End => {
                if normal(f.text).contains("demain") {
                    "À demain !"
                } else {
                    "À bientôt !"
                }
            }
            PauseHere => "D’accord, on en reste là.",
            MarkChange => {
                if f.scene(NewTopic) {
                    "D’accord, on laisse ça de côté."
                } else {
                    "Oui, on peut discuter un peu."
                }
            }
            Recognize => "Merci de me le raconter.",
            Quote => {
                return Some(format!(
                    "{} « {} ».",
                    form("Tu me dis", "Vous me dites"),
                    focus()?
                ));
            }
            Concern => form(
                "Je t’écoute. On peut prendre le temps d’en parler.",
                "Je vous écoute. On peut prendre le temps d’en parler.",
            ),
            Achievement => form("Bravo à toi !", "Bravo à vous !"),
            Hard => "Ça n’a pas l’air facile.",
            Uncertainty => form(
                "Tu n’as pas besoin d’avoir déjà une réponse.",
                "Vous n’avez pas besoin d’avoir déjà une réponse.",
            ),
            NameDetail => {
                return Some(format!(
                    "{} « {} ».",
                    form("Tu précises", "Vous précisez"),
                    focus()?
                ));
            }
            Contrast => {
                let mut accounts = f.nodes.iter().filter(|n| n.kind.account());
                let first = f.span(accounts.next()?);
                let last = f.span(accounts.next_back()?);
                return Some(format!(
                    "{} « {first} » et aussi « {last} ».",
                    form("Tu me dis", "Vous me dites")
                ));
            }
            Recall => {
                let prior = f.prior()?;
                let mood = normal(f.text)
                    .split_whitespace()
                    .any(|w| matches!(w, "inquiete" | "preoccupe" | "pourquoi" | "souci"));
                let limit = if mood && !matches!(prior.kind, Kind::Scene(Worry)) {
                    " Je ne peux pas en déduire la cause d’un ressenti."
                } else {
                    ""
                };
                return Some(format!(
                    "{} « {} ».{limit}",
                    form("Tu m’as dit", "Vous m’avez dit"),
                    prior.source
                ));
            }
            Summarize => {
                return Some(format!(
                    "{} « {} ». Je peux me tromper sur ce que ça signifie {}.",
                    form("Je retiens tes mots", "Je retiens vos mots"),
                    reference()?,
                    form("pour toi", "pour vous")
                ));
            }
            Check => form(
                "C’est ce que tu voulais dire ?",
                "C’est ce que vous vouliez dire ?",
            ),
            BoundedAdvice => form(
                "Pour commencer, tu peux distinguer ce que tu sais déjà de ce qui reste incertain, puis choisir une petite étape qui dépend de toi.",
                "Pour commencer, vous pouvez distinguer ce que vous savez déjà de ce qui reste incertain, puis choisir une petite étape qui dépend de vous.",
            ),
            PersonalLimits => {
                "Je n’ai pas d’expérience personnelle à raconter. Je peux en discuter ici."
            }
            Availability => "Oui, je suis là.",
            Repair => {
                if f.has(Kind::Informal) || f.scene(Informal) {
                    "Le tutoiement ou le vouvoiement pour la suite ?"
                } else {
                    "Je ne sais pas quelle demande privilégier. Quelle est la plus importante pour la suite ?"
                }
            }
            AskAbout => return Some(format!("Et {}, comment ça s’est passé ?", topic(f)?)),
            AskTrace => {
                return Some(format!(
                    "{} {} pour la dernière fois ?",
                    form("Quand as-tu vu", "Quand avez-vous vu"),
                    topic(f)?
                ));
            }
            AskDoubt => {
                return Some(format!(
                    "Pour {}, {} ?",
                    topic(f)?,
                    form(
                        "qu’est-ce qui te préoccupe le plus",
                        "qu’est-ce qui vous préoccupe le plus"
                    )
                ));
            }
            Yield => return None,
            MakeRoom => form(
                "Prends ton temps, je t’écoute.",
                "Prenez votre temps, je vous écoute.",
            ),
            Explore => form(
                "Qu’est-ce qui t’a le plus marqué dans tout ça ?",
                "Qu’est-ce qui vous a le plus marqué dans tout ça ?",
            ),
            AskOutcome => "Et ensuite, comment ça s’est passé ?",
            AskFeeling => form("Comment tu le vis ?", "Comment le vivez-vous ?"),
            AskConcern => form(
                "Qu’est-ce qui te préoccupe le plus ?",
                "Qu’est-ce qui vous préoccupe le plus ?",
            ),
            AskPriority => form(
                "Qu’est-ce qui compte le plus pour toi dans ce qui se prépare ?",
                "Qu’est-ce qui compte le plus pour vous dans ce qui se prépare ?",
            ),
            AskDetail => form(
                "Tu veux m’en dire un peu plus ?",
                "Voulez-vous m’en dire un peu plus ?",
            ),
            HearMore => form(
                "Tu peux continuer si tu en as envie.",
                "Vous pouvez continuer si vous en avez envie.",
            ),
            Prompt => {
                if f.scene(Disagree) {
                    form(
                        "Qu’est-ce que j’ai mal compris ?",
                        "Quel point ai-je mal compris ?",
                    )
                } else {
                    form(
                        "Qu’est-ce que tu aimerais me raconter ?",
                        "Qu’aimeriez-vous me raconter ?",
                    )
                }
            }
            AskStep => form(
                "Tu préfères que je t’écoute ou qu’on cherche une idée ensemble ?",
                "Vous préférez que je vous écoute ou qu’on cherche une idée ensemble ?",
            ),
            StartSmall => form(
                "On peut commencer par un détail, même si tu hésites encore.",
                "On peut commencer par un détail, même si vous hésitez encore.",
            ),
            LetChoose => "On peut aussi laisser la question ouverte.",
            LightTopic => form(
                "Quel petit moment de ta journée aimerais-tu raconter ?",
                "Quel petit moment de votre journée aimeriez-vous raconter ?",
            ),
        };
        Some(line.to_owned())
    }
}
