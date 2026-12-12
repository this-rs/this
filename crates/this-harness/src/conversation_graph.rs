//! Graphe d'incidence des échanges. Une expression reprise ou une même référence
//! permet de retrouver une autre source. Cela ne crée ni fait ni jugement humain.
//!
//! L'hôte scelle une trace avec l'échange déjà masqué. À la lecture il fournit
//! seulement des sources encore autorisées. Les voisins se recalculent sur cette
//! vue : retirer un message retire aussi sa contribution à la fréquence des motifs.
//! Le format v1 décrit des observations littérales, sans ontologie métier ni
//! classement sémantique. Les empreintes servent à rapprocher, jamais à identifier
//! une personne, autoriser une lecture ou valider une citation.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{MemoryExchange, Stop};

const PER_ROLE: usize = 24;
const MAX_CHARS: usize = 4096;
/// Nombre maximal d'échanges dans une projection.
pub const WINDOW: usize = 96;
/// La trace n'est jamais un nouveau canal de texte libre.
const MAX_BYTES: usize = 4096;

type Mark = [u8; 16];

/// Liste d'incidences d'une source. Les deux rôles restent séparés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    source: Mark,
    user: BTreeSet<Mark>,
    assistant: BTreeSet<Mark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<PublicationOrder>,
}

/// Ordre local attesté par l'hôte, pas une heure civile susceptible de reculer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicationOrder {
    queue: Mark,
    input_id: u64,
    next_input_id: u64,
}

fn digest(parts: &[&str]) -> Mark {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    }
    hash.finalize()[..16].try_into().expect("SHA256")
}

fn source_key(exchange: &MemoryExchange) -> Option<Mark> {
    let identity = &exchange.identity;
    let source = exchange.source.as_ref()?;
    if exchange.stop != Stop::Done
        || exchange.user.trim().is_empty()
        || [
            &identity.entity,
            &identity.scope,
            &identity.conversation,
            &source.id,
            &source.author,
        ]
        .iter()
        .any(|part| part.trim().is_empty())
    {
        return None;
    }
    Some(digest(&[
        "source/v1",
        &identity.entity,
        &identity.scope,
        &identity.conversation,
        &source.id,
        &source.author,
    ]))
}

fn queue_key(exchange: &MemoryExchange) -> Mark {
    let identity = &exchange.identity;
    digest(&[
        "queue/v1",
        &identity.entity,
        &identity.scope,
        &identity.conversation,
        &identity.session,
    ])
}

fn marks(exchange: &MemoryExchange, text: &str) -> BTreeSet<Mark> {
    let mut result = BTreeSet::new();
    let identity = &exchange.identity;
    let mark = |kind: &str, a: &str, b: &str| {
        digest(&[
            "incidence/v1",
            &identity.entity,
            &identity.scope,
            kind,
            a,
            b,
        ])
    };
    let end = text
        .char_indices()
        .nth(MAX_CHARS)
        .map_or(text.len(), |(pos, _)| pos);
    let mut sample = &text[..end];
    if end < text.len() {
        // Ne pas indexer comme mot entier ou citation un préfixe tronqué.
        sample = sample
            .rsplit_once(char::is_whitespace)
            .map_or("", |(s, _)| s);
        // Le recul à l'espace peut lui-même couper DANS un masque complet.
        // Écarter tout suffixe qui est un début du marqueur, avant l'extraction.
        if let Some(start) = sample.rfind('[')
            && this_agent::masque::MASQUE.starts_with(&sample[start..])
        {
            sample = &sample[..start];
        }
    }
    for citation in this_agent::cite::cited_refs(sample)
        .into_iter()
        .take(PER_ROLE)
    {
        result.insert(mark("ref", &citation.token(), ""));
    }
    // Ne jamais relier deux échanges par un secret masqué ni joindre ses bords.
    for segment in sample.split(this_agent::masque::MASQUE) {
        let lower = segment.to_lowercase();
        let mut previous = None;
        for token in lower.split_whitespace() {
            if result.len() >= PER_ROLE {
                return result;
            }
            // Deux UUID différents peuvent avoir un long préfixe commun.
            // Une référence ne participe que par sa forme canonique complète.
            let word = token.trim_matches(|c: char| !c.is_alphanumeric());
            let len = word.chars().count();
            if !(3..=64).contains(&len)
                || !word.chars().any(char::is_alphabetic)
                || !word.chars().all(char::is_alphanumeric)
            {
                previous = None;
                continue;
            }
            if let Some((first, size)) = previous
                && first != word
                && size + len >= 10
            {
                result.insert(mark("pair", first, word));
            }
            previous = (!token.ends_with(['.', '!', '?', ';'])).then_some((word, len));
        }
    }
    result
}

impl Trace {
    /// À appeler sur l'échange terminé et filtré par l'hôte. Aucun effet de bord.
    /// N'atteste aucun ordre de publication : les motifs de réponse ne créent
    /// donc pas de lien sans `observe_published`.
    pub fn observe(exchange: &MemoryExchange) -> Option<Self> {
        let source = source_key(exchange)?;
        let user = marks(exchange, &exchange.user);
        let assistant = exchange
            .assistant
            .as_deref()
            .map(|text| marks(exchange, text))
            .unwrap_or_default();
        (!user.is_empty() || !assistant.is_empty()).then_some(Self {
            source,
            user,
            assistant,
            order: None,
        })
    }

    /// L'hôte atteste que la réponse complète a été publiée AVANT la capture de
    /// `next_input_id`, premier identifiant qui pourra ensuite entrer en file.
    /// Les identifiants sont croissants dans une session unique du harnais.
    /// Sans cette preuve (notamment v1 historique), seuls les liens entre entrées
    /// sont possibles. Aucun ordre n'est inféré entre sessions ou entre fils.
    pub fn observe_published(exchange: &MemoryExchange, next_input_id: u64) -> Option<Self> {
        let mut trace = Self::observe(exchange)?;
        if next_input_id > exchange.input_id && !exchange.identity.session.trim().is_empty() {
            trace.order = Some(PublicationOrder {
                queue: queue_key(exchange),
                input_id: exchange.input_id,
                next_input_id,
            });
        }
        Some(trace)
    }

    fn published_before(&self, other: &Self) -> bool {
        match (&self.order, &other.order) {
            (Some(a), Some(b)) => a.queue == b.queue && a.next_input_id <= b.input_id,
            _ => false,
        }
    }

    /// Une propriété de l'échange suffit. Aucun index mutable à synchroniser au rejeu.
    pub fn encode(&self) -> Option<String> {
        serde_json::to_string(self)
            .ok()
            .filter(|s| s.len() <= MAX_BYTES)
    }

    /// Une trace illisible ou rattachée à une autre source ne participe pas.
    pub fn decode(exchange: &MemoryExchange, data: &str) -> Option<Self> {
        if data.len() > MAX_BYTES {
            return None;
        }
        let trace: Self = serde_json::from_str(data).ok()?;
        (trace.source == source_key(exchange)?
            && trace.user.len() <= PER_ROLE
            && trace.assistant.len() <= PER_ROLE
            && trace.order.as_ref().is_none_or(|o| {
                o.input_id < o.next_input_id
                    && o.input_id == exchange.input_id
                    && o.queue == queue_key(exchange)
                    && !exchange.identity.session.trim().is_empty()
            }))
        .then_some(trace)
    }
}

/// Nature de l'observation. Une reprise peut aussi être une réfutation.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Link {
    SharedInput,
    ReplyThenInput,
}

/// Voisin et nombre de motifs distincts qui le relient à la source.
#[derive(Debug, PartialEq, Eq)]
pub struct Neighbor<K> {
    pub key: K,
    pub link: Link,
    pub support: usize,
}

/// Projection éphémère, indexée par les clés locales de l'hôte.
/// Les groupes se recouvrent librement. Un échange peut relier plusieurs sujets.
pub struct ConversationGraph<K> {
    rows: BTreeMap<K, (u64, Trace)>,
    incidence: BTreeMap<Mark, BTreeSet<K>>,
}

impl<K: Ord + Copy> ConversationGraph<K> {
    /// Garder les sources autorisées les plus pertinentes en tête.
    pub fn project(rows: impl IntoIterator<Item = (K, u64, Trace)>) -> Self {
        let mut graph = Self {
            rows: BTreeMap::new(),
            incidence: BTreeMap::new(),
        };
        let mut seen = BTreeSet::new();
        for (key, at, trace) in rows.into_iter().take(WINDOW) {
            if graph.rows.contains_key(&key) || !seen.insert(trace.source) {
                continue;
            }
            for mark in trace.user.union(&trace.assistant) {
                graph.incidence.entry(*mark).or_default().insert(key);
            }
            graph.rows.insert(key, (at, trace));
        }
        graph
    }

    /// Un seul saut. Les formules omniprésentes ne sont pas des ponts.
    /// Une reprise par une personne doit être postérieure à la réponse.
    pub fn neighbors(&self, seed: K) -> Vec<Neighbor<K>> {
        let Some((_, trace)) = self.rows.get(&seed) else {
            return Vec::new();
        };
        let max_degree = (self.rows.len() / 4).clamp(2, 8);
        let mut hits = BTreeMap::new();
        for mark in trace.user.union(&trace.assistant) {
            let group = &self.incidence[mark];
            if group.len() > max_degree {
                continue;
            }
            for &key in group {
                if key == seed {
                    continue;
                }
                let (_, other) = &self.rows[&key];
                let shared = trace.user.contains(mark) && other.user.contains(mark);
                let uptake = (trace.published_before(other)
                    && trace.assistant.contains(mark)
                    && other.user.contains(mark))
                    || (other.published_before(trace)
                        && other.assistant.contains(mark)
                        && trace.user.contains(mark));
                if !shared && !uptake {
                    continue;
                }
                let hit = hits.entry(key).or_insert(Neighbor {
                    key,
                    link: Link::ReplyThenInput,
                    support: 0,
                });
                if shared {
                    hit.link = Link::SharedInput;
                }
                hit.support += 1;
            }
        }
        let mut result: Vec<_> = hits.into_values().collect();
        result.sort_by_key(|n| {
            (
                std::cmp::Reverse(n.support),
                std::cmp::Reverse(self.rows[&n.key].0),
                n.key,
            )
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConversationIdentity, ConversationMessageSource};

    fn exchange(n: u64, user: &str, reply: &str) -> MemoryExchange {
        MemoryExchange {
            identity: ConversationIdentity {
                entity: "atelier".into(),
                scope: "espace".into(),
                conversation: "fil".into(),
                session: "session".into(),
            },
            input_id: n,
            source: Some(ConversationMessageSource {
                id: format!("source-{n}"),
                author: "personne".into(),
            }),
            at_ms: n,
            user: user.into(),
            assistant: Some(reply.into()),
            stop: Stop::Done,
        }
    }

    fn row(e: &MemoryExchange) -> (u64, u64, Trace) {
        (
            e.input_id,
            e.at_ms,
            Trace::observe_published(e, e.input_id + 1).unwrap(),
        )
    }

    #[test]
    fn publication_avant_entree_et_non_ordre_des_heures_civiles() {
        let a = exchange(1, "spectrographe", "prisme boréal");
        let b = exchange(2, "prisme boréal", "rotation");
        // B est déjà en file lorsque A publie : next_input_id vaut 3.
        let overlap = ConversationGraph::project([
            (1, a.at_ms, Trace::observe_published(&a, 3).unwrap()),
            row(&b),
        ]);
        assert!(overlap.neighbors(1).is_empty());
        assert!(overlap.neighbors(2).is_empty());
        let mut b = b;
        b.at_ms = 0; // Même si l'heure civile recule, l'ordre local reste probant.
        let sequential = ConversationGraph::project([row(&a), row(&b)]);
        assert_eq!(sequential.neighbors(1)[0].link, Link::ReplyThenInput);
        assert_eq!(sequential.neighbors(2)[0].key, 1);
        let echo = exchange(2, "rotation", "prisme boréal");
        assert!(
            ConversationGraph::project([row(&a), row(&echo)])
                .neighbors(1)
                .is_empty()
        );
    }

    #[test]
    fn aucune_reprise_sans_preuve_ou_entre_files_distinctes() {
        let a = exchange(1, "spectrographe", "prisme boréal");
        let mut b = exchange(2, "prisme boréal", "rotation");
        let legacy = (1, a.at_ms, Trace::observe(&a).unwrap());
        assert!(
            ConversationGraph::project([legacy, row(&b)])
                .neighbors(1)
                .is_empty()
        );
        for field in ["session", "conversation"] {
            b.identity = a.identity.clone();
            if field == "session" {
                b.identity.session = "autre".into();
            } else {
                b.identity.conversation = "autre".into();
            }
            assert!(
                ConversationGraph::project([row(&a), row(&b)])
                    .neighbors(1)
                    .is_empty()
            );
        }
        b.identity = a.identity.clone();
        let invalid = (1, a.at_ms, Trace::observe_published(&a, 1).unwrap());
        assert!(
            ConversationGraph::project([invalid, row(&b)])
                .neighbors(1)
                .is_empty()
        );
    }

    #[test]
    fn une_preuve_de_file_incoherente_est_refusee_a_la_lecture() {
        let e = exchange(1, "accord mineur", "prisme boréal");
        let trace = Trace::observe_published(&e, 2).unwrap();
        let raw = trace.encode().unwrap();
        assert_eq!(Trace::decode(&e, &raw), Some(trace.clone()));
        let mut autre = e.clone();
        autre.identity.session = "autre".into();
        assert!(Trace::decode(&autre, &raw).is_none());
        autre = e.clone();
        autre.input_id = 2;
        assert!(Trace::decode(&autre, &raw).is_none());
        let mut invalide = trace;
        invalide.order.as_mut().unwrap().next_input_id = e.input_id;
        assert!(Trace::decode(&e, &invalide.encode().unwrap()).is_none());
    }

    #[test]
    fn deux_sujets_peuvent_se_recouper_sans_les_confondre() {
        let a = exchange(1, "accord mineur", "prisme boréal");
        let b = exchange(2, "prisme boréal", "rotation");
        let c = exchange(3, "Accord MINEUR", "terce");
        let graph = ConversationGraph::project([row(&a), row(&b), row(&c)]);
        let neighbors = graph.neighbors(1);
        assert_eq!(neighbors.len(), 2);
        assert_eq!(neighbors[0].link, Link::SharedInput);
        assert_eq!(neighbors[1].link, Link::ReplyThenInput);
        assert_eq!(graph.neighbors(2).len(), 1);
        assert_eq!(graph.neighbors(3)[0].key, 1);
        assert!(
            ConversationGraph::project([row(&b), row(&c)])
                .neighbors(2)
                .is_empty()
        );
    }

    #[test]
    fn seuls_les_motifs_distinctifs_de_la_portee_comptent() {
        let a = exchange(1, "formule courante", "prisme boréal");
        let b = exchange(2, "formule courante", "prisme boréal");
        let c = exchange(3, "formule courante", "prisme boréal");
        assert!(
            ConversationGraph::project([row(&a), row(&b), row(&c)])
                .neighbors(1)
                .is_empty()
        );
        let mut autre = exchange(4, "prisme boréal", "sonate");
        autre.identity.scope = "ailleurs".into();
        assert!(
            ConversationGraph::project([row(&a), row(&autre)])
                .neighbors(1)
                .is_empty()
        );
        let avant = exchange(0, "prisme boréal", "sonate");
        assert!(
            ConversationGraph::project([row(&a), row(&avant)])
                .neighbors(1)
                .is_empty()
        );
        let masquee = exchange(8, "prisme [secret masqué] boréal", "[secret masqué]");
        assert!(Trace::observe(&masquee).is_none());
    }

    #[test]
    fn une_trace_est_bornee_sans_texte_et_attachee_a_sa_source() {
        let long: String = (0..2000).map(|i| format!("exemple{i} ")).collect();
        let mut e = exchange(9, &long, &long);
        let trace = Trace::observe(&e).unwrap();
        assert_eq!(trace.user.len(), PER_ROLE);
        let raw = trace.encode().unwrap();
        assert!(!raw.contains("exemple"));
        assert_eq!(Trace::decode(&e, &raw), Some(trace));
        assert!(Trace::decode(&e, "{}").is_none());
        assert!(Trace::decode(&e, &" ".repeat(MAX_BYTES + 1)).is_none());
        e.source.as_mut().unwrap().id.push('2');
        assert!(Trace::decode(&e, &raw).is_none());
        e.stop = Stop::Interrupted;
        assert!(Trace::observe(&e).is_none());
        e.stop = Stop::Done;
        e.source = None;
        assert!(Trace::observe(&e).is_none());
    }

    #[test]
    fn chaque_coupure_dans_un_masque_exclut_aussi_ses_fragments() {
        let masque = this_agent::masque::MASQUE;
        for coupe in 0..=masque.chars().count() {
            let padding = " ".repeat(MAX_CHARS - "prisme ".chars().count() - coupe);
            let texte = format!("{padding}prisme {masque} boréal");
            let e = exchange(1, &texte, &texte);
            assert!(Trace::observe(&e).is_none(), "coupure {coupe}");
        }
        // Ni le masque complet ni le masque coupé ne doivent joindre leurs bords.
        assert!(Trace::observe(&exchange(1, "prisme [secret masqué] boréal", "")).is_none());
    }

    #[test]
    fn frontiere_4096_caracteres_unicode_sans_mot_tronque() {
        let motif = "prisme boréal";
        let texte = format!(
            "{}{motif}",
            "\u{2003}".repeat(MAX_CHARS - motif.chars().count())
        );
        assert_eq!(texte.chars().count(), MAX_CHARS);
        assert!(texte.len() > MAX_CHARS);
        let e = exchange(1, &texte, &texte);
        let exact = Trace::observe(&e).unwrap();
        assert_eq!(exact.user.len(), 1);
        assert_eq!(exact.assistant.len(), 1);
        let plus_un = format!("{texte}x");
        assert_eq!(plus_un.chars().count(), MAX_CHARS + 1);
        assert!(Trace::observe(&exchange(1, &plus_un, &plus_un)).is_none());
        let apres = format!("prisme boréal {}accord mineur", " ".repeat(MAX_CHARS));
        let borne = Trace::observe(&exchange(1, &apres, &apres)).unwrap();
        assert_eq!(borne.user, exact.user);
        assert_eq!(borne.assistant, exact.assistant);
    }

    #[test]
    fn la_96e_source_participe_mais_pas_la_97e() {
        let mut rows: Vec<_> = (1..=97)
            .map(|i| exchange(i, &format!("motif{i} unique{i}"), ""))
            .collect();
        rows[0].user = "prisme boréal".into();
        rows[95].user = "prisme boréal".into();
        rows[1].user = "accord mineur".into();
        rows[96].user = "accord mineur".into();
        let avant = ConversationGraph::project(rows[..95].iter().map(row));
        assert!(avant.neighbors(1).is_empty());
        for count in [96, 97] {
            let graph = ConversationGraph::project(rows[..count].iter().map(row));
            assert_eq!(graph.rows.len(), WINDOW);
            assert_eq!(graph.neighbors(1)[0].key, 96);
            assert!(graph.neighbors(2).is_empty());
            assert!(graph.neighbors(97).is_empty());
        }
    }

    #[test]
    fn fixture_v1_figee_reste_lisible_sans_inventer_une_publication() {
        // Schéma et domaines de 858fa5aa, jamais régénéré par le test.
        let raw = include_str!("../tests/fixtures/conversation_graph_v1.json").trim();
        let e = exchange(1, "accord mineur", "prisme boréal");
        let old = Trace::decode(&e, raw).unwrap();
        assert_eq!(old, Trace::observe(&e).unwrap());
        assert_eq!(old.encode().as_deref(), Some(raw));
        let shared = exchange(2, "accord mineur", "rotation");
        let graph = ConversationGraph::project([(1, e.at_ms, old.clone()), row(&shared)]);
        assert_eq!(graph.neighbors(1)[0].link, Link::SharedInput);
        let uptake = exchange(2, "prisme boréal", "rotation");
        assert!(
            ConversationGraph::project([(1, e.at_ms, old), row(&uptake)])
                .neighbors(1)
                .is_empty()
        );
    }

    #[test]
    fn une_reference_commune_lie_sans_vocabulaire_partage() {
        let a = exchange(1, "Veille", "#note:0f8fad5b-d9cb-469f-a165-70867728950e");
        let b = exchange(2, "#note:0f8fad5b-d9cb-469f-a165-70867728950e", "Soleil");
        let graph = ConversationGraph::project([row(&a), row(&b), row(&b)]);
        assert_eq!(graph.neighbors(1).len(), 1);
        assert_eq!(graph.neighbors(1)[0].link, Link::ReplyThenInput);
        assert_eq!(graph.neighbors(1)[0].support, 1);
        let c = exchange(3, "#note:0f8fad5b-d9cb-469f-a165-70867728950f", "Soleil");
        assert!(
            ConversationGraph::project([row(&a), row(&c)])
                .neighbors(1)
                .is_empty()
        );
    }
}
