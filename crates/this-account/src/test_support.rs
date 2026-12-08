//! Outils de test : horloge réglable, aléa **déterministe**, clés d'appareil valides.
//!
//! Compilé seulement pour les tests ou avec la feature `test-support`. L'aléa d'ici n'est
//! PAS cryptographique : un binaire de production ne doit jamais l'utiliser.

use crate::entites::CleAppareil;
use crate::{Alea, Horloge, Instant};
use std::sync::atomic::{AtomicI64, Ordering};

/// Une horloge que le test avance à la main.
#[derive(Debug, Default)]
pub struct HorlogeReglable(AtomicI64);

impl HorlogeReglable {
    pub fn a(ms: i64) -> Self {
        Self(AtomicI64::new(ms))
    }
    pub fn avancer_ms(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Horloge for HorlogeReglable {
    fn maintenant(&self) -> Instant {
        Instant(self.0.load(Ordering::SeqCst))
    }
}

impl<H: Horloge + ?Sized> Horloge for &H {
    fn maintenant(&self) -> Instant {
        (**self).maintenant()
    }
}

/// Un générateur xorshift64* : reproductible, NON cryptographique.
#[derive(Debug, Clone)]
pub struct AleaDeterministe(u64);

impl AleaDeterministe {
    pub fn new(graine: u64) -> Self {
        Self(graine.max(1))
    }
    fn suivant(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

impl Alea for AleaDeterministe {
    fn remplir(&mut self, octets: &mut [u8]) {
        for bloc in octets.chunks_mut(8) {
            let v = self.suivant().to_le_bytes();
            bloc.copy_from_slice(&v[..bloc.len()]);
        }
    }
}

/// Un aléa qui rejoue des octets fixés (pour forcer un code donné), puis des zéros.
#[derive(Debug, Clone, Default)]
pub struct AleaRejoue(pub Vec<u8>);

impl Alea for AleaRejoue {
    fn remplir(&mut self, octets: &mut [u8]) {
        for o in octets.iter_mut() {
            *o = if self.0.is_empty() {
                0
            } else {
                self.0.remove(0)
            };
        }
    }
}

/// Une clé publique d'appareil valide, dérivée d'une graine.
pub fn cle_appareil(graine: u8) -> CleAppareil {
    let signature = ed25519_dalek::SigningKey::from_bytes(&[graine; 32]);
    CleAppareil::depuis_octets(signature.verifying_key().to_bytes()).expect("clé valide")
}

/// Suite de conformité des stores : le contrat d'unicité et d'atomicité de
/// [`crate::store`], vérifié sur n'importe quelle implémentation (mémoire ici, obrain dans
/// le serveur). Chaque fonction panique sur la première violation.
pub mod conformite {
    use crate::challenge::{Challenge, PolitiqueChallenge, TicketInscription};
    use crate::entites::{
        Appareil, Compte, CompteId, Identifiant, IdentiteRattachee, Plateforme, StatutCompte,
        TypeIdentite,
    };
    use crate::normalisation::IdentifiantNormalise;
    use crate::profil::Profil;
    use crate::store::Stores;
    use crate::{Erreur, Instant};

    use super::{AleaDeterministe, cle_appareil};

    fn compte(alea: &mut AleaDeterministe, pseudo: &str) -> Compte {
        Compte {
            id: CompteId::generer(alea),
            pseudo: pseudo.into(),
            naissance: None,
            statut: StatutCompte::Active,
            cree_le: Instant(0),
        }
    }

    fn email(s: &str) -> IdentifiantNormalise {
        IdentifiantNormalise::email(s).unwrap()
    }

    fn ident(c: &Compte, s: &str) -> Identifiant {
        Identifiant {
            valeur: email(s),
            compte: c.id,
            verifie_le: Instant(0),
        }
    }

    /// Lance toute la suite sur des stores neufs fournis par `neuf`.
    pub fn tout<S: Stores>(neuf: impl Fn() -> S) {
        unicite_pseudo_et_identifiant(&neuf());
        identite_rattachee_a_un_seul_compte(&neuf());
        appareil_a_un_seul_compte(&neuf());
        verification_persistee(&neuf());
        profil_version_optimiste(&neuf());
    }

    pub fn unicite_pseudo_et_identifiant<S: Stores>(s: &S) {
        let mut a = AleaDeterministe::new(11);
        let c1 = compte(&mut a, "theo");
        s.creer_compte(&c1, &ident(&c1, "t@x.fr")).unwrap();
        // Pseudo en double.
        let c2 = compte(&mut a, "theo");
        assert_eq!(
            s.creer_compte(&c2, &ident(&c2, "autre@x.fr")),
            Err(Erreur::PseudoPris)
        );
        // Identifiant en double : rien n'est créé (atomicité compte + identifiant).
        let c3 = compte(&mut a, "aurelie");
        assert_eq!(
            s.creer_compte(&c3, &ident(&c3, "t@x.fr")),
            Err(Erreur::IdentifiantPris)
        );
        assert_eq!(s.compte(c3.id).unwrap(), None);
        assert_eq!(s.compte_par_pseudo("aurelie").unwrap(), None);
        // Ajout d'un identifiant déjà pris.
        assert_eq!(
            s.ajouter_identifiant(&ident(&c1, "t@x.fr")),
            Err(Erreur::IdentifiantPris)
        );
        // Renommer vers un pseudo pris.
        s.creer_compte(&c3, &ident(&c3, "a@x.fr")).unwrap();
        let mut renomme = c3.clone();
        renomme.pseudo = "theo".into();
        assert_eq!(s.maj_compte(&renomme), Err(Erreur::PseudoPris));
        renomme.pseudo = "aurelie_2".into();
        s.maj_compte(&renomme).unwrap();
        assert!(s.compte_par_pseudo("aurelie").unwrap().is_none());
        assert_eq!(s.compte_par_pseudo("aurelie_2").unwrap().unwrap().id, c3.id);
    }

    pub fn identite_rattachee_a_un_seul_compte<S: Stores>(s: &S) {
        let mut a = AleaDeterministe::new(12);
        let (c1, c2) = (compte(&mut a, "un_"), compte(&mut a, "deux"));
        s.creer_compte(&c1, &ident(&c1, "1@x.fr")).unwrap();
        s.creer_compte(&c2, &ident(&c2, "2@x.fr")).unwrap();
        let id = |c: &Compte| IdentiteRattachee {
            kind: TypeIdentite::Forge,
            sujet: "forge-42".into(),
            compte: c.id,
            rattache_le: Instant(0),
            preuve: "forge:login".into(),
        };
        s.rattacher(&id(&c1)).unwrap();
        assert_eq!(s.rattacher(&id(&c1)).unwrap().compte, c1.id, "idempotent");
        assert_eq!(s.rattacher(&id(&c2)), Err(Erreur::IdentiteDejaRattachee));
        // Même sujet, autre service : indépendant.
        let mut voix = id(&c2);
        voix.kind = TypeIdentite::Voix;
        s.rattacher(&voix).unwrap();
        assert_eq!(s.identites_du_compte(c2.id).unwrap().len(), 1);
    }

    pub fn appareil_a_un_seul_compte<S: Stores>(s: &S) {
        let mut a = AleaDeterministe::new(13);
        let (c1, c2) = (compte(&mut a, "mac_"), compte(&mut a, "ios_"));
        let cle = cle_appareil(1);
        let app = |c: &Compte| Appareil {
            id: cle.appareil_id(),
            compte: c.id,
            cle,
            nom: "Mac".into(),
            plateforme: Plateforme::Macos,
            ajoute_le: Instant(0),
            derniere_vue: Instant(0),
            revoque_le: None,
        };
        s.ajouter_appareil(&app(&c1)).unwrap();
        assert_eq!(s.ajouter_appareil(&app(&c1)).unwrap().compte, c1.id);
        assert_eq!(s.ajouter_appareil(&app(&c2)), Err(Erreur::AppareilDejaLie));
        s.modifier_appareil(&cle.appareil_id(), &mut |a| a.revoque_le = Some(Instant(5)))
            .unwrap();
        assert!(
            s.appareil(&cle.appareil_id())
                .unwrap()
                .unwrap()
                .est_revoque()
        );
    }

    pub fn verification_persistee<S: Stores>(s: &S) {
        let mut a = AleaDeterministe::new(14);
        let (c, _) = Challenge::emettre(
            email("v@x.fr"),
            PolitiqueChallenge::default(),
            b"p",
            Instant(0),
            &mut a,
        );
        s.inserer_challenge(&c).unwrap();
        s.modifier_challenge(&c.id, &mut |c| {
            let _ = c.verifier("000000x", b"p", Instant(1));
        })
        .unwrap();
        let mut essais = 0;
        s.modifier_challenge(&c.id, &mut |c| essais = c.essais)
            .unwrap();
        assert_eq!(essais, 1, "un essai raté est persisté");
        let (t, secret) = TicketInscription::emettre(email("v@x.fr"), Instant(0), 1_000, &mut a);
        s.inserer_ticket(&t).unwrap();
        let hache = TicketInscription::hacher(secret.as_str());
        s.modifier_ticket(&hache, &mut |t| {
            t.consommer(Instant(1)).unwrap();
        })
        .unwrap();
        assert!(s.ticket(&hache).unwrap().unwrap().utilise_le.is_some());
        assert_eq!(
            s.modifier_ticket("inconnu", &mut |_| {}),
            Err(Erreur::TicketInconnu)
        );
    }

    pub fn profil_version_optimiste<S: Stores>(s: &S) {
        let mut a = AleaDeterministe::new(15);
        let id = CompteId::generer(&mut a);
        let p = Profil::default();
        assert_eq!(s.ecrire_profil(id, &p, None), Ok(1));
        assert_eq!(
            s.ecrire_profil(id, &p, None),
            Err(Erreur::ConflitVersion {
                attendue: None,
                actuelle: Some(1)
            })
        );
        assert_eq!(s.ecrire_profil(id, &p, Some(1)), Ok(2));
        assert_eq!(s.profil(id).unwrap().unwrap().1, 2);
    }
}
