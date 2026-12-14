//! La forme des événements qu'un [`crate::Fil`] lit : un objet JSON avec un type `t`.
//!
//! | `t` | Champs | Ce que c'est |
//! |---|---|---|
//! | `personne` | `texte` | une parole de la personne est entrée dans le fil |
//! | `file` | `messages: [{id, texte}]` | les messages qui attendent le tour suivant |
//! | `tour` | `n` | un tour du modèle commence |
//! | `texte` | `texte` | un morceau de ce que l'agent écrit |
//! | `pense` | `texte` | un morceau de son raisonnement |
//! | `ecrit` | `rang`, `id`, `nom`, `taille`, `entree` | un appel d'outil en train de s'écrire |
//! | `outil` | `id`, `nom`, `entree` | un appel d'outil part |
//! | `resultat` | `id`, `nom`, `texte`, `refuse`, `echec`, `inchange`, `ms` | son résultat |
//! | `modele` | `nom` | le modèle qui a servi le tour |
//! | `usage` | `entree`, `sortie` | les jetons mesurés par le moteur |
//! | `indice` | `texte` | une relance du harnais |
//! | `avis` | `texte` | un avis de l'hôte |
//! | `memoire` | `rappel` | des souvenirs ont été rappelés |
//! | `coupe` | `messages` | des messages anciens sont sortis du contexte |
//! | `arret` | `raison`, `phrase`, `texte`, `tours`, `ms` | le run s'arrête |
//!
//! La coquille qui fait tourner `this-harness` obtient cette forme par [`du_harnais`]
//! (feature `harness`) ; ce que le harnais ne dit pas — le raisonnement, un appel en train de
//! s'écrire — vient du transport, par [`pense`] et [`ecrit`]. Tout est borné ici : la page ne
//! reçoit jamais une entrée ou un résultat d'outil entier.

use serde_json::{Value, json};

/// Ce que la page voit de l'entrée d'un outil, au plus.
pub const LIMITE_ENTREE: usize = 1_500;
/// Ce que la page voit du résultat d'un outil, au plus.
pub const LIMITE_RESULTAT: usize = 2_500;
const LIMITE_PENSEE: usize = 4_000;
const LIMITE_AVIS: usize = 600;

/// Coupe un texte à `limite` caractères, en le disant (`…`).
pub fn court(texte: &str, limite: usize) -> String {
    if texte.chars().count() <= limite {
        return texte.to_owned();
    }
    let mut c: String = texte.chars().take(limite).collect();
    c.push('…');
    c
}

/// Un morceau du raisonnement du modèle, rapporté par le transport.
pub fn pense(texte: &str) -> Value {
    json!({"t": "pense", "texte": court(texte, LIMITE_PENSEE)})
}

/// Un appel d'outil en train de s'écrire : son rang dans le tour et ce qui est arrivé.
pub fn ecrit(rang: usize, id: &str, nom: &str, arguments: &str) -> Value {
    json!({"t": "ecrit", "rang": rang, "id": id, "nom": nom, "taille": arguments.chars().count(), "entree": court(arguments, LIMITE_ENTREE)})
}

/// Un avis de l'hôte, posé dans le tour en cours (ou sur la dernière réponse).
pub fn avis(texte: &str) -> Value {
    json!({"t": "avis", "texte": court(texte, LIMITE_AVIS)})
}

/// La raison d'un arrêt, en un mot stable.
#[cfg(feature = "harness")]
pub fn raison(stop: &this_harness::Stop) -> &'static str {
    use this_harness::Stop;
    match stop {
        Stop::Done => "termine",
        Stop::Budget => "budget",
        Stop::Refused(_) => "bloque",
        Stop::Failed(_) => "echec",
        Stop::Cancelled => "annule",
        Stop::Interrupted => "interrompu",
    }
}

/// La forme, stable et bornée, d'un événement du harnais. `None` : rien à montrer.
///
/// Une parole sourcée (mémoire de conversation branchée) émet `ConversationUser` PUIS `User` :
/// seule `User` est rendue, la parole ne se voit qu'une fois.
#[cfg(feature = "harness")]
pub fn du_harnais(evenement: &this_harness::Event) -> Option<Value> {
    use this_harness::Event;
    Some(match evenement {
        Event::User { text } => json!({"t": "personne", "texte": text}),
        Event::Pending { messages } => {
            json!({"t": "file", "messages": messages.iter().map(|m| json!({"id": m.id, "texte": m.text})).collect::<Vec<_>>()})
        }
        Event::Turn { index } => json!({"t": "tour", "n": index}),
        Event::Delta { text } => json!({"t": "texte", "texte": text}),
        Event::ToolUse { id, tool, input } => {
            json!({"t": "outil", "id": id, "nom": tool, "entree": court(&input.to_string(), LIMITE_ENTREE)})
        }
        Event::ToolResult {
            id,
            tool,
            text,
            refused,
            failed,
            unchanged,
            ms,
            ..
        } => json!({
            "t": "resultat", "id": id, "nom": tool, "texte": court(text, LIMITE_RESULTAT),
            "refuse": refused, "echec": failed, "inchange": unchanged, "ms": ms
        }),
        Event::Served { served } => json!({"t": "modele", "nom": served}),
        Event::Usage {
            prompt_tokens,
            completion_tokens,
        } => json!({"t": "usage", "entree": prompt_tokens, "sortie": completion_tokens}),
        Event::Hint { text, .. } => json!({"t": "indice", "texte": court(text, LIMITE_AVIS)}),
        Event::Trimmed { messages, .. } => json!({"t": "coupe", "messages": messages}),
        Event::Compacted { messages, .. } => json!({"t": "coupe", "messages": messages}),
        Event::ConversationMemoryContext { text } => {
            json!({"t": "memoire", "rappel": text.as_ref().is_some_and(|t| !t.trim().is_empty())})
        }
        Event::Stopped {
            stop,
            text,
            turns,
            ms,
            ..
        } => {
            json!({"t": "arret", "raison": raison(stop), "phrase": stop.phrase(), "texte": text, "tours": turns, "ms": ms})
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ce_que_le_transport_rapporte_est_borne() {
        assert_eq!(pense("un pont"), json!({"t": "pense", "texte": "un pont"}));
        assert_eq!(
            ecrit(1, "a", "game_edit", "{\"op"),
            json!({"t": "ecrit", "rang": 1, "id": "a", "nom": "game_edit", "taille": 4, "entree": "{\"op"})
        );
        let long = "x".repeat(5_000);
        let vu = ecrit(0, "", "game_replace", &long);
        assert_eq!(vu["taille"], 5_000);
        assert_eq!(
            vu["entree"].as_str().unwrap().chars().count(),
            LIMITE_ENTREE + 1,
            "coupé, et le dit"
        );
        assert_eq!(avis("Retenu")["t"], "avis");
    }
}
