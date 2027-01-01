# Le gain résiste-t-il à un changement d'ordre ?

**La répartition améliore le bilan sur ce banc. Le transfert déplace
des validations entre moteurs.** Avec six ordres du même catalogue, deux
plans perdent une classe 3D pourtant trouvée par l'adaptatif local. Le critère
de non-régression appariée de #735 ne se généralise donc pas à ces ordres.
Aucune promotion.

Cette contre-épreuve conserve la politique de #735, y compris les coûts,
la calibration sur #734 et les contrôles réservés. Elle vient après le test
primaire. Elle ne fournit aucun nouveau cas indépendant. Aucun changement de
règle du solveur. Les trois bras passent par le même
[Journal](../../../../crates/this-inert-generator/src/descent/research.rs).

## Expérience directe

Au cas 15, Brain ne livre pas de lecture du budget de remise en état d'une
machine à écrire. Même si la phrase indique un montant, le refus est débité
et les cinq classes restent ouvertes. Sur le textile préhumecté, This-3D
mesure 5 866 nL supplémentaires. Le radeau 2 de Game atteint un débattement
de 831 mm sur 171 pas. Les grandeurs sont contrôlées **après** les six achats.
Elles ne font pas partie des entrées de sélection.

Les seuils sont inclusifs. B40 teste 40 euros, D800 teste 800 nL et G600
teste 600 mm. Les deux ordres suivants gardent les seuils croissants.
La rotation modifie l'ordre des propositions en cas d'égalité.

| Cas 15 | Politique | Six achats successifs | Classes contrôlées |
|---|---|---|---|
| Brain, 3D, Game | Locale | B40 D800 G250 B80 D1600 D3200 | 3D |
| Brain, 3D, Game | Allocation | B40 D800 G250 D1600 D3200 G600 | 3D |
| Brain, 3D, Game | Complète | B40 G600 G1200 D800 D1600 D3200 | 3D et Game |
| 3D, Game, Brain | Locale | D800 G250 B40 B80 D1600 D3200 | 3D |
| 3D, Game, Brain | Allocation | D800 G250 B40 D1600 D3200 G600 | 3D |
| 3D, Game, Brain | Complète | D800 G250 B40 G600 G1200 D1600 | Game |

Dans le premier ordre, après le refus, les quatre meilleures coupures
partagent les cinq modèles en deux et trois. Le journal complet indique
un coût de sélection de 14 376 pour G600, 14 377 pour G250 et 14 387 pour
D800 et D1600, hors opérateurs identiques. Les historiques externes de
G600 et G250 fournissent respectivement six et cinq essais compatibles.
Ces coûts départagent les options. Chaque achat coûte une lecture.
G600 répond oui puis G1200 non, ce qui fixe la classe [600, 1 200[ mm.

Dans le second ordre le même crédit favorise Game après deux achats
déjà effectués avant B40. Il manque D3200 pour départager les classes
3 et 4. Le contrôle 5 866 nL arrive trop tard pour réparer l'abstention.
Le cas 6 dans l'ordre initial fournit une autre perte, face à la seule
allocation. Le radeau 3 atteint 200 mm et le textile sec absorbe 3 442 nL.

## Mesures sur les producteurs

[Protocole complémentaire](ORDERS.md) et [paires exactes](orders-summary.json).
Chaque ligne regroupe les trois moteurs. Les 24 triplets restent liés d'un
ordre à l'autre. Chaque plan paie six achats et six contrôles, y compris
les refus. Les pertes sont des classes redevenues ambiguës. Aucune
prévision contrôlable émise n'est erronée.

| Ordres par triplet | Plans par bras | Lectures par bras | Locale | Allocation | Complète | Gains et pertes de la complète face au local |
|---|---:|---:|---:|---:|---:|---:|
| Deux de #735 | 48 | 576 | 88 | 98 | 99 | +11 et 0 |
| Quatre complémentaires | 96 | 1 152 | 174 | 194 | 193 | +21 et −2 |
| Ensemble | 144 | 1 728 | 262 | 292 | 292 | +32 et −2 |

| Six ordres | Achats Brain / 3D / Game | Refus avec contrôles | Classes Brain / 3D / Game | Inédit Brain / 3D / Game | Pas / vérifications |
|---|---|---:|---|---|---|
| Locale | 288 / 289 / 287 | 216 | 64 / 96 / 102 | 70 / 98 / 109 | 2 081 373 / 517 091 |
| Allocation | 252 / 307 / 305 | 180 | 64 / 112 / 116 | 70 / 102 / 109 | 2 052 997 / 519 393 |
| Complète | 253 / 303 / 308 | 181 | 64 / 108 / 120 | 70 / 102 / 109 | 2 052 688 / 520 446 |

Les compteurs de calcul couvrent les certificats de sélection et de
projection. Les frais de calibration, d'acquisition et de persistance sont
hors compteurs. Les deux pertes face au local touchent les cas 15 et 21
avec la 3D en tête et les coupures croissantes. Face à l'allocation seule,
le transfert gagne quatre validations Game et en perd quatre en 3D.
Il n'ajoute aucune réussite sur les requêtes inédites.

Les 432 trajectoires utilisent les paquets des instruments. Le mode connecté
répète les neuf trajectoires témoins en appelant les producteurs après chaque
choix, soit 108 lectures supplémentaires. Les neuf journaux identiques
confirment le mécanisme sur ces cas. Les limites des références, dont le
spectre de houle partagé, restent celles du [banc initial](../README.md).

## Domaine fini et frontière du résultat

[Protocole](PROTOCOL.md) et [décompte des singletons](finite-summary.json).
Cette énumération utilise des réponses synthétiques cohérentes. Un singleton
désigne une seule hypothèse restante. Il n'a pas reçu de contrôle externe.

| Disponibilité de Brain | États avec ordres | Locale Brain / 3D / Game | Allocation | Complète | Pertes de la complète face au local |
|---|---:|---|---|---|---|
| Totale | 750 | 530 / 530 / 530 | 530 / 530 / 530 | 530 / 530 / 530 | 0 |
| Refus durable | 150 | 0 / 102 / 102 | 0 / 138 / 138 | 0 / 126 / 150 | 8 en 3D |
| Premier achat refusé | 750 | 378 / 345 / 345 | 0 / 690 / 690 | 0 / 630 / 750 | 378 dans Brain |

**Pourquoi les plans sans refus coïncident.** Pour ces cinq classes,
les meilleurs coûts locaux avant opérateurs sont 551 pour deux survivants,
653 pour cinq, 722 pour trois. Une division 1 + 4 coûte 869 et une sonde
sans séparation 1 101. Les deux opérateurs ajoutent au plus 40. On traite
donc toute paire avant de créer une autre paire. Les tailles atteignables
sont 5, 3, 2 et 1.

Attribuons à ces tailles les bornes inférieures de travail 2, 1, 1 et 0.
La somme initiale vaut six. Un achat la réduit d'au plus un. Elle reste
donc au moins égale au budget restant. Or la condition de couverture
exige que la somme des tailles moins un par facteur soit au plus égale
à ce budget. Cette dernière somme est strictement supérieure à la borne
tant qu'il reste un facteur de taille 5 ou 3. Il ne reste alors au plus
qu'une paire et une seule coupure utile. Avant cela, sans refus, le
[coût appris](../../../../crates/this-inert-generator/src/descent/research/policy.rs)
est simplement 22 fois le coût local plus 21. Les ex æquo restent possibles.
Le vérificateur contrôle donc aussi le départage effectif sur les 750 plans.
Il y a 162 plans avec trois singletons, 516 avec deux et 72 avec un seul.

**Un refus temporaire change la conclusion.** Avec les classes (0, 0, 2)
dans l'ordre initial, le local paie B40 refusé, D800, D400, G250, B80 et
B20. Les deux dernières lectures isolent la classe 0. Le bras complet paie
B40 refusé, G600, D800, D400, G250 puis B80. Brain reste entre 0, 1 et 2.
La calibration comportait quatre contextes de refus répétés et aucune
récupération. On ne peut pas en déduire qu'une reprise est impossible.
Cette intervention est un test de robustesse, sans estimation de prévalence.

## Reproduire

Depuis `experiments/meta-rhizome`, sur Linux avec Rust stable et Python 3.9+,
choisir un dossier neuf. La [procédure complète](../README.md) peut aussi
fournir le dossier d'apprentissage et les trois exécutables.

```bash
export CARGO_PROFILE_DEV_DEBUG=0
cargo run --locked --features obrain --example peer_campaign -- allocation-fit /tmp/limites
bash allocation/boundary/check.sh /tmp/limites
```

Pour inclure les appels aux producteurs, définir `THIS_HOLDOUT_DRIVERS`
avant la deuxième commande. Les sous-dossiers de résultats doivent être neufs.
La CI rejoue les captures et conserve les journaux. Le mode connecté reste
facultatif. Le contrôle indépendant reconstruit les ensembles survivants
et vérifie que deux préfixes identiques conduisent au même achat pour une
politique et un ordre donnés, quel que soit le scénario. La comparaison
des deux bilans lie les empreintes des fichiers JSONL. Les journaux natifs
restent la source des preuves de sélection.
