# Le transfert conserve-t-il les acquis à budget égal ?

**Les deux pertes 3D de #737 disparaissent. Sur les 24 triplets rejoués, la protection
stricte égale le local à chaque budget. Elle coûte davantage de calcul.** Aucune promotion.

Le [protocole](PROTOCOL.md) sépare deux questions. Le premier essai protège le local
à six lectures pendant qu'on ajoute du budget. Le second protège **aussi** le local qui
reçoit ce supplément. On a ajouté ce second essai après avoir constaté les pertes du premier.
Le [contrat Rust](INTERFACE.md) explique la récurrence, les refus et les limites.

## Captures des producteurs

Les mêmes 24 triplets de #735 passent par six ordres, soit 144 plans par bras.
Les ordres sont dépendants. Les protocoles de mesure et les oracles restent ceux de
[la campagne d'origine](../README.md). Les six contrôles en fin de plan sont payés
séparément et restent hors sélection. Les colonnes par moteur comptent les classes
qualifiées. « Inédit » compte les prévisions justes sur les requêtes réservées d'origine.

| Bras | Brain | 3D | Game | Total | Inédit | Lectures avec contrôles | Refus de recherche | Pas | Vérifications |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Local 6 | 64 | 96 | 102 | 262 | 277 | 1 728 | 108 | 2 081 373 | 517 091 |
| Allocation 6 | 64 | 112 | 116 | 292 | 281 | 1 728 | 72 | 2 052 997 | 519 393 |
| Appris 6 | 64 | 108 | 120 | 292 | 281 | 1 728 | 73 | 2 052 688 | 520 446 |
| Réserve 6 | 64 | 96 | 102 | 262 | 277 | 1 728 | 108 | 8 835 131 | 3 170 843 |
| Local 7 | 80 | 133 | 129 | 342 | 304 | 1 872 | 126 | 2 249 884 | 571 491 |
| Réserve historique 7 | 80 | 127 | 133 | 340 | 304 | 1 872 | 131 | 6 836 569 | 2 131 897 |
| Réserve stricte 7 | 80 | 133 | 129 | 342 | 304 | 1 872 | 126 | 5 740 917 | 1 834 582 |
| Local 8 | 87 | 141 | 141 | 369 | 308 | 2 016 | 174 | 2 334 081 | 610 777 |
| Réserve historique 8 | 87 | 141 | 141 | 369 | 308 | 2 016 | 177 | 5 132 336 | 1 599 465 |
| Réserve stricte 8 | 87 | 141 | 141 | 369 | 308 | 2 016 | 174 | 4 556 626 | 1 460 180 |

Ajouter 108 refus de contrôle par bras. Aucune réponse contrôlable émise n'est erronée.
Les journaux donnent séparément abstentions, conflits, refus, usages et contrôles.
Les compteurs de pas et vérifications couvrent les certificats des achats.
La préparation des 18 tables, une par contrat et ordre, ajoute 13 448 achats virtuels,
22 751 844 pas, 5 564 986 vérifications et 2 689 200 partitions examinées.
Chaque table compte 13 275 cellules. Le coût horaire, les calculs des producteurs,
la calibration, la persistance et les opérations sur les masques sont hors compteurs.

### Ce que cachait le total

- À six, le bras protégé retrouve les deux classes 3D perdues aux cas 15 et 21 en
  rotation 1 directe. Il renonce aux 32 gains de l'ancien bras appris face au local.
- À sept, la réserve historique gagne quatre validations Game mais perd six 3D face
  au local à sept. La variante stricte n'en perd aucune face à ce local. Elle manque
  encore quatre validations Game de l'ancien bras appris à six.
- À huit, la variante stricte conserve chaque résultat des deux références à six
  sur ces producteurs. Face à l'appris à six, elle ajoute 23 Brain, 33 3D et 21 Game.
  Le local à huit atteint déjà les mêmes résultats. Le budget supplémentaire suffit
  à expliquer cette amélioration sur le banc. Aucun avantage propre du transfert établi.

Au cas 15, les trois premiers achats sont 3D à 800 nL, Game à 250 mm et Brain
à 40 euros, refusé. Parmi les 54 mondes compatibles, commencer par Game à 600 mm
coûte quatre lectures au pire pour protéger le local à six. Il en reste trois.
Le journal interdit cette action, choisit la 3D à 1 600 nL et garde la classe 3D.
Avec huit achats et la protection stricte, Game à 600 mm devient admissible à ce point.
Le même préfixe conduit alors à isoler puis vérifier les deux classes physiques.

## Domaine synthétique exhaustif

1 650 situations du [modèle fini](../boundary/PROTOCOL.md), sept nouveaux bras,
11 550 trajectoires supplémentaires. Chaque gain ciblé désigne un triplet
(état, ordre, facteur) où le bras appris à six isole une classe que le local à six
laissait ambiguë. Le dénominateur est 770. Ces hypothèses isolées restent à qualifier.

| Achats | Gains sous protection historique | Gains sous protection stricte | Classes isolées strictes | Pertes face au local du même budget |
|---|---:|---:|---:|---:|
| 6 | 0 | 0 | 2 862 | 0 |
| 7 | 522 | 358 | 3 732 | 0 |
| 8 | 770 | 710 | 4 332 | 0 |

La contrainte stricte à huit laisse 60 gains Game hors de portée, tous dans
le scénario de refus temporaire. Cette panne était absente des captures réelles.
Le contrôle indépendant reconstitue les observations et les classes restantes,
apparie les décisions à préfixe égal et vérifie que les 30 optimums annoncés
par le calcul natif sont atteints. Un oracle de test par intervalles recalcule les
30 maxima à partir des trajectoires des références et des profils de refus.
Il partage le modèle et les données, sans importer la table Rust. Les preuves de
composition elles-mêmes restent contrôlées par le rejeu du journal natif.

## Reproduction

Sur Linux avec Rust stable et Python 3.9+, utiliser les dépendances épinglées
du dépôt et un dossier neuf depuis `experiments/meta-rhizome`.

```bash
export CARGO_PROFILE_DEV_DEBUG=0
out="$PWD/target/replay-viability"
bash allocation/check.sh "$out"
bash allocation/boundary/check.sh "$out"
bash allocation/viability/check.sh "$out"
```

Le dernier script conserve les assertions de débogage et optimise les deux crates
locales pour l'énumération. Il exige l'identité des empreintes [RECEIPTS](RECEIPTS),
y compris la préparation et la reprise. Le détail des paires et coûts figure dans
`viability-producers.json`, les 1 650 groupes dans `protected.jsonl`, les bornes par
ordre dans `reserved/preparation.json` et les preuves natives dans les fichiers de
`reserved/`. Le pilote interrompt le processus par SIGKILL après trois achats du cas
15 en rotation 1 directe. Un nouveau processus rétablit le crédit et la réserve stricte
à huit, reprend les cinq achats restants et conserve les deux révisions OBrain.

Avec `THIS_HOLDOUT_DRIVERS` pointant sur les trois exécutables épinglés de #735,
le dernier script exige aussi l'identité des journaux des vingt témoins directs
et des empreintes [LIVE](LIVE). Cette passe facultative appelle les producteurs
après chaque choix, soit 264 lectures avec contrôles. La CI travaille sur captures.
Aucun nouveau cas indépendant, aucune mesure de fréquence réelle des pannes.

## Reçus du rejeu local

Les deux séries de vingt témoins directs (dont une après correction de l'adaptateur
OBRain) produisent les mêmes journaux et le même bilan. Elles portent sur les mêmes
quatre paires cas-ordre. Le premier essai d'archivage a refusé la clé reserve avant
écriture. La correction accepte uniquement la version 1 déclarée, impose le préfixe
continu et maintient le rejet des champs inconnus.

Le reçu du cas 15 porte les sondes [3, 4, 5] avant interruption et [7, 6, 9, 8, 10]
après reprise. Le journal de 63 280 octets se termine avec zéro unité restante.
Son empreinte SHA-256 est `e9893f7c8d688441ddba4b612bf430e00254a742dce12b2ca8b4474ce668140e`.
