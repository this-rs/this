//! Le journal d'un run : de quoi rattraper un fil qu'on n'a pas vu naître.
//!
//! Une fenêtre qui s'ouvre pendant un run (un chat détaché, une page rechargée, un autre
//! appareil) n'a reçu aucun des événements d'avant : elle ne montre que ce que le disque garde,
//! c'est-à-dire les tours finis. Le run en cours, lui, n'est écrit qu'à son arrêt.
//!
//! La coquille qui fait tourner le harnais tient donc un [`Journal`] : chaque événement qu'elle
//! diffuse y est NOTÉ, et reçoit un numéro qui ne fait que croître pour sa discussion. La page
//! envoie ce numéro avec l'événement ; une fenêtre neuve demande le [`Rejeu`] (tout le run en
//! cours, dans l'ordre), l'applique avec [`crate::Fil::recevoir_numerote`], puis suit le direct :
//! ce qu'elle a déjà vu est ignoré, rien n'est compté deux fois et rien n'est perdu entre les deux.
//!
//! Le journal ne garde que le run en cours. Un run fini est écrit par l'hôte avec la
//! conversation : le rejeu est alors vide, sinon la fenêtre le montrerait deux fois. Il est
//! borné (événements et octets) : au-delà, le début s'oublie et le rejeu le dit (`tronque`).
//! Les morceaux de texte et de réflexion qui se suivent n'y font qu'une entrée.

use serde_json::Value;
use std::collections::{HashMap, VecDeque};

/// Combien d'entrées un run garde, au plus.
pub const EVENEMENTS_MAX: usize = 20_000;
/// Combien d'octets (JSON) un run garde, au plus.
pub const OCTETS_MAX: usize = 8 * 1024 * 1024;

#[derive(Debug)]
struct Run {
    /// Le numéro du dernier événement noté ; il ne revient jamais en arrière, d'un run à l'autre.
    dernier: u64,
    evenements: VecDeque<(u64, Value)>,
    octets: usize,
    /// Le début a été oublié (bornes dépassées).
    tronque: bool,
    /// Aucun run ne tourne : seule une parole (`personne`) en ouvre un autre.
    clos: bool,
}

impl Run {
    fn neuf() -> Self {
        Self {
            dernier: 0,
            evenements: VecDeque::new(),
            octets: 0,
            tronque: false,
            clos: true,
        }
    }
}

/// Ce qu'une fenêtre neuve relit pour rattraper le run en cours d'une discussion.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rejeu {
    /// Les événements du run en cours, dans l'ordre, chacun avec son numéro.
    pub evenements: Vec<(u64, Value)>,
    /// Le début du run a été oublié : le fil rattrapé commence en cours de route.
    pub tronque: bool,
}

/// Les runs en cours, une entrée par discussion (la clé est celle de l'hôte : `jeu/discussion`).
#[derive(Debug)]
pub struct Journal {
    runs: HashMap<String, Run>,
    evenements_max: usize,
    octets_max: usize,
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

fn texte_de(evenement: &Value) -> Option<(&str, &str)> {
    let t = evenement["t"]
        .as_str()
        .filter(|t| matches!(*t, "texte" | "pense"))?;
    Some((t, evenement["texte"].as_str()?))
}

fn poids(evenement: &Value) -> usize {
    evenement.to_string().len()
}

impl Journal {
    pub fn new() -> Self {
        Self::avec_bornes(EVENEMENTS_MAX, OCTETS_MAX)
    }

    pub fn avec_bornes(evenements_max: usize, octets_max: usize) -> Self {
        Self {
            runs: HashMap::new(),
            evenements_max: evenements_max.max(1),
            octets_max: octets_max.max(1),
        }
    }

    /// Note un événement de la discussion `cle` et rend son numéro (1, 2, 3… sans jamais
    /// repartir de zéro pour cette discussion). Seule une parole (`personne`) ouvre un run : elle
    /// oublie l'ancien. Ce qui arrive quand rien ne tourne (un avis après l'arrêt) est numéroté,
    /// mais ni gardé ni rejoué.
    pub fn noter(&mut self, cle: &str, evenement: &Value) -> u64 {
        let run = self.runs.entry(cle.to_owned()).or_insert_with(Run::neuf);
        let genre = evenement["t"].as_str().unwrap_or("");
        run.dernier += 1;
        let numero = run.dernier;
        if run.clos {
            if genre != "personne" {
                return numero;
            }
            run.evenements.clear();
            run.octets = 0;
            run.tronque = false;
            run.clos = false;
        }
        if genre == "arret" {
            run.clos = true;
        }
        // Des morceaux de texte qui se suivent ne font qu'une entrée, au numéro du dernier ;
        // un appel en train de s'écrire remplace son état d'avant : le rejeu reste court.
        if let Some((vu, precedent)) = run.evenements.back_mut() {
            if let (Some((t, ajout)), Some((tp, avant))) = (
                texte_de(evenement),
                texte_de(precedent).map(|(t, a)| (t.to_owned(), a.len())),
            ) {
                if tp == t {
                    let fusion = format!("{}{ajout}", precedent["texte"].as_str().unwrap_or(""));
                    run.octets = run.octets + fusion.len() - avant;
                    precedent["texte"] = Value::String(fusion);
                    *vu = numero;
                    Self::borner(run, self.evenements_max, self.octets_max);
                    return numero;
                }
            } else if genre == "ecrit"
                && precedent["t"] == "ecrit"
                && precedent["rang"] == evenement["rang"]
            {
                run.octets = run.octets + poids(evenement) - poids(precedent);
                *precedent = evenement.clone();
                *vu = numero;
                Self::borner(run, self.evenements_max, self.octets_max);
                return numero;
            }
        }
        run.octets += poids(evenement);
        run.evenements.push_back((numero, evenement.clone()));
        Self::borner(run, self.evenements_max, self.octets_max);
        numero
    }

    fn borner(run: &mut Run, evenements_max: usize, octets_max: usize) {
        while run.evenements.len() > 1
            && (run.evenements.len() > evenements_max || run.octets > octets_max)
        {
            if let Some((_, ancien)) = run.evenements.pop_front() {
                run.octets = run.octets.saturating_sub(poids(&ancien));
                run.tronque = true;
            }
        }
    }

    /// Le run en cours de la discussion `cle`, pour une fenêtre qui s'ouvre. Vide quand rien ne
    /// tourne : un run fini est dans la conversation que l'hôte a écrite.
    pub fn rejeu(&self, cle: &str) -> Rejeu {
        match self.runs.get(cle) {
            Some(run) if !run.clos => Rejeu {
                evenements: run.evenements.iter().cloned().collect(),
                tronque: run.tronque,
            },
            _ => Rejeu::default(),
        }
    }

    /// Le journal de la discussion `cle` est oublié (discussion ou jeu supprimé).
    pub fn oublier(&mut self, cle: &str) {
        self.runs.remove(cle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fil;
    use serde_json::json;

    fn run() -> Vec<Value> {
        vec![
            json!({"t": "personne", "texte": "un pont"}),
            json!({"t": "tour", "n": 1}),
            json!({"t": "texte", "texte": "Je com"}),
            json!({"t": "texte", "texte": "mence."}),
            json!({"t": "outil", "id": "a", "nom": "game_read", "entree": "{}"}),
            json!({"t": "resultat", "id": "a", "nom": "game_read", "texte": "ok", "refuse": false, "echec": false, "inchange": false, "ms": 3}),
            json!({"t": "tour", "n": 2}),
            json!({"t": "pense", "texte": "Les piliers "}),
            json!({"t": "pense", "texte": "d'abord."}),
        ]
    }

    fn fil_de(evenements: &[Value]) -> Fil {
        let mut f = Fil::new();
        for e in evenements {
            f.recevoir(e);
        }
        f
    }

    #[test]
    fn les_numeros_croissent_par_discussion_et_les_morceaux_de_texte_se_fondent() {
        let mut j = Journal::new();
        let numeros: Vec<u64> = run().iter().map(|e| j.noter("jeu/a", e)).collect();
        assert_eq!(numeros, (1..=9).collect::<Vec<_>>());
        assert_eq!(
            j.noter("jeu/b", &json!({"t": "personne", "texte": "x"})),
            1,
            "une autre discussion compte à part"
        );
        let r = j.rejeu("jeu/a");
        assert_eq!(
            r.evenements.len(),
            7,
            "deux paires de morceaux ne font qu'une entrée chacune"
        );
        assert!(!r.tronque);
        assert_eq!(
            r.evenements[2],
            (4, json!({"t": "texte", "texte": "Je commence."})),
            "l'entrée fondue porte le dernier numéro"
        );
        assert_eq!(r.evenements.last().unwrap().0, 9);
    }

    #[test]
    fn un_rejeu_donne_le_meme_fil_que_le_direct() {
        let evenements = run();
        let mut j = Journal::new();
        for e in &evenements {
            j.noter("c", e);
        }
        let mut neuve = Fil::new();
        for (n, e) in j.rejeu("c").evenements {
            neuve.recevoir_numerote(n, &e);
        }
        assert_eq!(neuve.messages, fil_de(&evenements).messages);
        assert_eq!(neuve.vu(), 9);
    }

    #[test]
    fn rattraper_puis_suivre_le_direct_ne_compte_rien_deux_fois() {
        let evenements = run();
        let mut j = Journal::new();
        let numerotes: Vec<(u64, Value)> = evenements
            .iter()
            .map(|e| (j.noter("c", e), e.clone()))
            .collect();
        // Le direct arrive pendant le rattrapage : les derniers événements sont reçus d'abord,
        // puis le rejeu entier, puis encore deux du direct déjà couverts par le rejeu.
        let mut neuve = Fil::new();
        let rejeu = j.rejeu("c").evenements;
        for (n, e) in &rejeu {
            neuve.recevoir_numerote(*n, e);
        }
        for (n, e) in &numerotes[6..] {
            assert_eq!(
                neuve.recevoir_numerote(*n, e),
                crate::Effet::Rien,
                "déjà vu : ignoré"
            );
        }
        let suite = json!({"t": "pense", "texte": " Puis le tablier."});
        let n = j.noter("c", &suite);
        neuve.recevoir_numerote(n, &suite);
        let mut attendu = fil_de(&evenements);
        attendu.recevoir(&suite);
        assert_eq!(neuve.messages, attendu.messages);
    }

    #[test]
    fn un_run_fini_ne_se_rejoue_pas_et_le_suivant_repart_propre() {
        let mut j = Journal::new();
        j.noter("c", &json!({"t": "personne", "texte": "un"}));
        j.noter("c", &json!({"t": "arret", "raison": "termine", "phrase": "terminé", "texte": "ok", "tours": 1, "ms": 5}));
        assert_eq!(
            j.rejeu("c"),
            Rejeu::default(),
            "fini : la conversation écrite par l'hôte le porte"
        );
        let n = j.noter("c", &json!({"t": "personne", "texte": "deux"}));
        assert_eq!(n, 3, "les numéros ne repartent pas de zéro");
        let r = j.rejeu("c");
        assert_eq!(r.evenements.len(), 1, "l'ancien run est oublié");
        assert_eq!(r.evenements[0].0, 3);
    }

    #[test]
    fn au_dela_des_bornes_le_debut_s_oublie_et_le_rejeu_le_dit() {
        let mut j = Journal::avec_bornes(3, usize::MAX);
        j.noter("c", &json!({"t": "personne", "texte": "x"}));
        for i in 0..5 {
            j.noter("c", &json!({"t": "tour", "n": i}));
        }
        let r = j.rejeu("c");
        assert!(r.tronque);
        assert_eq!(
            r.evenements.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            vec![4, 5, 6]
        );
        let mut j = Journal::avec_bornes(100, 120);
        j.noter("c", &json!({"t": "personne", "texte": "x"}));
        for i in 0..20 {
            j.noter("c", &json!({"t": "tour", "n": i}));
        }
        let r = j.rejeu("c");
        assert!(r.tronque && r.evenements.len() < 20 && r.evenements.last().unwrap().0 == 21);
        j.oublier("c");
        assert_eq!(j.rejeu("c"), Rejeu::default());
    }

    #[test]
    fn un_appel_qui_s_ecrit_remplace_son_etat_d_avant() {
        let mut j = Journal::new();
        j.noter("c", &json!({"t": "personne", "texte": "x"}));
        j.noter("c", &json!({"t": "ecrit", "rang": 0, "id": "a", "nom": "game_edit", "taille": 10, "entree": "{"}));
        j.noter("c", &json!({"t": "ecrit", "rang": 0, "id": "a", "nom": "game_edit", "taille": 400, "entree": "{\"operations\""}));
        j.noter("c", &json!({"t": "ecrit", "rang": 1, "id": "b", "nom": "game_edit", "taille": 5, "entree": "{"}));
        let r = j.rejeu("c");
        assert_eq!(
            r.evenements.len(),
            3,
            "l'appel de rang 0 n'a qu'une entrée, celle de rang 1 est à part"
        );
        assert_eq!(r.evenements[1].1["taille"], 400);
        assert_eq!(r.evenements[1].0, 3, "au numéro de sa dernière mise à jour");
    }

    #[test]
    fn rien_ne_s_ouvre_sans_parole_et_un_avis_tardif_n_ouvre_pas_de_run() {
        let mut j = Journal::new();
        assert_eq!(
            j.noter("c", &json!({"t": "avis", "texte": "avant tout"})),
            1,
            "numéroté"
        );
        assert_eq!(j.rejeu("c"), Rejeu::default(), "mais rien ne tourne");
        j.noter("c", &json!({"t": "personne", "texte": "x"}));
        j.noter("c", &json!({"t": "arret", "raison": "termine", "phrase": "terminé", "texte": "ok", "tours": 1, "ms": 5}));
        j.noter(
            "c",
            &json!({"t": "avis", "texte": "il retient quelque chose"}),
        );
        assert_eq!(
            j.rejeu("c"),
            Rejeu::default(),
            "un avis après l'arrêt ne fait pas un run à rejouer"
        );
    }
}
