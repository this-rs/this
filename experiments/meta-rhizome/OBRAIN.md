# Reprise d’un journal avec OBrain

Le témoin reprend le contrat de [recursive-boutures-witness](../recursive-boutures-witness)
et la révision OBrain `b238f84b78e7d89a45e7b9117ab142aa77b6847b` épinglée par This pour
`obrain-engine` et `obrain-common`. Activer le test depuis la racine de This avec

```sh
cargo test --locked --manifest-path experiments/meta-rhizome/Cargo.toml --features obrain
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

## Reprise avec crédit transféré

L'archive conserve son marqueur de version 1. Le **schéma du journal** dépend
de l'usage de la mémoire. Les méthodes `append` et `resume` acceptent uniquement
le schéma 1, sans crédit importé. Après le premier usage de `step_with_credit`,
utiliser exclusivement `append_with_credit` et `resume_with_credit` pour ce
journal de schéma 2, même si les étapes suivantes reviennent à `step`.
Un premier ajout peut déjà être au schéma 2. Un journal de schéma 1 passe au
schéma 2 uniquement en ajoutant des événements.

Exemple pour poursuivre une cible déjà créditée, avec une étude donneuse
ordinaire conservée dans un autre répertoire.

```rust
use this_meta_rhizome::obrain::Archive;
use this_inert_generator::descent::research::TransferCredit;

let donor = Archive::open(&donor_path)?;
let (revision, current) = donor.resume(donor_study)?;
let credit = TransferCredit::from_qualified(&[&current])?;
let mut target = Archive::open(&target_path)?;
let (head, mut journal) = target.resume_with_credit(target_study, &credit)?;
let before = journal.checkpoint()?;
let result = journal.step_with_credit(&credit, observe);
let after = journal.checkpoint()?;
if before != after {
    // L'hôte doit garantir l'exclusivité sur les deux archives.
    if donor.head_revision()? != revision {
        return Err("donneur modifié".into());
    }
    target.append_with_credit(head, &after, &credit)?;
}
// Une tentative échouée peut aussi avoir consommé du budget.
let acquisition = result?;
```

`head_revision()` renvoie zéro sur une archive vide. Cette lecture vérifie la
chaîne et la continuité des préfixes. La validation des preuves appartient au
rejeu. À l'ajout et à la reprise, `Journal::restore_with_credit` recalcule les
choix sur les donneurs fournis par l'hôte. Les empreintes ordonnées de
`transfer.sources` sont immuables. Les indices de `transfer.steps` se prolongent
strictement dans les nouveaux événements, sans crédit rétroactif, même si une
tentative a échoué avant de produire un certificat.

L'hôte doit fournir les contrats, l'ordre et les chemins authentiques des
donneurs. Il doit reprendre leurs **dernières** révisions avant d'en dériver le
crédit. Une révocation active empêche cette dérivation. Un donneur modifié et
toujours qualifié change l'empreinte attendue. La reprise de la cible échoue
alors, sans repli sur le schéma 1. Les octets historiques restent consultables
avec `reopen`. Un ancien exemplaire d'un journal en mémoire ignore les
révocations ultérieures. Aucun verrou ni transaction ne couvre plusieurs
archives. Les revues composées exigent en outre le moniteur vivant et les
liens vers leurs reçus. Une archive de donneur isolée ne les reconstitue pas.

Les [tests de reprise](tests/credit_archive.rs) ferment les poignées, relisent
séparément donneur et cible et vérifient les budgets, le passage de schéma,
les tentatives échouées, la révocation et les refus d'altérations.

La [campagne inter-moteurs](peer/README.md) ajoute une interruption par
SIGKILL après validation et vidage du WAL. Elle redémarre avec un nouveau
processus et vérifie l’identité du résultat au niveau des octets.
Les deux schémas de journal peuvent contenir l’événement `Refused` après
un refus débité. Il faut un lecteur qui connaît cette variante pour ces
journaux. Les anciens journaux sans refus gardent leur représentation.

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

## Crédit calibré

Le [banc de transfert conditionnel](allocation/README.md) réutilise le
schéma 2. Son manifeste contient une empreinte de la calibration complète,
qui lie les donneurs ordonnés, les comparaisons et le mode de décision.
Conserver les archives sources et les contrôles du moniteur. Pour reconstruire
le crédit, relire les têtes, rejouer les journaux appariés et appeler
`TransferCredit::from_peer_domains(&donors)?.calibrated(&pairs, true)?`.
Le rapport JSON sert à détecter une divergence. Aucune préférence ne peut
être reconstruite avec ce seul rapport. Une reprise avec le mode sans
transfert ou avec le crédit brut échoue.
