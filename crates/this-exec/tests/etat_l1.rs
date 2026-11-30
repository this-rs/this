use this_exec::Refus;
use this_exec::lang::eval::{EtatShell, LieuMemoire, evaluer_ligne};
use this_exec::lang::syntax::analyser;

#[test]
fn cwd_persiste_et_ne_change_pas_la_racine() {
    let lieu = LieuMemoire::nouveau();
    lieu.poser("/work/sous/entree", b"b\n");
    let mut etat = EtatShell::nouveau("/work");

    let premier = analyser("pwd; cd sous; pwd").unwrap();
    let sortie = evaluer_ligne(&premier, &lieu, &mut etat).unwrap();
    assert_eq!(sortie.stdout, "/work\n/work/sous\n");

    let suite = analyser("cat entree; echo repris >> entree; cat entree").unwrap();
    let sortie = evaluer_ligne(&suite, &lieu, &mut etat).unwrap();
    assert_eq!(sortie.stdout, "b\nb\nrepris\n");

    let evasion = analyser("cd ../../").unwrap();
    assert!(matches!(
        evaluer_ligne(&evasion, &lieu, &mut etat),
        Err(Refus::HorsPortee(_))
    ));

    let racine = analyser("cd absent || pwd; cd; pwd").unwrap();
    let sortie = evaluer_ligne(&racine, &lieu, &mut etat).unwrap();
    assert_eq!(sortie.stdout, "/work/sous\n/work\n");
}

#[test]
fn jobs_liste_la_table_et_exit_ferme_la_session() {
    let lieu = LieuMemoire::nouveau();
    let mut etat = EtatShell::nouveau("/work");
    let commande =
        analyser("gate & jobs; exit 7 || echo ne-doit-pas-tourner; echo x > apres").unwrap();
    let sortie = evaluer_ligne(&commande, &lieu, &mut etat).unwrap();
    assert_eq!(sortie.stdout, "1 en_cours\n");
    assert_eq!(sortie.statut, 7);
    assert!(lieu.contenu("/work/apres").is_none());
    assert!(matches!(
        evaluer_ligne(&analyser("pwd").unwrap(), &lieu, &mut etat),
        Err(Refus::HorsPortee(_))
    ));
}
