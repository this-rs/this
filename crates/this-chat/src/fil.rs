//! Le fil d'une conversation avec un harnais, reconstruit depuis ses événements.
//!
//! Pur : ni DOM, ni réseau, ni horloge. Un hôte lui donne les événements dans l'ordre
//! ([`Fil::recevoir`], forme décrite dans [`crate::evenement`]) et relit des **lignes**
//! ([`Fil::lignes`]) au contrat de la brique `message` de `this-ui` : `role`, `contenu`,
//! `etat`, `journal`. C'est ce contrat que l'Atelier nourrit ; le fil se dessine donc
//! pareil partout.

use serde_json::{Value, json};

/// Qui parle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Personne,
    Agent,
}

/// Où en est un appel d'outil.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EtatOutil {
    /// Le modèle est encore en train d'écrire l'appel : son rang dans le tour, et le nombre
    /// de caractères d'arguments arrivés.
    Ecrit {
        rang: u64,
        taille: u64,
    },
    EnCours,
    Fait,
    SansEffet,
    Refuse,
    Echec,
    /// Le run s'est arrêté avant le résultat.
    Coupe,
}

impl EtatOutil {
    /// L'état dans les mots que `this-ui` sait teinter.
    pub fn mot(&self) -> &'static str {
        match self {
            Self::Ecrit { .. } | Self::EnCours => "en cours",
            Self::Fait => "fait",
            Self::SansEffet => "sans effet",
            Self::Refuse => "refusé",
            Self::Echec => "échec",
            Self::Coupe => "interrompu",
        }
    }

    /// Lit un état gardé par un hôte (`fait`, `refus`, `echec`, `sans_effet`, autre = coupé).
    pub fn garde(mot: &str) -> Self {
        match mot {
            "fait" => Self::Fait,
            "refus" | "refusé" => Self::Refuse,
            "echec" | "échec" => Self::Echec,
            "sans_effet" | "sans effet" => Self::SansEffet,
            _ => Self::Coupe,
        }
    }
}

/// Une étape du travail de l'agent dans un message, dans l'ordre où elle est arrivée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Etape {
    /// Frontière d’un tour effectivement annoncé par le moteur.
    Tour(u32),
    /// Ce que l'agent a écrit avant de se servir d'un outil.
    Dit(String),
    /// Son raisonnement, quand le modèle le montre.
    Pense(String),
    Outil {
        id: String,
        nom: String,
        entree: String,
        etat: EtatOutil,
        resultat: String,
        ms: u64,
    },
    /// Un avis de l'hôte ou du harnais (relance, mémoire, arrêt).
    Avis(String),
    /// Une parole de la personne prise en compte en cours de run.
    Intervention(String),
}

/// Un message du fil.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub texte: String,
    pub etapes: Vec<Etape>,
    pub en_cours: bool,
    pub tour: u32,
    pub modele: Option<String>,
    pub duree_ms: u64,
}

impl Message {
    pub fn personne(texte: impl Into<String>) -> Self {
        Self {
            id: String::new(),
            role: Role::Personne,
            texte: texte.into(),
            etapes: Vec::new(),
            en_cours: false,
            tour: 0,
            modele: None,
            duree_ms: 0,
        }
    }

    pub fn agent(texte: impl Into<String>) -> Self {
        Self {
            role: Role::Agent,
            ..Self::personne(texte)
        }
    }

    pub fn avec_etapes(mut self, etapes: Vec<Etape>) -> Self {
        self.etapes = etapes;
        self
    }

    pub fn avec_modele(mut self, modele: Option<String>) -> Self {
        self.modele = modele;
        self
    }

    pub fn avec_duree(mut self, ms: u64) -> Self {
        self.duree_ms = ms;
        self
    }
}

/// Un message écrit pendant que l'agent travaille : il attend le tour suivant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnFile {
    pub id: u64,
    pub texte: String,
}

/// Pourquoi et comment un run s'est arrêté.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arret {
    /// `termine`, `budget`, `bloque`, `echec`, `annule`, `interrompu`.
    pub raison: String,
    pub phrase: String,
    pub tours: u32,
    pub ms: u64,
}

impl Arret {
    pub fn normal(&self) -> bool {
        self.raison == "termine"
    }
}

/// Ce que l'hôte peut vouloir faire après un événement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effet {
    Rien,
    /// Une parole de la personne est entrée dans le fil.
    Personne(String),
    /// Un outil a rendu son résultat ; `effet` : ni refusé, ni en échec, ni sans effet.
    Outil {
        nom: String,
        effet: bool,
    },
    /// Le run s'est arrêté ; le texte est la réponse de l'agent.
    Arret(String),
}

/// Comment dire un appel d'outil à la personne : (nom, entrée JSON) → libellé.
pub type Libelle<'a> = &'a dyn Fn(&str, &str) -> String;

const ANNONCE: &str = "annonce";

/// Le fil : ses messages, la file d'attente, et les mesures du run en cours ou du dernier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fil {
    pub messages: Vec<Message>,
    pub file: Vec<EnFile>,
    pub modele: Option<String>,
    pub jetons_entree: u64,
    pub jetons_sortie: u64,
    /// Des souvenirs d'échanges passés ont été rappelés pour ce run.
    pub rappel: bool,
    /// Des messages anciens sont sortis du contexte.
    pub coupes: u64,
    pub arret: Option<Arret>,
    suivant: u64,
    /// Le numéro du dernier événement numéroté appliqué (voir [`Fil::recevoir_numerote`]).
    vu: u64,
}

fn court(texte: &str, limite: usize) -> String {
    if texte.chars().count() <= limite {
        return texte.to_owned();
    }
    let mut c: String = texte.chars().take(limite).collect();
    c.push('…');
    c
}

impl Fil {
    pub fn new() -> Self {
        Self::default()
    }

    /// Remplace les messages par un historique gardé par l'hôte (les mesures repartent).
    pub fn poser(&mut self, messages: Vec<Message>) {
        *self = Self {
            modele: self.modele.take(),
            suivant: self.suivant,
            ..Self::default()
        };
        for message in messages {
            self.pousser(message);
        }
    }

    fn pousser(&mut self, mut message: Message) {
        if message.id.is_empty() {
            self.suivant += 1;
            message.id = format!("m{}", self.suivant);
        }
        self.messages.push(message);
    }

    /// La personne vient d'envoyer : sa parole se voit tout de suite, avant que le harnais
    /// la confirme. Pendant un run, rien n'est annoncé : le harnais dira qu'il la tient en file.
    pub fn annoncer(&mut self, texte: &str) {
        if self.en_cours() {
            return;
        }
        self.retirer_l_annonce();
        self.messages.push(Message {
            id: ANNONCE.into(),
            ..Message::personne(texte)
        });
    }

    /// L'envoi a échoué avant d'atteindre le harnais : l'annonce disparaît.
    pub fn retirer_l_annonce(&mut self) {
        self.messages.retain(|m| m.id != ANNONCE);
    }

    /// Un run est en cours : le dernier message de l'agent n'est pas terminé.
    pub fn en_cours(&self) -> bool {
        self.messages
            .last()
            .is_some_and(|m| m.role == Role::Agent && m.en_cours)
    }

    pub fn est_vide(&self) -> bool {
        self.messages.is_empty()
    }

    fn courant(&mut self) -> &mut Message {
        if !self.en_cours() {
            self.pousser(Message {
                en_cours: true,
                ..Message::agent("")
            });
        }
        self.messages
            .last_mut()
            .expect("un message vient d'être posé")
    }

    /// Ce que l'agent a écrit avant un outil passe dans son journal ; le contenu du message
    /// reste ce qu'il dit en dernier.
    fn ranger_le_texte(message: &mut Message) {
        let texte = std::mem::take(&mut message.texte);
        if !texte.trim().is_empty() {
            message.etapes.push(Etape::Dit(texte));
        }
    }

    /// Un appel resté « en train de s'écrire » n'a jamais été lancé (tour rejoué, flux coupé).
    fn oublier_les_appels_inacheves(message: &mut Message) {
        message.etapes.retain(|e| {
            !matches!(
                e,
                Etape::Outil {
                    etat: EtatOutil::Ecrit { .. },
                    ..
                }
            )
        });
    }

    /// Le numéro du dernier événement numéroté appliqué ; 0 si aucun.
    pub fn vu(&self) -> u64 {
        self.vu
    }

    /// Applique un événement que la coquille a numéroté (voir [`crate::journal`]) : un numéro
    /// déjà vu est ignoré, de sorte qu'un rattrapage et le direct peuvent se recouvrir sans que
    /// rien soit compté deux fois. Le numéro 0 veut dire « non numéroté » : toujours appliqué.
    pub fn recevoir_numerote(&mut self, numero: u64, evenement: &Value) -> Effet {
        if numero != 0 {
            if numero <= self.vu {
                return Effet::Rien;
            }
            self.vu = numero;
        }
        self.recevoir(evenement)
    }

    /// Applique un événement (voir [`crate::evenement`]).
    pub fn recevoir(&mut self, evenement: &Value) -> Effet {
        let texte = |cle: &str| evenement[cle].as_str().unwrap_or("").to_owned();
        match evenement["t"].as_str().unwrap_or("") {
            "personne" => {
                let dit = texte("texte");
                self.retirer_l_annonce();
                if self.en_cours() {
                    // Une parole prise en compte en cours de run : elle s'inscrit dans le tour.
                    let message = self.courant();
                    Self::ranger_le_texte(message);
                    message.etapes.push(Etape::Intervention(dit.clone()));
                } else {
                    self.arret = None;
                    (
                        self.jetons_entree,
                        self.jetons_sortie,
                        self.rappel,
                        self.coupes,
                    ) = (0, 0, false, 0);
                    self.pousser(Message::personne(dit.clone()));
                    self.pousser(Message {
                        en_cours: true,
                        ..Message::agent("")
                    });
                }
                return Effet::Personne(dit);
            }
            "file" => {
                self.file = evenement["messages"]
                    .as_array()
                    .map(|liste| {
                        liste
                            .iter()
                            .map(|m| EnFile {
                                id: m["id"].as_u64().unwrap_or(0),
                                texte: m["texte"].as_str().unwrap_or("").to_owned(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "tour" => {
                let n = evenement["n"].as_u64().unwrap_or(0) as u32;
                let message = self.courant();
                if n > message.tour {
                    Self::oublier_les_appels_inacheves(message);
                    Self::ranger_le_texte(message);
                    message.tour = n;
                    message.etapes.push(Etape::Tour(n));
                }
            }
            "texte" => self.courant().texte.push_str(&texte("texte")),
            "pense" => {
                let message = self.courant();
                match message.etapes.last_mut() {
                    Some(Etape::Pense(courant)) => courant.push_str(&texte("texte")),
                    _ => message.etapes.push(Etape::Pense(texte("texte"))),
                }
            }
            "ecrit" => {
                let rang = evenement["rang"].as_u64().unwrap_or(0);
                let etat = EtatOutil::Ecrit {
                    rang,
                    taille: evenement["taille"].as_u64().unwrap_or(0),
                };
                let message = self.courant();
                let deja = message.etapes.iter_mut().find(|e| matches!(e, Etape::Outil { etat: EtatOutil::Ecrit { rang: r, .. }, .. } if *r == rang));
                match deja {
                    Some(Etape::Outil {
                        id,
                        nom,
                        entree,
                        etat: e,
                        ..
                    }) => {
                        (*id, *nom, *entree, *e) =
                            (texte("id"), texte("nom"), texte("entree"), etat)
                    }
                    _ => {
                        Self::ranger_le_texte(message);
                        message.etapes.push(Etape::Outil {
                            id: texte("id"),
                            nom: texte("nom"),
                            entree: texte("entree"),
                            etat,
                            resultat: String::new(),
                            ms: 0,
                        });
                    }
                }
            }
            "outil" => {
                let (id, nom) = (texte("id"), texte("nom"));
                let message = self.courant();
                // L'appel a pu se voir pendant qu'il s'écrivait : il devient l'appel lancé.
                let deja = message.etapes.iter_mut().find(|e| matches!(e, Etape::Outil { id: i, nom: n, etat: EtatOutil::Ecrit { .. }, .. } if *i == id || (i.is_empty() && *n == nom)));
                match deja {
                    Some(Etape::Outil {
                        id: i,
                        entree,
                        etat,
                        ..
                    }) => (*i, *entree, *etat) = (id, texte("entree"), EtatOutil::EnCours),
                    _ => {
                        Self::ranger_le_texte(message);
                        message.etapes.push(Etape::Outil {
                            id,
                            nom,
                            entree: texte("entree"),
                            etat: EtatOutil::EnCours,
                            resultat: String::new(),
                            ms: 0,
                        });
                    }
                }
            }
            "resultat" => {
                let id = texte("id");
                let vrai = |cle: &str| evenement[cle].as_bool().unwrap_or(false);
                let rendu = if vrai("echec") {
                    EtatOutil::Echec
                } else if vrai("refuse") {
                    EtatOutil::Refuse
                } else if vrai("inchange") {
                    EtatOutil::SansEffet
                } else {
                    EtatOutil::Fait
                };
                let effet = rendu == EtatOutil::Fait;
                let ms = evenement["ms"].as_u64().unwrap_or(0);
                let message = self.courant();
                if let Some(Etape::Outil { etat, resultat, ms: duree, .. }) =
                    message.etapes.iter_mut().rev().find(|e| matches!(e, Etape::Outil { id: i, etat: EtatOutil::EnCours, .. } if *i == id))
                {
                    (*etat, *resultat, *duree) = (rendu, texte("texte"), ms);
                }
                return Effet::Outil {
                    nom: texte("nom"),
                    effet,
                };
            }
            // La relance cite le motif dans une enveloppe technique : seule sa première ligne se lit.
            "indice" => {
                let motif = texte("texte").lines().next().unwrap_or("").to_owned();
                self.courant()
                    .etapes
                    .push(Etape::Avis(format!("Relance : {motif}")));
            }
            "avis" => {
                let avis = texte("texte");
                if !avis.trim().is_empty() {
                    // Un avis arrivé après l'arrêt (consolidation) se pose sur la réponse.
                    match self
                        .messages
                        .iter_mut()
                        .rev()
                        .find(|m| m.role == Role::Agent)
                    {
                        Some(message) => message.etapes.push(Etape::Avis(avis)),
                        None => self.courant().etapes.push(Etape::Avis(avis)),
                    }
                }
            }
            "modele" => {
                self.modele = Some(texte("nom")).filter(|m| !m.is_empty());
                let modele = self.modele.clone();
                self.courant().modele = modele;
            }
            "usage" => {
                self.jetons_entree += evenement["entree"].as_u64().unwrap_or(0);
                self.jetons_sortie += evenement["sortie"].as_u64().unwrap_or(0);
            }
            "memoire" => {
                self.rappel = self.rappel || evenement["rappel"].as_bool().unwrap_or(false)
            }
            "coupe" => self.coupes += evenement["messages"].as_u64().unwrap_or(0),
            "arret" => {
                let arret = Arret {
                    raison: texte("raison"),
                    phrase: texte("phrase"),
                    tours: evenement["tours"].as_u64().unwrap_or(0) as u32,
                    ms: evenement["ms"].as_u64().unwrap_or(0),
                };
                let dit = texte("texte");
                let message = self.courant();
                Self::oublier_les_appels_inacheves(message);
                for etape in &mut message.etapes {
                    if let Etape::Outil { etat, .. } = etape
                        && *etat == EtatOutil::EnCours
                    {
                        *etat = EtatOutil::Coupe;
                    }
                }
                if !dit.trim().is_empty() {
                    message.texte = dit;
                }
                if !arret.normal() {
                    message
                        .etapes
                        .push(Etape::Avis(format!("Arrêt : {}", arret.phrase)));
                }
                if message.texte.trim().is_empty() {
                    message.texte = arret.phrase.clone();
                }
                (message.en_cours, message.duree_ms, message.tour) =
                    (false, arret.ms, arret.tours.max(message.tour));
                let reponse = message.texte.clone();
                self.arret = Some(arret);
                return Effet::Arret(reponse);
            }
            _ => {}
        }
        Effet::Rien
    }

    /// Ce que l'agent fait en ce moment, en quelques mots ; `None` hors run.
    pub fn phase(&self, libelle: Libelle<'_>) -> Option<String> {
        let message = self
            .messages
            .last()
            .filter(|m| m.role == Role::Agent && m.en_cours)?;
        if !message.texte.is_empty() {
            return Some("Écrit…".into());
        }
        Some(match message.etapes.last() {
            Some(Etape::Outil {
                nom,
                entree,
                etat: EtatOutil::Ecrit { .. },
                ..
            }) => format!("Prépare : {}", libelle(nom, entree)),
            Some(Etape::Outil {
                nom,
                entree,
                etat: EtatOutil::EnCours,
                ..
            }) => format!("{}…", libelle(nom, entree)),
            Some(Etape::Pense(_)) => "Réfléchit…".into(),
            _ => "Attend le modèle…".into(),
        })
    }

    /// La ligne de mesure du run : tour, modèle, jetons mesurés par le moteur.
    pub fn mesure(&self) -> String {
        let mut parties = Vec::new();
        if let Some(tour) = self
            .messages
            .last()
            .filter(|m| m.role == Role::Agent && m.tour > 0)
            .map(|m| m.tour)
        {
            parties.push(format!("tour {tour}"));
        }
        if let Some(m) = &self.modele {
            parties.push(m.clone());
        }
        if self.jetons_entree + self.jetons_sortie > 0 {
            parties.push(format!(
                "{} jetons lus, {} écrits",
                self.jetons_entree, self.jetons_sortie
            ));
        }
        if self.rappel {
            parties.push("souvenirs rappelés".into());
        }
        if self.coupes > 0 {
            parties.push(format!(
                "{} anciens messages sortis du contexte",
                self.coupes
            ));
        }
        parties.join(" · ")
    }

    /// Les lignes de l'entité `message`, au contrat de la brique `message` de `this-ui`.
    pub fn lignes(&self, libelle: Libelle<'_>) -> Vec<Value> {
        self.messages.iter().map(|m| ligne(m, libelle)).collect()
    }
}

fn ligne(message: &Message, libelle: Libelle<'_>) -> Value {
    let mut tour = 0u32;
    let journal: Vec<Value> = message
        .etapes
        .iter()
        .map(|etape| match etape {
            Etape::Dit(texte) => {
                tour += 1;
                json!({"genre": "dit", "texte": texte, "tour": tour})
            }
            Etape::Pense(texte) => json!({"genre": "avis", "texte": format!("Réflexion : {}", court(texte.trim(), 400))}),
            Etape::Outil { nom, entree, etat, resultat, ms, .. } => {
                let resume = match etat {
                    EtatOutil::Ecrit { taille, .. } => format!("s’écrit… {taille} caractères"),
                    _ => court(resultat.trim(), 600),
                };
                json!({"outil": libelle(nom, entree), "etat": etat.mot(), "resume": resume, "ms": ms})
            }
            Etape::Tour(n) => json!({"genre": "avis", "texte": format!("Tour {n}")}),
            Etape::Avis(texte) => json!({"genre": "avis", "texte": texte}),
            Etape::Intervention(texte) => json!({"genre": "intervention", "texte": texte}),
        })
        .collect();
    json!({
        "id": message.id,
        "role": if message.role == Role::Personne { "utilisateur" } else { "agent" },
        "contenu": message.texte,
        "etat": if message.en_cours { "en_cours" } else { "fini" },
        "journal": journal,
        "duree": message.duree_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nom(nom: &str, _: &str) -> String {
        nom.to_owned()
    }

    fn jouer(fil: &mut Fil, evenements: Vec<Value>) -> Vec<Effet> {
        evenements.iter().map(|e| fil.recevoir(e)).collect()
    }

    #[test]
    fn un_run_devient_deux_lignes_au_contrat_du_fil() {
        let mut fil = Fil::new();
        fil.annoncer("Ajoute une tour");
        assert_eq!(
            fil.lignes(&nom)[0]["role"],
            "utilisateur",
            "la parole se voit avant la confirmation"
        );
        let effets = jouer(
            &mut fil,
            vec![
                json!({"t": "personne", "texte": "Ajoute une tour"}),
                json!({"t": "tour", "n": 1}),
                json!({"t": "pense", "texte": "Il faut "}),
                json!({"t": "pense", "texte": "lire le jeu."}),
                json!({"t": "texte", "texte": "Je regarde le jeu."}),
                json!({"t": "ecrit", "rang": 0, "id": "", "nom": "game_read", "taille": 2, "entree": "{}"}),
                json!({"t": "outil", "id": "a1", "nom": "game_read", "entree": "{}"}),
                json!({"t": "resultat", "id": "a1", "nom": "game_read", "texte": "révision 1", "refuse": false, "echec": false, "inchange": false, "ms": 4}),
                json!({"t": "tour", "n": 2}),
                json!({"t": "modele", "nom": "qwen"}),
                json!({"t": "usage", "entree": 900, "sortie": 40}),
                json!({"t": "texte", "texte": "Voilà **la tour**."}),
            ],
        );
        assert_eq!(effets[0], Effet::Personne("Ajoute une tour".into()));
        assert_eq!(
            effets[7],
            Effet::Outil {
                nom: "game_read".into(),
                effet: true
            }
        );
        assert!(fil.en_cours());
        assert_eq!(fil.phase(&nom).as_deref(), Some("Écrit…"));
        assert_eq!(fil.mesure(), "tour 2 · qwen · 900 jetons lus, 40 écrits");
        let lignes = fil.lignes(&nom);
        assert_eq!(
            lignes.len(),
            2,
            "l'annonce a été remplacée par la parole confirmée"
        );
        assert_eq!(lignes[1]["etat"], "en_cours");
        assert_eq!(lignes[1]["contenu"], "Voilà **la tour**.");
        assert_eq!(
            lignes[1]["journal"],
            json!([
                {"genre": "avis", "texte": "Tour 1"},
                {"genre": "avis", "texte": "Réflexion : Il faut lire le jeu."},
                {"genre": "dit", "texte": "Je regarde le jeu.", "tour": 1},
                {"outil": "game_read", "etat": "fait", "resume": "révision 1", "ms": 4},
                {"genre": "avis", "texte": "Tour 2"},
            ])
        );
        let fin = fil.recevoir(&json!({"t": "arret", "raison": "termine", "phrase": "terminé", "texte": "Voilà **la tour**.", "tours": 2, "ms": 3200}));
        assert_eq!(fin, Effet::Arret("Voilà **la tour**.".into()));
        assert!(!fil.en_cours() && fil.phase(&nom).is_none());
        assert_eq!(fil.lignes(&nom)[1]["etat"], "fini");
        assert_eq!(fil.lignes(&nom)[1]["duree"], 3200);
    }

    #[test]
    fn deux_tours_distincts_restent_dans_l_ordre_sans_doubler_le_rejeu() {
        let mut fil = Fil::new();
        for (i, e) in [
            json!({"t":"personne","texte":"un pont"}),
            json!({"t":"tour","n":1}),
            json!({"t":"texte","texte":"je regarde"}),
            json!({"t":"tour","n":2}),
            json!({"t":"tour","n":2}),
            json!({"t":"texte","texte":"je construis"}),
        ]
        .iter()
        .enumerate()
        {
            fil.recevoir_numerote((i + 1) as u64, e);
        }
        let m = &fil.messages[1];
        assert_eq!(
            m.etapes,
            [
                Etape::Tour(1),
                Etape::Dit("je regarde".into()),
                Etape::Tour(2)
            ]
        );
        assert_eq!(m.texte, "je construis");
    }

    #[test]
    fn un_appel_qui_s_ecrit_se_voit_puis_devient_l_appel_lance_ou_disparait() {
        let mut fil = Fil::new();
        jouer(
            &mut fil,
            vec![
                json!({"t": "personne", "texte": "x"}),
                json!({"t": "ecrit", "rang": 0, "id": "", "nom": "game_edit", "taille": 12, "entree": "{\"op"}),
                json!({"t": "ecrit", "rang": 0, "id": "a1", "nom": "game_edit", "taille": 40, "entree": "{\"operations\""}),
                json!({"t": "ecrit", "rang": 1, "id": "a2", "nom": "game_read", "taille": 2, "entree": "{}"}),
            ],
        );
        let journal = fil.lignes(&nom)[1]["journal"].clone();
        assert_eq!(
            journal[0],
            json!({"outil": "game_edit", "etat": "en cours", "resume": "s’écrit… 40 caractères", "ms": 0})
        );
        assert_eq!(
            journal.as_array().unwrap().len(),
            2,
            "un seul appel par rang"
        );
        assert_eq!(fil.phase(&nom).as_deref(), Some("Prépare : game_read"));
        fil.recevoir(
            &json!({"t": "outil", "id": "a1", "nom": "game_edit", "entree": "{\"operations\":[]}"}),
        );
        assert!(
            matches!(&fil.messages[1].etapes[0], Etape::Outil { entree, etat: EtatOutil::EnCours, .. } if entree == "{\"operations\":[]}")
        );
        // Le tour suivant commence : l'appel jamais lancé disparaît ; l'arrêt coupe l'appel en cours.
        fil.recevoir(&json!({"t": "tour", "n": 2}));
        assert!(matches!(
            fil.messages[1].etapes.as_slice(),
            [
                Etape::Outil {
                    etat: EtatOutil::EnCours,
                    ..
                },
                Etape::Tour(2)
            ]
        ));
        fil.recevoir(&json!({"t": "arret", "raison": "annule", "phrase": "annulé", "texte": "", "tours": 2, "ms": 10}));
        let ligne = &fil.lignes(&nom)[1];
        assert_eq!(
            ligne["contenu"], "annulé",
            "un arrêt sans texte dit sa raison"
        );
        assert_eq!(
            ligne["journal"],
            json!([{"outil": "game_edit", "etat": "interrompu", "resume": "", "ms": 0}, {"genre": "avis", "texte": "Tour 2"}, {"genre": "avis", "texte": "Arrêt : annulé"}])
        );
    }

    #[test]
    fn une_parole_en_cours_de_run_s_inscrit_dans_le_tour_et_la_file_se_lit() {
        let mut fil = Fil::new();
        jouer(
            &mut fil,
            vec![
                json!({"t": "personne", "texte": "un pont"}),
                json!({"t": "texte", "texte": "Je commence."}),
            ],
        );
        fil.annoncer("et une tour");
        assert_eq!(
            fil.messages.len(),
            2,
            "pendant un run, rien n'est annoncé : la file le dira"
        );
        fil.recevoir(&json!({"t": "file", "messages": [{"id": 7, "texte": "et une tour"}]}));
        assert_eq!(
            fil.file,
            vec![EnFile {
                id: 7,
                texte: "et une tour".into()
            }]
        );
        jouer(
            &mut fil,
            vec![
                json!({"t": "file", "messages": []}),
                json!({"t": "personne", "texte": "et une tour"}),
            ],
        );
        assert!(fil.file.is_empty());
        assert_eq!(fil.messages.len(), 2);
        assert_eq!(
            fil.lignes(&nom)[1]["journal"],
            json!([{"genre": "dit", "texte": "Je commence.", "tour": 1}, {"genre": "intervention", "texte": "et une tour"}])
        );
    }

    #[test]
    fn un_historique_se_pose_et_un_nouveau_run_remet_les_mesures_a_zero() {
        let mut fil = Fil::new();
        fil.poser(vec![
            Message::personne("des îles"),
            Message::agent("Trois îles.")
                .avec_modele(Some("qwen".into()))
                .avec_duree(900)
                .avec_etapes(vec![Etape::Outil {
                    id: String::new(),
                    nom: "game_edit".into(),
                    entree: "{}".into(),
                    etat: EtatOutil::garde("refus"),
                    resultat: String::new(),
                    ms: 2,
                }]),
        ]);
        assert!(!fil.en_cours() && !fil.est_vide());
        let lignes = fil.lignes(&nom);
        assert_ne!(lignes[0]["id"], lignes[1]["id"]);
        assert_eq!(lignes[1]["journal"][0]["etat"], "refusé");
        fil.jetons_entree = 10;
        fil.recevoir(&json!({"t": "personne", "texte": "encore"}));
        assert_eq!((fil.jetons_entree, fil.messages.len()), (0, 4));
        fil.recevoir(&json!({"t": "avis", "texte": "Retenu : « pas de rouge »"}));
        assert!(
            matches!(fil.messages[3].etapes.last(), Some(Etape::Avis(a)) if a.starts_with("Retenu"))
        );
        // Un envoi refusé avant le harnais retire l'annonce.
        let mut autre = Fil::new();
        autre.annoncer("x");
        autre.retirer_l_annonce();
        assert!(autre.est_vide());
    }
}
