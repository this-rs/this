//! L'implémentation obrain tient le contrat des stores de `this-account`, et tout ce
//! qu'elle écrit se relit après réouverture du store sur disque.

use this_account::store::{
    StoreAppareils, StoreComptes, StoreIdentites, StoreProfils, StoreVerification,
};
use this_account::test_support::{AleaDeterministe, cle_appareil, conformite};
use this_account::{
    Appareil, Challenge, Compte, CompteId, Identifiant, IdentifiantNormalise, IdentiteRattachee,
    Instant, Plateforme, PolitiqueChallenge, Profil, StatutCompte, TicketInscription, TypeIdentite,
};
use this_account_server::store_obrain::{NouvelleEntree, StoreObrain};

#[test]
fn conformite_en_memoire() {
    conformite::tout(StoreObrain::en_memoire);
}

#[test]
fn conformite_sur_disque() {
    let dir = tempfile::tempdir().unwrap();
    let n = std::sync::atomic::AtomicUsize::new(0);
    conformite::tout(|| {
        let i = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        StoreObrain::ouvrir(&dir.path().join(format!("s{i}.obrain"))).unwrap()
    });
}

#[test]
fn tout_est_relu_apres_reouverture() {
    let dir = tempfile::tempdir().unwrap();
    let chemin = dir.path().join("comptes.obrain");
    let mut a = AleaDeterministe::new(42);
    let email = IdentifiantNormalise::email("theo@exemple.fr").unwrap();
    let compte = Compte {
        id: CompteId::generer(&mut a),
        pseudo: "theo".into(),
        naissance: None,
        statut: StatutCompte::Active,
        cree_le: Instant(1),
    };
    let cle = cle_appareil(7);
    let (challenge, _) = Challenge::emettre(
        email.clone(),
        PolitiqueChallenge::default(),
        b"poivre",
        Instant(2),
        &mut a,
    );
    let (ticket, _) = TicketInscription::emettre(email.clone(), Instant(3), 1000, &mut a);
    {
        let s = StoreObrain::ouvrir(&chemin).unwrap();
        s.creer_compte(
            &compte,
            &Identifiant {
                valeur: email.clone(),
                compte: compte.id,
                verifie_le: Instant(1),
            },
        )
        .unwrap();
        s.ajouter_appareil(&Appareil {
            id: cle.appareil_id(),
            compte: compte.id,
            cle,
            nom: "Mac".into(),
            plateforme: Plateforme::Macos,
            ajoute_le: Instant(4),
            derniere_vue: Instant(4),
            revoque_le: None,
        })
        .unwrap();
        s.modifier_appareil(&cle.appareil_id(), &mut |a| a.revoque_le = Some(Instant(9)))
            .unwrap();
        s.rattacher(&IdentiteRattachee {
            kind: TypeIdentite::Atrium,
            sujet: "acct-1".into(),
            compte: compte.id,
            rattache_le: Instant(5),
            preuve: "test".into(),
        })
        .unwrap();
        s.inserer_challenge(&challenge).unwrap();
        s.modifier_challenge(&challenge.id, &mut |c| {
            let _ = c.verifier("999999x", b"poivre", Instant(6));
        })
        .unwrap();
        s.inserer_ticket(&ticket).unwrap();
        let mut p = Profil::default();
        p.voix.lecture_auto = true;
        assert_eq!(s.ecrire_profil(compte.id, &p, None), Ok(1));
        assert_eq!(s.ecrire_profil(compte.id, &p, Some(1)), Ok(2));
        s.journaliser(
            NouvelleEntree {
                action: "test".into(),
                compte: Some(compte.id),
                ..Default::default()
            },
            Instant(7),
        )
        .unwrap();
    }
    // Réouverture : le verrou exclusif a été rendu, tout revient d'obrain.
    let s = StoreObrain::ouvrir(&chemin).unwrap();
    assert_eq!(s.compte(compte.id).unwrap(), Some(compte.clone()));
    assert_eq!(s.compte_par_pseudo("theo").unwrap().unwrap().id, compte.id);
    assert_eq!(s.identifiant(&email).unwrap().unwrap().compte, compte.id);
    let app = s.appareil(&cle.appareil_id()).unwrap().unwrap();
    assert_eq!(app.revoque_le, Some(Instant(9)));
    assert_eq!(s.identites_du_compte(compte.id).unwrap().len(), 1);
    let c = s.dernier_challenge(&email).unwrap().unwrap();
    assert_eq!(c.essais, 1, "l'essai raté survit au redémarrage");
    assert!(s.ticket(&ticket.hache).unwrap().is_some());
    let (p, r) = s.profil(compte.id).unwrap().unwrap();
    assert_eq!(r, 2);
    assert!(p.voix.lecture_auto);
    let audit = s.audit().unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].action, "test");
    // Les unicités tiennent toujours après relecture.
    let autre = Compte {
        id: CompteId::generer(&mut a),
        pseudo: "theo".into(),
        ..compte.clone()
    };
    assert!(
        s.creer_compte(
            &autre,
            &Identifiant {
                valeur: IdentifiantNormalise::email("x@y.fr").unwrap(),
                compte: autre.id,
                verifie_le: Instant(1)
            }
        )
        .is_err()
    );
}
