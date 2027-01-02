# Apprentissage entre études

Le [protocole v1](TRANSFER_PROTOCOL.md) a été gelé dans `64c9c40` avant la
première comparaison. Les [traces](transfer-results.jsonl) couvrent les huit
sources et les 138 essais cibles, sans suppression des cas défavorables.
L'[évaluateur](examples/transfer_credit.rs) fournit les oracles. Le choix reste
dans [la composition native](../../crates/this-inert-generator/src/descent/research/policy.rs).

## Résultat et limites

Sur les lots asymétriques, avec deux acquisitions par essai, le départage appris
permet 14 découvertes validées sur 18 contre 10 en adaptatif local et 2 en fixe.
Il consomme **442 pas et 606 vérifications de plus** que l'adaptatif local sur la
série. Le gain concerne les unités d'acquisition par découverte. Les effectifs
sont identiques entre les deux bras adaptatifs sur les deux séries de contrôle.

| Série | Politique | Validées | Abstentions | Unités / découverte | Pas | Vérifications |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Principale | Fixe | 2/18 | 16 | 36/2 | 32 678 | 9 216 |
| Principale | Adaptative | 10/18 | 8 | 36/10 | 49 682 | 13 692 |
| Principale | Avec mémoire | 14/18 | 4 | 36/14 | 50 124 | 14 298 |
| Équilibrée | Fixe | 2/10 | 8 | 20/2 | 18 462 | 5 168 |
| Équilibrée | Adaptative | 6/10 | 4 | 20/6 | 27 620 | 7 552 |
| Équilibrée | Avec mémoire | 6/10 | 4 | 20/6 | 27 796 | 7 610 |
| Dérive | Fixe | 2/18 | 16 | 36/2 | 32 786 | 9 216 |
| Dérive | Adaptative | 10/18 | 8 | 36/10 | 49 790 | 13 692 |
| Dérive | Avec mémoire | 10/18 | 8 | 36/10 | 49 984 | 13 298 |

Aucun singleton erroné dans ces neuf cellules. **Certaines découvertes cibles
se perdent** par rapport au bras adaptatif local. En comparaison appariée, on
gagne sept validations et on en perd trois sur la série principale, trois
contre trois sur la série équilibrée et cinq contre cinq en dérive. La mémoire
privilégie d'abord la coupure 2. Si le défaut est dans les trois dernières
pièces, elle essaye ensuite 4. Les positions 2 et 3 restent alors confondues.
Un gain agrégé ne garantit donc pas la conservation de chaque solution cible.

Les huit pressostats antérieurs restent qualifiés et leurs journaux identiques
octet pour octet. Coût commun de cet historique disponible aux trois bras,
19 acquisitions, 25 797 pas et 6 980 vérifications. Si un déploiement devait
collecter cet historique **uniquement** pour le transfert sur la série
principale, il dépenserait 55/14 acquisitions par réussite, contre 36/10 pour
un bras local démarrant sans historique. L'avantage économique dépend donc
aussi de la disponibilité de journaux préalables.

Le comptage des pas et vérifications additionne sélection et projection.
Les contrôles réservés sont calculés dans les trois bras, hors budget
d'acquisition, puis soumis à la revue si un singleton existe. Construction
des tables, agrégation des crédits, rejeu, stockage et temps machine restent
hors de ces compteurs. Les deux permutations par cas rendent visible le rôle
des égalités. Les répétitions ne sont pas indépendantes. Les deux familles
sont synthétiques et partagent une structure ordinale choisie à l'avance.
On mesure un transfert de stratégie de partition sur cette structure, avec
des contrôles analytiques distincts issus du même état simulé. Ces essais
n'établissent ni une indépendance expérimentale en laboratoire, ni une
amélioration générale, ni un critère de promotion automatique.

## Contrat natif

1. L'hôte fournit à [TransferCredit::from_qualified](../../crates/this-inert-generator/src/descent/research/credit.rs)
   de 1 à 32 journaux adaptatifs sans crédit importé. Leurs objectifs et
   identités de source doivent être disjoints entre études. Tous les facteurs
   ont une qualification active. L'admission hors ligne rejoue les preuves.
   Seules les mesures actives couvertes par la revue et dont les dépendances
   subsistent contribuent au crédit. Les étiquettes de revue restent réservées.
2. Sur un journal cible adaptatif distinct, utiliser
   `journal.step_with_credit(&credit, acquire)`. La clé de comparaison du
   [protocole](TRANSFER_PROTOCOL.md) comprend le vocabulaire ordonné et la
   partition des prédictions indépendamment des noms de classe. L'hôte
   garantit le sens commun de cet ordre et l'identité des sources.
   Le coût natif devient `21 × coût initial + pénalité`, pénalité entière
   entre 0 et 20. Une préférence historique ne peut inverser une différence
   stricte du coût initial. Chaque option porte le nombre d'essais, le gain
   cumulé, les unités et la pénalité. Un échec de preuve reste un échec.
   L'oracle, la projection, les contraintes et la revue restent inchangés.
3. Revenir à `journal.step(acquire)` supprime immédiatement le départage sur
   les prochaines décisions. Les observations déjà achetées et les dépenses
   restent dans le journal. Une cible ayant utilisé le crédit ne peut
   devenir source, même après ce retour. Le crédit ne s'auto-entretient pas.
4. Le journal standard conserve le schéma 1 et `Journal::restore`. Dès la
   première sélection avec mémoire, le schéma 2 ajoute `transfer.sources`
   (empreintes SHA-256 des journaux sources ordonnés) et `transfer.steps`
   (indices des événements concernés). Archiver les sources avec la cible.
   À la reprise, reconstituer le crédit et utiliser
   `Journal::restore_with_credit(study, bytes, &credit)`. Le rejeu recalcule
   les choix et vérifie aussi le manifeste. La première et la dernière
   sauvegarde de chaque essai sont ainsi contrôlées. Aucun poids lu sur disque
   ne tient lieu de preuve. Ce banc utilise des octets en mémoire.
   L'[adaptateur OBrain](OBRAIN.md) accepte aussi le schéma 2 avec
   `resume_with_credit` et les sources authentifiées. Voir la
   [reprise après interruption](peer/README.md).
5. Le crédit emprunte des journaux immuables. Après révocation d'une source,
   reconstruire le crédit échoue et la reprise avec d'autres sources est
   refusée. L'hôte doit garantir l'authenticité et la fraîcheur des versions,
   y compris en présence de copies archivées. Il n'y a pas de diffusion de
   révocation entre processus. Un journal déjà ouvert peut poursuivre
   sans crédit. Changer de donneurs demande une nouvelle étude.

## Reproduire

Depuis ce dossier, avec les dépendances verrouillées disponibles localement.

```sh
cargo run --offline --locked --example transfer_credit > /tmp/transfer.jsonl
cmp transfer-results.jsonl /tmp/transfer.jsonl
cargo run --offline --locked --bin this-meta-rhizome > /tmp/legacy.jsonl
cmp results.jsonl /tmp/legacy.jsonl
cd ../..
cargo test --locked --offline -p this-inert-generator --features composition,harness --lib descent::research
cargo test --locked --offline -p this-inert-generator --features composition,harness --test research
```

Dans chaque ligne JSON, `traces` suit l'ordre des positions puis des
permutations du protocole. Chaque essai contient ses acquisitions puis le
verdict. Une acquisition donne la coupure, les méthodes, les nombres
d'hypothèses avant et après. Les fractions restent exactes sous forme de
deux entiers. Les traces résument le rejeu, sans les certificats complets.

Pour des données issues du moniteur, passer par
[`Monitor::transfer_credit`](../live-observations/COMPOSED.md). Une revue de
groupe détachée est refusée car son empreinte seule ne permet pas de vérifier
le partage de ses reçus entre plusieurs études.
