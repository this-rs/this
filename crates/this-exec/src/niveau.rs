//! Les niveaux d'accès : quatre barreaux, chacun strictement inclus dans le suivant.
//!
//! Un niveau est un **bundle nommé**, pas un interrupteur : « monte d'un cran » doit
//! vouloir dire quelque chose, et « fais redescendre le sous-agent » aussi. Ce module porte
//! la table et la règle d'inclusion ; il ne porte aucun octroi — accorder est le métier de
//! la porte (`desktop_consent`), et un fichier de table n'accorde rien.
//!
//! Trois choses y sont DÉCLARÉES, jamais déduites :
//!
//! - les **outils** de harnais qu'un niveau ouvre (`fs_write`, `fs_patch`, `sh_job`…) ;
//! - les **classes** de commande qu'il autorise (voir [`crate::Classe`]) ;
//! - l'**étendue** des chemins qu'il couvre ([`Etendue`]).
//!
//! L'inclusion se démontre par [`Niveau::inclus`], et le test
//! `les_niveaux_sont_emboites` la vérifie sur les quatre : si quelqu'un ajoute un outil au
//! mauvais barreau, le test tombe. C'est la seule façon d'empêcher qu'une échelle devienne
//! une collection de cases.
//!
//! `Classe::Privilege` n'apparaît dans AUCUN barreau : un niveau qui la contiendrait
//! promettrait ce que rien ne peut accorder.

use crate::classe::Classe;

/// Un niveau d'accès, du plus faible au plus engageant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Niveau {
    /// Lire : rien ne change.
    Lecture,
    /// Écrire dans la racine de travail déclarée. Le défaut d'un agent qui code.
    Espace,
    /// Écrire hors de la racine (dossier de la personne) et sortir sur le réseau.
    Hote,
    /// Tout, sauf ce qui n'est accordable à personne.
    Complet,
}

/// Jusqu'où les chemins d'un niveau peuvent aller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Etendue {
    /// La racine de travail déclarée, et rien au-dessus.
    Racine,
    /// Le dossier de la personne, moins les zones sensibles (la porte les nomme).
    DossierPersonnel,
    /// La machine.
    Machine,
}

/// La phrase d'un refus de CLASSE : elle nomme le barreau qu'il faudrait, et celui qui est
/// accordé. Une seule phrase, la même pour l'écran et pour le modèle — c'est ce qui rend une
/// porte compréhensible sans documenter un code d'erreur.
pub fn refus_classe(classe: Classe, accorde: Option<Niveau>) -> String {
    if !classe.accordable() {
        return format!(
            "refusé : la classe {classe} n'est accordable à PERSONNE, à aucun mode — un \
             interpréteur exécute ce qu'on lui écrit, donc il n'est pas bornable"
        );
    }
    let requis = match Niveau::pour_classe(classe) {
        Some(niveau) => niveau,
        // Une classe accordable qu'aucun barreau n'ouvre est une incohérence de l'échelle :
        // on la dit, plutôt que de laisser croire qu'un mode l'ouvrirait.
        None => {
            return format!(
                "refusé : aucune échelle n'ouvre la classe {classe} — l'échelle est incohérente"
            );
        }
    };
    match accorde {
        None => format!(
            "refusé : cette commande est de classe {classe} ; rien n'est accordé (mode « Fermé »). \
             Il faut au moins « {} ».",
            requis.libelle()
        ),
        Some(niveau) => format!(
            "refusé : cette commande est de classe {classe} ; le mode « {} » ne l'ouvre pas. \
             Il faut « {} ».",
            niveau.libelle(),
            requis.libelle()
        ),
    }
}

/// Les zones qu'AUCUNE étendue n'ouvre : les secrets de la personne, nommés une fois.
///
/// Chemin relatif au dossier personnel. La liste est courte et déclarée : ce qui n'y est pas
/// est lisible au barreau « Personnel », et c'est ce que la phrase de ce barreau promet.
/// Ajouter une zone est une décision relue, comme une ligne de la table de classification.
pub const ZONES_SENSIBLES: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".netrc",
    ".pgpass",
    ".config/gh",
    ".docker/config.json",
    "Library/Keychains",
    "Library/Cookies",
];

/// Ce qu'un niveau ouvre. Table DÉCLARÉE, une ligne par barreau, sans calcul.
pub struct Droits {
    /// Les outils de harnais ouverts à ce niveau.
    pub outils: &'static [&'static str],
    /// Les classes de commande autorisées à ce niveau.
    pub classes: &'static [Classe],
    /// L'étendue des chemins couverte.
    pub etendue: Etendue,
}

/// Lecture seule. Aucun octet du monde ne change.
pub const LECTURE: Droits = Droits {
    outils: &[
        "fs_ls",
        "fs_read",
        "fs_grep",
        "fs_glob",
        "vcs_log",
        "vcs_diff",
        "architecture",
    ],
    classes: &[Classe::Lecture],
    etendue: Etendue::Racine,
};

/// Écrire dans la racine. Le défaut d'un agent qui code.
pub const ESPACE: Droits = Droits {
    outils: &[
        "fs_ls",
        "fs_read",
        "fs_grep",
        "fs_glob",
        "vcs_log",
        "vcs_diff",
        "architecture",
        "fs_write",
        "fs_edit",
        "fs_rm",
        "fs_mv",
        "fs_patch",
        "vcs_restore",
    ],
    classes: &[Classe::Lecture, Classe::EcritureEspace],
    etendue: Etendue::Racine,
};

/// Écrire hors racine dans une portée nommée, et sortir sur le réseau.
pub const HOTE: Droits = Droits {
    outils: &[
        "fs_ls",
        "fs_read",
        "fs_grep",
        "fs_glob",
        "vcs_log",
        "vcs_diff",
        "architecture",
        "fs_write",
        "fs_edit",
        "fs_rm",
        "fs_mv",
        "fs_patch",
        "vcs_restore",
    ],
    classes: &[
        Classe::Lecture,
        Classe::EcritureEspace,
        Classe::EcritureHorsEspace,
        Classe::Reseau,
    ],
    etendue: Etendue::DossierPersonnel,
};

/// Tout, sauf ce qui n'est accordable à personne : les processus longs arrivent ici.
pub const COMPLET: Droits = Droits {
    outils: &[
        "fs_ls",
        "fs_read",
        "fs_grep",
        "fs_glob",
        "vcs_log",
        "vcs_diff",
        "architecture",
        "fs_write",
        "fs_edit",
        "fs_rm",
        "fs_mv",
        "fs_patch",
        "vcs_restore",
        "sh_exec",
        "sh_job",
    ],
    classes: &[
        Classe::Lecture,
        Classe::EcritureEspace,
        Classe::EcritureHorsEspace,
        Classe::Reseau,
        Classe::ProcessusLong,
    ],
    etendue: Etendue::Machine,
};

impl Niveau {
    /// Le nom stable, pour les refus et les journaux.
    pub fn nom(self) -> &'static str {
        match self {
            Niveau::Lecture => "lecture",
            Niveau::Espace => "espace",
            Niveau::Hote => "hote",
            Niveau::Complet => "complet",
        }
    }

    /// Le rang : 1 à 4. Le zéro est réservé au refus (« fermé »), qui n'est pas un barreau
    /// mais l'absence d'accord — c'est pourquoi il n'est pas un [`Niveau`].
    pub fn rang(self) -> u8 {
        match self {
            Niveau::Lecture => 1,
            Niveau::Espace => 2,
            Niveau::Hote => 3,
            Niveau::Complet => 4,
        }
    }

    /// Le barreau d'un rang. `None` pour 0 (fermé) et au-delà du dernier.
    pub fn depuis_rang(rang: u8) -> Option<Niveau> {
        [
            Niveau::Lecture,
            Niveau::Espace,
            Niveau::Hote,
            Niveau::Complet,
        ]
        .into_iter()
        .find(|niveau| niveau.rang() == rang)
    }

    /// Le mot que la personne lit dans l'écran. Court, et il ne promet que ce que le
    /// barreau ouvre.
    pub fn libelle(self) -> &'static str {
        match self {
            Niveau::Lecture => "Lire",
            Niveau::Espace => "Travailler",
            Niveau::Hote => "Personnel",
            Niveau::Complet => "Machine",
        }
    }

    /// Ce que le barreau ouvre, en une phrase que la personne peut contredire. C'est le seul
    /// texte de l'écran qui compte : un libellé sans phrase est un nom de code.
    pub fn en_clair(self) -> &'static str {
        match self {
            Niveau::Lecture => {
                "Il mesure la machine (df, du, ps, lsof, uname) et lit son dossier de travail. \
                 Aucun fichier n'est modifié."
            }
            Niveau::Espace => {
                "Il écrit dans son dossier de travail, et lance builds et tests. Rien hors de \
                 ce dossier."
            }
            Niveau::Hote => {
                "Il sort de son dossier : il lit ton dossier personnel — sauf les zones \
                 secrètes nommées — écrit dedans, et sort sur le réseau."
            }
            Niveau::Complet => {
                "Toute la machine, sauf ce qui n'est accordable à personne : changement de \
                 droits, d'identité, de démarrage (sudo, chown, launchctl…)."
            }
        }
    }

    /// Les droits de ce niveau.
    pub fn droits(self) -> &'static Droits {
        match self {
            Niveau::Lecture => &LECTURE,
            Niveau::Espace => &ESPACE,
            Niveau::Hote => &HOTE,
            Niveau::Complet => &COMPLET,
        }
    }

    /// Les PROGRAMMES que ce niveau accorde, lus dans la table de classification.
    ///
    /// Un programme dont la classe de base n'est pas ouverte au barreau n'est pas accordé —
    /// et `Privilege` n'apparaît nulle part, par [`Niveau::permet_classe`], pas par une
    /// exception écrite ici.
    pub fn programmes(self) -> Vec<&'static str> {
        crate::classe::programmes()
            .filter(|(_, classe)| self.permet_classe(*classe))
            .map(|(programme, _)| programme)
            .collect()
    }

    /// Les préfixes de chemins que l'étendue du barreau ouvre. `racine` : le dossier de
    /// travail ; `personnel` : le dossier de la personne (vide si on ne le connaît pas).
    pub fn autorises(self, racine: &str, personnel: &str) -> Vec<String> {
        match self.droits().etendue {
            Etendue::Racine => vec![racine.to_string()],
            Etendue::DossierPersonnel => vec![racine.to_string(), personnel.to_string()],
            Etendue::Machine => vec!["/".to_string()],
        }
    }

    /// Les zones qu'aucune étendue n'ouvre, en absolu. Elles ne s'appliquent que si
    /// l'étendue va au-delà de la racine : dans son dossier de travail, l'agent lit tout.
    pub fn interdits(self, personnel: &str) -> Vec<String> {
        if self.droits().etendue == Etendue::Racine || personnel.is_empty() {
            return Vec::new();
        }
        ZONES_SENSIBLES
            .iter()
            .map(|zone| format!("{}/{zone}", personnel.trim_end_matches('/')))
            .collect()
    }

    /// Vrai si cet outil est ouvert à ce niveau.
    pub fn permet_outil(self, outil: &str) -> bool {
        self.droits().outils.contains(&outil)
    }

    /// Vrai si cette classe est autorisée à ce niveau.
    ///
    /// `Privilege` rend TOUJOURS faux, quel que soit le niveau : c'est une propriété de la
    /// classe ([`Classe::accordable`]), pas une case à cocher dans un barreau.
    pub fn permet_classe(self, classe: Classe) -> bool {
        classe.accordable() && self.droits().classes.contains(&classe)
    }

    /// Vrai si `self` est **inclus** dans `autre` : tout ce que `self` ouvre, `autre`
    /// l'ouvre aussi.
    pub fn inclus(self, autre: Niveau) -> bool {
        if self > autre {
            return false;
        }
        let (moi, lui) = (self.droits(), autre.droits());
        moi.etendue <= lui.etendue
            && moi.outils.iter().all(|o| lui.outils.contains(o))
            && moi.classes.iter().all(|c| lui.classes.contains(c))
    }

    /// Le niveau qui ouvre exactement cet outil. `None` si aucun.
    pub fn pour_outil(outil: &str) -> Option<Niveau> {
        [
            Niveau::Lecture,
            Niveau::Espace,
            Niveau::Hote,
            Niveau::Complet,
        ]
        .into_iter()
        .find(|n| n.permet_outil(outil))
    }

    /// Le niveau qui autorise cette classe. `None` pour `Privilege`.
    pub fn pour_classe(classe: Classe) -> Option<Niveau> {
        [
            Niveau::Lecture,
            Niveau::Espace,
            Niveau::Hote,
            Niveau::Complet,
        ]
        .into_iter()
        .find(|n| n.permet_classe(classe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOUS: [Niveau; 4] = [
        Niveau::Lecture,
        Niveau::Espace,
        Niveau::Hote,
        Niveau::Complet,
    ];

    #[test]
    fn les_niveaux_sont_emboites() {
        // L'échelle est un emboîtement, pas une collection de cases. Ce test tombe si
        // quelqu'un ajoute un outil au mauvais barreau, ou retire une classe d'un barreau
        // supérieur.
        for (i, bas) in TOUS.iter().enumerate() {
            for haut in &TOUS[i..] {
                assert!(
                    bas.inclus(*haut),
                    "{} devrait être inclus dans {}",
                    bas.nom(),
                    haut.nom()
                );
            }
            for bas2 in TOUS.iter().take(i) {
                assert!(
                    !bas.inclus(*bas2),
                    "{} ne doit pas être inclus dans {}",
                    bas.nom(),
                    bas2.nom()
                );
            }
        }
    }

    #[test]
    fn privilege_n_est_ouvert_a_aucun_niveau() {
        for niveau in TOUS {
            assert!(
                !niveau.permet_classe(Classe::Privilege),
                "{} ne doit pas ouvrir Privilege",
                niveau.nom()
            );
        }
        assert_eq!(Niveau::pour_classe(Classe::Privilege), None);
    }

    #[test]
    fn ecrire_demande_l_espace_et_lire_la_lecture() {
        assert!(Niveau::Lecture.permet_outil("fs_read"));
        assert!(!Niveau::Lecture.permet_outil("fs_write"));
        assert!(Niveau::Espace.permet_outil("fs_write"));
        assert!(Niveau::Espace.permet_outil("fs_patch"));
        assert!(!Niveau::Espace.permet_outil("sh_job"));
        assert_eq!(Niveau::pour_outil("fs_edit"), Some(Niveau::Espace));
        assert_eq!(Niveau::pour_outil("outil_qui_n_existe_pas"), None);
    }

    #[test]
    fn executer_une_commande_de_lecture_ne_demande_pas_l_espace() {
        assert!(Niveau::Lecture.permet_classe(Classe::Lecture));
        assert!(!Niveau::Lecture.permet_classe(Classe::EcritureEspace));
        assert!(Niveau::Espace.permet_classe(Classe::EcritureEspace));
        assert!(
            !Niveau::Espace.permet_classe(Classe::Reseau),
            "le réseau demande l'hôte"
        );
        assert!(Niveau::Hote.permet_classe(Classe::Reseau));
        assert!(!Niveau::Hote.permet_classe(Classe::ProcessusLong));
        assert!(Niveau::Complet.permet_classe(Classe::ProcessusLong));
        assert_eq!(Niveau::pour_classe(Classe::Reseau), Some(Niveau::Hote));
    }

    #[test]
    fn les_etendues_ne_descendent_jamais() {
        assert_eq!(Niveau::Lecture.droits().etendue, Etendue::Racine);
        assert_eq!(Niveau::Espace.droits().etendue, Etendue::Racine);
        assert_eq!(Niveau::Hote.droits().etendue, Etendue::DossierPersonnel);
        assert_eq!(Niveau::Complet.droits().etendue, Etendue::Machine);
    }

    #[test]
    fn aucun_outil_n_est_ouvert_par_deux_niveaux_non_adjacents_sans_l_etre_au_milieu() {
        // Un outil ouvert à `Lecture` doit l'être partout ; un outil propre à `Complet` ne
        // doit pas apparaître à `Espace`.
        for niveau in TOUS {
            for outil in niveau.droits().outils {
                let premier = Niveau::pour_outil(outil).expect("un outil ouvert a un niveau");
                assert!(
                    premier <= niveau,
                    "{outil} apparaît à {} mais son premier niveau est {}",
                    niveau.nom(),
                    premier.nom()
                );
            }
        }
    }

    #[test]
    fn chaque_barreau_a_un_mot_et_une_phrase() {
        // L'écran ne montre que ça : un libellé court, et une phrase qui dit ce qu'il ouvre.
        // Un libellé sans phrase serait un nom de code.
        let mut mots = Vec::new();
        for niveau in TOUS {
            assert!(!niveau.libelle().is_empty(), "{}", niveau.nom());
            assert!(!niveau.en_clair().is_empty(), "{}", niveau.nom());
            assert!(!mots.contains(&niveau.libelle()), "libellé en double");
            mots.push(niveau.libelle());
        }
        assert_eq!(
            Niveau::depuis_rang(0),
            None,
            "zéro est « fermé », pas un barreau"
        );
        for niveau in TOUS {
            assert_eq!(Niveau::depuis_rang(niveau.rang()), Some(niveau));
        }
        assert_eq!(Niveau::depuis_rang(5), None);
    }

    #[test]
    fn les_programmes_d_un_barreau_sont_ceux_de_ses_classes() {
        // La porte accorde des NOMS de programmes : la liste doit donc venir de la table,
        // pas d'une seconde liste tenue à la main.
        let lire = Niveau::Lecture.programmes();
        assert!(
            lire.contains(&"df") && lire.contains(&"du"),
            "les mesures entrent en « Lire »"
        );
        assert!(lire.contains(&"cat") && lire.contains(&"ls"));
        // `git` écrit `.git` même pour `status` : sa base est une écriture, donc il demande
        // « Travailler ». Limite DITE, pas un oubli — une sous-commande lue ne fait pas
        // descendre une classe.
        assert!(
            !lire.contains(&"git"),
            "git écrit son index : barreau « Travailler »"
        );
        assert!(Niveau::Espace.programmes().contains(&"git"));
        assert!(
            !lire.contains(&"rm"),
            "rm écrit : il n'est pas au barreau « Lire »"
        );
        assert!(Niveau::Espace.programmes().contains(&"rm"));
        assert!(
            !Niveau::Espace.programmes().contains(&"curl"),
            "curl sort : barreau « Personnel »"
        );
        assert!(Niveau::Hote.programmes().contains(&"curl"));
        for niveau in TOUS {
            for programme in niveau.programmes() {
                assert_ne!(
                    programme, "sudo",
                    "aucun barreau ne peut accorder un privilège"
                );
                assert_ne!(
                    programme, "sh",
                    "un interpréteur n'est accordable à aucun barreau"
                );
            }
        }
        // L'emboîtement : tout ce qu'un barreau accorde, le suivant l'accorde aussi.
        for (i, bas) in TOUS.iter().enumerate() {
            for haut in &TOUS[i..] {
                for programme in bas.programmes() {
                    assert!(haut.programmes().contains(&programme), "{programme}");
                }
            }
        }
    }

    #[test]
    fn l_etendue_ouvre_des_prefixes_et_ferme_les_zones_secretes() {
        let personnel = "/Users/personne";
        let racine = "/Users/personne/Documents/Atelier";
        assert_eq!(
            Niveau::Lecture.autorises(racine, personnel),
            vec![racine.to_string()],
            "« Lire » ne sort pas du dossier de travail"
        );
        assert!(Niveau::Lecture.interdits(personnel).is_empty());
        let hote = Niveau::Hote.autorises(racine, personnel);
        assert!(hote.contains(&personnel.to_string()));
        let fermes = Niveau::Hote.interdits(personnel);
        assert!(fermes.contains(&format!("{personnel}/.ssh")), "{fermes:?}");
        assert_eq!(
            Niveau::Complet.autorises(racine, personnel),
            vec!["/".to_string()]
        );
        assert!(
            Niveau::Complet
                .interdits(personnel)
                .contains(&format!("{personnel}/.ssh")),
            "le barreau le plus haut ne promet pas les secrets"
        );
    }

    #[test]
    fn un_refus_de_classe_nomme_le_mode_qu_il_faudrait() {
        let rien = refus_classe(Classe::Lecture, None);
        assert!(
            rien.contains("Fermé") && rien.contains("« Lire »"),
            "{rien}"
        );
        let trop_bas = refus_classe(Classe::Reseau, Some(Niveau::Espace));
        assert!(
            trop_bas.contains("« Travailler »") && trop_bas.contains("« Personnel »"),
            "{trop_bas}"
        );
        let jamais = refus_classe(Classe::Privilege, Some(Niveau::Complet));
        assert!(jamais.contains("PERSONNE"), "{jamais}");
        // Une phrase de refus ne cite jamais de contenu : elle nomme une classe et un mode.
        for texte in [rien, trop_bas, jamais] {
            assert!(texte.starts_with("refusé : "), "{texte}");
        }
    }
}
