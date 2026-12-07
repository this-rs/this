//! Composition par socle : chaque bloc de contexte entre UNE fois dans le fil, à la place
//! qu'il avait au tour où il est apparu, et n'en bouge plus.
//!
//! Le placement en queue ([`ContextPlacement::Tail`](crate::ContextPlacement::Tail)) régénère
//! le contexte et le rappel à chaque tour, en fin de fil : le moteur repréremplit alors toute la
//! queue, et elle grandit avec la conversation (mesuré dans l'Atelier : 2,9k → 6,9k jetons
//! recalculés par tour, TTFT de 3 à 26 s). Ici, le fil envoyé est la suite exacte du fil
//! précédent : les blocs déjà montrés gardent leurs octets et leur position, seul le nouveau
//! (la demande, le bloc neuf s'il y en a un) est à calculer. Banc synthétique : ~220 jetons
//! par tour, constants sur 20 tours, contre 750 → 1 100 en queue.
//!
//! Un bloc est rattaché à l'empreinte du fil qui le précède. Si ce préfixe change (nouvelle
//! conversation, fil réduit par le budget, message retiré), le socle repart de zéro : tout est
//! remontré une fois, rien n'est attaché à un fil qui n'est plus le sien.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::wire::Message;

#[derive(Debug, Default)]
pub(crate) struct Socle {
    blocs: Vec<Bloc>,
    /// Les souvenirs (leur JSON d'origine) déjà entrés dans un bloc du socle.
    vus: HashSet<String>,
    /// Les souvenirs rendus pour le tour en cours, pas encore entrés dans un bloc. Ils ne
    /// deviennent « vus » qu'au moment où leur bloc entre vraiment dans le fil.
    en_attente: Vec<String>,
}

#[derive(Debug)]
struct Bloc {
    /// Le nombre de messages du fil avant ce bloc.
    apres: usize,
    /// L'empreinte de ces messages.
    empreinte: u64,
    texte: String,
    /// Un rappel de mémoire conversationnelle (retiré du fil envoyé à un pair).
    memoire: bool,
}

/// Les empreintes cumulées : `e[i]` couvre `messages[..i]`.
fn empreintes(messages: &[Message]) -> Vec<u64> {
    let mut sortie = Vec::with_capacity(messages.len() + 1);
    let mut courante = 0u64;
    sortie.push(courante);
    for message in messages {
        let mut h = DefaultHasher::new();
        courante.hash(&mut h);
        serde_json::to_string(message)
            .unwrap_or_default()
            .hash(&mut h);
        courante = h.finish();
        sortie.push(courante);
    }
    sortie
}

impl Socle {
    /// Les souvenirs déjà montrés : le rappel ne les rend plus. Lu par les tests seuls ; le
    /// rappel consulte l'ensemble directement.
    #[cfg(test)]
    pub(crate) fn deja_vu(&self, souvenir: &str) -> bool {
        self.vus.contains(souvenir)
    }

    /// L'ensemble des souvenirs déjà montrés.
    pub(crate) fn vus(&self) -> &HashSet<String> {
        &self.vus
    }

    /// Les souvenirs que le rappel vient de rendre pour ce tour.
    pub(crate) fn proposer(&mut self, souvenirs: Vec<String>) {
        self.en_attente = souvenirs;
    }

    /// Les textes des blocs déjà dans le socle (pour la mémoire fournie et le budget).
    pub(crate) fn textes(&self) -> impl Iterator<Item = &str> {
        self.blocs.iter().map(|b| b.texte.as_str())
    }

    /// Les textes des blocs de mémoire conversationnelle.
    pub(crate) fn memoires(&self) -> Vec<String> {
        self.blocs
            .iter()
            .filter(|b| b.memoire)
            .map(|b| b.texte.clone())
            .collect()
    }

    /// Le fil à envoyer : `fil` avec les blocs du socle à leur place, puis les `nouveaux`
    /// blocs (ceux dont le texte n'y est pas déjà) entrés en fin de fil, pour de bon.
    pub(crate) fn composer(
        &mut self,
        fil: &[Message],
        nouveaux: impl IntoIterator<Item = (String, bool)>,
    ) -> Vec<Message> {
        let e = empreintes(fil);
        let intact = self
            .blocs
            .iter()
            .all(|b| b.apres <= fil.len() && e[b.apres] == b.empreinte);
        if !intact {
            // Le fil n'est plus la suite de celui des blocs : on repart de zéro.
            self.blocs.clear();
            self.vus.clear();
        }
        let mut ajoute = false;
        for (texte, memoire) in nouveaux {
            if texte.trim().is_empty() || self.blocs.iter().any(|b| b.texte == texte) {
                continue;
            }
            self.blocs.push(Bloc {
                apres: fil.len(),
                empreinte: e[fil.len()],
                texte,
                memoire,
            });
            ajoute = true;
        }
        let attente = std::mem::take(&mut self.en_attente);
        if ajoute {
            self.vus.extend(attente);
        }
        let mut sortie = Vec::with_capacity(fil.len() + self.blocs.len());
        let mut i = 0;
        for bloc in &self.blocs {
            sortie.extend(fil[i..bloc.apres].iter().cloned());
            sortie.push(Message::system(&bloc.texte));
            i = bloc.apres;
        }
        sortie.extend(fil[i..].iter().cloned());
        sortie
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fil(n: usize) -> Vec<Message> {
        (0..n)
            .map(|i| {
                if i % 2 == 0 {
                    Message::user(format!("question {i}"))
                } else {
                    Message::assistant(format!("réponse {i}"))
                }
            })
            .collect()
    }

    fn prefixe_de(a: &[Message], b: &[Message]) -> bool {
        a.len() <= b.len() && a.iter().zip(b).all(|(x, y)| x == y)
    }

    #[test]
    fn chaque_tour_prolonge_exactement_le_fil_precedent() {
        let mut socle = Socle::default();
        let t1 = socle.composer(&fil(1), [("contexte A".to_string(), false)]);
        // La réponse du tour 1 entre dans le transcript, puis vient la question 2.
        let mut envoye_1 = t1.clone();
        envoye_1.push(Message::assistant("réponse 1"));
        let t2 = socle.composer(
            &fil(3),
            [
                ("contexte A".to_string(), false),
                ("contexte B".to_string(), false),
            ],
        );
        assert!(
            prefixe_de(&envoye_1, &t2),
            "le tour 2 doit prolonger le tour 1 octet pour octet"
        );
        let t3 = socle.composer(&fil(5), [("contexte B".to_string(), false)]);
        assert!(prefixe_de(&t2, &t3));
        // A et B n'apparaissent qu'une fois chacun.
        let blocs: Vec<_> = t3
            .iter()
            .filter(|m| matches!(m, Message::System { .. }))
            .collect();
        assert_eq!(blocs.len(), 2);
    }

    #[test]
    fn un_fil_change_remet_le_socle_a_zero() {
        let mut socle = Socle::default();
        socle.proposer(vec!["souvenir".into()]);
        socle.composer(&fil(3), [("contexte A".to_string(), false)]);
        assert!(socle.deja_vu("souvenir"));
        // Nouvelle conversation : le préfixe ne correspond plus.
        let autre = vec![Message::user("autre sujet")];
        let t = socle.composer(&autre, [("contexte C".to_string(), false)]);
        assert!(!socle.deja_vu("souvenir"));
        assert_eq!(t.len(), 2);
        assert_eq!(socle.textes().collect::<Vec<_>>(), ["contexte C"]);
    }

    #[test]
    fn un_souvenir_n_est_vu_que_si_son_bloc_entre() {
        let mut socle = Socle::default();
        socle.composer(&fil(1), [("contexte A".to_string(), false)]);
        socle.proposer(vec!["souvenir".into()]);
        // Le même texte revient : aucun bloc n'entre, le souvenir n'est pas marqué vu.
        socle.composer(&fil(3), [("contexte A".to_string(), false)]);
        assert!(!socle.deja_vu("souvenir"));
    }
}
