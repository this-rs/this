//! Shared leisure only. These are recipes for proposals, not observations
//! about the user's surroundings. A round needs no purchase or tool access.
use super::*;

struct Round {
    name: &'static str,
    minutes: u16,
    needs: &'static [&'static str],
    rule: &'static str,
    first: &'static str,
}

const ROUNDS: &[Round] = &[
    Round {
        name: "une histoire en relais",
        minutes: 2,
        needs: &["talk"],
        rule: "Chacun ajoute une phrase à la suite de la précédente.",
        first: "Lancez « Ce matin, la porte donnait sur la mer. » La personne suivante raconte ce qu’elle voit derrière la porte.",
    },
    Round {
        name: "le jeu du miroir",
        minutes: 1,
        needs: &["quiet"],
        rule: "Un joueur fait un geste lent, les autres le reproduisent en silence, même assis.",
        first: "Face à face, levez doucement une main. Les autres suivent comme dans un miroir. Changez de guide au tour suivant.",
    },
    Round {
        name: "des mimes",
        minutes: 3,
        needs: &["move"],
        rule: "À tour de rôle, faites deviner une action sans parler.",
        first: "La première personne mime une promenade sous la pluie. Les autres montrent leur réponse avec un geste.",
    },
    Round {
        name: "un dessin à plusieurs",
        minutes: 4,
        needs: &["quiet", "paper", "pen"],
        rule: "Chacun ajoute un trait au même dessin sans expliquer son idée.",
        first: "Si vous avez une feuille et un crayon, tracez une spirale puis passez la feuille. La personne suivante prolonge le trait.",
    },
    Round {
        name: "une chasse aux couleurs",
        minutes: 5,
        needs: &["move", "outside"],
        rule: "En marchant, chacun désigne à son tour un détail de la même couleur.",
        first: "Choisissez un trajet accessible à tous et cherchez chacun trois détails bleus, puis changez de couleur.",
    },
    Round {
        name: "un jeu de détails en photo",
        minutes: 6,
        needs: &["screen"],
        rule: "Chacun fait deviner un objet en montrant un gros plan.",
        first: "Si vous avez un téléphone, cadrez un détail d’un objet, sans personne dans l’image. Montrez le détail avant de révéler l’objet.",
    },
];

fn mentions(t: &Turn, options: &str) -> bool {
    options.split('|').any(|w| !w.is_empty() && t.has(&[w]))
}
fn alternative(t: &Turn) -> bool {
    mentions(
        t,
        "autre chose|une autre|un autre|d autres|changeons|autrement",
    )
}
fn begin(t: &Turn) -> bool {
    mentions(
        t,
        "commencer|commence|demarrer|demarre|debuter|premier tour|premiere etape|comment jouer|comment on fait",
    )
}
fn ask(t: &Turn) -> bool {
    mentions(
        t,
        "idee|idees|propose|proposes|suggeres|conseilles|choisirais|faire quoi|fait quoi|quoi faire|que faire|jouer a quoi|a quoi jouer",
    ) || t.question && t.has(&["jeu", "activite", "jouer", "amuser", "occuper"])
}

// Update only the roles actually supplied. Absence of a material never
// implies it is available. Screens and going out require positive evidence.
fn constraints(t: &Turn, i: &mut Idea) -> bool {
    let mut supplied = false;
    for (role, yes, no) in [
        (
            "outside",
            "dehors|en plein air|au parc|en exterieur",
            "sans sortir|interieur|maison|chez nous|pleut|pas dehors",
        ),
        (
            "screen",
            "telephone|smartphone|tablette",
            "sans ecran|pas d ecran|sans ecrans|sans telephone|pas de telephone|sans electronique|deconnecte",
        ),
        (
            "talk",
            "parler|discussion|discuter|bavarder",
            "sans parler|silence|silencieux|sans bruit|pas de bruit|pas parler",
        ),
        (
            "move",
            "bouger|se depenser|dynamique|actif|sportif",
            "sans bouger|assis|fatigue|fatigues|peu d energie|pas d energie|creves",
        ),
        ("quiet", "calme|tranquille|reposant|discret", "pas calme"),
        (
            "paper",
            "papier|feuille|feuilles",
            "sans papier|pas de papier|sans materiel|rien sous la main",
        ),
        (
            "pen",
            "stylo|crayon|feutre",
            "sans crayon|pas de stylo|sans materiel|rien sous la main",
        ),
        (
            "free",
            "gratuit|sans rien acheter|sans depenser|sans achat|pas de budget|gratuitement",
            "",
        ),
    ] {
        let denied = mentions(t, no);
        if denied || mentions(t, yes) {
            i.slots
                .insert(role, if denied { "no" } else { "yes" }.into());
            supplied = true;
        }
    }
    if let Some(cap) = re(r"\b(\w+) (?:minutes?|min|heures?)\b").captures(&t.n) {
        if let Some(n) =
            goal_graph::decimal(&cap[1]).and_then(|q| q.to_string().parse::<u16>().ok())
        {
            let scale = if cap[0].contains("heure") { 60 } else { 1 };
            i.slots.insert("limit", n.saturating_mul(scale).to_string());
            supplied = true;
        }
    }
    supplied
}

pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    if mentions(
        &v.now,
        "travail|devoirs|cours|projet|budget de|code|adresse|rendez vous|argent|numeros|qui est|qui a|ou est|ou sont",
    ) {
        return;
    }
    let mut frame =
        Idea::new("activity_suggest", Mode::Propose, None, 11).slot("variable", "activity");
    let mut requested = false;
    let mut leisure = false;
    let mut group = false;
    let mut declined = vec![];
    for (source, t) in v
        .prior
        .iter()
        .enumerate()
        .rev()
        .map(|(k, t)| (Some(k), t))
        .chain(std::iter::once((None, &v.now)))
    {
        if mentions(t, "seul|seule|en solo|arretons|plus envie de jouer") {
            return;
        }
        if mentions(
            t,
            "si|imagine|suppose|aurait|peut etre|selon|hypothese|serait",
        ) {
            continue;
        }
        let play = mentions(
            t,
            "jeu|jeux|detente|loisirs|divertissement|jouer|s amuser|se divertir|se detendre|s occuper|ennuie|ennuyons|tourne en rond|passer le temps|loisir|activite ludique",
        );
        let together = mentions(
            t,
            "ensemble|entre amis|a deux|a plusieurs|a trois|a quatre|en duo|en famille|en groupe|entre nous|et moi",
        ) || play && t.has(&["on", "nous"]);
        leisure |= play;
        group |= together;
        let active = group && leisure;
        // Re-evaluate the earlier proposal with the constraints that existed
        // then. Never subtract an option chosen under today's new constraint.
        if requested && alternative(t) {
            let rows = bind(v, &frame);
            if let Some((old, _)) = choose::solve(v, rows) {
                if let Some(name) = old.get("topic") {
                    declined.push(name.to_owned());
                    frame.slots.insert("declined", declined.join("|"));
                }
            }
        }
        let edit = (leisure || group) && constraints(t, &mut frame);
        let explicit = active && ask(t);
        let continuation = requested && (edit || alternative(t) || begin(t));
        if source.is_none() {
            if !(explicit || continuation) {
                return;
            }
            if continuation && !explicit && !alternative(t) {
                frame.kind = "activity_review"
            }
        }
        if let Some(k) = source {
            if play || together || edit || explicit || continuation {
                frame = frame.via(k)
            }
            if play || explicit {
                frame.origin = Some(k)
            }
        }
        requested |= explicit;
    }
    if !requested
        || v.now
            .has(&["si", "imagine", "suppose", "selon", "hypothese"])
    {
        return;
    }
    if begin(&v.now) {
        frame.kind = "activity_start"
    }
    ideas.push(frame.signal("shared_leisure", 2))
}

pub(super) fn bind(_v: &View<'_>, frame: &Idea) -> Vec<Idea> {
    let mut rows = vec![];
    let cap = frame
        .get("limit")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(u16::MAX);
    let mut base = frame.clone();
    base.slots.remove("variable");
    for r in ROUNDS {
        if r.minutes > cap
            || frame
                .get("declined")
                .is_some_and(|s| s.split('|').any(|name| name == r.name))
        {
            continue;
        }
        if r.needs.iter().any(|&role| match role {
            "outside" | "screen" | "paper" | "pen" => frame.get(role) != Some("yes"),
            _ => frame.get(role) == Some("no"),
        }) {
            continue;
        }
        let mut row = base
            .clone()
            .slot("topic", r.name)
            .slot("minutes", r.minutes)
            .slot("requires", r.needs.join(","));
        for &role in r.needs {
            if frame.get(role) == Some("yes") {
                row = row.signal(role, 3)
            }
        }
        rows.push(
            row.signal(
                "short_round",
                if r.minutes <= 2 {
                    2
                } else if r.minutes <= 4 {
                    1
                } else {
                    0
                },
            )
            .signal("low_setup", i64::from(r.needs.len() == 1))
            .signal("exploration", 2 * i64::from(r.needs.contains(&"outside")))
            .signal("visual_game", i64::from(r.needs.contains(&"screen")))
            .signal(
                "low_energy",
                2 * i64::from(frame.get("move") == Some("no") && r.needs.contains(&"quiet")),
            )
            .signal(
                "co_creation",
                i64::from(r.needs.contains(&"talk") || r.needs.contains(&"paper")),
            ),
        );
    }
    if rows.is_empty() {
        base.kind = "activity_relax";
        base.mode = Mode::Ask;
        rows.push(base)
    }
    rows
}

pub(super) fn render(_v: &View<'_>, i: &Idea) -> Option<String> {
    if i.kind == "activity_relax" {
        return Some("Je n’ai plus de jeu qui respecte toutes ces contraintes. Laquelle pourrait-on assouplir ?".into());
    }
    let r = ROUNDS.iter().find(|r| Some(r.name) == i.get("topic"))?;
    if i.kind == "activity_start" {
        return Some(r.first.into());
    }
    if i.kind == "activity_review" {
        let mut terms = Vec::new();
        for (role, condition, label) in [
            ("outside", "no", "à l’intérieur"),
            ("free", "yes", "sans achat"),
            ("screen", "no", "sans écran"),
            ("talk", "no", "en silence"),
            ("move", "no", "sans se lever"),
        ] {
            if i.get(role) == Some(condition) {
                terms.push(label.to_owned())
            }
        }
        let context = join(&terms, "et");
        let suffix = if context.is_empty() {
            String::new()
        } else {
            format!(", {context}")
        };
        return Some(format!("Je proposerais {}{suffix}. {}", r.name, r.rule));
    }
    let duration = if r.minutes == 1 {
        "une minute".into()
    } else {
        format!("{} minutes", r.minutes)
    };
    let cost = if i.get("free") == Some("yes") {
        ", sans achat"
    } else {
        ""
    };
    Some(format!(
        "Essayez {} pendant {duration}{cost}. {}",
        r.name, r.rule
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn round(turns: &[&str]) -> Option<Idea> {
        let (now, prefix) = turns.split_last()?;
        let memory = Memory::default();
        let v = View {
            formal: false,
            now: Turn::new(now, "", ""),
            memory: &memory,
            prior: prefix
                .iter()
                .rev()
                .enumerate()
                .map(|(n, t)| Turn::new(t, &n.to_string(), "grounding_v4_propose"))
                .collect(),
        };
        let mut requests = vec![];
        expand(&v, &mut requests);
        let rows = bind(&v, requests.first()?);
        let (i, _) = choose::solve(&v, rows)?;
        assert!(render(&v, &i).is_some());
        Some(i)
    }

    #[test]
    fn replays_only_the_surviving_proposal() {
        let mut turns = vec!["Une idée de jeu calme à deux ?"];
        let initial = round(&turns).unwrap();
        turns.push("Autre chose, sans écran.");
        let other = round(&turns).unwrap();
        assert_ne!(other.get("topic"), initial.get("topic"));
        assert!(!other.get("requires").unwrap().contains("screen"));
        turns.push("Comment commencer ?");
        let detail = round(&turns).unwrap();
        assert_eq!(detail.kind, "activity_start");
        assert_eq!(detail.get("topic"), other.get("topic"));
    }

    #[test]
    fn resource_and_duration_are_constraints() {
        assert!(round(&["Une idée pour le repas ?"]).is_none());
        let idea = round(&[
            "On cherche une idée de jeu ensemble.",
            "On a du papier et un stylo, mais juste une minute.",
        ])
        .unwrap();
        assert_eq!(idea.get("minutes"), Some("1"));
        assert!(!idea.get("requires").unwrap().contains("paper"));
    }
}
