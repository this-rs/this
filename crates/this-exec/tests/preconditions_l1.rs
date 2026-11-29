use std::sync::Barrier;

use async_trait::async_trait;
use this_exec::Refus;
use this_exec::lang::eval::{EtatShell, Lieu, LieuMemoire, Meta, Precondition, evaluer_ligne};
use this_exec::lang::syntax::analyser;

struct LieuCreationConcurrente {
    memoire: LieuMemoire,
    deux_lectures_effectuees: Barrier,
}

#[async_trait]
impl Lieu for LieuCreationConcurrente {
    async fn stat(&self, chemin: &str) -> Result<Option<Meta>, Refus> {
        let meta = self.memoire.stat(chemin).await?;
        assert!(meta.is_none());
        self.deux_lectures_effectuees.wait();
        Ok(meta)
    }

    async fn lire(&self, chemin: &str) -> Result<Vec<u8>, Refus> {
        self.memoire.lire(chemin).await
    }

    async fn ecrire(&self, chemin: &str, octets: &[u8], pre: Precondition) -> Result<(), Refus> {
        self.memoire.ecrire(chemin, octets, pre).await
    }

    fn etag(&self, octets: &[u8]) -> String {
        self.memoire.etag(octets)
    }
}

#[test]
fn deux_appels_constatent_absence_et_un_seul_cree() {
    let lieu = &LieuCreationConcurrente {
        memoire: LieuMemoire::nouveau(),
        deux_lectures_effectuees: Barrier::new(2),
    };

    let (premier, second) = std::thread::scope(|taches| {
        let premier = taches.spawn(|| {
            let mut etat = EtatShell::nouveau("/work");
            let ligne = analyser("echo premier >> /work/note").unwrap();
            evaluer_ligne(&ligne, lieu, &mut etat)
        });
        let second = taches.spawn(|| {
            let mut etat = EtatShell::nouveau("/work");
            let ligne = analyser("echo second >> /work/note").unwrap();
            evaluer_ligne(&ligne, lieu, &mut etat)
        });
        (premier.join().unwrap(), second.join().unwrap())
    });

    let resultat = lieu.memoire.contenu("/work/note").unwrap();
    match (premier, second) {
        (Ok(vainqueur), Err(Refus::Concurrence { chemin })) => {
            assert_eq!(vainqueur.statut, 0);
            assert_eq!(chemin, "/work/note");
            assert_eq!(resultat, b"premier\n");
        }
        (Err(Refus::Concurrence { chemin }), Ok(vainqueur)) => {
            assert_eq!(vainqueur.statut, 0);
            assert_eq!(chemin, "/work/note");
            assert_eq!(resultat, b"second\n");
        }
        _ => panic!("exactement une écriture doit gagner et l’autre rendre Concurrence"),
    }
}
