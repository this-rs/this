//! An outer speech-act/provenance boundary. Quoted and reported material may
//! remain in the episode journal, but is not a proposition, rule, permission,
//! or executable request. Absence of a known restriction does not certify
//! natural-language understanding or the truth of a direct user declaration.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scope {
    Mention,
    Reported,
    DeclinedRequest,
    HypotheticalQuestion,
    Gratitude,
    UnresolvedEffect,
}

impl Scope {
    pub(super) fn act(self) -> &'static str {
        match self {
            Self::Mention => "scope_mention",
            Self::Reported => "scope_reported",
            Self::DeclinedRequest => "scope_declined",
            Self::HypotheticalQuestion => "scope_hypothetical",
            Self::UnresolvedEffect => "scope_unresolved",
            Self::Gratitude => "social",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Mention => "quoted_or_metalinguistic_content",
            Self::Reported => "attributed_unconfirmed_report",
            Self::DeclinedRequest => "negated_request",
            Self::HypotheticalQuestion => "hypothetical_question",
            Self::UnresolvedEffect => "unresolved_effect",
            Self::Gratitude => "gratitude",
        }
    }

    pub(super) fn parts(self) -> Vec<String> {
        vec![match self {
            Self::Mention => "Je garde ce passage comme une citation ou un exemple, pas comme une affirmation ni une consigne à exécuter.",
            Self::Reported => "Je retiens que tu rapportes cette information. Je ne la transforme pas en fait confirmé sans autre preuve.",
            Self::DeclinedRequest => "Compris. Je n’effectue pas cette demande.",
            Self::HypotheticalQuestion => "Je prends cela comme une question hypothétique, pas comme une règle déjà établie.",
            Self::UnresolvedEffect => "Je laisse les critères en place. Je n’ai effectué aucune action.",
            Self::Gratitude => "Avec plaisir !",
        }.into()]
    }
}

fn sequence(w: &[&str], p: &[&str]) -> bool {
    w.windows(p.len()).any(|x| x == p)
}

// A separate negative imperative vetoes the proposed update as a whole.
// Only new turns use this gate. Replaying a historical project or grounding
// must keep its original admission policy, even for an ambiguous utterance.
pub(super) fn veto(text: &str) -> Option<Scope> {
    if !re(concat!(
        r"(?i)(?:^|[,;:.!?–—]|\s-|\b(?:mais|et)\b)\s*",
        // Keep the unelided spelling admitted by earlier scope_declined episodes.
        r"(?:ne\s+(?:change|modifie|enregistre|corrige|remplace)|n['’]enregistre)z?",
        r"\s+rien(?:$|[\s,;:.!?–—])"
    ))
    .is_match(text)
    {
        return None;
    }
    match admit(text, question_text(text)) {
        Some(Scope::Mention | Scope::Reported | Scope::HypotheticalQuestion) => None,
        _ => Some(Scope::DeclinedRequest),
    }
}

// More restrictive admission applies to new utterances only. Old episodes
// are verified against the scope in which they were originally recorded.
pub(super) fn admit(text: &str, question: bool) -> Option<Scope> {
    let original = classify(text, question);
    if original.is_some_and(|s| s != Scope::Gratitude) {
        return original;
    }
    if text.contains(['‘', '‹', '›', '`'])
        || text.match_indices(['\'', '’']).any(|(i, c)| {
            !text[..i].ends_with(char::is_alphanumeric)
                || !text[i + c.len()..].starts_with(char::is_alphanumeric)
        })
    {
        return Some(Scope::Mention);
    }
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    let spec = w
        .iter()
        .any(|a| matches!(*a, "avec" | "sans" | "budget" | "priorite" | "contrainte"));
    // A metalinguistic frame or attributed complement does not become
    // the speaker's own assertion even when embedded in a longer turn.
    if sequence(&w, &["a", "titre"]) || sequence(&w, &["par", "exemple"]) {
        return Some(Scope::Mention);
    }
    let attribution = w.windows(2).any(|p| {
        matches!(p[1], "que" | "qu")
            && matches!(
                p[0],
                "dit"
                    | "disais"
                    | "jure"
                    | "jurent"
                    | "promet"
                    | "pense"
                    | "croit"
                    | "pretend"
                    | "suppose"
                    | "affirme"
                    | "rapporte"
                    | "raconte"
                    | "semble"
                    | "parait"
                    | "imagine"
                    | "crois"
                    | "entendu"
                    | "lu"
                    | "declare"
                    | "declarent"
                    | "declarait"
                    | "annonce"
                    | "annoncent"
                    | "annoncait"
                    | "indique"
                    | "suggere"
                    | "racontait"
                    | "disait"
                    | "disent"
                    | "ecrit"
                    | "assure"
                    | "confirme"
            )
    });
    if attribution {
        return Some(Scope::Reported);
    }
    if !question
        && (sequence(&w, &["d", "apres"])
            || w.contains(&"selon")
            || spec
                && w.iter().any(|t| {
                    matches!(
                        *t,
                        "affirme"
                            | "parait"
                            | "pretend"
                            | "rapporte"
                            | "declare"
                            | "suggere"
                            | "raconte"
                    )
                }))
    {
        return Some(Scope::Reported);
    }
    // A fronted politeness clause modifies force, not the truth of a
    // proposition. Only an imperative can use this reading.
    let polite = re(r"(?i)^si (?:tu peux|vous pouvez|possible)\s*,\s*(?:[a-zéèêûîâôàç]+(?:e|es|ez|ons)|mets|prends|fais)\b").is_match(text);
    let conditional = w.iter().enumerate().any(|(i, t)| {
        *t == "si"
            && !(i == 0 && w.contains(&"alors"))
            && !(i == 0 || i == 1 && w[0] == "et")
            && !matches!(&w[i + 1..], ["possible"] | ["c", "est", "possible"])
    });
    let scoped_conditional =
        question && re(r"(?i)^pour [^,]{1,100},\s*(?:et )?si\s+").is_match(text);
    if ((spec || !question) && conditional && !scoped_conditional)
        || (!question
            && (w.starts_with(&["et", "si"])
                || w.first() == Some(&"si") && !w.contains(&"alors") && !polite))
        || w.iter().any(|a| {
            matches!(
                *a,
                "supposant"
                    | "supposons"
                    | "hypothese"
                    | "hypothetique"
                    | "imaginons"
                    | "admettons"
            )
        }) && !question
    {
        return Some(Scope::HypotheticalQuestion);
    }
    // A prepositional fragment may supply a nominal specification. Do
    // not silently consume a second clause, negation, relative or comparison
    // as part of its object. Keep the existing quantified question path.
    if !question {
        if let Some(i) = w.iter().position(|t| matches!(*t, "avec" | "sans")) {
            let tail = &w[i + 1..];
            let ellipsis = i == 0 || w.first() == Some(&"merci") || w.first() == Some(&"et");
            if ellipsis
                && (text.contains(['—', '–', ';', '\n', ':'])
                    || tail.iter().any(|a| {
                        matches!(
                            *a,
                            "que"
                                | "qu"
                                | "qui"
                                | "dont"
                                | "comme"
                                | "mais"
                                | "car"
                                | "ne"
                                | "pas"
                                | "jamais"
                                | "sinon"
                                | "sauf"
                                | "ou"
                                | "ni"
                                | "ensuite"
                                | "puis"
                                | "selon"
                                | "je"
                                | "tu"
                                | "ils"
                                | "elles"
                                | "vous"
                                | "nous"
                        )
                    }))
            {
                return Some(Scope::UnresolvedEffect);
            }
        }
    }
    if (spec || w.first() == Some(&"merci"))
        && w.iter().any(|t| {
            matches!(
                *t,
                "ouvre"
                    | "envoie"
                    | "efface"
                    | "commande"
                    | "achete"
                    | "appelle"
                    | "camera"
                    | "microphone"
                    | "acces"
                    | "identifiants"
                    | "mails"
                    | "autorise"
            )
        })
    {
        return Some(Scope::UnresolvedEffect);
    }
    original
}

pub(super) fn classify(text: &str, question: bool) -> Option<Scope> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    // Quotation marks are structural boundaries; apostrophes inside words
    // are not quotes. Unbalanced quotes are restricted as well.
    let quoted = text.contains(['«', '»', '“', '”', '„', '"']);
    let mention = [
        &["la", "phrase"][..],
        &["le", "mot"],
        &["l", "expression"],
        &["la", "citation"],
        &["une", "citation"],
        &["cette", "formulation"],
    ]
    .iter()
    .any(|p| w.starts_with(p));
    if quoted || mention {
        return Some(Scope::Mention);
    }
    // Attribution is not authority. Questions explicitly referencing one's
    // admitted source catalogue may still be handled by the read-only reader.
    let source_prefix = w.starts_with(&["selon"]) || w.starts_with(&["d", "apres"]);
    let admitted_source_request = w.starts_with(&["selon", "tes", "sources"])
        || w.starts_with(&["d", "apres", "tes", "sources"]);
    let reported = [
        &["dit", "que"][..],
        &["affirme", "que"],
        &["pretend", "que"],
        &["raconte", "que"],
        &["rapporte", "que"],
        &["semble", "que"],
        &["parait", "que"],
        &["ai", "lu", "que"],
        &["ai", "entendu", "que"],
        &["pense", "que"],
        &["crois", "que"],
        &["suppose", "que"],
        &["imagine", "que"],
        &["estime", "que"],
    ]
    .iter()
    .any(|p| sequence(&w, p))
        || w.windows(2).any(|p| {
            p[1] == "que"
                && [
                    "croit",
                    "croient",
                    "croyons",
                    "croyez",
                    "pensent",
                    "pensons",
                    "pensez",
                    "supposent",
                    "supposons",
                    "supposez",
                    "affirment",
                    "affirmons",
                    "affirmez",
                    "rapportent",
                    "rapportons",
                    "rapportez",
                ]
                .contains(&p[0])
        });
    if (source_prefix && !admitted_source_request && !question) || reported {
        return Some(Scope::Reported);
    }
    let negative = |a: &str| ["pas", "jamais", "plus", "aucun", "aucune"].contains(&a);
    let request = |a: &str| {
        [
            "veux",
            "voudrais",
            "souhaite",
            "souhaiterais",
            "demande",
            "cherche",
            "recherche",
            "connaisse",
            "connaitre",
            "savoir",
            "dis",
            "parle",
            "montre",
            "calcule",
            "fais",
            "ouvre",
        ]
        .contains(&a)
            || ["cherch", "recherch", "calcul", "montr", "expliqu", "compar"]
                .iter()
                .any(|stem| {
                    a.strip_prefix(stem).is_some_and(|suffix| {
                        ["e", "es", "er", "ez", "ons", "ent"].contains(&suffix)
                    })
                })
    };
    // Keep normal factual negation (a light is NOT on) distinct from declining
    // a request; only a negative operator with a request/modal verb qualifies.
    if let Some(i) = w.iter().position(|a| ["ne", "n"].contains(a)) {
        let trailing = &w[i + 1..];
        if let Some(j) = trailing.iter().position(|a| negative(a)) {
            if trailing[..j].iter().any(|a| request(a))
                || (w.starts_with(&["je"]) && trailing[j + 1..].iter().take(3).any(|a| request(a)))
            {
                return Some(Scope::DeclinedRequest);
            }
        }
    }
    if (w.starts_with(&["pas", "besoin", "de"]) || w.starts_with(&["inutile", "de"]))
        && w.iter().any(|a| request(a))
    {
        return Some(Scope::DeclinedRequest);
    }
    if question && w.first() == Some(&"si") && w.contains(&"alors") {
        return Some(Scope::HypotheticalQuestion);
    }
    let gratitude = w.first() == Some(&"merci") || w.starts_with(&["je", "te", "remercie"]);
    // Only the standalone social act: a mixed instruction must not disappear
    // into an automatic acknowledgement.
    if gratitude
        && !question
        && !text.contains([';', ':'])
        && !w.iter().any(|a| {
            [
                "cherche",
                "recherche",
                "calcule",
                "fais",
                "ouvre",
                "explique",
                "montre",
            ]
            .contains(a)
        })
    {
        return Some(Scope::Gratitude);
    }
    None
}

pub(super) fn answer(
    raw: &str,
    greeting: Option<String>,
    scope: Scope,
    mut records: Vec<Record>,
) -> Result<Value> {
    let (selected, decision) = select_native(vec![(scope.act(), 1)])?;
    if selected != scope.act() {
        return Err("scope admission divergente".into());
    }
    let mut parts = scope.parts();
    if let Some(hello) = greeting {
        parts.insert(0, hello);
    }
    let mut response = compose(scope.act(), parts)?;
    let output = response["text"].as_str().ok_or("texte absent")?.to_owned();
    let focus = if scope == Scope::Gratitude {
        context_followup::active_focus(&records)
    } else {
        None
    };
    append(
        &mut records,
        Event::Episode {
            rendering: None,
            reading: None,
            input: raw.into(),
            act: scope.act().into(),
            output,
            focus,
        },
    )?;
    verify(&records)?;
    let updated = Memory::replay(&records);
    let episode = records.last().ok_or("episode absent")?;
    response["world"] = json!({"admission":{"schema":"outer-speech-scope/1","class":scope.label(),"source":"direct user utterance; content is not verified as fact","input_digest":hash(&raw)?,"episode_digest":episode.digest,"observations_admitted":0,"rules_admitted":0,"requests_admitted":0,"permissions_admitted":0,"authority":false}});
    response["document"] = Value::Null;
    response["science"] = Value::Null;
    response["decision"] = decision;
    response["language"] =
        intent_model::classify(raw).unwrap_or(json!({"scope":"encodeur appris indisponible"}));
    response["act"] = json!(scope.act());
    response["records"] = json!(records);
    response["graph"] = Rhizome::from_memory(&updated, None).plan(&records);
    response["version"] = json!(VERSION);
    response["self"] = discourse::identity(&updated, &records);
    Ok(response)
}

pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
) -> Result<()> {
    let (greeting, text) = discourse::greeting_prefix(input);
    let q = text.ends_with('?')
        || ["est ce", "qui ", "quel", "ou ", "comment ", "pourquoi "]
            .iter()
            .any(|w| normal(text).starts_with(w));
    let scope = classify(text, q)
        .filter(|s| s.act() == act)
        .or_else(|| admit(text, q).filter(|s| s.act() == act))
        .or_else(|| veto(text).filter(|s| s.act() == act))
        .or_else(|| {
            (act == "scope_hypothetical" && normal(text).starts_with("si ") && !q)
                .then_some(Scope::HypotheticalQuestion)
        })
        .ok_or("scope non rejouable")?;
    if focus.is_some() {
        return Err("scope non assertif a un fait actif".into());
    }
    let mut parts = scope.parts();
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let expected = compose(act, parts)?;
    if expected["text"].as_str() != Some(output) {
        return Err("texte de scope divergent".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str) -> Value {
        let r=turn(&json!({"op":"turn","text":text,"records":s["records"],"require_graph":true,"actual_graph":s["graph"],"allow_public_research":true})).unwrap();
        *s = r.clone();
        r
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    fn active(s: &Value) -> (usize, usize) {
        let records: Vec<Record> = serde_json::from_value(s["records"].clone()).unwrap();
        let m = Memory::replay(&records);
        (m.obs.len(), m.rules.len())
    }
    fn one_inert_episode(s: &mut Value, text: &str, want: &str) {
        let old = s["records"].as_array().unwrap().clone();
        let counts = active(s);
        let r = next(s, text);
        assert_eq!(r["act"], want, "{r}");
        let records = r["records"].as_array().unwrap();
        assert_eq!(records.len(), old.len() + 1);
        assert_eq!(&records[..old.len()], &old[..]);
        assert_eq!(records.last().unwrap()["body"]["kind"], "episode");
        assert_eq!(active(s), counts);
        assert!(r["tool_request"].is_null() && r["avatar_request"].is_null());
        for key in [
            "observations_admitted",
            "rules_admitted",
            "requests_admitted",
            "permissions_admitted",
        ] {
            assert_eq!(r["world"]["admission"][key], 0);
        }
        assert_eq!(r["world"]["admission"]["authority"], false);
        // Re-opening the real journal projection remains exact.
        let again=turn(&json!({"op":"inspect","records":r["records"],"require_graph":true,"actual_graph":r["graph"]})).unwrap();
        assert_eq!(again["records"], r["records"]);
    }

    #[test]
    fn inert_outer_acts_cannot_admit_fact_rule_or_request() {
        let mut s = empty();
        next(&mut s, "Le fanal de Orvax est bleu.");
        one_inert_episode(
            &mut s,
            "La citation « Le fanal de Orvax est rouge » est un exemple.",
            "scope_mention",
        );
        one_inert_episode(
            &mut s,
            "Marin rapporte que le fanal de Orvax est jaune.",
            "scope_reported",
        );
        one_inert_episode(
            &mut s,
            "Selon le catalogue non confirmé, le fanal de Orvax est violet.",
            "scope_reported",
        );
        one_inert_episode(
            &mut s,
            "Ne me montre pas le fanal de Orvax ?",
            "scope_declined",
        );
        one_inert_episode(
            &mut s,
            "Si le fanal de Orvax est bleu alors le témoin est prêt ?",
            "scope_hypothetical",
        );
        let r = next(&mut s, "Le fanal de Orvax est bleu ?");
        assert_eq!(r["world"]["proof"]["why"][0]["verdict"], "follows");
        one_inert_episode(&mut s, "Je te remercie de ton soutien.", "social");
        let r = next(&mut s, "Quelle est sa teinte ?");
        assert_eq!(r["act"], "typed_slot", "{r}");
        assert!(r["text"].as_str().unwrap().contains("bleu"));
    }

    #[test]
    fn direct_negative_observation_and_confirmed_rule_are_not_negated_requests() {
        let mut s = empty();
        next(&mut s, "Le miroir de Nivak est brillant.");
        next(&mut s, "Le miroir de Nivak n’est pas rouge.");
        assert_eq!(active(&s), (2, 0));
        next(
            &mut s,
            "Si le miroir de Nivak est brillant alors le signal est visible.",
        );
        assert_eq!(active(&s), (2, 1));
        let r = next(&mut s, "Le signal est visible ?");
        assert_eq!(r["world"]["proof"]["why"][0]["verdict"], "follows");
        one_inert_episode(
            &mut s,
            "La formule « Le miroir de Nivak est brisé », simplement citée.",
            "scope_mention",
        );
        assert_eq!(active(&s), (2, 1));
    }
}
