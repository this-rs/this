# Conserver les distinctions avant transfert

Ce mode facultatif s'applique au crédit interdomaines calibré. L'appelant déclare le facteur
dont la disponibilité est incertaine. Il fournit un Study de référence qui doit correspondre
au contrat de calibration, avec l'ordre de présentation voulu. Les acquisitions restent
dans `Journal::step_observed`, la composition dans `Session::solve` et les contrôles
externes dans `Journal::review`.

```rust
let learned = TransferCredit::from_peer_domains(&donors)?.calibrated(&pairs, true)?;
let guarded = learned.with_matched_reserve(&reference, fallible_id, target.units)?;
let preparation = guarded.reserve_report();
let mut journal = Journal::new(target.clone())?;
while journal.step_observed(Some(&guarded), &mut observe)?.is_some() {}
let record = journal.checkpoint()?;
let restored = Journal::restore_with_credit(target, &record, &guarded)?;
```

`observe` reçoit le numéro de sonde choisi. Il renvoie le reçu du moniteur sous forme
de `Result<Sample, String>` où l'erreur contient la preuve du refus. Le journal débite ce refus,
retire la sonde et garde les hypothèses. Une qualification exige encore un contrôle indépendant.
Les journaux sans réserve conservent leur format. Une campagne protégée lie son premier achat
à la version et à l'empreinte du crédit protégé. Une reprise doit reconstruire le crédit et la
réserve. Une substitution, une modification du budget ou une tentative de retirer la réserve
en cours de plan échoue. Pour revenir à l'ancienne méthode, démarrer une autre étude en
conservant les journaux antérieurs.

## Deux obligations différentes

- Avec `with_matched_reserve`, le journal doit conserver les exclusions de l'adaptatif local
  au budget de référence **et** au budget effectif. Utiliser cette variante pour comparer
  des moteurs à coût de lecture égal. Elle refuse un autre plafond d'achats.
- Avec `with_reserve`, seule la référence initiale est protégée. Cette variante permet de
  mesurer la valeur d'une lecture supplémentaire vis-à-vis du même point de départ.
  Son résultat à sept peut perdre des validations face à un local qui dispose aussi de sept.

Les deux variantes gardent comme gains visés les couples monde-facteur que le bras calibré
isole au budget de référence et que le local laisse ambigus à ce budget. Une réussite locale
supplémentaire peut déjà en couvrir une partie. Compter séparément le gain face au local
à budget égal. Un total supérieur ne donne jamais droit à une promotion.

## Calcul natif

Un monde fixe une classe par facteur et un profil de disponibilité. Le produit couvre les
combinaisons possibles. Les deux politiques de référence sont exécutées sur les branches
de leurs propres prédictions par le journal natif, sans capteur réel. Leurs journaux temporaires
n'entrent jamais dans l'apprentissage. Une cellule U contient les mondes compatibles avec
les seules réponses payées et garde l'indice de la première sonde refusée. Les lectures
réussies sont constantes sur U. Dans le seul régime où plusieurs refus sont possibles,
toutes les autres sondes de ce facteur échouent aussi.

Pour chaque facteur f et modèle m, conserver le masque E(f,m) des mondes où la référence
locale exclut m. Une feuille est conforme si, pour chaque modèle encore possible à cette
feuille, U et E(f,m) sont disjoints. Cette condition englobe les distinctions partielles
et préserve les prédictions unanimes du catalogue.

Pour une feuille conforme, K(U) vaut zéro. Sinon, K(U) est le minimum sur les sondes
disponibles de 1 + max K(U_y) sur leurs branches non vides. Une obligation inaccessible
vaut l'infini. La marge de chaque action est le budget restant diminué de ce coût au pire,
achat inclus. Une marge négative écarte l'action. Pour chaque horizon et parmi les possibilités
viables, maximiser d'abord les gains visés, puis le total de classes isolées. Les effectifs
s'additionnent sur les branches disjointes, sans probabilité supposée.

La table se construit par récurrence sur les partitions strictes. Un achat qui ne sépare rien
ne peut améliorer une borne. En exécution, il reste possible pour compléter un protocole
à coût fixe si l'optimum reste accessible. Chaque alternative écartée produit une interdiction
unaire dans le problème de composition natif. Les méthodes, le crédit et le solveur départagent
les ex æquo restants. Aucun arbre de décisions externe ou gagnant sérialisé n'est importé.

## Preuves, coûts et refus

Dans le journal, suivre `Acquire.alternatives.pool[k].allocation.reserve` ou
`Refused.selection.alternatives.pool[k].allocation.reserve`. La position k dans le pool
après filtrage est distincte du numéro de sonde du Study.

| Champ | Sens |
|---|---|
| remaining, need, margin | Lectures disponibles, minimum au pire pour ce choix, différence |
| branches | Deux réponses dans l'ordre lexical du contrat puis refus. Une branche nulle est impossible. Un coût nul au sens JSON (null) indique une obligation inaccessible |
| score, optimum | Couples (gains récupérés, classes isolées) pour ce choix et au mieux. Un score absent indique une continuation infaisable |
| admissible | Viable et à l'optimum. Les autres options sont interdites dans la preuve de composition |

Le rapport de préparation détaille mondes, cellules, partitions visitées, achats virtuels, pas
et vérifications des références. Ce coût hors ligne est mutualisable par ordre et contrat.
Les pas et vérifications des achats réels couvrent les certificats de sélection et de projection.
Ils excluent le temps de préparation, le calcul des masques, la persistance et les producteurs.
Le budget d'acquisition ne mesure pas ce temps CPU.

La version 1 accepte un modèle fini de facteurs sans greffes, partitions binaires à prix un,
12 sondes, 320 mondes et 60 000 cellules maximum. Les réponses d'un seul facteur peuvent
manquer, soit au premier achat seulement, soit jusqu'au terme. Les autres répondent.
L'hôte doit garantir ce contrat et la sémantique des prédictions sur les nouveaux contextes.
Une observation incompatible est payée et conservée en échec. La prédiction et la revue
du facteur concerné sont suspendues. Les autres facteurs gardent leurs propres preuves.
Une révision ou un échec interdit de poursuivre le préfixe protégé. Une indisponibilité
réelle plus longue que prévu peut rester indétectable si on ne réinterroge pas le facteur.
La garantie suppose des mesures conformes et un plan mené à terme. Un plafond insuffisant,
une projection non certifiée ou une préparation hors limites doit rester une erreur explicite.
