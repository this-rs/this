//! Le parseur du langage d'exécution, profil `exec-lang/1`.
//!
//! Pur : aucun processus, aucun système de fichiers, aucune entrée/sortie — compile
//! `wasm32-unknown-unknown`. Ce module rend un AST et n'exécute rien : chaque mot est
//! conservé en FRAGMENTS (citation, variable) pour que l'évaluateur fasse l'expansion au
//! moment de l'exécution, jamais ici.
//!
//! # Grammaire — un seul niveau pour le pipe
//!
//! ```text
//! liste       := (sep* and_or)*            sep = ';' | '&' | newline
//! and_or      := pipeline ( ('&&' | '||') pipeline )*
//! pipeline    := commande ('|' commande)*
//! commande    := (affectation | redirection | mot)+
//! redirection := ('>' | '>>' | '<' | '2>' | '2>>') mot
//! affectation := NOM '=' mot               (en TÊTE de commande seulement)
//! ```
//!
//! `&` termine la liste à sa gauche et l'avant-plan continue dans la même ligne :
//! `sleep 2 & pid=$!; wait "$pid"`. `grep < fichier motif` est valide (redirection
//! intercalée parmi les mots). Un `#` en début de mot ouvre un commentaire jusqu'à la
//! fin de ligne ; un saut de ligne est un séparateur de liste ; `\` + saut de ligne est
//! une continuation.
//!
//! # Refus des formes hors profil
//!
//! Une forme reconnue mais hors du profil v1 est **refusée en la nommant**, jamais
//! dégradée en littéral : un `*` qui ne globbe pas mais qui est passé comme nom de
//! fichier serait un mensonge silencieux. [`ErreurSyntaxe::FormeHorsProfil`] dit la
//! forme ; l'évaluateur la traduira en `Refus::FormeHorsProfil`.

use std::fmt;

/// Le nom du profil. Il apparaît dans les refus, pour que le modèle sache quoi ne pas
/// générer.
pub const PROFIL: &str = "exec-lang/1";

/// Longueur maximale d'une ligne, en octets. Vérifiée AVANT toute allocation.
pub const LONGUEUR_MAX: usize = 8 * 1024;

/// Une erreur de syntaxe, nommée. Rien n'est deviné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErreurSyntaxe {
    /// Une construction reconnue mais hors du profil v1 (glob, substitution, contrôle…).
    FormeHorsProfil { forme: &'static str },
    /// Un opérateur attendait un mot (`|` en fin de ligne, `>` sans cible…).
    MotAttendu { apres: &'static str },
    /// Fin de ligne ou état inattendu (citation non fermée, entrée invalide…).
    Inattendu(String),
}

impl fmt::Display for ErreurSyntaxe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErreurSyntaxe::FormeHorsProfil { forme } => write!(
                f,
                "refusé : la forme {forme} n'est pas dans le profil {PROFIL} — reconnue et refusée, jamais devinée"
            ),
            ErreurSyntaxe::MotAttendu { apres } => {
                write!(f, "refusé : un mot était attendu après {apres}")
            }
            ErreurSyntaxe::Inattendu(detail) => write!(f, "refusé : {detail}"),
        }
    }
}

// ---------------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------------

/// La ligne entière : une liste d'éléments, chacun suivi de sa disposition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ligne {
    pub elements: Vec<Element>,
}

/// Un `and_or` de la liste, et s'il est lancé en arrière-plan (`&`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub and_or: AndOr,
    pub fond: bool,
}

/// `pipeline (('&&' | '||') pipeline)*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndOr {
    pub premier: Pipeline,
    /// `(opérateur, pipeline)` dans l'ordre.
    pub suites: Vec<(Logique, Pipeline)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Logique {
    /// `&&`
    Et,
    /// `||`
    Ou,
}

/// `commande ('|' commande)*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipeline {
    pub segments: Vec<Commande>,
}

/// Une commande simple : affectations de tête, mots, redirections (dans l'ordre).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commande {
    /// `NOM=valeur` avant le nom de commande (ou seules).
    pub affectations: Vec<Affectation>,
    pub mots: Vec<Mot>,
    pub redirections: Vec<Redirection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Affectation {
    pub nom: String,
    pub valeur: Mot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirection {
    pub op: RedirOp,
    pub cible: Mot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirOp {
    /// `>`
    Ecrit,
    /// `>>`
    Ajout,
    /// `<`
    Lit,
    /// `2>`
    ErrEcrit,
    /// `2>>`
    ErrAjout,
}

/// Un mot : une liste de fragments dans l'ordre. La découpe est faite, l'expansion non.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mot {
    pub fragments: Vec<Fragment>,
}

impl Mot {
    /// Vrai si le mot est de forme `NOM=valeur` (au découpage). Le `=` doit être un
    /// littéral nu en tête du mot : un `\=` échappé, une citation ou une expansion
    /// **ne fabriquent pas** une affectation.
    pub fn affectation(&self) -> Option<Affectation> {
        let premier = self.fragments.first()?;
        let Fragment::Litteral(texte) = premier else {
            return None;
        };
        let eq = texte.find('=')?;
        let nom = &texte[..eq];
        if !nom_valide(nom) {
            return None;
        }
        let mut valeur = Vec::new();
        let reste = &texte[eq + 1..];
        if !reste.is_empty() {
            valeur.push(Fragment::Litteral(reste.to_string()));
        }
        valeur.extend_from_slice(&self.fragments[1..]);
        Some(Affectation {
            nom: nom.to_string(),
            valeur: Mot { fragments: valeur },
        })
    }
}

/// Un nom de variable valide : `[A-Za-z_][A-Za-z0-9_]*`.
fn nom_valide(nom: &str) -> bool {
    let mut chars = nom.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fragment {
    /// Caractères littéraux hors citation (déjà déséchappés par `\`).
    Litteral(String),
    /// `'…'` : littéral, aucun traitement.
    Simple(String),
    /// `"…"` : fragments entre guillemets.
    Double(Vec<FragmentDouble>),
    /// `$NOM` ou `${NOM}` hors citation.
    Variable(String),
    /// `$?` (dernier statut) ou `$!` (dernier job).
    Special(char),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FragmentDouble {
    Texte(String),
    Variable(String),
    Special(char),
}

/// Le littéral d'un mot, si le mot est fait d'UN SEUL fragment littéral nu (aucune
/// citation, aucun échappement, aucune expansion). Sert à reconnaître les mots réservés
/// sans qu'un `\if` ou un `'if'` y soit confondu.
fn mot_litteral(mot: &Mot) -> Option<&str> {
    match mot.fragments.as_slice() {
        [Fragment::Litteral(texte)] => Some(texte.as_str()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

fn est_operateur(c: char) -> bool {
    matches!(c, '|' | '&' | ';' | '>' | '<')
}

/// Les mots réservés du contrôle de flux, refusés en tête de commande (hors profil v1).
const MOTS_RESERVES: &[&str] = &["if", "for", "while", "case", "function", "select", "until"];

enum Token {
    Mot(Mot),
    Ope(Ope),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ope {
    Pipe,
    Et,
    Ou,
    PointVirgule,
    Esperluette,
    NouvelleLigne,
    Redir(RedirOp),
}

fn flush(courant: &mut String, fragments: &mut Vec<Fragment>) {
    if !courant.is_empty() {
        fragments.push(Fragment::Litteral(std::mem::take(courant)));
    }
}

fn flush_double(texte: &mut String, doubles: &mut Vec<FragmentDouble>) {
    if !texte.is_empty() {
        doubles.push(FragmentDouble::Texte(std::mem::take(texte)));
    }
}

struct Lexeur<'a> {
    chars: &'a [char],
    pos: usize,
}

impl<'a> Lexeur<'a> {
    fn courant(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn pic(&self, n: usize) -> Option<char> {
        self.chars.get(self.pos + n).copied()
    }

    /// Saute les espaces et les commentaires, mais PAS les sauts de ligne (qui sont des
    /// séparateurs de liste).
    fn sauts(&mut self) {
        loop {
            while matches!(self.courant(), Some(' ') | Some('\t') | Some('\r')) {
                self.pos += 1;
            }
            if self.courant() == Some('#') {
                while let Some(c) = self.courant() {
                    if c == '\n' {
                        break;
                    }
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn prochain_token(&mut self) -> Result<Option<Token>, ErreurSyntaxe> {
        self.sauts();
        let Some(c) = self.courant() else {
            return Ok(None);
        };
        if c == '\n' {
            self.pos += 1;
            return Ok(Some(Token::Ope(Ope::NouvelleLigne)));
        }
        match c {
            '|' => {
                self.pos += 1;
                if self.courant() == Some('|') {
                    self.pos += 1;
                    Ok(Some(Token::Ope(Ope::Ou)))
                } else if self.courant() == Some('&') {
                    Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "redirection |&",
                    })
                } else {
                    Ok(Some(Token::Ope(Ope::Pipe)))
                }
            }
            '&' => {
                self.pos += 1;
                if self.courant() == Some('&') {
                    self.pos += 1;
                    Ok(Some(Token::Ope(Ope::Et)))
                } else if self.courant() == Some('>') {
                    self.pos += 1;
                    Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "redirection combinée &>",
                    })
                } else {
                    Ok(Some(Token::Ope(Ope::Esperluette)))
                }
            }
            ';' => {
                self.pos += 1;
                Ok(Some(Token::Ope(Ope::PointVirgule)))
            }
            '>' => {
                self.pos += 1;
                match self.courant() {
                    Some('>') => {
                        self.pos += 1;
                        Ok(Some(Token::Ope(Ope::Redir(RedirOp::Ajout))))
                    }
                    Some('&') => {
                        self.pos += 1;
                        Err(ErreurSyntaxe::FormeHorsProfil {
                            forme: "duplication de descripteur >&",
                        })
                    }
                    Some('|') => {
                        self.pos += 1;
                        Err(ErreurSyntaxe::FormeHorsProfil {
                            forme: "redirection >|",
                        })
                    }
                    _ => Ok(Some(Token::Ope(Ope::Redir(RedirOp::Ecrit)))),
                }
            }
            '<' => {
                self.pos += 1;
                match self.courant() {
                    Some('<') => {
                        self.pos += 1;
                        Err(ErreurSyntaxe::FormeHorsProfil {
                            forme: "here-doc <<",
                        })
                    }
                    Some('(') => {
                        self.pos += 1;
                        Err(ErreurSyntaxe::FormeHorsProfil {
                            forme: "substitution de processus <()",
                        })
                    }
                    Some('>') => {
                        self.pos += 1;
                        Err(ErreurSyntaxe::FormeHorsProfil {
                            forme: "redirection <>",
                        })
                    }
                    _ => Ok(Some(Token::Ope(Ope::Redir(RedirOp::Lit)))),
                }
            }
            c if c.is_ascii_digit() && matches!(self.pic(1), Some('<') | Some('>')) => {
                // Un chiffre suivi IMMÉDIATEMENT de '<' ou '>' est une redirection de
                // descripteur. Seul `2>` / `2>>` est dans le profil ; tout autre préfixe
                // est refusé — jamais relu comme un mot + opérateur.
                if c == '2' && self.pic(1) == Some('>') {
                    self.pos += 2; // '2' '>'
                    match self.courant() {
                        Some('>') => {
                            self.pos += 1;
                            Ok(Some(Token::Ope(Ope::Redir(RedirOp::ErrAjout))))
                        }
                        Some('&') => {
                            self.pos += 1;
                            Err(ErreurSyntaxe::FormeHorsProfil {
                                forme: "duplication de descripteur 2>&",
                            })
                        }
                        _ => Ok(Some(Token::Ope(Ope::Redir(RedirOp::ErrEcrit)))),
                    }
                } else {
                    Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "redirection d'un descripteur autre que 2>",
                    })
                }
            }
            _ => Ok(Some(Token::Mot(self.mot()?))),
        }
    }

    fn mot(&mut self) -> Result<Mot, ErreurSyntaxe> {
        let mut fragments: Vec<Fragment> = Vec::new();
        let mut courant = String::new();
        while let Some(c) = self.courant() {
            if c.is_whitespace() || est_operateur(c) {
                break;
            }
            match c {
                '\'' => {
                    flush(&mut courant, &mut fragments);
                    self.pos += 1;
                    let mut contenu = String::new();
                    loop {
                        match self.courant() {
                            None => {
                                return Err(ErreurSyntaxe::Inattendu(
                                    "citation simple non fermée".to_string(),
                                ));
                            }
                            Some('\'') => {
                                self.pos += 1;
                                break;
                            }
                            Some(c2) => {
                                contenu.push(c2);
                                self.pos += 1;
                            }
                        }
                    }
                    fragments.push(Fragment::Simple(contenu));
                }
                '"' => {
                    flush(&mut courant, &mut fragments);
                    self.pos += 1;
                    let mut doubles: Vec<FragmentDouble> = Vec::new();
                    let mut texte = String::new();
                    loop {
                        match self.courant() {
                            None => {
                                return Err(ErreurSyntaxe::Inattendu(
                                    "citation double non fermée".to_string(),
                                ));
                            }
                            Some('"') => {
                                self.pos += 1;
                                break;
                            }
                            Some('\\') => {
                                self.pos += 1;
                                match self.courant() {
                                    // Échappements spéciaux : le backslash disparaît.
                                    Some(c2) if matches!(c2, '$' | '`' | '"' | '\\' | '\n') => {
                                        if c2 != '\n' {
                                            texte.push(c2);
                                        }
                                        self.pos += 1;
                                    }
                                    // Backslash ordinaire : il RESTE, suivi du caractère.
                                    Some(c2) => {
                                        texte.push('\\');
                                        texte.push(c2);
                                        self.pos += 1;
                                    }
                                    None => {
                                        return Err(ErreurSyntaxe::Inattendu(
                                            "échappement en fin de ligne".to_string(),
                                        ));
                                    }
                                }
                            }
                            Some('$') => {
                                flush_double(&mut texte, &mut doubles);
                                self.pos += 1;
                                self.expansion_dans_guillemets(&mut doubles)?;
                            }
                            Some(c2) => {
                                texte.push(c2);
                                self.pos += 1;
                            }
                        }
                    }
                    flush_double(&mut texte, &mut doubles);
                    fragments.push(Fragment::Double(doubles));
                }
                '\\' => {
                    self.pos += 1;
                    match self.courant() {
                        // `\` + saut de ligne : continuation, sans fragment.
                        Some('\n') => {
                            self.pos += 1;
                        }
                        Some(c2) => {
                            flush(&mut courant, &mut fragments);
                            fragments.push(Fragment::Litteral(c2.to_string()));
                            self.pos += 1;
                        }
                        None => {
                            return Err(ErreurSyntaxe::Inattendu(
                                "échappement en fin de ligne".to_string(),
                            ));
                        }
                    }
                }
                '$' => {
                    flush(&mut courant, &mut fragments);
                    self.pos += 1;
                    self.expansion(&mut fragments)?;
                }
                '*' | '?' => return Err(ErreurSyntaxe::FormeHorsProfil { forme: "glob" }),
                '[' => return Err(ErreurSyntaxe::FormeHorsProfil { forme: "glob [..]" }),
                '~' if courant.is_empty() && fragments.is_empty() => {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "expansion tilde",
                    });
                }
                '{' => {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "brace expansion",
                    });
                }
                '`' => {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "substitution par accents graves",
                    });
                }
                '(' | ')' => {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "sous-coquille ()",
                    });
                }
                c => {
                    courant.push(c);
                    self.pos += 1;
                }
            }
        }
        flush(&mut courant, &mut fragments);
        Ok(Mot { fragments })
    }

    /// Un `$` hors guillemets (le `$` est déjà consommé).
    fn expansion(&mut self, fragments: &mut Vec<Fragment>) -> Result<(), ErreurSyntaxe> {
        match self.courant() {
            None => {
                fragments.push(Fragment::Litteral("$".to_string()));
                Ok(())
            }
            Some('(') => {
                self.pos += 1;
                if self.courant() == Some('(') {
                    Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "expansion arithmétique $(( ))",
                    })
                } else {
                    Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "substitution de commande $()",
                    })
                }
            }
            Some('{') => {
                self.pos += 1;
                match self.courant() {
                    Some('#') | Some('!') => {
                        return Err(ErreurSyntaxe::FormeHorsProfil {
                            forme: "opérateur de paramètre ${…}",
                        });
                    }
                    _ => {}
                }
                let nom = self.nom_var()?;
                if nom.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "paramètre positionnel ${N}",
                    });
                }
                if self.courant() != Some('}') {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "opérateur de paramètre ${…}",
                    });
                }
                self.pos += 1; // '}'
                fragments.push(Fragment::Variable(nom));
                Ok(())
            }
            Some('?') => {
                self.pos += 1;
                fragments.push(Fragment::Special('?'));
                Ok(())
            }
            Some('!') => {
                self.pos += 1;
                fragments.push(Fragment::Special('!'));
                Ok(())
            }
            Some('$') => Err(ErreurSyntaxe::FormeHorsProfil { forme: "PID $$" }),
            Some(c) if c.is_ascii_digit() => Err(ErreurSyntaxe::FormeHorsProfil {
                forme: "paramètre positionnel $N",
            }),
            Some('\'') => Err(ErreurSyntaxe::FormeHorsProfil {
                forme: "citation ANSI-C $'…'",
            }),
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let nom = self.nom_var()?;
                fragments.push(Fragment::Variable(nom));
                Ok(())
            }
            Some(_) => {
                fragments.push(Fragment::Litteral("$".to_string()));
                Ok(())
            }
        }
    }

    /// Un `$` DANS des guillemets doubles (le `$` est déjà consommé).
    fn expansion_dans_guillemets(
        &mut self,
        doubles: &mut Vec<FragmentDouble>,
    ) -> Result<(), ErreurSyntaxe> {
        match self.courant() {
            None => {
                doubles.push(FragmentDouble::Texte("$".to_string()));
                Ok(())
            }
            Some('(') => Err(ErreurSyntaxe::FormeHorsProfil {
                forme: "substitution de commande $()",
            }),
            Some('{') => {
                self.pos += 1;
                match self.courant() {
                    Some('#') | Some('!') => {
                        return Err(ErreurSyntaxe::FormeHorsProfil {
                            forme: "opérateur de paramètre ${…}",
                        });
                    }
                    _ => {}
                }
                let nom = self.nom_var()?;
                if nom.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "paramètre positionnel ${N}",
                    });
                }
                if self.courant() != Some('}') {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "opérateur de paramètre ${…}",
                    });
                }
                self.pos += 1;
                doubles.push(FragmentDouble::Variable(nom));
                Ok(())
            }
            Some('?') => {
                self.pos += 1;
                doubles.push(FragmentDouble::Special('?'));
                Ok(())
            }
            Some('!') => {
                self.pos += 1;
                doubles.push(FragmentDouble::Special('!'));
                Ok(())
            }
            Some('$') => Err(ErreurSyntaxe::FormeHorsProfil { forme: "PID $$" }),
            Some(c) if c.is_ascii_digit() => Err(ErreurSyntaxe::FormeHorsProfil {
                forme: "paramètre positionnel $N",
            }),
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let nom = self.nom_var()?;
                doubles.push(FragmentDouble::Variable(nom));
                Ok(())
            }
            Some(_) => {
                doubles.push(FragmentDouble::Texte("$".to_string()));
                Ok(())
            }
        }
    }

    fn nom_var(&mut self) -> Result<String, ErreurSyntaxe> {
        let mut nom = String::new();
        while let Some(c) = self.courant() {
            if c.is_ascii_alphanumeric() || c == '_' {
                nom.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        if nom.is_empty() {
            return Err(ErreurSyntaxe::Inattendu(
                "nom de variable attendu".to_string(),
            ));
        }
        Ok(nom)
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

struct Parser<'a> {
    jetons: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn cur(&self) -> Option<&Token> {
        self.jetons.get(self.pos)
    }

    fn fin(&self) -> bool {
        self.pos >= self.jetons.len()
    }

    fn est(&self, ope: Ope) -> bool {
        matches!(self.cur(), Some(Token::Ope(o)) if *o == ope)
    }

    fn ligne(&mut self) -> Result<Ligne, ErreurSyntaxe> {
        let mut elements = Vec::new();
        loop {
            // Lignes blanches et sauts de ligne en tête : ignorés.
            while self.est(Ope::NouvelleLigne) {
                self.pos += 1;
            }
            if self.fin() {
                break;
            }
            if self.est(Ope::PointVirgule) {
                return Err(ErreurSyntaxe::Inattendu(
                    "séparateur ';' en tête de ligne".to_string(),
                ));
            }
            if self.est(Ope::Esperluette) {
                return Err(ErreurSyntaxe::Inattendu(
                    "séparateur '&' en tête de ligne".to_string(),
                ));
            }
            let and_or = self.and_or()?;
            let mut fond = false;
            if self.est(Ope::Esperluette) {
                self.pos += 1;
                fond = true;
            } else if self.est(Ope::PointVirgule) || self.est(Ope::NouvelleLigne) {
                self.pos += 1;
            }
            elements.push(Element { and_or, fond });
        }
        Ok(Ligne { elements })
    }

    fn and_or(&mut self) -> Result<AndOr, ErreurSyntaxe> {
        let premier = self.pipeline()?;
        let mut suites = Vec::new();
        loop {
            if self.est(Ope::Et) {
                self.pos += 1;
                suites.push((Logique::Et, self.pipeline_requis("&&")?));
            } else if self.est(Ope::Ou) {
                self.pos += 1;
                suites.push((Logique::Ou, self.pipeline_requis("||")?));
            } else {
                break;
            }
        }
        Ok(AndOr { premier, suites })
    }

    fn pipeline(&mut self) -> Result<Pipeline, ErreurSyntaxe> {
        let mut segments = vec![self.commande()?];
        while self.est(Ope::Pipe) {
            self.pos += 1;
            segments.push(self.commande_apres("|")?);
        }
        Ok(Pipeline { segments })
    }

    fn pipeline_requis(&mut self, apres: &'static str) -> Result<Pipeline, ErreurSyntaxe> {
        if self.commence_commande() {
            self.pipeline()
        } else {
            Err(ErreurSyntaxe::MotAttendu { apres })
        }
    }

    fn commence_commande(&self) -> bool {
        matches!(
            self.cur(),
            Some(Token::Mot(_)) | Some(Token::Ope(Ope::Redir(_)))
        )
    }

    fn commande_apres(&mut self, apres: &'static str) -> Result<Commande, ErreurSyntaxe> {
        if self.commence_commande() {
            self.commande()
        } else {
            Err(ErreurSyntaxe::MotAttendu { apres })
        }
    }

    fn commande(&mut self) -> Result<Commande, ErreurSyntaxe> {
        let mut affectations: Vec<Affectation> = Vec::new();
        let mut mots: Vec<Mot> = Vec::new();
        let mut redirections: Vec<Redirection> = Vec::new();
        loop {
            match self.cur() {
                Some(Token::Mot(m)) => {
                    let m = m.clone();
                    self.pos += 1;
                    if mots.is_empty() {
                        if let Some(aff) = m.affectation() {
                            affectations.push(aff);
                            continue;
                        }
                    }
                    mots.push(m);
                }
                Some(Token::Ope(Ope::Redir(op))) => {
                    let op = *op;
                    self.pos += 1;
                    let cible = self.mot_requis("une redirection")?;
                    redirections.push(Redirection { op, cible });
                }
                _ => break,
            }
        }
        if affectations.is_empty() && mots.is_empty() && redirections.is_empty() {
            return Err(ErreurSyntaxe::Inattendu("commande vide".to_string()));
        }
        if let Some(premier) = mots.first() {
            if let Some(nom) = mot_litteral(premier) {
                if MOTS_RESERVES.contains(&nom) {
                    return Err(ErreurSyntaxe::FormeHorsProfil {
                        forme: "mot réservé (contrôle de flux)",
                    });
                }
            }
        }
        Ok(Commande {
            affectations,
            mots,
            redirections,
        })
    }

    fn mot_requis(&mut self, apres: &'static str) -> Result<Mot, ErreurSyntaxe> {
        match self.cur() {
            Some(Token::Mot(m)) => {
                let m = m.clone();
                self.pos += 1;
                Ok(m)
            }
            _ => Err(ErreurSyntaxe::MotAttendu { apres }),
        }
    }
}

// ---------------------------------------------------------------------------
// Point d'entrée
// ---------------------------------------------------------------------------

/// Analyse une ligne en AST, ou rend l'erreur nommée. N'exécute rien.

/// Retire les continuations `\` + fin de ligne HORS citation simple (POSIX : le
/// backslash-newline est supprimé avant la découpe en jetons, sauf dans `'…'` où le
/// backslash est littéral). Appliqué AVANT le lexer : `2\<LF>>` redevient `2>` et
/// `\<LF>#` place le `#` en début de mot (commentaire), au lieu de souder un fragment.
fn normaliser(chars: &[char]) -> Vec<char> {
    let mut sortie = Vec::with_capacity(chars.len());
    let mut i = 0;
    let mut dans_simple = false;
    let mut dans_double = false;
    let mut dans_commentaire = false;
    let mut debut_mot = true;
    while i < chars.len() {
        let c = chars[i];
        if dans_commentaire {
            sortie.push(c);
            if c == '\n' {
                dans_commentaire = false;
                debut_mot = true;
            }
            i += 1;
            continue;
        }
        if dans_simple {
            sortie.push(c);
            if c == '\'' {
                dans_simple = false;
            }
            i += 1;
            continue;
        }
        if !dans_double && debut_mot && c == '#' {
            dans_commentaire = true;
            sortie.push(c);
            i += 1;
            continue;
        }
        if c == '\\' {
            if chars.get(i + 1) == Some(&'\n') {
                i += 2;
                continue;
            }
            if chars.get(i + 1..i + 3) == Some(&['\r', '\n']) {
                i += 3;
                continue;
            }
            debut_mot = false;
            sortie.push(c);
            if let Some(suivant) = chars.get(i + 1) {
                sortie.push(*suivant);
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if c == '\'' && !dans_double {
            dans_simple = true;
            debut_mot = false;
        } else if c == '"' {
            dans_double = !dans_double;
            debut_mot = false;
        } else if !dans_double {
            debut_mot = c.is_whitespace() || est_operateur(c);
        }
        sortie.push(c);
        i += 1;
    }
    sortie
}

pub fn analyser(ligne: &str) -> Result<Ligne, ErreurSyntaxe> {
    if ligne.len() > LONGUEUR_MAX {
        return Err(ErreurSyntaxe::Inattendu(format!(
            "ligne trop longue ({} octets, max {LONGUEUR_MAX})",
            ligne.len()
        )));
    }
    if ligne.contains('\0') {
        return Err(ErreurSyntaxe::Inattendu(
            "caractère NUL interdit".to_string(),
        ));
    }
    let mut chars: Vec<char> = ligne.chars().collect();
    chars = normaliser(&chars);
    let mut lexeur = Lexeur {
        chars: &chars,
        pos: 0,
    };
    let mut jetons = Vec::new();
    while let Some(j) = lexeur.prochain_token()? {
        jetons.push(j);
    }
    Parser {
        jetons: &jetons,
        pos: 0,
    }
    .ligne()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn lignes(texte: &str) -> Ligne {
        analyser(texte).expect("ligne valide")
    }

    fn refuse(texte: &str) -> ErreurSyntaxe {
        analyser(texte).expect_err("ligne attendue refusée")
    }

    #[test]
    fn pipe_deux_segments() {
        let l = lignes("cat /work/entree | grep '^b$'");
        assert_eq!(l.elements.len(), 1);
        let and_or = &l.elements[0].and_or;
        assert!(and_or.suites.is_empty());
        let seg = &and_or.premier.segments;
        assert_eq!(seg.len(), 2);
        // « cat /work/entree » : 2 mots ; « grep '^b$' » : 2 mots (grep + motif).
        assert_eq!(seg[0].mots.len(), 2);
        assert_eq!(seg[1].mots.len(), 2);
        assert_eq!(
            seg[1].mots[0].fragments,
            vec![Fragment::Litteral("grep".to_string())]
        );
        assert_eq!(
            seg[1].mots[1].fragments,
            vec![Fragment::Simple("^b$".to_string())]
        );
    }

    #[test]
    fn fond_puis_avant_plan_dans_la_meme_ligne() {
        let l = lignes("sleep 2 & pid=$!; wait \"$pid\"");
        assert_eq!(l.elements.len(), 3);
        assert!(l.elements[0].fond);
        assert!(!l.elements[1].fond);
        assert!(!l.elements[2].fond);
        let comm = &l.elements[1].and_or.premier.segments[0];
        assert_eq!(comm.affectations.len(), 1);
        assert_eq!(comm.affectations[0].nom, "pid");
        assert_eq!(
            comm.affectations[0].valeur.fragments,
            vec![Fragment::Special('!')]
        );
    }

    #[test]
    fn redirection_intercalee_parmi_les_mots() {
        let l = lignes("grep < fichier motif");
        let c = &l.elements[0].and_or.premier.segments[0];
        assert_eq!(c.mots.len(), 2);
        assert_eq!(c.redirections.len(), 1);
        assert_eq!(c.redirections[0].op, RedirOp::Lit);
        assert_eq!(
            c.redirections[0].cible.fragments,
            vec![Fragment::Litteral("fichier".to_string())]
        );
    }

    #[test]
    fn stderr_ajout() {
        let l = lignes("cmd 2>> log");
        let c = &l.elements[0].and_or.premier.segments[0];
        assert_eq!(c.redirections[0].op, RedirOp::ErrAjout);
    }

    #[test]
    fn fd_autre_que_2_refuse() {
        assert!(matches!(
            refuse("cmd 3>log"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "redirection d'un descripteur autre que 2>"
            }
        ));
        assert!(matches!(
            refuse("cmd 2<log"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "redirection d'un descripteur autre que 2>"
            }
        ));
    }

    #[test]
    fn deux_avec_espace_reste_un_argument() {
        let l = lignes("cmd 2 >log");
        let c = &l.elements[0].and_or.premier.segments[0];
        assert_eq!(c.mots.len(), 2); // cmd, 2
        assert_eq!(c.redirections[0].op, RedirOp::Ecrit);
    }

    #[test]
    fn and_et_ou() {
        let l = lignes("a && b || c");
        let and_or = &l.elements[0].and_or;
        assert_eq!(and_or.suites.len(), 2);
        assert_eq!(and_or.suites[0].0, Logique::Et);
        assert_eq!(and_or.suites[1].0, Logique::Ou);
    }

    #[test]
    fn esperluette_separe_deux_elements_et_distingue_de_et() {
        let l = lignes("a & b");
        assert_eq!(l.elements.len(), 2);
        assert!(l.elements[0].fond);
        assert!(!l.elements[1].fond);
    }

    #[test]
    fn newline_est_un_separateur_de_liste() {
        let l = lignes("echo a\necho b");
        assert_eq!(l.elements.len(), 2);
    }

    #[test]
    fn commentaire_mange_jusqu_a_la_fin_de_ligne() {
        // `# keep; echo b` est un COMMENTAIRE : un seul ordre, pas deux.
        let l = lignes("echo a # keep; echo b");
        assert_eq!(l.elements.len(), 1);
        assert_eq!(l.elements[0].and_or.premier.segments[0].mots.len(), 2); // echo, a
    }

    #[test]
    fn backslash_nouvelle_ligne_est_une_continuation() {
        let l = lignes("echo a\\\nb");
        // « echo a\<LF>b » : la continuation soude a et b en un seul mot.
        let mots = &l.elements[0].and_or.premier.segments[0].mots;
        assert_eq!(mots.len(), 2); // echo, ab
    }

    #[test]
    fn quoting_simple_et_double() {
        let l = lignes("echo 'a b' \"x $X y\"");
        let mots = &l.elements[0].and_or.premier.segments[0].mots;
        assert_eq!(mots[1].fragments, vec![Fragment::Simple("a b".to_string())]);
        assert_eq!(
            mots[2].fragments,
            vec![Fragment::Double(vec![
                FragmentDouble::Texte("x ".to_string()),
                FragmentDouble::Variable("X".to_string()),
                FragmentDouble::Texte(" y".to_string()),
            ])]
        );
    }

    #[test]
    fn backslash_ordinaire_preserve_dans_les_guillemets() {
        // "\q" garde le backslash ; "\\q" donne \q (backslash-backslash -> backslash).
        let l = lignes("echo \"\\q\"");
        let mots = &l.elements[0].and_or.premier.segments[0].mots;
        assert_eq!(
            mots[1].fragments,
            vec![Fragment::Double(vec![FragmentDouble::Texte(
                "\\q".to_string()
            )])]
        );
    }

    #[test]
    fn affectation_au_decoupage() {
        // `pid=$!` est une affectation ; `p\=x` est un mot (le = est échappé).
        let l1 = lignes("pid=$!");
        let c1 = &l1.elements[0].and_or.premier.segments[0];
        assert_eq!(c1.affectations.len(), 1);
        assert_eq!(c1.affectations[0].nom, "pid");

        let l2 = lignes("p\\=x");
        let c2 = &l2.elements[0].and_or.premier.segments[0];
        assert!(c2.affectations.is_empty());
        assert_eq!(c2.mots.len(), 1);
    }

    #[test]
    fn expansion_ne_fabrique_pas_une_affectation() {
        // `$X=Y` : le = suit une expansion, ce n'est pas une affectation.
        let l = lignes("$X=Y");
        let c = &l.elements[0].and_or.premier.segments[0];
        assert!(c.affectations.is_empty());
    }

    #[test]
    fn mot_reserve_echappe_est_litteral() {
        // `\if` et `'if'` ne sont PAS le mot réservé : seul `if` nu l'est.
        let l = lignes("\\if");
        assert_eq!(l.elements.len(), 1);
        let l2 = lignes("'if'");
        assert_eq!(l2.elements.len(), 1);
        assert!(matches!(
            refuse("if"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "mot réservé (contrôle de flux)"
            }
        ));
    }

    #[test]
    fn param_positionnel_et_ansi_c_refuses() {
        assert!(matches!(
            refuse("echo $1"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "paramètre positionnel $N"
            }
        ));
        assert!(matches!(
            refuse("echo ${1}"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "paramètre positionnel ${N}"
            }
        ));
        assert!(matches!(
            refuse("echo $'x'"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "citation ANSI-C $'…'"
            }
        ));
    }

    #[test]
    fn glob_et_substitution_refuses() {
        assert!(matches!(
            refuse("echo *"),
            ErreurSyntaxe::FormeHorsProfil { forme: "glob" }
        ));
        assert!(matches!(
            refuse("echo $(x)"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "substitution de commande $()"
            }
        ));
        assert!(matches!(
            refuse("cat <<EOF"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "here-doc <<"
            }
        ));
        assert!(matches!(
            refuse("echo ${x:-y}"),
            ErreurSyntaxe::FormeHorsProfil {
                forme: "opérateur de paramètre ${…}"
            }
        ));
    }

    #[test]
    fn redirection_seule_est_valide() {
        let l = lignes("> fichier");
        let c = &l.elements[0].and_or.premier.segments[0];
        assert_eq!(c.redirections.len(), 1);
        assert!(c.mots.is_empty());
    }

    #[test]
    fn diagnostics_incomplets() {
        assert!(matches!(
            refuse("echo x >"),
            ErreurSyntaxe::MotAttendu {
                apres: "une redirection"
            }
        ));
        assert!(matches!(
            refuse("a |"),
            ErreurSyntaxe::MotAttendu { apres: "|" }
        ));
        assert!(matches!(
            refuse("a &&"),
            ErreurSyntaxe::MotAttendu { apres: "&&" }
        ));
    }

    #[test]
    fn entree_bornee_et_nul_refuses() {
        let trop = "a".repeat(LONGUEUR_MAX + 1);
        assert!(matches!(refuse(&trop), ErreurSyntaxe::Inattendu(_)));
        assert!(matches!(refuse("echo a\0b"), ErreurSyntaxe::Inattendu(_)));
    }

    #[test]
    fn continuation_avant_commentaire() {
        // ligne 1 « echo \ » puis ligne 2 « # comment; echo should_not_run » : après
        // continuation, le # est en début de mot -> commentaire. UNE seule commande.
        let l = lignes("echo \\\n# comment; echo should_not_run");
        assert_eq!(l.elements.len(), 1);
        assert_eq!(l.elements[0].and_or.premier.segments[0].mots.len(), 1);
    }

    #[test]
    fn continuation_soude_le_fd_stderr() {
        // ligne 1 « echo 2\ » puis ligne 2 « >/work/err » : après continuation, 2> est
        // une redirection de descripteur stderr — pas un argv 2 + un stdout.
        let l = lignes("echo 2\\\n>/work/err");
        let c = &l.elements[0].and_or.premier.segments[0];
        assert_eq!(c.mots.len(), 1); // echo seulement, pas d'argv 2
        assert_eq!(c.redirections.len(), 1);
        assert_eq!(c.redirections[0].op, RedirOp::ErrEcrit);
    }

    #[test]
    fn commentaire_absorbe_backslash_final() {
        let l = lignes("echo first # comment \\\necho second");
        assert_eq!(l.elements.len(), 2);
    }

    #[test]
    fn guillemet_dans_commentaire_n_ouvre_pas_de_citation() {
        let l =
            lignes("echo first # ' comment\necho \\\n# this stays a comment; echo should_not_run");
        assert_eq!(l.elements.len(), 2);
    }

    #[test]
    fn commentaire_avec_guillemet_puis_continuation_fd() {
        let l = lignes("echo first # ' comment\necho 2\\\n>/work/err");
        assert_eq!(l.elements.len(), 2);
        let c = &l.elements[1].and_or.premier.segments[0];
        assert_eq!(c.mots.len(), 1);
        assert_eq!(c.redirections[0].op, RedirOp::ErrEcrit);
    }
}
