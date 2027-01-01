# Reprise d’un journal avec OBrain

Le témoin reprend le contrat de [recursive-boutures-witness](../recursive-boutures-witness)
et la révision OBrain `b238f84b78e7d89a45e7b9117ab142aa77b6847b` épinglée par This pour
`obrain-engine` et `obrain-common`. Activer le test depuis la racine de This avec

```sh
cargo test --manifest-path experiments/meta-rhizome/Cargo.toml --features obrain
```

## API facultative

Le module [this_meta_rhizome::obrain](src/obrain.rs) expose `Archive` sous la
feature `obrain`. L’hôte choisit explicitement un chemin dans un espace de
travail de confiance. Il conserve séparément la définition de l’étude.

```rust
use this_meta_rhizome::obrain::Archive;

// À la première sauvegarde, chemin encore absent.
let mut archive = Archive::create(&path)?;
archive.append(0, &journal.checkpoint()?)?;
drop(archive);

// Lors de la reprise, fournir le même contrat.
let mut archive = Archive::open(&path)?;
let (revision, mut journal) = archive.resume(study)?;
journal.step(observe)?;
archive.append(revision, &journal.checkpoint()?)?;
```

`create` exige un nouveau répertoire, même si la destination existante est
vide. Il initialise le substrat avec `ObrainDB::open_substrate`. `open` vérifie
en lecture seule la présence d’un marqueur unique `ResearchArchive` de version 1.
Le répertoire final ne peut pas être un lien symbolique. `temporary` crée un
magasin isolé qui disparaît à la destruction de l’adaptateur.

Chaque ajout rejoue le journal, ouvre le magasin exclusif avec
`open_existing_current_format`, vérifie la révision attendue, l’identité de
l’étude et la prolongation stricte des événements précédents. Il crée ensuite
un nœud `ResearchCheckpoint` dans une transaction, valide la transaction et
appelle `flush_wal`. Le premier ajout attend la révision zéro.
Chaque nœud conserve la révision suivante, les octets UTF-8 du journal JSON
complet et une empreinte SHA-256 chaînée. À partir de la deuxième version,
`PREVIOUS` relie le nouveau nœud à la version précédente.

Chaque lecture ouvre à nouveau le magasin avec `open_read_only`. Deux requêtes
GQL constantes relisent les nœuds et leurs liens. L’adaptateur vérifie les
révisions consécutives, les empreintes et les prédécesseurs avant de rendre
une version, y compris pour une lecture historique via `reopen(revision)`.
`resume` appelle `Journal::restore` sur la dernière version pour vérifier les
preuves, restaurer le budget et retrouver les dépendances dans le journal.
Aucune hypothèse ne gagne en validité du fait de son stockage.

## Limites du test

- Un seul écrivain, un journal par magasin. Le contrôle de révision protège
  des ajouts périmés dans ce périmètre. Voir les [limites du partage entre
  processus](../../docs/obrain-multi-writer-probe.md) pour les valeurs longues.
- Le test couvre la reprise après fermeture des poignées et le refus d’un
  historique altéré. Il ne couvre ni coupure électrique ni modification
  malveillante de toute la chaîne. Les empreintes ne sont pas signées.
- La relecture complète et les instantanés conviennent aux petits bancs.
  La taille cumulée croît comme la somme des tailles de tous les instantanés.
  Le test détruit son répertoire en fin de vie. Il ne modifie aucune base
  utilisateur et n’active aucun stockage par défaut dans Brain.
- Le stockage suppose un répertoire local contrôlé par l’hôte, sans
  substitution concurrente de fichiers. Le marqueur distingue les magasins
  ordinaires des archives de recherche. Il ne fournit aucune authentification.
