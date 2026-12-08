//! L'orchestration des règles au-dessus des stores : vérifier un identifiant, inscrire,
//! rattacher une identité, enregistrer un appareil, lire et écrire le profil.
//!
//! Le serveur (C2) n'a qu'à brancher ses routes ici : il fournit le store, l'horloge,
//! l'aléa cryptographique et le canal d'envoi du code ; aucune règle ne vit côté serveur.

use crate::challenge::{
    Challenge, ChallengeId, CodeClair, PolitiqueChallenge, SecretTicket, TTL_TICKET_DEFAUT_MS,
    TicketInscription,
};
use crate::entites::{
    Appareil, AppareilId, CleAppareil, Compte, CompteId, Identifiant, IdentiteRattachee,
    Plateforme, StatutCompte, TypeIdentite,
};
use crate::normalisation::IdentifiantNormalise;
use crate::profil::Profil;
use crate::regles::{normaliser_pseudo, verifier_naissance};
use crate::store::Stores;
use crate::{Alea, Erreur, Horloge, Resultat};
use chrono::NaiveDate;
use std::fmt;

/// Réglages du service.
#[derive(Clone)]
pub struct ConfigComptes {
    pub politique: PolitiqueChallenge,
    /// Secret du serveur mêlé au haché des codes (un vol de la base ne suffit pas à
    /// retrouver un code par force brute).
    pub poivre: Vec<u8>,
    pub ttl_ticket_ms: u64,
    /// Âge minimal pour s'inscrire ; `None` = aucun.
    pub age_minimal: Option<u8>,
    /// La date de naissance est-elle exigée à l'inscription ? (vrai si `age_minimal`).
    pub naissance_obligatoire: bool,
}

impl ConfigComptes {
    pub fn new(poivre: Vec<u8>) -> Self {
        Self {
            politique: PolitiqueChallenge::default(),
            poivre,
            ttl_ticket_ms: TTL_TICKET_DEFAUT_MS,
            age_minimal: None,
            naissance_obligatoire: false,
        }
    }

    pub fn avec_age_minimal(mut self, age: u8) -> Self {
        self.age_minimal = Some(age);
        self.naissance_obligatoire = true;
        self
    }

    /// La naissance est demandée si elle est obligatoire OU si un âge minimal est fixé.
    pub fn naissance_requise(&self) -> bool {
        self.naissance_obligatoire || self.age_minimal.is_some()
    }
}

impl fmt::Debug for ConfigComptes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigComptes")
            .field("politique", &self.politique)
            .field("poivre", &"******")
            .field("ttl_ticket_ms", &self.ttl_ticket_ms)
            .field("age_minimal", &self.age_minimal)
            .field("naissance_obligatoire", &self.naissance_obligatoire)
            .finish()
    }
}

/// L'issue d'une vérification réussie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueVerification {
    /// L'identifiant appartient déjà à un compte actif : connexion (le parcours saute à la
    /// fin, le serveur émet les jetons).
    CompteExistant(Compte),
    /// Identifiant inconnu : un ticket d'inscription à usage unique, à présenter à
    /// [`Comptes::inscrire`].
    NouveauCompte(SecretTicket),
}

/// Ce que la personne saisit pour s'inscrire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inscription {
    pub pseudo: String,
    pub naissance: Option<NaiveDate>,
}

/// Le service de comptes, pur : `S` porte la persistance, `H` le temps.
pub struct Comptes<S, H> {
    store: S,
    horloge: H,
    config: ConfigComptes,
}

impl<S: Stores, H: Horloge> Comptes<S, H> {
    pub fn new(store: S, horloge: H, config: ConfigComptes) -> Self {
        Self {
            store,
            horloge,
            config,
        }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn config(&self) -> &ConfigComptes {
        &self.config
    }

    /// Émet un challenge pour l'identifiant. Même comportement que l'identifiant soit connu
    /// ou non (rien ne renseigne un attaquant). Le code en clair va au canal, jamais dans la
    /// réponse.
    pub fn demarrer_verification(
        &self,
        identifiant: IdentifiantNormalise,
        alea: &mut dyn Alea,
    ) -> Resultat<(ChallengeId, CodeClair)> {
        let (challenge, code) = Challenge::emettre(
            identifiant,
            self.config.politique,
            &self.config.poivre,
            self.horloge.maintenant(),
            alea,
        );
        self.store.inserer_challenge(&challenge)?;
        Ok((challenge.id, code))
    }

    /// Soumet un code. L'essai est persisté quel qu'en soit le résultat.
    pub fn verifier_code(
        &self,
        id: &ChallengeId,
        code: &str,
        alea: &mut dyn Alea,
    ) -> Resultat<IssueVerification> {
        let maintenant = self.horloge.maintenant();
        let mut issue = Err(Erreur::ChallengeInconnu);
        self.store.modifier_challenge(id, &mut |c| {
            issue = c
                .verifier(code, &self.config.poivre, maintenant)
                .map(|()| c.identifiant.clone());
        })?;
        let identifiant = issue?;
        if let Some(existant) = self.store.identifiant(&identifiant)? {
            let compte = self
                .store
                .compte(existant.compte)?
                .ok_or(Erreur::CompteInconnu)?;
            if !compte.est_actif() {
                return Err(Erreur::CompteInactif);
            }
            return Ok(IssueVerification::CompteExistant(compte));
        }
        let (ticket, secret) =
            TicketInscription::emettre(identifiant, maintenant, self.config.ttl_ticket_ms, alea);
        self.store.inserer_ticket(&ticket)?;
        Ok(IssueVerification::NouveauCompte(secret))
    }

    /// Le pseudo est-il libre ? Une saisie invalide rend [`Erreur::PseudoInvalide`].
    pub fn pseudo_disponible(&self, saisie: &str) -> Resultat<bool> {
        let pseudo = normaliser_pseudo(saisie)?;
        Ok(self.store.compte_par_pseudo(&pseudo)?.is_none())
    }

    /// Crée un compte sur présentation d'un ticket d'inscription. Les saisies sont validées
    /// AVANT de toucher au ticket (une faute de frappe ne le brûle pas) ; l'unicité de
    /// l'identifiant, garantie par le store, empêche deux comptes pour un même ticket même
    /// sous concurrence ; le ticket est ensuite consommé.
    pub fn inscrire(
        &self,
        ticket: &str,
        inscription: Inscription,
        alea: &mut dyn Alea,
    ) -> Resultat<Compte> {
        let maintenant = self.horloge.maintenant();
        let pseudo = normaliser_pseudo(&inscription.pseudo)?;
        match inscription.naissance {
            Some(naissance) => {
                let aujourdhui = maintenant.date_utc().ok_or(Erreur::NaissanceInvalide)?;
                verifier_naissance(naissance, aujourdhui, self.config.age_minimal)?;
            }
            None if self.config.naissance_requise() => return Err(Erreur::NaissanceRequise),
            None => {}
        }
        let hache = TicketInscription::hacher(ticket);
        let lu = self.store.ticket(&hache)?.ok_or(Erreur::TicketInconnu)?;
        lu.controler(maintenant)?;

        let compte = Compte {
            id: CompteId::generer(alea),
            pseudo,
            naissance: inscription.naissance,
            statut: StatutCompte::Active,
            cree_le: maintenant,
        };
        let identifiant = Identifiant {
            valeur: lu.identifiant.clone(),
            compte: compte.id,
            verifie_le: maintenant,
        };
        self.store.creer_compte(&compte, &identifiant)?;

        let mut consomme = Err(Erreur::TicketInconnu);
        self.store.modifier_ticket(&hache, &mut |t| {
            consomme = t.consommer(maintenant).map(|_| ());
        })?;
        consomme?;
        Ok(compte)
    }

    fn compte_actif(&self, id: CompteId) -> Resultat<Compte> {
        let compte = self.store.compte(id)?.ok_or(Erreur::CompteInconnu)?;
        if compte.est_actif() {
            Ok(compte)
        } else {
            Err(Erreur::CompteInactif)
        }
    }

    /// Rattache l'identité `(kind, sujet)` au compte. La preuve de possession est faite par
    /// l'appelant (login forge, signature Atrium…) ; `preuve` en garde la trace.
    pub fn rattacher_identite(
        &self,
        compte: CompteId,
        kind: TypeIdentite,
        sujet: &str,
        preuve: &str,
    ) -> Resultat<IdentiteRattachee> {
        self.compte_actif(compte)?;
        let sujet = sujet.trim();
        if sujet.is_empty() {
            return Err(Erreur::IdentiteInvalide);
        }
        self.store.rattacher(&IdentiteRattachee {
            kind,
            sujet: sujet.to_string(),
            compte,
            rattache_le: self.horloge.maintenant(),
            preuve: preuve.to_string(),
        })
    }

    /// Enregistre l'appareil (sa clé publique Ed25519) sur le compte. Idempotent pour le
    /// même compte : rend l'appareil existant, révoqué ou non — l'appelant refuse un
    /// appareil révoqué.
    pub fn enregistrer_appareil(
        &self,
        compte: CompteId,
        cle: CleAppareil,
        nom: &str,
        plateforme: Plateforme,
    ) -> Resultat<Appareil> {
        self.compte_actif(compte)?;
        let maintenant = self.horloge.maintenant();
        let nom: String = nom.trim().chars().take(80).collect();
        self.store.ajouter_appareil(&Appareil {
            id: cle.appareil_id(),
            compte,
            cle,
            nom,
            plateforme,
            ajoute_le: maintenant,
            derniere_vue: maintenant,
            revoque_le: None,
        })
    }

    /// Note que l'appareil s'est montré.
    pub fn appareil_vu(&self, id: &AppareilId) -> Resultat<()> {
        let maintenant = self.horloge.maintenant();
        self.store
            .modifier_appareil(id, &mut |a| a.derniere_vue = maintenant)
    }

    /// Révoque un appareil du compte (un appareil d'un autre compte est « inconnu »).
    pub fn revoquer_appareil(&self, compte: CompteId, id: &AppareilId) -> Resultat<()> {
        match self.store.appareil(id)? {
            Some(a) if a.compte == compte => {}
            _ => return Err(Erreur::AppareilInconnu),
        }
        let maintenant = self.horloge.maintenant();
        self.store.modifier_appareil(id, &mut |a| {
            a.revoque_le.get_or_insert(maintenant);
        })
    }

    /// Le profil du compte et sa révision (`None` : jamais écrit, profil par défaut).
    pub fn profil(&self, compte: CompteId) -> Resultat<(Profil, Option<u64>)> {
        Ok(match self.store.profil(compte)? {
            Some((p, r)) => (p, Some(r)),
            None => (Profil::default(), None),
        })
    }

    /// Écrit le profil (normalisé) si la révision attendue est la courante.
    pub fn ecrire_profil(
        &self,
        compte: CompteId,
        profil: Profil,
        attendue: Option<u64>,
    ) -> Resultat<u64> {
        self.compte_actif(compte)?;
        let profil = profil.normaliser()?;
        self.store.ecrire_profil(compte, &profil, attendue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire::Memoire;
    use crate::store::StoreAppareils;
    use crate::normalisation::Indicatif;
    use crate::test_support::{AleaDeterministe, HorlogeReglable, cle_appareil};

    type Service<'h> = Comptes<Memoire, &'h HorlogeReglable>;

    fn service(h: &HorlogeReglable) -> Service<'_> {
        Comptes::new(Memoire::new(), h, ConfigComptes::new(b"poivre".to_vec()))
    }

    fn tel(n: &str) -> IdentifiantNormalise {
        IdentifiantNormalise::telephone(Indicatif::new(33).unwrap(), n).unwrap()
    }

    fn ticket(s: &Service<'_>, n: &str, a: &mut AleaDeterministe) -> SecretTicket {
        let (id, code) = s.demarrer_verification(tel(n), a).unwrap();
        match s.verifier_code(&id, code.as_str(), a).unwrap() {
            IssueVerification::NouveauCompte(t) => t,
            autre => panic!("attendu un ticket : {autre:?}"),
        }
    }

    fn inscription(pseudo: &str) -> Inscription {
        Inscription {
            pseudo: pseudo.into(),
            naissance: None,
        }
    }

    #[test]
    fn nouveau_compte_puis_connexion_du_compte_existant() {
        let h = HorlogeReglable::a(1_765_000_000_000);
        let s = service(&h);
        let mut a = AleaDeterministe::new(1);
        let t = ticket(&s, "0612345678", &mut a);
        let c = s
            .inscrire(t.as_str(), inscription("@Theo"), &mut a)
            .unwrap();
        assert_eq!(c.pseudo, "theo");
        // Même numéro saisi autrement : compte existant, pas de ticket.
        let (id, code) = s
            .demarrer_verification(tel("+33 6 12 34 56 78"), &mut a)
            .unwrap();
        assert_eq!(
            s.verifier_code(&id, code.as_str(), &mut a).unwrap(),
            IssueVerification::CompteExistant(c)
        );
    }

    #[test]
    fn ticket_rejoue_refuse() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(2);
        let t = ticket(&s, "0611111111", &mut a);
        s.inscrire(t.as_str(), inscription("premier"), &mut a)
            .unwrap();
        assert_eq!(
            s.inscrire(t.as_str(), inscription("second"), &mut a),
            Err(Erreur::TicketDejaUtilise)
        );
        assert_eq!(
            s.inscrire("pas-un-ticket", inscription("troisieme"), &mut a),
            Err(Erreur::TicketInconnu)
        );
    }

    #[test]
    fn ticket_expire_refuse() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(3);
        let t = ticket(&s, "0622222222", &mut a);
        h.avancer_ms(TTL_TICKET_DEFAUT_MS as i64);
        assert_eq!(
            s.inscrire(t.as_str(), inscription("tardif"), &mut a),
            Err(Erreur::TicketExpire)
        );
    }

    #[test]
    fn une_saisie_invalide_ne_brule_pas_le_ticket() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(4);
        let t = ticket(&s, "0633333333", &mut a);
        assert_eq!(
            s.inscrire(t.as_str(), inscription("x"), &mut a),
            Err(Erreur::PseudoInvalide)
        );
        assert!(
            s.inscrire(t.as_str(), inscription("valide"), &mut a)
                .is_ok()
        );
    }

    #[test]
    fn pseudo_en_double_refuse() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(5);
        let t1 = ticket(&s, "0644444444", &mut a);
        s.inscrire(t1.as_str(), inscription("theo"), &mut a)
            .unwrap();
        assert_eq!(s.pseudo_disponible("THEO"), Ok(false));
        assert_eq!(s.pseudo_disponible("aurelie"), Ok(true));
        let t2 = ticket(&s, "0655555555", &mut a);
        assert_eq!(
            s.inscrire(t2.as_str(), inscription("Theo"), &mut a),
            Err(Erreur::PseudoPris)
        );
        // Le ticket n'a pas été consommé : il sert avec un autre pseudo.
        assert!(
            s.inscrire(t2.as_str(), inscription("aurelie"), &mut a)
                .is_ok()
        );
    }

    #[test]
    fn identifiant_en_double_refuse() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(6);
        // Deux tickets pour le même numéro (deux vérifications en parallèle).
        let t1 = ticket(&s, "0666666666", &mut a);
        let t2 = ticket(&s, "0666666666", &mut a);
        s.inscrire(t1.as_str(), inscription("premier"), &mut a)
            .unwrap();
        assert_eq!(
            s.inscrire(t2.as_str(), inscription("second"), &mut a),
            Err(Erreur::IdentifiantPris)
        );
    }

    #[test]
    fn code_expire_et_sixieme_essai_via_le_store() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(7);
        let (id, code) = s.demarrer_verification(tel("0677777777"), &mut a).unwrap();
        let faux = if code.as_str() == "000000" {
            "000001"
        } else {
            "000000"
        };
        for _ in 0..5 {
            assert!(matches!(
                s.verifier_code(&id, faux, &mut a),
                Err(Erreur::CodeIncorrect { .. })
            ));
        }
        assert_eq!(
            s.verifier_code(&id, code.as_str(), &mut a),
            Err(Erreur::EssaisEpuises)
        );
        let (id, code) = s.demarrer_verification(tel("0677777777"), &mut a).unwrap();
        h.avancer_ms(10 * 60 * 1000);
        assert_eq!(
            s.verifier_code(&id, code.as_str(), &mut a),
            Err(Erreur::CodeExpire)
        );
        assert_eq!(
            s.verifier_code(&ChallengeId::depuis("inconnu"), "123456", &mut a),
            Err(Erreur::ChallengeInconnu)
        );
    }

    #[test]
    fn age_minimal_et_naissance_requise() {
        let h = HorlogeReglable::a(1_765_238_400_000); // 2025-12-09
        let s = Comptes::new(
            Memoire::new(),
            &h,
            ConfigComptes::new(b"p".to_vec()).avec_age_minimal(15),
        );
        let mut a = AleaDeterministe::new(8);
        let t = ticket(&s, "0688888888", &mut a);
        assert_eq!(
            s.inscrire(t.as_str(), inscription("jeune"), &mut a),
            Err(Erreur::NaissanceRequise)
        );
        let trop_jeune = Inscription {
            pseudo: "jeune".into(),
            naissance: NaiveDate::from_ymd_opt(2012, 1, 1),
        };
        assert_eq!(
            s.inscrire(t.as_str(), trop_jeune, &mut a),
            Err(Erreur::AgeInsuffisant { minimum: 15 })
        );
        let assez = Inscription {
            pseudo: "jeune".into(),
            naissance: NaiveDate::from_ymd_opt(2010, 12, 9),
        };
        assert!(s.inscrire(t.as_str(), assez, &mut a).is_ok());
    }

    #[test]
    fn identite_deja_rattachee_ailleurs_refusee() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(9);
        let t1 = ticket(&s, "0699999991", &mut a);
        let c1 = s
            .inscrire(t1.as_str(), inscription("un_compte"), &mut a)
            .unwrap();
        let t2 = ticket(&s, "0699999992", &mut a);
        let c2 = s
            .inscrire(t2.as_str(), inscription("deux_compte"), &mut a)
            .unwrap();
        s.rattacher_identite(c1.id, TypeIdentite::Atrium, "acct-01", "atrium:signature")
            .unwrap();
        assert_eq!(
            s.rattacher_identite(c2.id, TypeIdentite::Atrium, "acct-01", "atrium:signature"),
            Err(Erreur::IdentiteDejaRattachee)
        );
        assert_eq!(
            s.rattacher_identite(c2.id, TypeIdentite::Atrium, "  ", "x"),
            Err(Erreur::IdentiteInvalide)
        );
    }

    #[test]
    fn appareils_et_revocation() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(10);
        let t = ticket(&s, "0610101010", &mut a);
        let c = s
            .inscrire(t.as_str(), inscription("proprio"), &mut a)
            .unwrap();
        let app = s
            .enregistrer_appareil(c.id, cle_appareil(3), " iPhone ", Plateforme::Ios)
            .unwrap();
        assert_eq!(app.nom, "iPhone");
        h.avancer_ms(1_000);
        s.appareil_vu(&app.id).unwrap();
        let autre = CompteId::generer(&mut a);
        assert_eq!(
            s.revoquer_appareil(autre, &app.id),
            Err(Erreur::AppareilInconnu)
        );
        s.revoquer_appareil(c.id, &app.id).unwrap();
        let lu = s.store().appareil(&app.id).unwrap().unwrap();
        assert_eq!(lu.revoque_le, Some(crate::Instant(1_000)));
        assert_eq!(lu.derniere_vue, crate::Instant(1_000));
    }

    #[test]
    fn profil_par_defaut_puis_ecriture_optimiste() {
        let h = HorlogeReglable::a(0);
        let s = service(&h);
        let mut a = AleaDeterministe::new(11);
        let t = ticket(&s, "0612121212", &mut a);
        let c = s
            .inscrire(t.as_str(), inscription("reglages"), &mut a)
            .unwrap();
        let (mut p, rev) = s.profil(c.id).unwrap();
        assert_eq!(rev, None);
        p.voix.lecture_auto = true;
        let r1 = s.ecrire_profil(c.id, p.clone(), None).unwrap();
        assert!(matches!(
            s.ecrire_profil(c.id, p.clone(), None),
            Err(Erreur::ConflitVersion { .. })
        ));
        assert_eq!(s.ecrire_profil(c.id, p, Some(r1)), Ok(r1 + 1));
    }

    #[test]
    fn la_memoire_respecte_le_contrat_des_stores() {
        crate::test_support::conformite::tout(Memoire::new);
    }
}
