//! Les **vues déclarées** du parcours de compte et de l'écran « Compte », pour toute app
//! `this` : le même arbre est rendu par `this-ui` sur Mac (panneau centré) et sur iPhone
//! (plein écran).
//!
//! Ce module ne dessine rien et n'appelle rien. Il fournit :
//!
//! - [`descripteur_des_vues`] : le `ModuleDescriptor` `compte` — ses entités (fournies par
//!   l'HÔTE, jamais par un store), ses opérations, ses actions et ses neuf vues : les huit
//!   étapes du [`Parcours`](crate::Parcours) (`compte_bienvenue` … `compte_fin`) et l'écran
//!   [`VUE_COMPTE`]. Il passe `check` comme tout module ;
//! - [`EcranCompte`] : l'état de la page (étape, saisies, attente, erreur, délai de renvoi
//!   imposé par le serveur) et sa projection en lignes ([`EcranCompte::lignes`]) ;
//! - [`Geste`] : ce que la personne demande, décodé depuis une intention de la vue
//!   ([`geste_d_invocation`], [`geste_d_edition`]) ; l'hôte l'exécute avec les commandes
//!   natives du client (`this-account-client`) ;
//! - [`message_d_erreur`] : la phrase montrée pour une [`ErreurPage`].
//!
//! **Ce qui ne passe jamais ici** : un code de vérification. La saisie du code est une
//! brique `secret` à six cases ([`SECRET_CODE`]) : la valeur suit le chemin des secrets de
//! l'hôte (`Intent::SecretEntry` → commande native `compte_verifier`), elle n'entre dans
//! aucune ligne, aucun champ d'[`EcranCompte`] et aucun état persisté. Aucun jeton non plus :
//! la page ne reçoit que [`EtatCompte`].

use serde_json::{Value, json};
use this_descriptor::{ContractError, ModuleDescriptor};

use crate::page::{ErreurPage, EtapeParcours, EtatCompte};
use crate::parcours::{Etape, Evenement, Parcours};

/// Le nom du module des vues de compte.
pub const MODULE: &str = "compte";
/// Sa version (semver) : elle suit le vocabulaire des vues qu'il emploie.
pub const VERSION: &str = "0.1.0";

/// L'entité à UNE ligne qui porte l'état du parcours (fournie par l'hôte).
pub const ENTITE_PARCOURS: &str = "compte_parcours";
/// Les identifiants vérifiés du compte (téléphone, email).
pub const ENTITE_IDENTIFIANT: &str = "compte_identifiant";
/// Les appareils du compte.
pub const ENTITE_APPAREIL: &str = "compte_appareil";
/// Les identités rattachées (forge, atrium, voix…).
pub const ENTITE_IDENTITE: &str = "compte_identite";
/// Toutes les entités de ce module : l'hôte les fournit et applique leurs gestes.
pub const ENTITES: [&str; 4] = [
    ENTITE_PARCOURS,
    ENTITE_IDENTIFIANT,
    ENTITE_APPAREIL,
    ENTITE_IDENTITE,
];

/// Le nom du secret « code de vérification » (brique `secret` à six cases).
pub const SECRET_CODE: &str = "compte-code";
/// Le nombre de chiffres d'un code (voir `challenge`).
pub const CHIFFRES_DU_CODE: u8 = 6;

/// L'écran « Compte » des réglages.
pub const VUE_COMPTE: &str = "compte";

/// Le nom de la vue d'une étape du parcours : `compte_<étape>`.
pub fn vue_de(etape: Etape) -> &'static str {
    match etape {
        Etape::Bienvenue => "compte_bienvenue",
        Etape::Identifiant => "compte_identifiant",
        Etape::Code => "compte_code",
        Etape::Pseudo => "compte_pseudo",
        Etape::Naissance => "compte_naissance",
        Etape::Rattachement => "compte_rattachement",
        Etape::Preferences => "compte_preferences",
        Etape::Fin => "compte_fin",
    }
}

// ── Le descripteur ─────────────────────────────────────────────────────────────────────

fn champs(noms: &[(&str, &str)]) -> Value {
    Value::Array(
        noms.iter()
            .map(|(n, ty)| json!({ "name": n, "ty": ty }))
            .collect(),
    )
}

fn feuille(brique: Value) -> Value {
    json!({ "type": "leaf", "brick": brique })
}

fn si(champ: &str, valeur: Value, enfant: Value) -> Value {
    json!({ "type": "when", "entity": ENTITE_PARCOURS,
            "filter": { "cmp": { "field": champ, "op": "eq", "value": valeur } },
            "child": enfant })
}

fn bouton(action: &str) -> Value {
    feuille(json!({ "type": "button", "entity": ENTITE_PARCOURS, "action": action }))
}

fn texte(champ: &str) -> Value {
    feuille(json!({ "type": "text", "entity": ENTITE_PARCOURS, "field": champ }))
}

fn legende(champ: &str) -> Value {
    feuille(json!({ "type": "caption", "entity": ENTITE_PARCOURS, "field": champ }))
}

fn avis(ton: &str, champ: &str) -> Value {
    feuille(json!({ "type": "notice", "tone": ton, "entity": ENTITE_PARCOURS, "field": champ }))
}

fn banniere(texte: &str) -> Value {
    feuille(json!({ "type": "banner", "tone": "info", "text": texte }))
}

/// Ce que toute étape porte : la progression, le hors-ligne (avec « Réessayer »), l'attente
/// et l'erreur. L'erreur est un avis `error` : la brique de code se secoue quand il apparaît.
fn etape(nom: &str, titre: &str, corps: Vec<Value>) -> Value {
    let mut enfants = vec![
        legende("progression"),
        feuille(
            json!({ "type": "notice", "tone": "warning", "entity": ENTITE_PARCOURS,
                        "field": "hors_ligne", "action": "reessayer", "label": "Réessayer" }),
        ),
    ];
    enfants.extend(corps);
    enfants.push(avis("info", "attente"));
    enfants.push(avis("error", "erreur"));
    json!({ "name": nom, "surface": "main", "title": titre,
            "look": { "accent": "primary", "transition": "slide" },
            "root": { "type": "stack", "children": enfants } })
}

/// Le manifeste JSON du module `compte` (relu par [`descripteur_des_vues`]).
pub fn manifeste_des_vues() -> Value {
    let parcours = champs(&[
        ("etape", "string"),
        ("progression", "string"),
        ("mode", "string"),
        ("telephone", "string"),
        ("email", "string"),
        ("destination", "string"),
        ("renvoi", "string"),
        ("renvoi_possible", "bool"),
        ("pseudo", "string"),
        ("pseudo_etat", "string"),
        ("pseudo_libre", "bool"),
        ("naissance", "string"),
        ("naissance_facultative", "bool"),
        ("atrium", "string"),
        ("atrium_detecte", "bool"),
        ("lecture_auto", "bool"),
        ("fin_titre", "string"),
        ("fin_texte", "string"),
        ("attente", "string"),
        ("erreur", "string"),
        ("hors_ligne", "string"),
        ("connecte", "bool"),
        ("identite", "string"),
        ("resume", "string"),
    ]);
    let invoque = |nom: &str, operation: &str, entite: &str, libelle: &str| {
        json!({ "name": nom, "kind": "invoke", "operation": operation,
                "entity": entite, "label": libelle })
    };
    let operations: Vec<Value> = [
        ("commencer", ENTITE_PARCOURS, "Commencer"),
        (
            "mode_telephone",
            ENTITE_PARCOURS,
            "Utiliser un numéro de téléphone",
        ),
        ("mode_email", ENTITE_PARCOURS, "Utiliser une adresse email"),
        ("envoyer_code", ENTITE_PARCOURS, "Recevoir un code"),
        ("renvoyer_code", ENTITE_PARCOURS, "Renvoyer le code"),
        ("retour", ENTITE_PARCOURS, "Retour"),
        ("choisir_pseudo", ENTITE_PARCOURS, "Continuer"),
        ("valider_naissance", ENTITE_PARCOURS, "Créer mon compte"),
        (
            "passer_naissance",
            ENTITE_PARCOURS,
            "Passer et créer mon compte",
        ),
        ("continuer_rattachement", ENTITE_PARCOURS, "Continuer"),
        ("terminer_preferences", ENTITE_PARCOURS, "Terminer"),
        ("entrer", ENTITE_PARCOURS, "C'est parti"),
        ("reessayer", ENTITE_PARCOURS, "Réessayer"),
        ("se_deconnecter", ENTITE_PARCOURS, "Se déconnecter"),
        ("revoquer", ENTITE_APPAREIL, "Révoquer"),
    ]
    .iter()
    .map(|(n, e, l)| json!({ "name": n, "entity": e, "label": l }))
    .collect();
    let actions: Vec<Value> = vec![
        invoque("commencer", "commencer", ENTITE_PARCOURS, "Commencer"),
        invoque(
            "mode_telephone",
            "mode_telephone",
            ENTITE_PARCOURS,
            "Utiliser plutôt un téléphone",
        ),
        invoque(
            "mode_email",
            "mode_email",
            ENTITE_PARCOURS,
            "Utiliser plutôt un email",
        ),
        invoque(
            "envoyer_code",
            "envoyer_code",
            ENTITE_PARCOURS,
            "Recevoir un code",
        ),
        invoque(
            "renvoyer_code",
            "renvoyer_code",
            ENTITE_PARCOURS,
            "Renvoyer le code",
        ),
        invoque("retour", "retour", ENTITE_PARCOURS, "Retour"),
        invoque(
            "changer_identifiant",
            "retour",
            ENTITE_PARCOURS,
            "Changer d'identifiant",
        ),
        invoque(
            "choisir_pseudo",
            "choisir_pseudo",
            ENTITE_PARCOURS,
            "Continuer",
        ),
        invoque(
            "valider_naissance",
            "valider_naissance",
            ENTITE_PARCOURS,
            "Créer mon compte",
        ),
        invoque(
            "passer_naissance",
            "passer_naissance",
            ENTITE_PARCOURS,
            "Passer et créer mon compte",
        ),
        invoque(
            "continuer_rattachement",
            "continuer_rattachement",
            ENTITE_PARCOURS,
            "Continuer",
        ),
        invoque(
            "terminer_preferences",
            "terminer_preferences",
            ENTITE_PARCOURS,
            "Terminer",
        ),
        invoque("entrer", "entrer", ENTITE_PARCOURS, "C'est parti"),
        invoque("reessayer", "reessayer", ENTITE_PARCOURS, "Réessayer"),
        invoque(
            "se_deconnecter",
            "se_deconnecter",
            ENTITE_PARCOURS,
            "Se déconnecter",
        ),
        invoque("revoquer_appareil", "revoquer", ENTITE_APPAREIL, "Révoquer"),
    ];

    let vues = vec![
        etape(
            vue_de(Etape::Bienvenue),
            "Bienvenue",
            vec![
                banniere(
                    "Un seul compte pour retrouver tes réglages, tes voix et tes appareils, sur Mac comme sur iPhone. Pas de mot de passe : un code à usage unique suffit.",
                ),
                bouton("commencer"),
            ],
        ),
        etape(
            vue_de(Etape::Identifiant),
            "Ton numéro ou ton email",
            vec![
                banniere("On t'envoie un code à six chiffres pour vérifier que c'est bien toi."),
                si(
                    "mode",
                    json!("telephone"),
                    feuille(json!({ "type": "field", "entity": ENTITE_PARCOURS,
                                    "field": "telephone", "input": "phone",
                                    "label": "Numéro de téléphone" })),
                ),
                si(
                    "mode",
                    json!("email"),
                    feuille(json!({ "type": "field", "entity": ENTITE_PARCOURS,
                                    "field": "email", "input": "text",
                                    "label": "Adresse email" })),
                ),
                bouton("envoyer_code"),
                si("mode", json!("telephone"), bouton("mode_email")),
                si("mode", json!("email"), bouton("mode_telephone")),
                bouton("retour"),
            ],
        ),
        etape(
            vue_de(Etape::Code),
            "Le code reçu",
            vec![
                texte("destination"),
                feuille(json!({ "type": "secret", "name": SECRET_CODE,
                                "label": "Code de vérification", "cells": CHIFFRES_DU_CODE,
                                "hint": "Il part tout seul au sixième chiffre." })),
                legende("renvoi"),
                si("renvoi_possible", json!(true), bouton("renvoyer_code")),
                bouton("changer_identifiant"),
            ],
        ),
        etape(
            vue_de(Etape::Pseudo),
            "Ton pseudo",
            vec![
                banniere(
                    "3 à 30 caractères : lettres minuscules, chiffres et _. Il te représente auprès des autres.",
                ),
                feuille(
                    json!({ "type": "field", "entity": ENTITE_PARCOURS, "field": "pseudo",
                                "input": "live", "label": "Pseudo" }),
                ),
                legende("pseudo_etat"),
                si("pseudo_libre", json!(true), bouton("choisir_pseudo")),
            ],
        ),
        etape(
            vue_de(Etape::Naissance),
            "Ta date de naissance",
            vec![
                banniere(
                    "Elle sert seulement à vérifier l'âge minimal. Elle n'est montrée à personne.",
                ),
                feuille(
                    json!({ "type": "field", "entity": ENTITE_PARCOURS, "field": "naissance",
                                "input": "date", "label": "Date de naissance" }),
                ),
                bouton("valider_naissance"),
                si(
                    "naissance_facultative",
                    json!(true),
                    bouton("passer_naissance"),
                ),
                bouton("retour"),
            ],
        ),
        etape(
            vue_de(Etape::Rattachement),
            "Ce que tu as déjà",
            vec![texte("atrium"), bouton("continuer_rattachement")],
        ),
        etape(
            vue_de(Etape::Preferences),
            "Tes préférences",
            vec![
                banniere(
                    "Elles suivent ton compte sur tous tes appareils. Tu pourras les changer dans les réglages.",
                ),
                feuille(json!({ "type": "field", "entity": ENTITE_PARCOURS,
                                "field": "lecture_auto", "input": "toggle",
                                "label": "Lire les réponses à voix haute" })),
                bouton("terminer_preferences"),
                bouton("retour"),
            ],
        ),
        etape(
            vue_de(Etape::Fin),
            "C'est prêt",
            vec![texte("fin_titre"), texte("fin_texte"), bouton("entrer")],
        ),
        json!({ "name": VUE_COMPTE, "surface": "main", "title": "Compte",
            "root": { "type": "stack", "children": [
                feuille(json!({ "type": "notice", "tone": "warning", "entity": ENTITE_PARCOURS,
                                "field": "hors_ligne", "action": "reessayer", "label": "Réessayer" })),
                texte("identite"),
                legende("resume"),
                banniere("Identifiants"),
                feuille(json!({ "type": "list", "entity": ENTITE_IDENTIFIANT, "label": "valeur",
                                "subtitle": "detail",
                                "empty": "Aucun identifiant vérifié." })),
                banniere("Appareils"),
                feuille(json!({ "type": "list", "entity": ENTITE_APPAREIL, "label": "nom",
                                "subtitle": "detail", "empty": "Aucun appareil.",
                                "row_actions": ["revoquer_appareil"] })),
                banniere("Identités rattachées"),
                feuille(json!({ "type": "list", "entity": ENTITE_IDENTITE, "label": "sujet",
                                "subtitle": "detail",
                                "empty": "Aucune identité rattachée à ce compte." })),
                avis("info", "attente"),
                avis("error", "erreur"),
                si("connecte", json!(true), bouton("se_deconnecter")),
            ] } }),
    ];

    json!({
        "name": MODULE,
        "version": VERSION,
        "entities": [
            { "name": ENTITE_PARCOURS, "plural": "compte_parcours_etats", "kind": "data",
              "fields": parcours },
            { "name": ENTITE_IDENTIFIANT, "plural": "compte_identifiants", "kind": "data",
              "fields": champs(&[("valeur", "string"), ("detail", "string")]) },
            { "name": ENTITE_APPAREIL, "plural": "compte_appareils", "kind": "data",
              "fields": champs(&[("nom", "string"), ("detail", "string"), ("courant", "bool")]) },
            { "name": ENTITE_IDENTITE, "plural": "compte_identites", "kind": "data",
              "fields": champs(&[("sujet", "string"), ("detail", "string")]) },
        ],
        "operations": operations,
        "actions": actions,
        "views": vues,
    })
}

/// Le module `compte`, relu par le vrai `ModuleDescriptor`.
pub fn descripteur_des_vues() -> Result<ModuleDescriptor, Box<ContractError>> {
    ModuleDescriptor::from_json(&manifeste_des_vues().to_string()).map_err(Box::new)
}

// ── Les gestes ─────────────────────────────────────────────────────────────────────────

/// Comment la personne s'identifie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Telephone,
    Email,
}

/// Ce que la personne demande. L'hôte l'exécute (commandes natives), puis met
/// [`EcranCompte`] à jour.
#[derive(Debug, Clone, PartialEq)]
pub enum Geste {
    Commencer,
    Mode(Mode),
    /// Saisie du téléphone (`+33 612345678`) ou de l'email.
    Telephone(String),
    Email(String),
    /// `compte_demarrer(identifiant, indicatif?)`.
    EnvoyerCode,
    /// `compte_renvoyer`.
    RenvoyerCode,
    /// Recule d'une étape ; depuis `code`, `compte_abandonner`.
    Retour,
    /// Saisie du pseudo (débouncée par la vue) : `compte_pseudo_disponible`.
    Pseudo(String),
    ChoisirPseudo,
    Naissance(String),
    /// `compte_inscrire(pseudo, naissance)`.
    ValiderNaissance,
    /// `compte_inscrire(pseudo, None)`.
    PasserNaissance,
    ContinuerRattachement,
    LectureAuto(bool),
    /// `compte_profil_ecrire` (préférences), puis fin.
    TerminerPreferences,
    /// Le parcours est fini : l'hôte ouvre l'app.
    Entrer,
    /// Hors ligne : `compte_valider`.
    Reessayer,
    /// `compte_deconnecter`.
    SeDeconnecter,
    /// `compte_revoquer_appareil(id)`.
    RevoquerAppareil(String),
}

/// Le geste d'une action `invoke` de ces vues. `None` : l'intention n'est pas pour nous.
pub fn geste_d_invocation(entite: &str, operation: &str, ligne: Option<&str>) -> Option<Geste> {
    if entite == ENTITE_APPAREIL && operation == "revoquer" {
        return ligne.map(|id| Geste::RevoquerAppareil(id.to_string()));
    }
    if entite != ENTITE_PARCOURS {
        return None;
    }
    Some(match operation {
        "commencer" => Geste::Commencer,
        "mode_telephone" => Geste::Mode(Mode::Telephone),
        "mode_email" => Geste::Mode(Mode::Email),
        "envoyer_code" => Geste::EnvoyerCode,
        "renvoyer_code" => Geste::RenvoyerCode,
        "retour" => Geste::Retour,
        "choisir_pseudo" => Geste::ChoisirPseudo,
        "valider_naissance" => Geste::ValiderNaissance,
        "passer_naissance" => Geste::PasserNaissance,
        "continuer_rattachement" => Geste::ContinuerRattachement,
        "terminer_preferences" => Geste::TerminerPreferences,
        "entrer" => Geste::Entrer,
        "reessayer" => Geste::Reessayer,
        "se_deconnecter" => Geste::SeDeconnecter,
        _ => return None,
    })
}

/// Le geste d'une édition de champ (`texte` pour un texte, `drapeau` pour une bascule).
pub fn geste_d_edition(
    entite: &str,
    champ: &str,
    texte: Option<&str>,
    drapeau: Option<bool>,
) -> Option<Geste> {
    if entite != ENTITE_PARCOURS {
        return None;
    }
    let t = || texte.unwrap_or_default().to_string();
    Some(match champ {
        "telephone" => Geste::Telephone(t()),
        "email" => Geste::Email(t()),
        "pseudo" => Geste::Pseudo(t()),
        "naissance" => Geste::Naissance(t()),
        "lecture_auto" => Geste::LectureAuto(drapeau?),
        _ => return None,
    })
}

/// `+33 612345678` → (`612345678`, `Some("33")`) ; un email → (email, `None`).
pub fn decouper_telephone(saisie: &str) -> (String, Option<String>) {
    let saisie = saisie.trim();
    match saisie
        .strip_prefix('+')
        .and_then(|reste| reste.split_once(' '))
    {
        Some((indicatif, numero)) => (
            numero.chars().filter(|c| !c.is_whitespace()).collect(),
            Some(indicatif.to_string()),
        ),
        None => (saisie.to_string(), None),
    }
}

// ── La disponibilité du pseudo ─────────────────────────────────────────────────────────

/// Où en est la vérification du pseudo saisi.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Disponibilite {
    #[default]
    Inconnue,
    Verification,
    Libre,
    Prise,
    Invalide,
}

// ── L'état de la page ──────────────────────────────────────────────────────────────────

/// L'état de la page du compte, tenu par l'hôte. Ne contient ni jeton, ni code.
#[derive(Debug, Clone, PartialEq)]
pub struct EcranCompte {
    pub parcours: Parcours,
    pub mode: Mode,
    pub telephone: String,
    pub email: String,
    /// À qui le code a été envoyé (pour « Code envoyé au … »).
    pub destination: String,
    /// Quand le renvoi devient permis (ms Unix), d'après le délai IMPOSÉ par le serveur.
    pub renvoi_a_ms: Option<i64>,
    pub pseudo: String,
    pub disponibilite: Disponibilite,
    pub naissance: String,
    /// Une identité Atrium détectée sur l'appareil (son libellé), s'il y en a une.
    pub atrium: Option<String>,
    pub lecture_auto: bool,
    /// Une opération est en cours : sa phrase (« Envoi du code… »).
    pub attente: Option<String>,
    pub erreur: Option<String>,
    /// L'état rendu par la dernière commande native.
    pub compte: EtatCompte,
}

impl EcranCompte {
    /// Une page neuve, à l'étape `bienvenue`.
    pub fn nouveau(naissance_obligatoire: bool) -> Self {
        Self {
            parcours: Parcours::nouveau(naissance_obligatoire),
            mode: Mode::Telephone,
            telephone: String::new(),
            email: String::new(),
            destination: String::new(),
            renvoi_a_ms: None,
            pseudo: String::new(),
            disponibilite: Disponibilite::Inconnue,
            naissance: String::new(),
            atrium: None,
            lecture_auto: false,
            attente: None,
            erreur: None,
            compte: EtatCompte::default(),
        }
    }

    pub fn etape(&self) -> Etape {
        self.parcours.etape()
    }

    /// Le nom de la vue à dessiner.
    pub fn vue(&self) -> &'static str {
        vue_de(self.etape())
    }

    /// Fait avancer la machine ; une transition refusée laisse tout en l'état.
    pub fn avancer(&mut self, ev: Evenement) -> bool {
        self.parcours.avancer(ev).is_ok()
    }

    /// L'identifiant à envoyer : (saisie, indicatif).
    pub fn identifiant(&self) -> (String, Option<String>) {
        match self.mode {
            Mode::Telephone => decouper_telephone(&self.telephone),
            Mode::Email => (self.email.trim().to_string(), None),
        }
    }

    /// Commence une opération : l'attente s'affiche, l'erreur précédente s'efface (c'est ce
    /// qui fait rejouer la secousse si la réponse est une nouvelle erreur).
    pub fn commencer(&mut self, attente: &str) {
        self.attente = Some(attente.to_string());
        self.erreur = None;
    }

    /// Une erreur rendue par une commande : la phrase s'affiche, l'attente s'arrête.
    pub fn echouer(&mut self, e: &ErreurPage, maintenant_ms: i64) {
        self.attente = None;
        if e.code == "account.client.injoignable" {
            self.compte.hors_ligne = true;
        }
        if let Some(s) = e.reessayer_apres_s
            && self.etape() == Etape::Code
        {
            self.renvoi_a_ms = Some(maintenant_ms + secondes_ms(s));
        }
        self.erreur = Some(message_d_erreur(e));
    }

    /// Un nouvel état rendu par une commande : on le garde, l'attente s'arrête. Les délais
    /// du code envoyé viennent du SERVEUR (`renvoi_apres_s`).
    pub fn recevoir(&mut self, etat: EtatCompte, maintenant_ms: i64) {
        self.attente = None;
        if let EtapeParcours::CodeEnvoye { renvoi_apres_s, .. } = &etat.parcours {
            self.renvoi_a_ms = Some(maintenant_ms + secondes_ms(*renvoi_apres_s));
        }
        if let Some(p) = etat
            .profil
            .as_ref()
            .and_then(|p| p.pointer("/voix/lecture_auto"))
            .and_then(Value::as_bool)
        {
            self.lecture_auto = p;
        }
        self.compte = etat;
    }

    /// Le profil à écrire après les préférences : celui lu, avec `voix.lecture_auto`.
    pub fn profil_avec_preferences(&self) -> Value {
        let mut profil = self
            .compte
            .profil
            .clone()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({ "version": 1 }));
        if !profil["voix"].is_object() {
            profil["voix"] = json!({});
        }
        profil["voix"]["lecture_auto"] = json!(self.lecture_auto);
        profil
    }

    /// Les lignes que lisent les vues, entité par entité.
    pub fn lignes(&self, maintenant_ms: i64) -> Vec<(&'static str, Vec<Value>)> {
        let etape = self.etape();
        let connexion = self.parcours.est_connexion();
        let total = Etape::TOUTES.len();
        // Le parcours compte 8 étapes, de la bienvenue à la fin : chacune dit son rang.
        let progression = format!("Étape {} sur {}", etape.rang() + 1, total);
        let renvoi_dans = self
            .renvoi_a_ms
            .map(|a| ((a - maintenant_ms).max(0) + 999) / 1000)
            .unwrap_or(0);
        let renvoi = match (etape, renvoi_dans) {
            (Etape::Code, 0) => "Pas reçu ?".to_string(),
            (Etape::Code, s) => format!("Renvoyer le code dans {s} s"),
            _ => String::new(),
        };
        let pseudo_etat = match self.disponibilite {
            Disponibilite::Inconnue => String::new(),
            Disponibilite::Verification => "Vérification…".to_string(),
            Disponibilite::Libre => format!("@{} est libre", self.pseudo.trim()),
            Disponibilite::Prise => format!("@{} est déjà pris", self.pseudo.trim()),
            Disponibilite::Invalide => "3 à 30 caractères : a-z, 0-9 et _ seulement".to_string(),
        };
        let atrium = match &self.atrium {
            Some(a) => format!(
                "Atrium est installé sur cet appareil ({a}). Il sera rattaché à ton compte quand le service Atrium passera sur les comptes ; rien à faire pour l'instant."
            ),
            None => "Rien à rattacher sur cet appareil pour l'instant.".to_string(),
        };
        let pseudo_compte = self.compte.pseudo.clone().unwrap_or_default();
        let (fin_titre, fin_texte) = if connexion {
            (
                format!("Content de te revoir, @{pseudo_compte}."),
                "Tes réglages et tes appareils sont là où tu les as laissés.".to_string(),
            )
        } else {
            (
                format!("Bienvenue, @{pseudo_compte}."),
                "Ton compte est créé. Connecte-toi avec le même numéro ou email sur tes autres appareils.".to_string(),
            )
        };
        let hors_ligne = if self.compte.hors_ligne && self.compte.connecte {
            "Hors ligne : le service de comptes ne répond pas. Ta session est gardée.".to_string()
        } else if self.compte.hors_ligne {
            "Hors ligne : le service de comptes ne répond pas. Rien n'est perdu, réessaie quand tu es connecté.".to_string()
        } else {
            String::new()
        };
        let actifs = self
            .compte
            .appareils
            .iter()
            .filter(|a| a.revoque_le.is_none())
            .count();
        let resume = if self.compte.connecte {
            format!(
                "{} identifiant(s) vérifié(s) · {actifs} appareil(s) actif(s)",
                self.compte.identifiants.len()
            )
        } else {
            "Non connecté.".to_string()
        };
        let parcours = json!({
            "id": "parcours",
            "etape": etape.code(),
            "progression": progression,
            "mode": match self.mode { Mode::Telephone => "telephone", Mode::Email => "email" },
            "telephone": self.telephone,
            "email": self.email,
            "destination": if self.destination.is_empty() { String::new() } else {
                format!("Code envoyé à {}.", self.destination)
            },
            "renvoi": renvoi,
            "renvoi_possible": etape == Etape::Code && renvoi_dans == 0 && self.attente.is_none(),
            "pseudo": self.pseudo,
            "pseudo_etat": pseudo_etat,
            "pseudo_libre": self.disponibilite == Disponibilite::Libre && self.attente.is_none(),
            "naissance": self.naissance,
            "naissance_facultative": self
                .parcours
                .suivante(Evenement::NaissancePassee)
                .is_ok(),
            "atrium": atrium,
            "atrium_detecte": self.atrium.is_some(),
            "lecture_auto": self.lecture_auto,
            "fin_titre": fin_titre,
            "fin_texte": fin_texte,
            "attente": self.attente.clone().unwrap_or_default(),
            "erreur": self.erreur.clone().unwrap_or_default(),
            "hors_ligne": hors_ligne,
            "connecte": self.compte.connecte,
            "identite": if pseudo_compte.is_empty() { "Non connecté".to_string() } else {
                format!("@{pseudo_compte}")
            },
            "resume": resume,
        });
        let identifiants = self
            .compte
            .identifiants
            .iter()
            .map(|i| {
                json!({ "id": format!("{}:{}", i.kind, i.valeur), "valeur": i.valeur,
                        "detail": match i.kind.as_str() {
                            "telephone" => "Téléphone vérifié",
                            "email" => "Email vérifié",
                            _ => "Identifiant vérifié",
                        } })
            })
            .collect();
        let appareils = self
            .compte
            .appareils
            .iter()
            .map(|a| {
                let mut detail = vec![plateforme(&a.plateforme).to_string()];
                if a.courant {
                    detail.push("cet appareil".into());
                }
                detail.push(match a.revoque_le {
                    Some(_) => "révoqué".into(),
                    None => format!("vu le {}", date_courte(a.derniere_vue)),
                });
                let nom = if a.nom.trim().is_empty() {
                    a.id.clone()
                } else {
                    a.nom.clone()
                };
                json!({ "id": a.id, "nom": nom, "detail": detail.join(" · "),
                        "courant": a.courant })
            })
            .collect();
        let identites = self
            .compte
            .identites
            .iter()
            .map(|i| {
                json!({ "id": format!("{}:{}", i.kind, i.sujet), "sujet": i.sujet,
                        "detail": format!("{} · depuis le {}", service(&i.kind), date_courte(i.rattache_le)) })
            })
            .collect();
        vec![
            (ENTITE_PARCOURS, vec![parcours]),
            (ENTITE_IDENTIFIANT, identifiants),
            (ENTITE_APPAREIL, appareils),
            (ENTITE_IDENTITE, identites),
        ]
    }
}

fn secondes_ms(s: u64) -> i64 {
    i64::try_from(s.saturating_mul(1000)).unwrap_or(i64::MAX)
}

fn plateforme(p: &str) -> &str {
    match p {
        "macos" => "Mac",
        "ios" => "iPhone ou iPad",
        "web" => "Navigateur",
        "linux" => "Linux",
        "windows" => "Windows",
        "android" => "Android",
        autre => autre,
    }
}

fn service(kind: &str) -> &str {
    match kind {
        "forge" => "Forge",
        "atrium" => "Atrium",
        "voix" => "Voix",
        "po" => "Project Orchestrator",
        autre => autre,
    }
}

/// `JJ/MM/AAAA` (UTC) d'un instant en ms ; vide s'il est illisible.
fn date_courte(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%d/%m/%Y").to_string())
        .unwrap_or_default()
}

/// La phrase montrée pour une erreur rendue par une commande native.
pub fn message_d_erreur(e: &ErreurPage) -> String {
    let attendre = e
        .reessayer_apres_s
        .map(|s| format!(" Réessaie dans {s} s."))
        .unwrap_or_default();
    match e.code.as_str() {
        "account.code_incorrect" => match e.essais_restants {
            Some(0) | None => "Code incorrect.".to_string(),
            Some(1) => "Code incorrect. Encore 1 essai.".to_string(),
            Some(n) => format!("Code incorrect. Encore {n} essais."),
        },
        "account.code_expire" => "Ce code a expiré : demande-en un nouveau.".to_string(),
        "account.essais_epuises" => {
            "Trop d'essais pour ce code : demande-en un nouveau.".to_string()
        }
        "account.challenge_clos" | "account.challenge_inconnu" => {
            "Ce code n'est plus valable : demande-en un nouveau.".to_string()
        }
        "account.trop_de_requetes" => format!("Trop de demandes.{attendre}"),
        "account.telephone_invalide" => "Ce numéro de téléphone n'est pas valide.".to_string(),
        "account.indicatif_invalide" => "Cet indicatif pays n'est pas valide.".to_string(),
        "account.email_invalide" => "Cette adresse email n'est pas valide.".to_string(),
        "account.pseudo_invalide" => {
            "Pseudo invalide : 3 à 30 caractères, a-z, 0-9 et _.".to_string()
        }
        "account.pseudo_pris" => "Ce pseudo est déjà pris.".to_string(),
        "account.naissance_invalide" => "Cette date de naissance n'est pas valide.".to_string(),
        "account.naissance_requise" => "La date de naissance est requise.".to_string(),
        "account.age_insuffisant" => e.message.clone(),
        "account.ticket_expire" | "account.ticket_inconnu" | "account.ticket_deja_utilise" => {
            "L'inscription a expiré : recommence avec un nouveau code.".to_string()
        }
        "account.appareil_revoque" => "Cet appareil a été révoqué pour ce compte.".to_string(),
        "account.client.injoignable" => {
            "Le service de comptes ne répond pas. Vérifie ta connexion, puis réessaie.".to_string()
        }
        "account.client.session_revoquee" => {
            "Ta session a été révoquée : reconnecte-toi.".to_string()
        }
        "account.client.url_refusee" => e.message.clone(),
        _ if !e.message.is_empty() => e.message.clone(),
        autre => format!("Erreur ({autre})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{AppareilVue, IdentifiantVue};
    use this_descriptor::views::{Brick, Node};
    use this_descriptor::{CheckProfile, CustomRegistry};

    fn erreur(code: &str) -> ErreurPage {
        ErreurPage {
            code: code.into(),
            message: String::new(),
            reessayer_apres_s: None,
            essais_restants: None,
        }
    }

    #[test]
    fn le_module_des_vues_passe_check_comme_les_autres() {
        let d = descripteur_des_vues().expect("relu par le vrai descripteur");
        d.check(&CustomRegistry::default(), CheckProfile::Compiled)
            .unwrap_or_else(|e| panic!("check(Compiled) : {e:?}"));
        d.check(
            &CustomRegistry::default(),
            CheckProfile::Local {
                allow_public: false,
            },
        )
        .unwrap_or_else(|e| panic!("check(Local) : {e:?}"));
        let issues = this_descriptor::views::issues(&d);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn une_vue_par_etape_et_l_ecran_compte() {
        let d = descripteur_des_vues().unwrap();
        let noms: Vec<&str> = d.views.iter().map(|v| v.name.as_str()).collect();
        for e in Etape::TOUTES {
            assert!(noms.contains(&vue_de(e)), "{}", vue_de(e));
        }
        assert!(noms.contains(&VUE_COMPTE));
        assert_eq!(noms.len(), 9);
    }

    fn briques(n: &Node, sortie: &mut Vec<Brick>) {
        match n {
            Node::Leaf { brick } => sortie.push((**brick).clone()),
            Node::Stack { children } | Node::Row { children } => {
                children.iter().for_each(|c| briques(c, sortie))
            }
            Node::When { child, .. } => briques(child, sortie),
            _ => {}
        }
    }

    #[test]
    fn le_code_est_un_secret_a_six_cases_jamais_un_champ() {
        let d = descripteur_des_vues().unwrap();
        let vue = d.views.iter().find(|v| v.name == "compte_code").unwrap();
        let mut b = Vec::new();
        briques(&vue.root, &mut b);
        assert!(b.iter().any(|b| matches!(
            b,
            Brick::Secret { name, cells: Some(6), .. } if name == SECRET_CODE
        )));
        // Aucun champ éditable ne porte un code, et l'entité n'a pas de champ « code ».
        assert!(
            !b.iter()
                .any(|b| matches!(b, Brick::Field { field, .. } if field.contains("code")))
        );
        let parcours = d
            .entities
            .iter()
            .find(|e| e.name == ENTITE_PARCOURS)
            .unwrap();
        assert!(!parcours.fields.iter().any(|f| f.name == "code"));
    }

    #[test]
    fn les_gestes_se_decodent() {
        assert_eq!(
            geste_d_invocation(ENTITE_PARCOURS, "envoyer_code", None),
            Some(Geste::EnvoyerCode)
        );
        assert_eq!(
            geste_d_invocation(ENTITE_APPAREIL, "revoquer", Some("device-01")),
            Some(Geste::RevoquerAppareil("device-01".into()))
        );
        assert_eq!(geste_d_invocation(ENTITE_APPAREIL, "revoquer", None), None);
        assert_eq!(geste_d_invocation("autre", "commencer", None), None);
        assert_eq!(
            geste_d_edition(ENTITE_PARCOURS, "pseudo", Some("Alice"), None),
            Some(Geste::Pseudo("Alice".into()))
        );
        assert_eq!(
            geste_d_edition(ENTITE_PARCOURS, "lecture_auto", None, Some(true)),
            Some(Geste::LectureAuto(true))
        );
        // Chaque action de ce module a son geste : aucun bouton mort.
        let d = descripteur_des_vues().unwrap();
        for a in &d.actions {
            let v = serde_json::to_value(a).unwrap();
            let (op, ent) = (
                v["operation"].as_str().unwrap(),
                v["entity"].as_str().unwrap(),
            );
            assert!(
                geste_d_invocation(ent, op, Some("x")).is_some(),
                "{op} sur {ent}"
            );
        }
    }

    #[test]
    fn telephone_et_indicatif() {
        assert_eq!(
            decouper_telephone("+33 6 12 34 56 78"),
            ("612345678".into(), Some("33".into()))
        );
        assert_eq!(decouper_telephone(" a@b.fr "), ("a@b.fr".into(), None));
    }

    fn champ(e: &EcranCompte, t: i64, nom: &str) -> Value {
        e.lignes(t)[0].1[0][nom].clone()
    }

    #[test]
    fn le_delai_de_renvoi_vient_du_serveur() {
        let mut e = EcranCompte::nouveau(false);
        e.avancer(Evenement::Commencer);
        e.avancer(Evenement::IdentifiantSoumis);
        e.recevoir(
            EtatCompte {
                parcours: EtapeParcours::CodeEnvoye {
                    expire_dans_s: 600,
                    renvoi_apres_s: 30,
                },
                ..Default::default()
            },
            1_000_000,
        );
        assert_eq!(
            champ(&e, 1_000_000, "renvoi"),
            json!("Renvoyer le code dans 30 s")
        );
        assert_eq!(champ(&e, 1_000_000, "renvoi_possible"), json!(false));
        assert_eq!(
            champ(&e, 1_029_100, "renvoi"),
            json!("Renvoyer le code dans 1 s")
        );
        assert_eq!(champ(&e, 1_030_000, "renvoi_possible"), json!(true));
        // Un 429 qui impose un délai le repousse.
        e.echouer(
            &ErreurPage {
                reessayer_apres_s: Some(45),
                ..erreur("account.trop_de_requetes")
            },
            1_030_000,
        );
        assert_eq!(champ(&e, 1_030_000, "renvoi_possible"), json!(false));
        assert_eq!(
            champ(&e, 1_030_000, "erreur"),
            json!("Trop de demandes. Réessaie dans 45 s.")
        );
    }

    #[test]
    fn une_nouvelle_operation_efface_l_erreur_et_annonce_l_attente() {
        let mut e = EcranCompte::nouveau(false);
        e.echouer(
            &ErreurPage {
                essais_restants: Some(2),
                ..erreur("account.code_incorrect")
            },
            0,
        );
        assert_eq!(
            champ(&e, 0, "erreur"),
            json!("Code incorrect. Encore 2 essais.")
        );
        e.commencer("Vérification du code…");
        assert_eq!(champ(&e, 0, "erreur"), json!(""));
        assert_eq!(champ(&e, 0, "attente"), json!("Vérification du code…"));
    }

    #[test]
    fn la_progression_compte_les_huit_etapes() {
        let mut e = EcranCompte::nouveau(false);
        assert_eq!(champ(&e, 0, "progression"), json!("Étape 1 sur 8"));
        e.avancer(Evenement::Commencer);
        e.avancer(Evenement::IdentifiantSoumis);
        assert_eq!(champ(&e, 0, "progression"), json!("Étape 3 sur 8"));
    }

    #[test]
    fn hors_ligne_et_ecran_compte() {
        let mut e = EcranCompte::nouveau(false);
        e.echouer(&erreur("account.client.injoignable"), 0);
        assert!(
            champ(&e, 0, "hors_ligne")
                .as_str()
                .unwrap()
                .starts_with("Hors ligne")
        );
        e.recevoir(
            EtatCompte {
                connecte: true,
                pseudo: Some("claire".into()),
                appareils: vec![AppareilVue {
                    id: "device-aa".into(),
                    nom: "Mac de Claire".into(),
                    plateforme: "macos".into(),
                    cle_publique: "00".into(),
                    ajoute_le: 0,
                    derniere_vue: 0,
                    revoque_le: None,
                    courant: true,
                }],
                identifiants: vec![IdentifiantVue {
                    kind: "email".into(),
                    valeur: "claire@exemple.fr".into(),
                    verifie_le: 0,
                }],
                ..Default::default()
            },
            0,
        );
        let l = e.lignes(0);
        assert_eq!(l[0].1[0]["identite"], json!("@claire"));
        assert_eq!(l[0].1[0]["hors_ligne"], json!(""));
        assert_eq!(l[1].1[0]["detail"], json!("Email vérifié"));
        assert_eq!(
            l[2].1[0]["detail"],
            json!("Mac · cet appareil · vu le 01/01/1970")
        );
    }

    #[test]
    fn connexion_saute_a_la_fin_et_le_dit() {
        let mut e = EcranCompte::nouveau(false);
        e.avancer(Evenement::Commencer);
        e.avancer(Evenement::IdentifiantSoumis);
        assert!(e.avancer(Evenement::CodeVerifie {
            compte_existant: true
        }));
        e.compte.pseudo = Some("bob".into());
        assert_eq!(e.vue(), "compte_fin");
        assert_eq!(
            champ(&e, 0, "fin_titre"),
            json!("Content de te revoir, @bob.")
        );
    }

    #[test]
    fn les_preferences_ecrivent_le_profil_lu() {
        let mut e = EcranCompte::nouveau(false);
        e.compte.profil = Some(json!({ "version": 1, "voix": { "url_service": "https://v.x" } }));
        e.lecture_auto = true;
        let p = e.profil_avec_preferences();
        assert_eq!(p["voix"]["lecture_auto"], json!(true));
        assert_eq!(p["voix"]["url_service"], json!("https://v.x"));
        crate::profil::Profil::depuis_valeur(p).expect("profil valide");
    }
}
