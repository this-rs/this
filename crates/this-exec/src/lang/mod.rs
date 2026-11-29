//! Le langage d'exécution du harnais, profil `exec-lang/1`.
//!
//! Deux briques distinctes, toutes deux pures et `wasm32-unknown-unknown` :
//! - [`syntax`] — lexer + parseur → AST. N'exécute rien.
//! - `eval` — l'évaluateur (étape suivante).
//!
//! La séparation est la règle du RFC : une brique d'analyse réutilisable (qui rend un
//! AST) n'est pas un moteur de shell. Un consommateur peut parser sans jamais exécuter.
//!
//! # Choix : parseur interne, pas d'AST réutilisé (mesuré le 29/11/2026)
//!
//! Sur un corpus de 8 cas (6 valides, 2 incomplets), deux parseurs réutilisables ont été
//! exécutés (banc `/private/tmp/atelier-shell-parse.ytSek4`) :
//! - `brush-parser 0.4.0` : accepte les 6 valides, rejette les 2 incomplets ; compile
//!   `wasm32-unknown-unknown` ET `aarch64-apple-ios-sim` ;
//! - `yash-syntax 0.25.0` : mêmes verdicts sur le corpus, mais NE compile PAS
//!   `wasm32-unknown-unknown` (`yash-env` → `errno`).
//!
//! `brush-parser` est donc un candidat AST réel. La traduction de son AST vers le profil
//! n'est PAS petite : il faut mapper `Program→Ligne`, `AndOrList→AndOr`, `Pipeline`,
//! `SimpleCommand` (prefix/suffix : `Assignment`, `IoRedirect`, `Word`/`WordPiece`), ET
//! écrire une passe de REFUS qui énumère tout ce que brush accepte et que le profil v1
//! n'exécute pas (compound commands, fonctions, here-docs, `IoNumber`≠1/2, process
//! substitution, globs étendus, `ParameterExpr` de transformation, `$#`/`$@`/`$$`, brace
//! expansion, arithmétique). Cette énumération EST le vrai travail, et elle est identique
//! avec l'un ou l'autre parseur.
//!
//! Décision : **parseur interne**. Motifs : (1) le refus est la partie dure, écrite de
//! toute façon ; (2) zéro dépendance externe dans le bundle wasm/iOS ; (3) l'AST de brush
//! vise l'EXÉCUTION (WordPiece orienté expansion) alors que nous différons l'expansion et
//! classons les mots ; (4) aucun couplage à la maintenance d'un shell complet.
//! `brush-parser` reste le meilleur ORACLE de conformité (dev-dependency, wasm32-safe) :
//! rejouer le même corpus et exiger le même accept/reject — test de conformité à ajouter,
//! non bloquant et hors build de production.

pub mod eval;
pub mod syntax;
