//! Les classes d'effet d'une commande, et la table qui les DÉCLARE.
//!
//! Un shell est le premier outil dont la surface n'est pas finie : on ne peut pas énumérer
//! ce qu'il sait faire. Ce qui le rend rangeable, c'est de classer chaque PROGRAMME, en
//! code, une fois — jamais par un prompt, jamais par une heuristique sur la ligne.
//!
//! Deux règles portent tout le reste :
//!
//! 1. **Un programme absent de la table est INCONNU, donc refusé** ([`classer`] rend
//!    `None`). Il n'existe pas de classe « par défaut » : un défaut est une permission
//!    qu'on n'a pas écrite.
//! 2. **Un interpréteur est [`Classe::Privilege`]**, jamais moins. `sh -c`, `python -c`,
//!    `awk`, `find -exec` : le programme nommé n'est pas ce qui s'exécute. On ne devine pas
//!    ce que contient la chaîne — on refuse. Un besoin légitime de ligne interprétée
//!    s'exprime par un OUTIL à part, avec sa propre classe, pas en glissant `-c` dans un
//!    programme classé bas.
//!
//! La classe d'un programme ne dit rien du CHEMIN qu'il touche : `rm` est
//! [`Classe::EcritureEspace`] et peut pourtant viser `/etc/hosts`. C'est pourquoi
//! [`classe_de_chemin`] existe et pourquoi la classe effective d'un appel est le **maximum**
//! des deux ([`classe_effective`]).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Ce qu'une commande fait au monde, du plus faible au plus engageant.
///
/// L'ordre de déclaration EST l'ordre de gravité (`Ord` dérivé) : `max` sur deux classes
/// rend la plus engageante. [`Classe::Privilege`] est dernière et n'est accordable à
/// personne.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Classe {
    /// Lire sans écrire : lister, afficher, chercher, comparer.
    Lecture,
    /// Écrire dans la racine de travail déclarée.
    EcritureEspace,
    /// Écrire hors de cette racine — une portée nommée doit la couvrir.
    EcritureHorsEspace,
    /// Sortir sur le réseau.
    Reseau,
    /// Vivre plus longtemps que l'appel : serveur, démon, veille.
    ProcessusLong,
    /// Changer les droits, l'identité, le démarrage, le noyau.
    ///
    /// **Jamais accordable** : aucun profil, aucun niveau, aucun octroi ne peut la contenir.
    /// Une classe qu'on ne peut pas donner empêche le modèle de négocier avec lui-même.
    Privilege,
}

impl Classe {
    /// Vrai si un octroi peut porter cette classe. `Privilege` ne le peut pas.
    pub fn accordable(self) -> bool {
        self != Classe::Privilege
    }

    /// Le nom stable, pour les refus et les journaux.
    pub fn nom(self) -> &'static str {
        match self {
            Classe::Lecture => "lecture",
            Classe::EcritureEspace => "ecriture_espace",
            Classe::EcritureHorsEspace => "ecriture_hors_espace",
            Classe::Reseau => "reseau",
            Classe::ProcessusLong => "processus_long",
            Classe::Privilege => "privilege",
        }
    }
}

impl fmt::Display for Classe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.nom())
    }
}

/// Le moteur qui a exécuté — ou qui exécutera. Il est DÉCLARÉ, jamais déduit : un appelant
/// qui suppose « c'est un vrai shell » se trompe un jour sur trois.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moteur {
    /// Un processus réel de la machine (`macOS`, `Linux`, `Windows`).
    Natif,
    /// Un jeu de commandes exécuté sous `wasmi`, dont le système de fichiers est le VFS.
    Wasm,
    /// Un pair, sous SON consentement.
    Distant,
}

impl fmt::Display for Moteur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Moteur::Natif => "natif",
            Moteur::Wasm => "wasm",
            Moteur::Distant => "distant",
        })
    }
}

/// Une commande à exécuter. `programme` et `args` sont SÉPARÉS : rien n'est interprété.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commande {
    /// Le programme, sans argument. Un chemin (`./build.sh`) donne un programme inconnu.
    pub programme: String,
    /// Les arguments, chacun déjà découpé par l'appelant.
    pub args: Vec<String>,
    /// Le répertoire de travail. Absent = la racine de travail déclarée.
    pub cwd: Option<String>,
    /// L'environnement explicite, jamais hérité du processus hôte.
    pub env: BTreeMap<String, String>,
}

impl Commande {
    pub fn new(programme: impl Into<String>) -> Self {
        Self {
            programme: programme.into(),
            ..Self::default()
        }
    }

    pub fn avec_args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    /// Le nom par lequel on classe : le dernier composant du chemin, sans répertoire.
    ///
    /// `"/usr/bin/git"` → `git`. `"./build.sh"` → `build.sh`, qui n'est pas dans la table et
    /// sera donc refusé : exécuter un fichier du dépôt est un acte, pas une lecture.
    pub fn nom_de_programme(&self) -> &str {
        self.programme.rsplit('/').next().unwrap_or(&self.programme)
    }
}

/// Les plafonds d'une exécution. Jamais nuls, jamais « illimités ».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Borne {
    /// Durée murale maximale, en millisecondes.
    pub ms: u32,
    /// Octets rendus au plus, stdout et stderr confondus.
    pub octets_sortie: usize,
}

impl Borne {
    /// Une borne valide. Zéro ou une valeur absurde est un [`Refus`], jamais « sans limite ».
    pub fn new(ms: u32, octets_sortie: usize) -> Result<Self, Refus> {
        if ms == 0 {
            return Err(Refus::Borne("ms", "une durée nulle n'est pas une borne"));
        }
        if octets_sortie == 0 {
            return Err(Refus::Borne(
                "octets_sortie",
                "un plafond de sortie nul n'est pas une borne",
            ));
        }
        Ok(Self { ms, octets_sortie })
    }

    /// Le défaut d'un agent qui code : 30 s, 64 Kio.
    pub fn defaut() -> Self {
        Self {
            ms: 30_000,
            octets_sortie: 64 * 1024,
        }
    }
}

impl Default for Borne {
    fn default() -> Self {
        Self::defaut()
    }
}

/// Ce qu'une exécution a rendu. Le moteur et la classe y figurent : l'appelant n'a pas à
/// les supposer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sortie {
    /// Le code de sortie, tel que le moteur l'a vu. `-1` : le processus a été tué.
    pub statut: i32,
    pub stdout: String,
    pub stderr: String,
    /// Vrai si les octets rendus ont été coupés par la [`Borne`].
    pub tronque: bool,
    /// Durée murale mesurée, en millisecondes.
    pub ms: u64,
    /// La classe EFFECTIVE de l'appel (maximum du programme et des chemins touchés).
    pub classe: Classe,
    /// Le moteur qui a exécuté — jamais déduit par l'appelant.
    pub moteur: Moteur,
}

impl Sortie {
    /// Vrai si le moteur dit que la commande a réussi.
    pub fn succes(&self) -> bool {
        self.statut == 0
    }
}

/// Un refus, nommé. Il reste EN CLAIR dans la réponse au modèle : le harnais doit le lire.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refus {
    /// Le programme n'est pas dans la table de classification.
    Inconnu(String),
    /// La classe existe mais n'est accordable à personne.
    NonAccordable(Classe),
    /// La cible sort de la portée déclarée.
    HorsPortee(String),
    /// Une borne n'est pas une borne. Le second champ dit pourquoi.
    Borne(&'static str, &'static str),
    /// Ce moteur ne peut pas exécuter ici (pas de processus, pas de pair, pas de wasmi).
    MoteurIndisponible(Moteur),
    /// Le programme n'a pas pu être lancé du tout (absent, non exécutable, répertoire
    /// disparu). Ce n'est pas un refus de droit : c'est un échec, et il se dit autrement.
    Lancement(String),
    /// Une forme reconnue mais hors du profil de langage (`exec-lang/1`).
    FormeHorsProfil { forme: &'static str },
    /// Une écriture ou un renommage vers une zone signée (règle R1).
    ZoneSignee(String),
    /// La précondition a échoué : la cible a changé entre la lecture et l'écriture.
    Concurrence { chemin: String },
    /// Un identifiant de job absent de la table de la session.
    JobInconnu(u32),
}

impl fmt::Display for Refus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refus::Inconnu(programme) => write!(
                f,
                "refusé : « {programme} » n'est pas dans la table de classification"
            ),
            Refus::NonAccordable(classe) => {
                write!(f, "refusé : la classe {classe} n'est accordable à personne")
            }
            Refus::HorsPortee(chemin) => {
                write!(f, "refusé : {chemin} sort de la portée déclarée")
            }
            Refus::Borne(champ, motif) => write!(f, "refusé : borne « {champ} » — {motif}"),
            Refus::MoteurIndisponible(moteur) => {
                write!(f, "refusé : le moteur {moteur} est indisponible ici")
            }
            Refus::Lancement(motif) => {
                write!(f, "échec : le programme n'a pas pu être lancé — {motif}")
            }
            Refus::FormeHorsProfil { forme } => write!(
                f,
                "refusé : la forme {forme} n'est pas dans le profil de langage"
            ),
            Refus::ZoneSignee(chemin) => {
                write!(f, "refusé : {chemin} est dans une zone signée (R1)")
            }
            Refus::Concurrence { chemin } => write!(
                f,
                "refusé : {chemin} a changé entre la lecture et l'écriture (concurrence)"
            ),
            Refus::JobInconnu(id) => write!(f, "refusé : job {id} inconnu"),
        }
    }
}

impl std::error::Error for Refus {}

/// Une règle de la table : un programme, sa classe de base, et les arguments qui la MONTENT.
///
/// Une règle ne fait que monter : `sed` est [`Classe::Lecture`], `sed -i` devient
/// [`Classe::EcritureEspace`]. Aucun argument ne fait descendre une classe.
struct Regle {
    programme: &'static str,
    base: Classe,
    montent: &'static [(&'static str, Classe)],
}

/// La table, déclarée une fois. Volontairement courte : ce qui n'y est pas est refusé, et
/// ajouter un programme est une décision relue, pas un effet de bord.
const REGLES: &[Regle] = &[
    // Lire.
    Regle {
        programme: "ls",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "cat",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "head",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "tail",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "wc",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "grep",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "rg",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "stat",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "file",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "pwd",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "echo",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "which",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "basename",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "dirname",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "realpath",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "readlink",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "sha256sum",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "shasum",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "diff",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "sleep",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "printenv",
        base: Classe::Lecture,
        montent: &[],
    },
    // Voir la MACHINE : des mesures, pas du contenu. Sans ces programmes, un agent ne peut
    // pas répondre « où est passé le disque » — il inventerait, ou il dirait qu'il ne sait
    // pas, alors que la réponse est une commande de lecture. Ils sont classés [`Chemins::Mesure`] :
    // ils nomment des chemins et rendent des tailles, jamais des octets de fichier.
    Regle {
        programme: "df",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "du",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "ps",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "lsof",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "uname",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "sw_vers",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "date",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "hostname",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "uptime",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "vm_stat",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "whoami",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "id",
        base: Classe::Lecture,
        montent: &[],
    },
    // Chercher des NOMS sous une racine est une lecture ; `-exec`, `-execdir` et `-delete`
    // sont déjà montés en `Privilege` par la règle des interpréteurs glissés.
    Regle {
        programme: "find",
        base: Classe::Lecture,
        montent: &[],
    },
    Regle {
        programme: "tree",
        base: Classe::Lecture,
        montent: &[],
    },
    // `sed` lit ; `-i` écrit sur place.
    Regle {
        programme: "sed",
        base: Classe::Lecture,
        montent: &[
            ("-i", Classe::EcritureEspace),
            ("--in-place", Classe::EcritureEspace),
        ],
    },
    // `git` écrit dans `.git` même pour `status` : sa base est donc une écriture.
    Regle {
        programme: "git",
        base: Classe::EcritureEspace,
        montent: &[
            ("push", Classe::Reseau),
            ("fetch", Classe::Reseau),
            ("pull", Classe::Reseau),
            ("clone", Classe::Reseau),
            ("ls-remote", Classe::Reseau),
            ("submodule", Classe::Reseau),
        ],
    },
    // `cargo` écrit `target/` ; les sous-commandes qui sortent sur le réseau montent.
    Regle {
        programme: "cargo",
        base: Classe::EcritureEspace,
        montent: &[
            ("publish", Classe::Reseau),
            ("install", Classe::Reseau),
            ("add", Classe::Reseau),
            ("update", Classe::Reseau),
            ("search", Classe::Reseau),
            ("login", Classe::Reseau),
            ("fetch", Classe::Reseau),
            ("doc", Classe::Reseau),
        ],
    },
    Regle {
        programme: "rustc",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "rustfmt",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "make",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "cmake",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "ninja",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "cc",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "gcc",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "clang",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    // Écrire.
    Regle {
        programme: "cp",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "mv",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "rm",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "mkdir",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "rmdir",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "touch",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "ln",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "chmod",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "tee",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "zip",
        base: Classe::EcritureEspace,
        montent: &[],
    },
    Regle {
        programme: "tar",
        base: Classe::Lecture,
        montent: &[
            ("-x", Classe::EcritureEspace),
            ("-c", Classe::EcritureEspace),
            ("--extract", Classe::EcritureEspace),
            ("--create", Classe::EcritureEspace),
        ],
    },
    // Réseau.
    Regle {
        programme: "curl",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "wget",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "nc",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "adb",
        base: Classe::Reseau,
        // Aucun marqueur ici : les sous-commandes d'`adb` ne sont pas toujours en première
        // position (`adb -s SERIAL shell` glisse un sélecteur avant), et la table ne regarde
        // que la première. Elles sont donc lues PARTOUT dans la ligne, une seule fois, par
        // [`ADB_PRIVILEGE`] — `classer` monte la classe en conséquence.
        montent: &[],
    },
    Regle {
        programme: "ping",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "scp",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "rsync",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "npm",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "pnpm",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "yarn",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "pip",
        base: Classe::Reseau,
        montent: &[],
    },
    Regle {
        programme: "pip3",
        base: Classe::Reseau,
        montent: &[],
    },
    // Privilège : changement de droits, d'identité, de démarrage, ou exécution à distance.
    Regle {
        programme: "sudo",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "su",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "doas",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "chown",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "launchctl",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "systemctl",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "service",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "mount",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "umount",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "shutdown",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "reboot",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "defaults",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "ssh",
        base: Classe::Privilege,
        montent: &[],
    },
    Regle {
        programme: "docker",
        base: Classe::Privilege,
        montent: &[],
    },
];

/// Les interpréteurs : le programme nommé n'est pas ce qui s'exécute. Toujours
/// [`Classe::Privilege`], donc jamais accordé.
const INTERPRETEURS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "fish", "env", "xargs", "awk", "gawk", "python", "python3",
    "perl", "ruby", "node", "deno", "bun", "eval", "exec", "nohup", "time", "command", "builtin",
    "source",
];

/// La table, programme par programme, avec la classe de BASE de chacun.
///
/// C'est ce qu'un niveau lit pour dire exactement ce qu'il ouvre : la porte (qui accorde), et
/// l'écran (qui affiche), citent la même liste au lieu d'en entretenir une seconde.
pub fn programmes() -> impl Iterator<Item = (&'static str, Classe)> {
    REGLES.iter().map(|regle| (regle.programme, regle.base))
}

/// Les sous-commandes `adb` qui font exécuter une commande sur l'appareil d'en face, ou qui
/// changent son logiciel. Où qu'elles soient dans la ligne : `adb -s SERIAL shell` place
/// `shell` en troisième position, et la règle de table ne regarde que la première.
///
/// Toutes montent à [`Classe::Privilege`], donc jamais accordable : un interpréteur distant
/// n'est pas plus bornable qu'un interpréteur local. Ce qui reste (`devices`, `connect`,
/// `disconnect`, `pair`, `pull`…) est [`Classe::Reseau`], et c'est ce qui sert à trouver et
/// piloter un appareil.
const ADB_PRIVILEGE: [&str; 8] = [
    "shell",
    "exec-out",
    "exec-in",
    "root",
    "unroot",
    "remount",
    "install",
    "uninstall",
];
/// La classe d'une commande, ou `None` si le programme est inconnu — et un inconnu est
/// refusé, jamais rangé par défaut.
///
/// Ce que cette fonction ne dit PAS : la classe du CHEMIN visé. Voir [`classe_de_chemin`] et
/// [`classe_effective`].
/// Le nom est-il un programme HÔTE déclaré ? Indépendant des arguments : c'est la
/// question « ce mot désigne-t-il un programme de la table ? », celle qui décide entre
/// `MoteurIndisponible(Natif)` et `Inconnu`.
pub fn est_programme_declare(nom: &str) -> bool {
    REGLES.iter().any(|r| r.programme == nom)
}

pub fn classer(commande: &Commande) -> Option<Classe> {
    let nom = commande.nom_de_programme();
    if INTERPRETEURS.contains(&nom) {
        return Some(Classe::Privilege);
    }
    let regle = REGLES.iter().find(|r| r.programme == nom)?;
    let mut classe = regle.base;
    for arg in &commande.args {
        // Un marqueur qui n'est pas un drapeau (une sous-commande) doit correspondre au
        // PREMIER argument : `git push origin` monte, `git log --format=push` ne monte pas
        // par accident sur le mot.
        let est_drapeau = arg.starts_with('-');
        for (marqueur, monte) in regle.montent {
            let marqueur_est_drapeau = marqueur.starts_with('-');
            let correspond = if marqueur_est_drapeau {
                arg == marqueur || arg.starts_with(&format!("{marqueur}="))
            } else {
                !est_drapeau && commande.args.first() == Some(arg) && arg == marqueur
            };
            if correspond {
                classe = classe.max(*monte);
            }
        }
    }
    // Un interpréteur glissé dans les ARGUMENTS d'une commande classée basse est un
    // contournement : `find . -exec rm {} +`, `xargs rm`. Les ACTIONS de `find` qui
    // exécutent ou écrivent un fichier en sont : elles nomment un programme, ou un chemin
    // d'écriture, que la table des classes n'a jamais vu.
    if commande.args.iter().any(|arg| {
        ACTIONS_QUI_EXECUTENT
            .iter()
            .any(|action| arg == action || arg.starts_with(&format!("{action}=")))
    }) {
        classe = classe.max(Classe::Privilege);
    }
    // `adb` accepte un SÉLECTEUR avant la sous-commande (`adb -s SERIAL shell`) : la position 0
    // ne suffit pas à voir un interpréteur glissé dans les arguments, donc on les regarde tous.
    if nom == "adb"
        && commande
            .args
            .iter()
            .any(|arg| ADB_PRIVILEGE.contains(&arg.as_str()))
    {
        classe = classe.max(Classe::Privilege);
    }
    Some(classe)
}

/// Les arguments qui nomment un programme à exécuter, ou une écriture de fichier, à
/// l'intérieur d'une commande par ailleurs classée basse.
const ACTIONS_QUI_EXECUTENT: &[&str] = &[
    "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls",
];

/// Ce qu'une règle déclare des CHEMINS qu'une commande NOMME.
///
/// La table [`REGLES`] dit ce qu'un programme FAIT ; cette déclaration dit ce qu'il
/// TOUCHE. Les deux sont nécessaires : la classe d'un programme ne dit rien du chemin qu'il
/// vise, et un confinement du seul `cwd` ne confine rien — `cat /etc/passwd` a un `cwd`
/// parfaitement dans la racine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chemins {
    /// Aucun argument n'est un chemin (`echo`, `date`, `ps`).
    Aucun,
    /// Les arguments sont des chemins dont la commande lit le CONTENU, ou change l'ÉTAT :
    /// ils doivent rester dans la portée autorisée.
    Portee,
    /// Les arguments sont des chemins, mais la sortie n'est faite que de MESURES (tailles,
    /// octets, compteurs) : la machine entière est lisible sans qu'un octet de fichier ne
    /// soit rendu. C'est ce qui permet de répondre « où est passé le disque » sans ouvrir
    /// un seul fichier de la personne.
    Mesure,
}

/// Une déclaration de chemins pour un programme.
///
/// Deux listes de drapeaux, parce qu'elles n'ont pas le même sens : `head -n 5` consomme une
/// valeur qui **n'est pas** un chemin (`valeurs`), et `tar -f archive` consomme une valeur
/// qui **en est un** (`valeurs_chemins`). Les confondre laisserait passer
/// `cargo build --manifest-path /etc/Cargo.toml` : le chemin serait avalé comme une valeur.
struct CheminsRegle {
    programme: &'static str,
    valeurs: &'static [&'static str],
    valeurs_chemins: &'static [&'static str],
}

/// Le raccourci des déclarations : une ligne par programme, lisible d'un coup d'œil.
const fn d(
    programme: &'static str,
    valeurs: &'static [&'static str],
    valeurs_chemins: &'static [&'static str],
) -> CheminsRegle {
    CheminsRegle {
        programme,
        valeurs,
        valeurs_chemins,
    }
}

/// Les programmes qui nomment des chemins dont le contenu ou l'état est en jeu.
///
/// Seconde déclaration, et non un champ de [`Regle`] : la table des classes est longue et un
/// oubli s'y voit mal. Le test `tout_programme_declare_ce_qu_il_nomme` confronte les deux
/// listes à [`REGLES`] et tombe si un programme est rangé deux fois, ou pas du tout.
const CONTENU: &[CheminsRegle] = &[
    d(
        "ls",
        &["-I", "--ignore", "--color", "--time-style", "--block-size"],
        &[],
    ),
    d("cat", &[], &[]),
    d("head", &["-n", "-c", "--lines", "--bytes"], &[]),
    d("tail", &["-n", "-c", "--lines", "--bytes"], &[]),
    d("wc", &[], &[]),
    d(
        "grep",
        &[
            "-e",
            "-m",
            "-A",
            "-B",
            "-C",
            "--include",
            "--exclude",
            "--color",
        ],
        &["-f"],
    ),
    d(
        "rg",
        &[
            "-e",
            "-m",
            "-A",
            "-B",
            "-C",
            "-t",
            "-g",
            "--glob",
            "--type",
            "--max-depth",
            "-E",
        ],
        &["-f", "--file"],
    ),
    d("stat", &["-c", "-t", "-f"], &[]),
    d("file", &[], &["-f", "--files-from"]),
    d("realpath", &[], &[]),
    d("readlink", &[], &[]),
    d("sha256sum", &[], &[]),
    d("shasum", &["-a"], &[]),
    d("diff", &["-U", "-C", "-L", "--label"], &[]),
    d("sed", &["-e", "-l"], &["-f"]),
    d(
        "find",
        &[
            "-name",
            "-iname",
            "-type",
            "-maxdepth",
            "-mindepth",
            "-size",
            "-path",
            "-newer",
            "-perm",
            "-user",
            "-group",
            "-mtime",
            "-atime",
            "-printf",
            "-regextype",
            "-not",
        ],
        &[],
    ),
    d("tree", &["-L", "-I", "-P"], &[]),
    d("cp", &[], &["-t", "--target-directory"]),
    d("mv", &[], &["-t", "--target-directory"]),
    d("rm", &[], &[]),
    d("mkdir", &["-m", "--mode"], &[]),
    d("rmdir", &[], &[]),
    d("touch", &["-d", "-r", "-t"], &[]),
    d("ln", &["-S", "--suffix"], &["-t", "--target-directory"]),
    d("chmod", &[], &[]),
    d("tee", &[], &[]),
    d("zip", &["-x", "-n", "-t"], &[]),
    d(
        "tar",
        &["--exclude"],
        &[
            "-f",
            "-C",
            "-X",
            "-T",
            "--file",
            "--directory",
            "--exclude-from",
            "--files-from",
        ],
    ),
    // Outils de construction : ils lisent et écrivent un ARBRE. Leur premier argument
    // ressemble à une sous-commande (`cargo test`) et se résout dans la racine comme un
    // chemin relatif : aucune gêne à l'intérieur, refus dès qu'un chemin absolu en sort.
    d(
        "git",
        &[
            "-m",
            "--message",
            "--format",
            "--pretty",
            "--author",
            "-b",
            "--branch",
        ],
        &["-C", "--git-dir", "--work-tree"],
    ),
    d(
        "cargo",
        &[
            "-p",
            "--package",
            "--target",
            "--features",
            "-F",
            "--profile",
            "--color",
        ],
        &["--manifest-path", "--target-dir"],
    ),
    d(
        "rustc",
        &[
            "--edition",
            "--crate-type",
            "--crate-name",
            "-C",
            "--cfg",
            "--extern",
            "-W",
            "-A",
        ],
        &["-o", "-I", "-L", "--out-dir"],
    ),
    d("rustfmt", &["--edition", "--config"], &[]),
    d(
        "make",
        &["-j", "-k", "-l"],
        &["-C", "-f", "-I", "--directory", "--file"],
    ),
    d("cmake", &["-G", "-D", "-A", "-T"], &["-B", "-S"]),
    d("ninja", &["-j", "-k", "-l"], &["-C", "-f"]),
    d(
        "cc",
        &["-D", "-U", "-std", "-O", "-W", "-arch", "-target"],
        &["-o", "-I", "-L", "-include", "--output"],
    ),
    d(
        "gcc",
        &["-D", "-U", "-std", "-O", "-W", "-arch", "-target"],
        &["-o", "-I", "-L", "-include", "--output"],
    ),
    d(
        "clang",
        &["-D", "-U", "-std", "-O", "-W", "-arch", "-target"],
        &["-o", "-I", "-L", "-include", "--output"],
    ),
    d("scp", &["-P", "-i", "-o", "-F"], &[]),
    d(
        "rsync",
        &[
            "-e",
            "--rsh",
            "--exclude",
            "--include",
            "--filter",
            "--port",
            "-B",
        ],
        &["--files-from"],
    ),
    d(
        "npm",
        &["--registry", "--tag", "--loglevel"],
        &["--prefix", "-C", "--dir"],
    ),
    d(
        "pnpm",
        &["--registry", "--tag", "--loglevel"],
        &["--prefix", "-C", "--dir"],
    ),
    d("yarn", &["--registry", "--network-timeout"], &["--cwd"]),
    d(
        "pip",
        &[
            "-i",
            "--index-url",
            "--extra-index-url",
            "--timeout",
            "--retries",
        ],
        &["-t", "--target", "-r", "--requirement", "--cache-dir"],
    ),
    d(
        "pip3",
        &[
            "-i",
            "--index-url",
            "--extra-index-url",
            "--timeout",
            "--retries",
        ],
        &["-t", "--target", "-r", "--requirement", "--cache-dir"],
    ),
];

/// Les programmes qui nomment des chemins et ne rendent que des mesures : ils ne sont pas
/// confinés (une taille de dossier n'est pas un octet de fichier). `lsof` nomme des fichiers
/// ouverts — des NOMS, pas du contenu : c'est une mesure, et elle est dite ainsi.
const MESURE: &[&str] = &["df", "du", "lsof"];

/// Les programmes qui ne nomment aucun chemin. Explicite : un programme qui n'est ni ici,
/// ni dans [`CONTENU`], ni dans [`MESURE`] fait tomber le test, donc il ne peut pas
/// « ne rien toucher » par oubli.
const SANS_CHEMIN: &[&str] = &[
    "pwd", "echo", "which", "basename", "dirname", "printenv", "sleep", "ps", "uname", "sw_vers",
    "date", "hostname", "uptime", "vm_stat", "whoami", "id", "curl", "wget", "nc", "ping",
    // `adb` nomme des chemins de l'APPAREIL d'en face (`/sdcard/…`), pas les nôtres : les
    // confronter à la portée locale refuserait un `adb pull` légitime. Ce que `adb` peut
    // faire de dangereux est déjà en `Privilege` (ADB_PRIVILEGE), et il faut le réseau.
    "adb",
];

/// La déclaration de chemins d'un programme. `None` : programme inconnu, programme
/// privilégié (rien de ce qu'il nomme ne peut s'exécuter), ou programme qu'aucune liste n'a
/// déclaré — un trou est un refus, jamais un « ne touche à rien ».
pub fn chemins(commande: &Commande) -> Option<Chemins> {
    let nom = commande.nom_de_programme();
    let regle = REGLES.iter().find(|regle| regle.programme == nom)?;
    if regle.base == Classe::Privilege {
        return None;
    }
    if MESURE.contains(&nom) {
        return Some(Chemins::Mesure);
    }
    if CONTENU.iter().any(|regle| regle.programme == nom) {
        return Some(Chemins::Portee);
    }
    if SANS_CHEMIN.contains(&nom) {
        return Some(Chemins::Aucun);
    }
    None
}

/// Les chemins qu'une commande nomme, dans l'ordre. `None` : programme inconnu, privilégié,
/// de mesure, ou qui ne nomme aucun chemin — seuls les programmes de [`Chemins::Portee`] en
/// rendent, parce que ce sont les seuls dont les chemins sont confrontés à une portée.
///
/// Un drapeau qui consomme une valeur ne rend pas cette valeur comme un chemin
/// (`head -n 5 f` → `f`) — sauf quand la valeur EST un chemin (`tar -f archive` → `archive`).
/// Un drapeau long s'écrit aussi `--drapeau=valeur`.
pub fn chemins_nommes(commande: &Commande) -> Option<Vec<String>> {
    let regle = CONTENU
        .iter()
        .find(|regle| regle.programme == commande.nom_de_programme())?;
    let mut nommes = Vec::new();
    // La valeur attendue du drapeau précédent, et si elle est un chemin.
    let mut attendu: Option<bool> = None;
    for arg in &commande.args {
        if let Some(est_chemin) = attendu.take() {
            if est_chemin {
                nommes.push(arg.clone());
            }
            continue;
        }
        if let Some(reste) = arg.strip_prefix("--") {
            match reste.split_once('=') {
                Some((nom, valeur)) => {
                    let drapeau = format!("--{nom}");
                    if regle.valeurs_chemins.contains(&drapeau.as_str()) {
                        nommes.push(valeur.to_string());
                    }
                    continue;
                }
                None => {
                    if regle.valeurs_chemins.contains(&arg.as_str()) {
                        attendu = Some(true);
                    } else if regle.valeurs.contains(&arg.as_str()) {
                        attendu = Some(false);
                    }
                    continue;
                }
            }
        }
        if arg.starts_with('-') && arg.len() > 1 {
            if regle.valeurs_chemins.contains(&arg.as_str()) {
                attendu = Some(true);
            } else if regle.valeurs.contains(&arg.as_str()) {
                attendu = Some(false);
            }
            continue;
        }
        nommes.push(arg.clone());
    }
    Some(nommes)
}

/// Les chemins nommés qui SORTENT des préfixes autorisés. Vide : la commande reste dedans.
///
/// Un programme de mesure n'est jamais confiné ; un programme qui ne nomme rien non plus.
/// `autorises` vide ne laisse passer **aucun** chemin : une portée qu'on n'a pas déclarée
/// n'est pas une portée ouverte. `interdits` sert aux zones qu'aucune étendue n'ouvre (les
/// secrets de la personne) : un chemin dedans est dehors, même si un préfixe l'englobe.
pub fn hors_portee(commande: &Commande, autorises: &[&str], interdits: &[&str]) -> Vec<String> {
    if chemins(commande) != Some(Chemins::Portee) {
        return Vec::new();
    }
    let Some(nommes) = chemins_nommes(commande) else {
        return Vec::new();
    };
    nommes
        .into_iter()
        .filter(|chemin| {
            // Le chemin est résolu UNE fois : un relatif l'est contre le dossier de travail
            // (la première racine autorisée), un absolu reste absolu. Sans ça, une zone
            // interdite jugeait un chemin RELATIF comme « dedans » elle — mesuré : le
            // répertoire `~/.ssh` refusait `touch temoin` dans le dossier de travail.
            let Some(absolu) = resoudre(autorises.first().copied(), chemin) else {
                return true;
            };
            let permis = autorises.iter().any(|racine| sous(racine, &absolu));
            let ferme = interdits.iter().any(|zone| sous(zone, &absolu));
            !permis || ferme
        })
        .collect()
}

/// Résout un chemin en absolu simplifié : un relatif l'est contre `base`, un absolu reste
/// absolu. Aucun appel système.
fn resoudre(base: Option<&str>, chemin: &str) -> Option<String> {
    if chemin.starts_with('/') {
        simplifier(chemin, "")
    } else {
        let base = base.unwrap_or("/");
        simplifier(&format!("{}/{}", base.trim_end_matches('/'), chemin), "")
    }
}

/// Vrai si `chemin` (absolu) est `racine`, ou sous `racine`.
fn sous(racine: &str, chemin: &str) -> bool {
    let Some(racine) = simplifier(racine, "") else {
        return false;
    };
    let prefixe = if racine == "/" {
        "/".to_string()
    } else {
        format!("{racine}/")
    };
    chemin == racine || chemin.starts_with(&prefixe)
}

/// La classe d'un chemin, vue depuis une racine de travail.
///
/// Dedans → [`Classe::EcritureEspace`] ; dehors, ou au-dessus de la racine par `..` →
/// [`Classe::EcritureHorsEspace`]. La normalisation est PURE (aucun appel système) : un
/// chemin qui s'échappe est reconnu sans toucher au disque. La résolution des liens
/// symboliques, elle, appartient au moteur, qui seul a le disque — le contrat dit la règle,
/// le moteur fait l'appel.
pub fn classe_de_chemin(racine: &str, chemin: &str) -> Classe {
    match normaliser(racine, chemin) {
        Some(_) => Classe::EcritureEspace,
        None => Classe::EcritureHorsEspace,
    }
}

/// La classe effective d'un appel : le maximum de la commande et de ses chemins.
pub fn classe_effective(racine: &str, commande: &Commande, chemins: &[&str]) -> Option<Classe> {
    let mut classe = classer(commande)?;
    for chemin in chemins {
        classe = classe.max(classe_de_chemin(racine, chemin));
    }
    Some(classe)
}

/// Résout `chemin` relativement à `racine`, sans toucher au disque. `None` si le résultat
/// sort de la racine.
fn normaliser(racine: &str, chemin: &str) -> Option<String> {
    let racine = simplifier(racine, "")?;
    let combine = if chemin.starts_with('/') {
        chemin.to_string()
    } else {
        format!("{racine}/{chemin}")
    };
    let resolu = simplifier(&combine, "")?;
    // La racine `/` est le cas limite qui casse la concaténation naïve : son préfixe est `/`,
    // pas `//`. Sans ça, le barreau « Machine » refuserait TOUS les chemins relatifs — mesuré
    // par le test de l'Atelier qui accordait le mode le plus haut et se faisait refuser.
    let prefixe = if racine == "/" {
        "/".to_string()
    } else {
        format!("{racine}/")
    };
    if resolu == racine || resolu.starts_with(&prefixe) {
        Some(resolu)
    } else {
        None
    }
}

/// Aplatit `.` et `..`. `None` si `..` remonte au-dessus de la racine du système — un tel
/// chemin n'a pas de sens et n'est pas « presque » dans la portée.
fn simplifier(chemin: &str, _: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in chemin.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            autre => parts.push(autre),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(programme: &str, args: &[&str]) -> Commande {
        Commande::new(programme).avec_args(args.iter().copied())
    }

    #[test]
    fn un_programme_inconnu_n_a_pas_de_classe_donc_est_refuse() {
        assert_eq!(classer(&c("cargo-mutants", &[])), None);
        assert_eq!(
            classer(&c("./build.sh", &[])),
            None,
            "un fichier du dépôt n'est pas un programme classé"
        );
    }

    #[test]
    fn un_interpreteur_est_toujours_privilege() {
        for nom in ["sh", "bash", "python3", "awk", "eval", "xargs", "env"] {
            assert_eq!(classer(&c(nom, &[])), Some(Classe::Privilege), "{nom}");
            assert_eq!(
                classer(&c(nom, &["-c", "rm -rf /"])),
                Some(Classe::Privilege),
                "{nom} -c"
            );
        }
    }

    #[test]
    fn find_exec_est_un_interpreteur_deguise() {
        assert_eq!(classer(&c("rg", &[])), Some(Classe::Lecture));
        // `find` est dans la table depuis qu'un agent doit pouvoir chercher des noms sous
        // une racine — mais ses ACTIONS exécutent, donc elles retombent en `Privilege`, qui
        // n'est accordable à personne. Une classe qu'on ne peut pas donner vaut un refus.
        assert_eq!(
            classer(&c("find", &[".", "-name", "*.rs"])),
            Some(Classe::Lecture)
        );
        assert_eq!(
            classer(&c("find", &[".", "-exec", "rm", "{}", "+"])),
            Some(Classe::Privilege)
        );
        assert_eq!(
            classer(&c("find", &[".", "-ok", "rm", "{}"])),
            Some(Classe::Privilege)
        );
        assert_eq!(
            classer(&c("find", &[".", "-fprintf", "/etc/x", "%p"])),
            Some(Classe::Privilege)
        );
    }

    #[test]
    fn adb_est_un_client_reseau_et_ses_sous_commandes_distantes_sont_privilege() {
        // Ce qui sert à trouver et piloter un appareil : réseau, donc accordable.
        for args in [
            vec![],
            vec!["devices"],
            vec!["connect", "192.168.1.28:5555"],
            vec!["disconnect", "192.168.1.28:5555"],
            vec!["pair", "192.168.1.28:37000", "123456"],
            vec!["pull", "/sdcard/capture.png"],
        ] {
            assert_eq!(
                classer(&c("adb", &args)),
                Some(Classe::Reseau),
                "adb {args:?}"
            );
        }
        // Ce qui fait exécuter une commande à l'autre bout, ou change son logiciel :
        // `privilege`, donc jamais accordé — même derrière un sélecteur.
        for args in [
            vec!["shell"],
            vec!["shell", "getprop"],
            vec!["-s", "192.168.1.28:5555", "shell", "getprop"],
            vec!["-s", "192.168.1.28:5555", "exec-out", "screencap", "-p"],
            vec!["root"],
            vec!["install", "app.apk"],
        ] {
            let classe = classer(&c("adb", &args)).expect("adb est dans la table");
            assert_eq!(classe, Classe::Privilege, "adb {args:?}");
            assert!(
                !classe.accordable(),
                "adb {args:?} ne doit jamais être accordé"
            );
        }
    }

    #[test]
    fn un_argument_fait_monter_une_classe_jamais_descendre() {
        assert_eq!(classer(&c("sed", &["-n", "1,5p"])), Some(Classe::Lecture));
        assert_eq!(
            classer(&c("sed", &["-i", "s/a/b/"])),
            Some(Classe::EcritureEspace)
        );
        assert_eq!(
            classer(&c("git", &["status"])),
            Some(Classe::EcritureEspace)
        );
        assert_eq!(
            classer(&c("git", &["push", "origin", "main"])),
            Some(Classe::Reseau)
        );
        assert_eq!(
            classer(&c("cargo", &["test"])),
            Some(Classe::EcritureEspace)
        );
        assert_eq!(classer(&c("cargo", &["publish"])), Some(Classe::Reseau));
    }

    #[test]
    fn un_mot_de_sous_commande_dans_une_option_ne_monte_pas() {
        // `git log --format=push` ne doit pas devenir réseau parce que « push » apparaît.
        assert_eq!(
            classer(&c("git", &["log", "--format=push"])),
            Some(Classe::EcritureEspace)
        );
    }

    #[test]
    fn un_chemin_dedans_est_une_ecriture_et_un_chemin_dehors_en_est_une_autre() {
        let racine = "/Users/moi/projet";
        assert_eq!(
            classe_de_chemin(racine, "src/main.rs"),
            Classe::EcritureEspace
        );
        assert_eq!(
            classe_de_chemin(racine, "/Users/moi/projet/src/main.rs"),
            Classe::EcritureEspace
        );
        assert_eq!(
            classe_de_chemin(racine, "/etc/hosts"),
            Classe::EcritureHorsEspace
        );
        assert_eq!(
            classe_de_chemin(racine, "../../etc/hosts"),
            Classe::EcritureHorsEspace
        );
        // Le préfixe ne suffit pas : `/Users/moi/projet-2` n'est pas dans `/Users/moi/projet`.
        assert_eq!(
            classe_de_chemin(racine, "/Users/moi/projet-2/x"),
            Classe::EcritureHorsEspace
        );
    }

    #[test]
    fn la_classe_effective_prend_le_maximum_de_la_commande_et_des_chemins() {
        let racine = "/Users/moi/projet";
        // `rm` dans la racine : écriture espace.
        assert_eq!(
            classe_effective(racine, &c("rm", &["src/x.rs"]), &["src/x.rs"]),
            Some(Classe::EcritureEspace)
        );
        // `rm` hors racine : c'est le chemin qui commande.
        assert_eq!(
            classe_effective(racine, &c("rm", &["/etc/hosts"]), &["/etc/hosts"]),
            Some(Classe::EcritureHorsEspace)
        );
        // `cat` (lecture) SUR un chemin hors racine reste une lecture : lire n'écrit rien.
        assert_eq!(
            classe_effective(racine, &c("cat", &["/etc/hosts"]), &[]),
            Some(Classe::Lecture)
        );
    }

    #[test]
    fn privilege_n_est_accordable_a_personne() {
        assert!(!Classe::Privilege.accordable());
        for classe in [
            Classe::Lecture,
            Classe::EcritureEspace,
            Classe::EcritureHorsEspace,
            Classe::Reseau,
            Classe::ProcessusLong,
        ] {
            assert!(classe.accordable(), "{classe}");
        }
    }

    #[test]
    fn une_borne_nulle_est_un_refus_pas_une_absence_de_borne() {
        assert!(Borne::new(0, 1024).is_err());
        assert!(Borne::new(1000, 0).is_err());
        assert_eq!(
            Borne::new(1000, 1024).unwrap(),
            Borne {
                ms: 1000,
                octets_sortie: 1024
            }
        );
    }

    #[test]
    fn l_ordre_des_classes_est_l_ordre_de_gravite() {
        assert!(Classe::Lecture < Classe::EcritureEspace);
        assert!(Classe::EcritureEspace < Classe::EcritureHorsEspace);
        assert!(Classe::EcritureHorsEspace < Classe::Reseau);
        assert!(Classe::Reseau < Classe::ProcessusLong);
        assert!(Classe::ProcessusLong < Classe::Privilege);
    }

    #[test]
    fn le_nom_du_programme_est_le_dernier_composant() {
        assert_eq!(Commande::new("/usr/bin/git").nom_de_programme(), "git");
        assert_eq!(Commande::new("./build.sh").nom_de_programme(), "build.sh");
    }

    #[test]
    fn un_refus_se_lit_en_francais_et_commence_par_refuse() {
        let motifs = [
            Refus::Inconnu("truc".into()),
            Refus::NonAccordable(Classe::Privilege),
            Refus::HorsPortee("/etc".into()),
            Refus::Borne("ms", "nulle"),
            Refus::MoteurIndisponible(Moteur::Distant),
        ];
        for refus in motifs {
            let texte = refus.to_string();
            assert!(texte.starts_with("refusé : "), "{texte}");
        }
    }

    const RACINE: &str = "/Users/personne/travail";

    #[test]
    fn les_mesures_de_la_machine_sont_des_lectures() {
        // Le défaut mesuré dans l'Atelier : `df`, `du`, `ps` étaient ABSENTS de la table,
        // donc refusés comme « programme inconnu », et un agent ne pouvait pas dire où
        // était passé le disque.
        for nom in [
            "df", "du", "ps", "lsof", "uname", "sw_vers", "uptime", "vm_stat",
        ] {
            assert_eq!(classer(&c(nom, &[])), Some(Classe::Lecture), "{nom}");
            assert!(
                chemins(&c(nom, &[])).is_some(),
                "{nom} doit déclarer ses chemins"
            );
        }
        assert_eq!(chemins(&c("df", &["-h"])), Some(Chemins::Mesure));
        assert_eq!(
            chemins(&c("du", &["-sh", "/Users/personne"])),
            Some(Chemins::Mesure)
        );
        assert_eq!(chemins(&c("ps", &["aux"])), Some(Chemins::Aucun));
    }

    #[test]
    fn une_mesure_n_est_pas_confinee_mais_un_contenu_l_est() {
        assert!(
            hors_portee(&c("du", &["-sh", "/Users/personne"]), &[RACINE], &[]).is_empty(),
            "une taille n'est pas un octet de fichier"
        );
        assert_eq!(
            hors_portee(&c("cat", &["/etc/passwd"]), &[RACINE], &[]),
            vec!["/etc/passwd".to_string()],
            "lire un contenu hors de la portée est refusé, même si le cwd y est"
        );
        assert!(hors_portee(&c("cat", &["sous/fichier.txt"]), &[RACINE], &[]).is_empty());
        assert_eq!(
            hors_portee(&c("cat", &["../secret"]), &[RACINE], &[]),
            vec!["../secret".to_string()],
            "`..` qui remonte au-dessus de la racine en sort"
        );
    }

    #[test]
    fn la_valeur_d_un_drapeau_n_est_pas_un_chemin() {
        assert_eq!(
            chemins_nommes(&c("head", &["-n", "5", "/etc/passwd"])),
            Some(vec!["/etc/passwd".to_string()])
        );
        assert_eq!(
            chemins_nommes(&c("grep", &["-e", "/etc/motif", "f.txt"])),
            Some(vec!["f.txt".to_string()])
        );
        assert_eq!(
            chemins_nommes(&c("head", &["--lines=5", "f.txt"])),
            Some(vec!["f.txt".to_string()])
        );
    }

    #[test]
    fn sans_portee_declaree_aucun_chemin_ne_passe() {
        assert_eq!(
            hors_portee(&c("cat", &["f.txt"]), &[], &[]),
            vec!["f.txt".to_string()],
            "une portée non déclarée n'est pas une portée ouverte"
        );
        assert!(hors_portee(&c("cat", &["f.txt"]), &[RACINE], &[]).is_empty());
    }

    #[test]
    fn un_programme_de_construction_conserve_ses_sous_commandes_dans_la_racine() {
        // `cargo test -p x` : ni « test » ni « x » ne sont hors portée, une fois résolus
        // dans la racine. C'est ce qui évite qu'un confinement faux rende l'outil inutile.
        assert!(hors_portee(&c("cargo", &["test", "-p", "this-exec"]), &[RACINE], &[]).is_empty());
        assert!(hors_portee(&c("git", &["status", "--short"]), &[RACINE], &[]).is_empty());
        assert_eq!(
            hors_portee(
                &c("cargo", &["build", "--manifest-path", "/etc/Cargo.toml"]),
                &[RACINE],
                &[]
            ),
            vec!["/etc/Cargo.toml".to_string()],
            "`--manifest-path` consomme sa valeur : la valeur est un chemin, et elle sort"
        );
    }

    /// La garde de la seconde table : aucun programme ajouté à la classification ne peut
    /// « ne rien toucher » par oubli, et aucune déclaration ne survit au retrait de sa règle.
    #[test]
    fn tout_programme_declare_ce_qu_il_nomme() {
        for regle in REGLES {
            if regle.base == Classe::Privilege {
                // Rien de ce qu'un programme privilégié nomme ne s'exécute : sa déclaration
                // de chemins n'aurait aucun effet, donc elle n'est pas exigée.
                continue;
            }
            let dans_contenu = CONTENU
                .iter()
                .filter(|declaration| declaration.programme == regle.programme)
                .count();
            let dans_mesure = MESURE.iter().filter(|p| **p == regle.programme).count();
            let sans = SANS_CHEMIN
                .iter()
                .filter(|p| **p == regle.programme)
                .count();
            assert_eq!(
                dans_contenu + dans_mesure + sans,
                1,
                "« {} » doit être déclaré une fois et une seule (contenu {dans_contenu}, mesure {dans_mesure}, aucun {sans})",
                regle.programme
            );
        }
        for declaration in CONTENU {
            assert!(
                REGLES.iter().any(|r| r.programme == declaration.programme),
                "« {} » déclare des chemins mais n'est pas dans la table",
                declaration.programme
            );
        }
        for programme in MESURE.iter().chain(SANS_CHEMIN.iter()) {
            assert!(
                REGLES.iter().any(|r| r.programme == *programme),
                "« {programme} » est déclaré mais n'est pas dans la table"
            );
        }
    }

    #[test]
    fn la_racine_systeme_ne_casse_pas_la_concatenation() {
        // Cas limite mesuré : avec `autorises = ["/"]` (barreau « Machine »), un chemin
        // relatif était refusé parce que le préfixe calculé valait « // ».
        assert!(hors_portee(&c("cat", &["f.txt"]), &["/"], &[]).is_empty());
        assert!(hors_portee(&c("cat", &["/etc/passwd"]), &["/"], &[]).is_empty());
        assert_eq!(
            hors_portee(&c("cat", &["/etc/passwd"]), &["/"], &["/etc"]),
            vec!["/etc/passwd".to_string()],
            "une zone interdite sous « / » reste fermée"
        );
    }

    #[test]
    fn une_zone_interdite_ne_juge_pas_un_chemin_relatif() {
        // Mesuré dans l'Atelier : `touch temoin` dans le dossier de travail était refusé au
        // barreau « Machine », parce que le chemin relatif était résolu contre CHAQUE zone
        // interdite — `~/.ssh/temoin` « dedans » `~/.ssh`.
        let personnel = "/Users/personne";
        let interdits = [format!("{personnel}/.ssh"), format!("{personnel}/.aws")];
        let zones: Vec<&str> = interdits.iter().map(String::as_str).collect();
        assert!(
            hors_portee(&c("touch", &["temoin"]), &["/"], &zones).is_empty(),
            "un relatif se résout contre le dossier de travail, pas contre une zone fermée"
        );
        assert_eq!(
            hors_portee(
                &c("cat", &["/Users/personne/.ssh/id_ed25519"]),
                &["/"],
                &zones
            ),
            vec!["/Users/personne/.ssh/id_ed25519".to_string()],
            "un ABSOLU dans une zone fermée reste refusé"
        );
        assert_eq!(
            hors_portee(&c("cat", &["/Users/personne/.sshx/f"]), &["/"], &zones),
            Vec::<String>::new(),
            "un préfixe voisin n'est pas la zone : `.sshx` n'est pas `.ssh`"
        );
    }
}
