//! Les stores de `this-account`, persistés dans obrain.
//!
//! Même façon de faire que `this::storage::annuaire_identites` : un **store obrain dédié**
//! (verrou exclusif : le serveur en marche est LE processus qui détient les comptes), des
//! nœuds étiquetés, un index rebâti à l'ouverture. Chaque agrégat est un nœud :
//!
//! | étiquette            | `cle`                  | autres propriétés            |
//! |----------------------|------------------------|------------------------------|
//! | `AccountCompte`      | id du compte           | `pseudo`, `statut`, `data`   |
//! | `AccountIdentifiant` | `kind:valeur`          | `compte`, `data`             |
//! | `AccountAppareil`    | id de l'appareil       | `compte`, `data`             |
//! | `AccountIdentite`    | `kind:sujet`           | `compte`, `data`             |
//! | `AccountChallenge`   | id du challenge        | `identifiant`, `data`        |
//! | `AccountTicket`      | haché du ticket        | `data`                       |
//! | `AccountProfil`      | id du compte           | `revision`, `data`           |
//! | `AccountAudit`       | numéro d'ordre         | `action`, `horodatage`, `data` |
//! | `AccountInvitation`  | id de l'invitation     | `data`                       |
//! | `AccountFermeture`   | id du compte           | `data`                       |
//!
//! Les **droits** ne sont pas ici : ils sont dans l'IAM matérialisé de `this`, sur le même
//! store obrain (voir [`crate::droits`]).
//!
//! `data` est l'enregistrement complet en JSON (la forme serde du domaine) : c'est lui qui
//! est relu. Les identifiants, appareils, identités et profils sont aussi **liés** au nœud
//! de leur compte (`APPARTIENT_A`), pour que le graphe se parcoure.
//!
//! # Atomicité
//!
//! Un seul verrou protège le cache ET l'écriture : chaque méthode contrôle les unicités sur
//! le cache, écrit dans obrain, valide le WAL (`commit_wal`), puis seulement met le cache à
//! jour. Une écriture qui échoue au commit n'est pas visible des lectures suivantes du
//! processus. `creer_compte` écrit le compte et son identifiant sous le même verrou et un
//! seul commit.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use obrain_common::types::{NodeId, Value};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use this::storage::ObrainStore;
use this_account::challenge::{Challenge, ChallengeId, TicketInscription};
use this_account::conditions::{
    Abonnement, Acceptation, Consentement, Finalite, VersionConditions,
};
use this_account::entites::{
    Appareil, AppareilId, Compte, CompteId, Identifiant, IdentiteRattachee, TypeIdentite,
};
use this_account::normalisation::IdentifiantNormalise;
use this_account::profil::Profil;
use this_account::store::{
    StoreAppareils, StoreComptes, StoreConditions, StoreIdentites, StoreProfils, StoreVerification,
};
use this_account::{Erreur, Instant, Resultat};

pub const LABEL_COMPTE: &str = "AccountCompte";
pub const LABEL_IDENTIFIANT: &str = "AccountIdentifiant";
pub const LABEL_APPAREIL: &str = "AccountAppareil";
pub const LABEL_IDENTITE: &str = "AccountIdentite";
pub const LABEL_CHALLENGE: &str = "AccountChallenge";
pub const LABEL_TICKET: &str = "AccountTicket";
pub const LABEL_PROFIL: &str = "AccountProfil";
pub const LABEL_AUDIT: &str = "AccountAudit";
pub const LABEL_INVITATION: &str = "AccountInvitation";
pub const LABEL_FERMETURE: &str = "AccountFermeture";
pub const LABEL_CONDITIONS: &str = "AccountConditions";
pub const LABEL_ACCEPTATION: &str = "AccountAcceptation";
pub const LABEL_CONSENTEMENT: &str = "AccountConsentement";
pub const LABEL_ABONNEMENT: &str = "AccountAbonnement";
/// Le lien d'un agrégat vers son compte.
pub const LIEN_COMPTE: &str = "APPARTIENT_A";

/// Une entrée du journal d'audit. Jamais de numéro ni de code en clair : `identifiant` est
/// masqué par l'appelant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntreeAudit {
    pub numero: u64,
    pub horodatage: Instant,
    pub action: String,
    /// L'auteur d'un geste d'administration (le compte admin) ; `None` pour un geste de la
    /// personne elle-même ou de la ligne de commande (voir `details.par`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auteur: Option<CompteId>,
    /// Le compte concerné (la **cible** d'un geste d'administration).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compte: Option<CompteId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appareil: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifiant: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub details: serde_json::Value,
}

/// Ce que l'appelant fournit pour une entrée d'audit (le numéro est posé par le store).
#[derive(Debug, Clone, Default)]
pub struct NouvelleEntree {
    pub horodatage: Option<Instant>,
    pub action: String,
    pub auteur: Option<CompteId>,
    pub compte: Option<CompteId>,
    pub appareil: Option<String>,
    pub identifiant: Option<String>,
    pub ip: Option<String>,
    pub details: serde_json::Value,
}

/// Une invitation : un secret à usage unique, porteur de droits pré-attachés, accordés au
/// compte qui la présente (à l'inscription ou après). Seul le haché du secret est gardé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    pub id: String,
    /// SHA-256 hexadécimal du secret.
    pub hache: String,
    pub droits: Vec<this_account::Droit>,
    pub cree_par: Option<CompteId>,
    pub cree_le: Instant,
    pub expire_le: Instant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Expirée à la main par un admin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiree_le: Option<Instant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utilisee_par: Option<CompteId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utilisee_le: Option<Instant>,
}

impl Invitation {
    /// Utilisable à `maintenant` : ni expirée (échéance ou geste admin), ni utilisée.
    pub fn utilisable(&self, maintenant: Instant) -> bool {
        self.expiree_le.is_none() && self.utilisee_par.is_none() && maintenant < self.expire_le
    }

    pub fn statut(&self, maintenant: Instant) -> &'static str {
        if self.utilisee_par.is_some() {
            "used"
        } else if self.expiree_le.is_some() || maintenant >= self.expire_le {
            "expired"
        } else {
            "pending"
        }
    }

    /// Le haché d'un secret d'invitation.
    pub fn hacher(secret: &str) -> String {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(secret.trim().as_bytes()))
    }
}

/// La fermeture d'un compte (« suppression avec rétention ») : le compte est clos, ses
/// sessions et appareils révoqués, ses données gardées jusqu'à `purge_apres`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fermeture {
    pub compte: CompteId,
    pub ferme_le: Instant,
    pub purge_apres: Instant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub par: Option<CompteId>,
}

#[derive(Default)]
struct Etat {
    /// (étiquette, clé) → nœud obrain.
    noeuds: HashMap<(&'static str, String), NodeId>,
    comptes: BTreeMap<CompteId, Compte>,
    pseudos: BTreeMap<String, CompteId>,
    identifiants: BTreeMap<IdentifiantNormalise, Identifiant>,
    appareils: BTreeMap<AppareilId, Appareil>,
    identites: BTreeMap<(TypeIdentite, String), IdentiteRattachee>,
    challenges: BTreeMap<ChallengeId, Challenge>,
    /// Le challenge le plus récent de chaque identifiant (`/auth/verify` ne reçoit que
    /// l'identifiant).
    derniers_challenges: BTreeMap<IdentifiantNormalise, ChallengeId>,
    tickets: BTreeMap<String, TicketInscription>,
    profils: BTreeMap<CompteId, (Profil, u64)>,
    audit: Vec<EntreeAudit>,
    invitations: BTreeMap<String, Invitation>,
    fermetures: BTreeMap<CompteId, Fermeture>,
    conditions: BTreeMap<(Option<String>, u32), VersionConditions>,
    acceptations: BTreeMap<(CompteId, Option<String>, u32), Acceptation>,
    consentements: BTreeMap<(CompteId, Finalite), Consentement>,
    abonnements: BTreeMap<(CompteId, String), Abonnement>,
}

/// Les stores du domaine, sur un store obrain dédié. Un clone partage le même store et
/// le même cache (l'annuaire du STS en tient un).
#[derive(Clone)]
pub struct StoreObrain {
    store: Arc<ObrainStore>,
    etat: Arc<Mutex<Etat>>,
}

fn stockage(e: impl std::fmt::Display) -> Erreur {
    Erreur::Stockage(e.to_string())
}

fn cle_identifiant(v: &IdentifiantNormalise) -> String {
    format!("{}:{}", v.kind().code(), v.valeur())
}

fn cle_identite(kind: TypeIdentite, sujet: &str) -> String {
    format!("{}:{}", kind.code(), sujet)
}

fn json<T: Serialize>(v: &T) -> Resultat<Value> {
    serde_json::to_string(v)
        .map(|s| Value::from(s.as_str()))
        .map_err(stockage)
}

fn texte(s: &str) -> Value {
    Value::from(s)
}

impl StoreObrain {
    /// Ouvre (ou crée) le store à `chemin` et relit tout ce qu'il contient.
    pub fn ouvrir(chemin: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = chemin.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let store = ObrainStore::open(chemin).map_err(|e| {
            anyhow::anyhow!("ouverture du store des comptes {}: {e}", chemin.display())
        })?;
        Self::depuis_store(store)
    }

    /// Sur un store déjà ouvert (en mémoire pour les tests de conformité).
    pub fn depuis_store(store: Arc<ObrainStore>) -> anyhow::Result<Self> {
        let s = Self {
            store,
            etat: Arc::new(Mutex::new(Etat::default())),
        };
        s.recharger()?;
        Ok(s)
    }

    /// Un store obrain en mémoire (tests).
    pub fn en_memoire() -> Self {
        Self::depuis_store(ObrainStore::new_in_memory()).expect("store en mémoire")
    }

    /// Le store obrain sous-jacent (le store de refresh du STS y vit aussi).
    pub fn obrain(&self) -> Arc<ObrainStore> {
        self.store.clone()
    }

    fn etat(&self) -> Resultat<MutexGuard<'_, Etat>> {
        self.etat
            .lock()
            .map_err(|_| Erreur::Stockage("verrou empoisonné".into()))
    }

    /// Relit tous les nœuds du store et reconstruit le cache et les index. Rend le nombre de
    /// comptes.
    pub fn recharger(&self) -> anyhow::Result<usize> {
        let mut e = Etat::default();
        let db = self.store.db();
        let session = db.session();
        let magasin = db.store().clone();

        let lire = |label: &'static str| -> anyhow::Result<Vec<(String, String, NodeId)>> {
            let mut sortie = Vec::new();
            for nid in magasin.nodes_by_label(label) {
                let Some(noeud) = session.get_node(nid) else {
                    continue;
                };
                let prop = |k: &str| {
                    noeud
                        .get_property(k)
                        .and_then(|v| v.as_str().map(String::from))
                };
                let (Some(cle), Some(data)) = (prop("cle"), prop("data")) else {
                    anyhow::bail!("nœud {label} {nid:?} sans `cle` ou `data`");
                };
                sortie.push((cle, data, nid));
            }
            Ok(sortie)
        };
        fn de<T: DeserializeOwned>(label: &str, data: &str) -> anyhow::Result<T> {
            serde_json::from_str(data).map_err(|err| anyhow::anyhow!("{label} illisible : {err}"))
        }

        for (cle, data, nid) in lire(LABEL_COMPTE)? {
            let c: Compte = de(LABEL_COMPTE, &data)?;
            e.pseudos.insert(c.pseudo.clone(), c.id);
            e.comptes.insert(c.id, c);
            e.noeuds.insert((LABEL_COMPTE, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_IDENTIFIANT)? {
            let i: Identifiant = de(LABEL_IDENTIFIANT, &data)?;
            e.identifiants.insert(i.valeur.clone(), i);
            e.noeuds.insert((LABEL_IDENTIFIANT, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_APPAREIL)? {
            let a: Appareil = de(LABEL_APPAREIL, &data)?;
            e.appareils.insert(a.id.clone(), a);
            e.noeuds.insert((LABEL_APPAREIL, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_IDENTITE)? {
            let i: IdentiteRattachee = de(LABEL_IDENTITE, &data)?;
            e.identites.insert((i.kind, i.sujet.clone()), i);
            e.noeuds.insert((LABEL_IDENTITE, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_CHALLENGE)? {
            let c: Challenge = de(LABEL_CHALLENGE, &data)?;
            let plus_recent = e
                .derniers_challenges
                .get(&c.identifiant)
                .and_then(|id| e.challenges.get(id))
                .is_none_or(|d| d.emis_le <= c.emis_le);
            if plus_recent {
                e.derniers_challenges
                    .insert(c.identifiant.clone(), c.id.clone());
            }
            e.challenges.insert(c.id.clone(), c);
            e.noeuds.insert((LABEL_CHALLENGE, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_TICKET)? {
            let t: TicketInscription = de(LABEL_TICKET, &data)?;
            e.tickets.insert(t.hache.clone(), t);
            e.noeuds.insert((LABEL_TICKET, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_PROFIL)? {
            #[derive(Deserialize)]
            struct P {
                compte: CompteId,
                revision: u64,
                profil: Profil,
            }
            let p: P = de(LABEL_PROFIL, &data)?;
            e.profils.insert(p.compte, (p.profil, p.revision));
            e.noeuds.insert((LABEL_PROFIL, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_AUDIT)? {
            let a: EntreeAudit = de(LABEL_AUDIT, &data)?;
            e.audit.push(a);
            e.noeuds.insert((LABEL_AUDIT, cle), nid);
        }
        e.audit.sort_by_key(|a| a.numero);
        for (cle, data, nid) in lire(LABEL_INVITATION)? {
            let i: Invitation = de(LABEL_INVITATION, &data)?;
            e.invitations.insert(i.id.clone(), i);
            e.noeuds.insert((LABEL_INVITATION, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_FERMETURE)? {
            let f: Fermeture = de(LABEL_FERMETURE, &data)?;
            e.fermetures.insert(f.compte, f);
            e.noeuds.insert((LABEL_FERMETURE, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_CONDITIONS)? {
            let v: VersionConditions = de(LABEL_CONDITIONS, &data)?;
            e.conditions.insert((v.service.clone(), v.version), v);
            e.noeuds.insert((LABEL_CONDITIONS, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_ACCEPTATION)? {
            let a: Acceptation = de(LABEL_ACCEPTATION, &data)?;
            e.acceptations
                .insert((a.compte, a.service.clone(), a.version), a);
            e.noeuds.insert((LABEL_ACCEPTATION, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_CONSENTEMENT)? {
            let c: Consentement = de(LABEL_CONSENTEMENT, &data)?;
            e.consentements.insert((c.compte, c.finalite), c);
            e.noeuds.insert((LABEL_CONSENTEMENT, cle), nid);
        }
        for (cle, data, nid) in lire(LABEL_ABONNEMENT)? {
            let a: Abonnement = de(LABEL_ABONNEMENT, &data)?;
            e.abonnements.insert((a.compte, a.service.clone()), a);
            e.noeuds.insert((LABEL_ABONNEMENT, cle), nid);
        }

        let n = e.comptes.len();
        *self
            .etat
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))? = e;
        Ok(n)
    }

    /// Crée ou met à jour le nœud `(label, cle)` avec `props` (sans commit).
    fn poser(
        &self,
        e: &mut Etat,
        label: &'static str,
        cle: &str,
        props: Vec<(&'static str, Value)>,
    ) -> NodeId {
        let session = self.store.db().session();
        if let Some(&nid) = e.noeuds.get(&(label, cle.to_string())) {
            for (k, v) in props {
                session.set_node_property(nid, k, v);
            }
            nid
        } else {
            let mut tout = vec![("cle", texte(cle))];
            tout.extend(props);
            let nid = session.create_node_with_props(&[label], tout);
            e.noeuds.insert((label, cle.to_string()), nid);
            nid
        }
    }

    /// Lie le nœud `nid` au nœud du compte, s'il existe.
    fn lier_au_compte(&self, e: &Etat, nid: NodeId, compte: CompteId) {
        if let Some(&cible) = e.noeuds.get(&(LABEL_COMPTE, compte.to_string())) {
            self.store
                .db()
                .session()
                .create_edge(nid, cible, LIEN_COMPTE);
        }
    }

    fn avant_ecriture(&self) -> Resultat<()> {
        self.store.check_write().map_err(stockage)
    }

    fn valider(&self) -> Resultat<()> {
        self.store.commit_wal().map_err(stockage)
    }

    // ── Au-delà des traits : ce dont le serveur a besoin ─────────────────────────────

    /// Le challenge le plus récent émis pour cet identifiant.
    pub fn dernier_challenge(
        &self,
        identifiant: &IdentifiantNormalise,
    ) -> Resultat<Option<Challenge>> {
        let e = self.etat()?;
        Ok(e.derniers_challenges
            .get(identifiant)
            .and_then(|id| e.challenges.get(id))
            .cloned())
    }

    /// Ajoute une entrée au journal d'audit (persistée, commit immédiat).
    pub fn journaliser(
        &self,
        entree: NouvelleEntree,
        maintenant: Instant,
    ) -> Resultat<EntreeAudit> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let numero = e.audit.last().map_or(1, |a| a.numero + 1);
        let a = EntreeAudit {
            numero,
            horodatage: entree.horodatage.unwrap_or(maintenant),
            action: entree.action,
            auteur: entree.auteur,
            compte: entree.compte,
            appareil: entree.appareil,
            identifiant: entree.identifiant,
            ip: entree.ip,
            details: entree.details,
        };
        let nid = self.poser(
            &mut e,
            LABEL_AUDIT,
            &format!("{numero:012}"),
            vec![
                ("action", texte(&a.action)),
                ("horodatage", Value::from(a.horodatage.0)),
                ("data", json(&a)?),
            ],
        );
        if let Some(c) = a.compte {
            self.lier_au_compte(&e, nid, c);
        }
        self.valider()?;
        e.audit.push(a.clone());
        Ok(a)
    }

    /// Le journal d'audit, du plus ancien au plus récent.
    pub fn audit(&self) -> Resultat<Vec<EntreeAudit>> {
        Ok(self.etat()?.audit.clone())
    }

    /// Tous les comptes, dans un ordre déterministe : par pseudo, puis par id en départage
    /// (la pagination de l'administration en dépend ; l'id est aléatoire, jamais l'ordre).
    pub fn comptes(&self) -> Resultat<Vec<Compte>> {
        let mut v: Vec<Compte> = self.etat()?.comptes.values().cloned().collect();
        v.sort_by(|a, b| a.pseudo.cmp(&b.pseudo).then(a.id.cmp(&b.id)));
        Ok(v)
    }

    /// Détache l'identité `(kind, sujet)` du compte `compte` (le nœud est effacé : le sujet
    /// redevient rattachable). [`Erreur::IdentiteInconnue`] si elle n'est pas à ce compte.
    pub fn detacher_identite(
        &self,
        compte: CompteId,
        kind: TypeIdentite,
        sujet: &str,
    ) -> Resultat<IdentiteRattachee> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let cle = (kind, sujet.to_string());
        let identite = match e.identites.get(&cle) {
            Some(i) if i.compte == compte => i.clone(),
            _ => return Err(Erreur::IdentiteInconnue),
        };
        let cle_noeud = (LABEL_IDENTITE, cle_identite(kind, sujet));
        if let Some(&nid) = e.noeuds.get(&cle_noeud) {
            let magasin = self.store.db().store().clone();
            magasin.delete_node_edges(nid);
            magasin.delete_node(nid);
        }
        self.valider()?;
        e.noeuds.remove(&cle_noeud);
        e.identites.remove(&cle);
        Ok(identite)
    }

    /// Enregistre une nouvelle invitation.
    pub fn inserer_invitation(&self, invitation: &Invitation) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        self.poser(
            &mut e,
            LABEL_INVITATION,
            &invitation.id,
            vec![("data", json(invitation)?)],
        );
        self.valider()?;
        e.invitations
            .insert(invitation.id.clone(), invitation.clone());
        Ok(())
    }

    /// Les invitations, des plus récentes aux plus anciennes.
    pub fn invitations(&self) -> Resultat<Vec<Invitation>> {
        let mut v: Vec<Invitation> = self.etat()?.invitations.values().cloned().collect();
        v.sort_by_key(|i| std::cmp::Reverse(i.cree_le));
        Ok(v)
    }

    /// L'invitation dont le secret a ce haché.
    pub fn invitation_par_hache(&self, hache: &str) -> Resultat<Option<Invitation>> {
        Ok(self
            .etat()?
            .invitations
            .values()
            .find(|i| i.hache == hache)
            .cloned())
    }

    /// Lecture-modification-écriture d'une invitation sous verrou ; la closure décide
    /// (`Err` : rien n'est écrit). [`Erreur::InvitationInvalide`] si elle n'existe pas.
    pub fn modifier_invitation(
        &self,
        id: &str,
        maj: &mut dyn FnMut(&mut Invitation) -> Resultat<()>,
    ) -> Resultat<Invitation> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let mut i = e
            .invitations
            .get(id)
            .cloned()
            .ok_or(Erreur::InvitationInvalide)?;
        maj(&mut i)?;
        self.poser(&mut e, LABEL_INVITATION, id, vec![("data", json(&i)?)]);
        self.valider()?;
        e.invitations.insert(id.to_string(), i.clone());
        Ok(i)
    }

    /// Note la fermeture d'un compte.
    pub fn noter_fermeture(&self, f: &Fermeture) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let nid = self.poser(
            &mut e,
            LABEL_FERMETURE,
            &f.compte.to_string(),
            vec![("data", json(f)?)],
        );
        self.lier_au_compte(&e, nid, f.compte);
        self.valider()?;
        e.fermetures.insert(f.compte, f.clone());
        Ok(())
    }

    /// La fermeture d'un compte, s'il est fermé.
    pub fn fermeture(&self, compte: CompteId) -> Resultat<Option<Fermeture>> {
        Ok(self.etat()?.fermetures.get(&compte).cloned())
    }
}

impl StoreComptes for StoreObrain {
    fn creer_compte(&self, compte: &Compte, identifiant: &Identifiant) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        if e.pseudos.contains_key(&compte.pseudo) {
            return Err(Erreur::PseudoPris);
        }
        if e.identifiants.contains_key(&identifiant.valeur) {
            return Err(Erreur::IdentifiantPris);
        }
        self.poser(
            &mut e,
            LABEL_COMPTE,
            &compte.id.to_string(),
            vec![
                ("pseudo", texte(&compte.pseudo)),
                ("statut", texte(compte.statut.code())),
                ("data", json(compte)?),
            ],
        );
        let nid = self.poser(
            &mut e,
            LABEL_IDENTIFIANT,
            &cle_identifiant(&identifiant.valeur),
            vec![
                ("compte", texte(&compte.id.to_string())),
                ("data", json(identifiant)?),
            ],
        );
        self.lier_au_compte(&e, nid, compte.id);
        self.valider()?;
        e.pseudos.insert(compte.pseudo.clone(), compte.id);
        e.comptes.insert(compte.id, compte.clone());
        e.identifiants
            .insert(identifiant.valeur.clone(), identifiant.clone());
        Ok(())
    }

    fn compte(&self, id: CompteId) -> Resultat<Option<Compte>> {
        Ok(self.etat()?.comptes.get(&id).cloned())
    }

    fn compte_par_pseudo(&self, pseudo: &str) -> Resultat<Option<Compte>> {
        let e = self.etat()?;
        Ok(e.pseudos
            .get(pseudo)
            .and_then(|id| e.comptes.get(id))
            .cloned())
    }

    fn maj_compte(&self, compte: &Compte) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let ancien = e
            .comptes
            .get(&compte.id)
            .map(|c| c.pseudo.clone())
            .ok_or(Erreur::CompteInconnu)?;
        if ancien != compte.pseudo && e.pseudos.contains_key(&compte.pseudo) {
            return Err(Erreur::PseudoPris);
        }
        self.poser(
            &mut e,
            LABEL_COMPTE,
            &compte.id.to_string(),
            vec![
                ("pseudo", texte(&compte.pseudo)),
                ("statut", texte(compte.statut.code())),
                ("data", json(compte)?),
            ],
        );
        self.valider()?;
        if ancien != compte.pseudo {
            e.pseudos.remove(&ancien);
            e.pseudos.insert(compte.pseudo.clone(), compte.id);
        }
        e.comptes.insert(compte.id, compte.clone());
        Ok(())
    }

    fn identifiant(&self, valeur: &IdentifiantNormalise) -> Resultat<Option<Identifiant>> {
        Ok(self.etat()?.identifiants.get(valeur).cloned())
    }

    fn ajouter_identifiant(&self, identifiant: &Identifiant) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        if !e.comptes.contains_key(&identifiant.compte) {
            return Err(Erreur::CompteInconnu);
        }
        if e.identifiants.contains_key(&identifiant.valeur) {
            return Err(Erreur::IdentifiantPris);
        }
        let nid = self.poser(
            &mut e,
            LABEL_IDENTIFIANT,
            &cle_identifiant(&identifiant.valeur),
            vec![
                ("compte", texte(&identifiant.compte.to_string())),
                ("data", json(identifiant)?),
            ],
        );
        self.lier_au_compte(&e, nid, identifiant.compte);
        self.valider()?;
        e.identifiants
            .insert(identifiant.valeur.clone(), identifiant.clone());
        Ok(())
    }

    fn identifiants_du_compte(&self, compte: CompteId) -> Resultat<Vec<Identifiant>> {
        Ok(self
            .etat()?
            .identifiants
            .values()
            .filter(|i| i.compte == compte)
            .cloned()
            .collect())
    }
}

impl StoreAppareils for StoreObrain {
    fn ajouter_appareil(&self, appareil: &Appareil) -> Resultat<Appareil> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        if let Some(existant) = e.appareils.get(&appareil.id) {
            return if existant.compte == appareil.compte && existant.cle == appareil.cle {
                Ok(existant.clone())
            } else {
                Err(Erreur::AppareilDejaLie)
            };
        }
        let nid = self.poser(
            &mut e,
            LABEL_APPAREIL,
            appareil.id.as_str(),
            vec![
                ("compte", texte(&appareil.compte.to_string())),
                ("data", json(appareil)?),
            ],
        );
        self.lier_au_compte(&e, nid, appareil.compte);
        self.valider()?;
        e.appareils.insert(appareil.id.clone(), appareil.clone());
        Ok(appareil.clone())
    }

    fn appareil(&self, id: &AppareilId) -> Resultat<Option<Appareil>> {
        Ok(self.etat()?.appareils.get(id).cloned())
    }

    fn appareils_du_compte(&self, compte: CompteId) -> Resultat<Vec<Appareil>> {
        Ok(self
            .etat()?
            .appareils
            .values()
            .filter(|a| a.compte == compte)
            .cloned()
            .collect())
    }

    fn modifier_appareil(
        &self,
        id: &AppareilId,
        maj: &mut dyn FnMut(&mut Appareil),
    ) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let mut a = e
            .appareils
            .get(id)
            .cloned()
            .ok_or(Erreur::AppareilInconnu)?;
        maj(&mut a);
        self.poser(
            &mut e,
            LABEL_APPAREIL,
            id.as_str(),
            vec![("data", json(&a)?)],
        );
        self.valider()?;
        e.appareils.insert(id.clone(), a);
        Ok(())
    }
}

impl StoreIdentites for StoreObrain {
    fn rattacher(&self, identite: &IdentiteRattachee) -> Resultat<IdentiteRattachee> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let cle = (identite.kind, identite.sujet.clone());
        if let Some(existante) = e.identites.get(&cle) {
            return if existante.compte == identite.compte {
                Ok(existante.clone())
            } else {
                Err(Erreur::IdentiteDejaRattachee)
            };
        }
        let nid = self.poser(
            &mut e,
            LABEL_IDENTITE,
            &cle_identite(identite.kind, &identite.sujet),
            vec![
                ("compte", texte(&identite.compte.to_string())),
                ("data", json(identite)?),
            ],
        );
        self.lier_au_compte(&e, nid, identite.compte);
        self.valider()?;
        e.identites.insert(cle, identite.clone());
        Ok(identite.clone())
    }

    fn identite(&self, kind: TypeIdentite, sujet: &str) -> Resultat<Option<IdentiteRattachee>> {
        Ok(self
            .etat()?
            .identites
            .get(&(kind, sujet.to_string()))
            .cloned())
    }

    fn identites_du_compte(&self, compte: CompteId) -> Resultat<Vec<IdentiteRattachee>> {
        Ok(self
            .etat()?
            .identites
            .values()
            .filter(|i| i.compte == compte)
            .cloned()
            .collect())
    }
}

impl StoreVerification for StoreObrain {
    fn inserer_challenge(&self, challenge: &Challenge) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        self.poser(
            &mut e,
            LABEL_CHALLENGE,
            challenge.id.as_str(),
            vec![
                (
                    "identifiant",
                    texte(&cle_identifiant(&challenge.identifiant)),
                ),
                ("data", json(challenge)?),
            ],
        );
        self.valider()?;
        e.derniers_challenges
            .insert(challenge.identifiant.clone(), challenge.id.clone());
        e.challenges.insert(challenge.id.clone(), challenge.clone());
        Ok(())
    }

    fn modifier_challenge(
        &self,
        id: &ChallengeId,
        maj: &mut dyn FnMut(&mut Challenge),
    ) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let mut c = e
            .challenges
            .get(id)
            .cloned()
            .ok_or(Erreur::ChallengeInconnu)?;
        maj(&mut c);
        // Persisté quel que soit le résultat constaté par la closure : un essai raté compte.
        self.poser(
            &mut e,
            LABEL_CHALLENGE,
            id.as_str(),
            vec![("data", json(&c)?)],
        );
        self.valider()?;
        e.challenges.insert(id.clone(), c);
        Ok(())
    }

    fn inserer_ticket(&self, ticket: &TicketInscription) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        self.poser(
            &mut e,
            LABEL_TICKET,
            &ticket.hache,
            vec![("data", json(ticket)?)],
        );
        self.valider()?;
        e.tickets.insert(ticket.hache.clone(), ticket.clone());
        Ok(())
    }

    fn ticket(&self, hache: &str) -> Resultat<Option<TicketInscription>> {
        Ok(self.etat()?.tickets.get(hache).cloned())
    }

    fn modifier_ticket(
        &self,
        hache: &str,
        maj: &mut dyn FnMut(&mut TicketInscription),
    ) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let mut t = e.tickets.get(hache).cloned().ok_or(Erreur::TicketInconnu)?;
        maj(&mut t);
        self.poser(&mut e, LABEL_TICKET, hache, vec![("data", json(&t)?)]);
        self.valider()?;
        e.tickets.insert(hache.to_string(), t);
        Ok(())
    }
}

impl StoreProfils for StoreObrain {
    fn profil(&self, compte: CompteId) -> Resultat<Option<(Profil, u64)>> {
        Ok(self.etat()?.profils.get(&compte).cloned())
    }

    fn ecrire_profil(
        &self,
        compte: CompteId,
        profil: &Profil,
        attendue: Option<u64>,
    ) -> Resultat<u64> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let actuelle = e.profils.get(&compte).map(|(_, r)| *r);
        if actuelle != attendue {
            return Err(Erreur::ConflitVersion { attendue, actuelle });
        }
        let suivante = actuelle.map_or(1, |r| r + 1);
        let neuf = !e.noeuds.contains_key(&(LABEL_PROFIL, compte.to_string()));
        let nid = self.poser(
            &mut e,
            LABEL_PROFIL,
            &compte.to_string(),
            vec![
                ("revision", Value::from(suivante as i64)),
                (
                    "data",
                    json(&serde_json::json!({
                        "compte": compte,
                        "revision": suivante,
                        "profil": profil,
                    }))?,
                ),
            ],
        );
        if neuf {
            self.lier_au_compte(&e, nid, compte);
        }
        self.valider()?;
        e.profils.insert(compte, (profil.clone(), suivante));
        Ok(suivante)
    }
}

fn portee(service: &Option<String>) -> &str {
    service.as_deref().unwrap_or("*")
}

impl StoreConditions for StoreObrain {
    fn publier_conditions(&self, v: &VersionConditions) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let cle = (v.service.clone(), v.version);
        if e.conditions.contains_key(&cle) {
            return Err(Erreur::ConditionsDejaPubliees);
        }
        self.poser(
            &mut e,
            LABEL_CONDITIONS,
            &format!("{}:{}", portee(&v.service), v.version),
            vec![("data", json(v)?)],
        );
        self.valider()?;
        e.conditions.insert(cle, v.clone());
        Ok(())
    }

    fn versions_conditions(&self) -> Resultat<Vec<VersionConditions>> {
        Ok(self.etat()?.conditions.values().cloned().collect())
    }

    fn accepter_conditions(&self, a: &Acceptation) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let cle = (a.compte, a.service.clone(), a.version);
        if e.acceptations.contains_key(&cle) {
            return Ok(());
        }
        let nid = self.poser(
            &mut e,
            LABEL_ACCEPTATION,
            &format!("{}:{}:{}", a.compte, portee(&a.service), a.version),
            vec![("data", json(a)?)],
        );
        self.lier_au_compte(&e, nid, a.compte);
        self.valider()?;
        e.acceptations.insert(cle, a.clone());
        Ok(())
    }

    fn acceptations_du_compte(&self, compte: CompteId) -> Resultat<Vec<Acceptation>> {
        Ok(self
            .etat()?
            .acceptations
            .values()
            .filter(|a| a.compte == compte)
            .cloned()
            .collect())
    }

    fn poser_consentement(&self, c: &Consentement) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let neuf = !e.noeuds.contains_key(&(
            LABEL_CONSENTEMENT,
            format!("{}:{}", c.compte, c.finalite.code()),
        ));
        let nid = self.poser(
            &mut e,
            LABEL_CONSENTEMENT,
            &format!("{}:{}", c.compte, c.finalite.code()),
            vec![("data", json(c)?)],
        );
        if neuf {
            self.lier_au_compte(&e, nid, c.compte);
        }
        self.valider()?;
        e.consentements.insert((c.compte, c.finalite), c.clone());
        Ok(())
    }

    fn consentements_du_compte(&self, compte: CompteId) -> Resultat<Vec<Consentement>> {
        Ok(self
            .etat()?
            .consentements
            .values()
            .filter(|c| c.compte == compte)
            .cloned()
            .collect())
    }

    fn poser_abonnement(&self, a: &Abonnement) -> Resultat<()> {
        self.avant_ecriture()?;
        let mut e = self.etat()?;
        let cle = format!("{}:{}", a.compte, a.service);
        let neuf = !e.noeuds.contains_key(&(LABEL_ABONNEMENT, cle.clone()));
        let nid = self.poser(&mut e, LABEL_ABONNEMENT, &cle, vec![("data", json(a)?)]);
        if neuf {
            self.lier_au_compte(&e, nid, a.compte);
        }
        self.valider()?;
        e.abonnements
            .insert((a.compte, a.service.clone()), a.clone());
        Ok(())
    }

    fn abonnement(&self, compte: CompteId, service: &str) -> Resultat<Option<Abonnement>> {
        Ok(self
            .etat()?
            .abonnements
            .get(&(compte, service.to_string()))
            .cloned())
    }

    fn abonnements_du_compte(&self, compte: CompteId) -> Resultat<Vec<Abonnement>> {
        Ok(self
            .etat()?
            .abonnements
            .values()
            .filter(|a| a.compte == compte)
            .cloned()
            .collect())
    }
}
