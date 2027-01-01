# Composition de fractales dans le solveur natif

## Étude préalable et périmètre

Base vérifiée par ascendance Git sur `this-rs/this` à `74b720c66b5cedbaf7e807f7620f8a2e57b7e667`, arbre `389683e3a0ca04a4ccb17433263f9a1cc060aabf`.

| PR | État à la prise de base | Contrat retenu |
| --- | --- | --- |
| [679](https://github.com/this-rs/this/pull/679) | fusionnée `0b4055e74e9425b2e986f4c369c59912f26b5b73` | `descent::Question`, budget de recherche partagé, borne et rejeu |
| [688](https://github.com/this-rs/this/pull/688) | fusionnée `f9bd9358a78941d916333aa0c724cb5052ee173b` | compositions typées, `UsageDesc`, contrôle du câblage |
| [694](https://github.com/this-rs/this/pull/694) | fusionnée `e1047bb23729f5f07df70eda72d875574cd17963` | ordre itératif, partage et invalidation transitive |
| [693](https://github.com/this-rs/this/pull/693) | fusionnée `93c52531c40700233186803324605e28afb66715` | calibration expérimentale séparée de la preuve |
| [697](https://github.com/this-rs/this/pull/697) | fusionnée `74b720c66b5cedbaf7e807f7620f8a2e57b7e667` | partitions observables, pire résidu et coût |
| [720](https://github.com/this-rs/this/pull/720) | ouverte, tête `67982464b6c76b0119fee2dc50c426563b41650c` | diagnostic fini, preuve manquante explicite, aucune dépendance à cette branche |

Les quatre témoins fusionnés dans `experiments/` sont des exécutables isolés.
Leur contrat inspire les tests. Les API partagées sont dans `this-inert-generator`
et `this-descriptor`. Surfaces réservées après lecture des diffs ouverts
de Brain et de la consolidation (#709, #713, #714, #719), voix (#711, #720)
et matière (#680, Maxwell #681) — aucun changement à leurs fichiers, à
`ci.yml`, aux dépôts clients ou aux branches d'intégration. Extension opt-in
du solveur, tests et banc propres. Aucune action, écriture OBrain, exécution
d'outil ou publication d'un état de production.

## Objet mathématique

Une instance versionnée fixe un ensemble fini de sous-problèmes obligatoires.
Une fractale i expose (identité, révision, échelle, ports entrants typés, type
de sortie, domaine fini Dᵢ de boutures, relations incidentes). Chaque bouture
désigne un outil, une valeur sémantique et un coût entier positif ou nul.
Une lentille apporte une relation finie ou une observation identifiée et révisée.
Une précondition « a requiert l'une de B » se traduit en exclusions de a avec
chaque autre valeur du port. Une relation interdit un tuple partiel de rangs,
de toute arité dans les bornes du modèle. La frontière d'un ensemble est
l'ensemble des variables incidentes à une relation traversante ou à un port
externe. L'échelle décrit le niveau de la décision, elle ne dispense d'aucune
relation. Une sortie partagée a un seul producteur et un seul coût.

La concurrence maintient des options mutuellement exclusives pour une même
variable. La coopération satisfait une relation par des choix de plusieurs
variables. La composition transmet les sorties dans un DAG vérifié. Le
parallélisme d'exécution est indépendant et hors de ce premier contrat pur.
Un cycle du câblage exigeant une sortie avant son calcul est rejeté. Une
boucle logique de contraintes reste autorisée.

Soit S l'ensemble des choix x dans le produit des Dᵢ qui ne contiennent aucun
tuple interdit et respectent les exclusions des observations fermes. Pour
chaque mesure empirique, une pénalité peut modifier le rang d'un choix,
jamais S. L'objectif est la somme des coûts et pénalités, sur S. La question
épistémique est distincte. Pour la projection π vers la valeur de sortie
demandée, il faut S non vide et |π(S)| = 1. Une preuve par réfutation de
la négation, vérifiée dans la théorie ferme, suffit. Deux réalisations d'un
même résultat ne justifient aucun sondage. Si plusieurs valeurs survivent,
choisir une partition des valeurs possibles qui minimise le plus grand
résidu, puis les collisions et le coût. À défaut de partition informative
ou de preuve suffisante garder l'incertitude. Aucune induction de loi physique
ou de capacité générale ne découle d'une observation.

## Recomposition, borne et arrêt

Pour deux sous-ensembles disjoints sans contrainte traversante et à interfaces
de types fixes, S est un produit cartésien et le minimum additif est la somme
des minima. Sinon éliminer une partie exige de conserver toutes les affectations
de frontière réalisables et leurs coûts conditionnels, ou de résoudre ensemble
toute la composante reliée par ces contraintes. On choisit ce second procédé.
Contre-exemple minimal, interdire (1,1,1) dans trois domaines binaires laisse
toutes les projections par paires complètes. De même, la parité de deux bits
ne se lit dans aucun des deux isolément.

Par composante, un rang par option, exactement un rang par variable, exclusions
entières dans `Question::choose_but` (même moteur avec comptage des refus).
Si Mᵢ est le maximum des coûts ajustés du domaine, maximiser Σ(Mᵢ−cᵢ)
équivaut à minimiser Σcᵢ. Une borne supérieure U du solveur donne la borne
inférieure max(0,ΣMᵢ−U). Une solution relue donne une borne supérieure sur
le minimum. Une borne admissible peut être lâche. Le moteur améliore un
témoin par contraintes de somme et apprentissage de clauses. Aucun top-k,
aucun seuil de popularité. Le pire cas reste exponentiel.

Un plafond global de travail se répartit entre optimisation et certification,
refus et recherches de preuve inclus. Contrôles de rejeu et construction ont
des bornes distinctes, comme dans la descente native. À épuisement garder
séparés témoin, intervalle, preuve de projection et absence de conclusion.
Une impossibilité exige une réfutation vérifiée. Le témoin est relu sur les
relations d'origine. Une seconde traduction via `resolve::graph` et `Theory`
interroge la projection sur tout S, aucune décision proposée n'y est affirmée.

Une révision relit le contenu exact des composants, observations, domaines,
arêtes et dépendances amont, y compris les ajouts. Seul un optimum vérifié
inchangé est réutilisable. La preuve globale est reconstruite et liée à
l'instantané complet. Les reçus précédents restent aux appelants. Ce modèle
ne propose aucun acquittement. Pour une future persistance, une comparaison
atomique de l'identité, de la tête et du readset complet (absences comprises)
avec écriture conditionnelle serait nécessaire. Le CAS par clé de
`this-harness/src/durable.rs` ne suffit pas pour plusieurs clés indépendantes.

## Hypothèses falsifiables avant implémentation

1. Sur les petites familles énumérées indépendamment, aucune fausse admission
   ni impossibilité infondée. Toute borne encadre l'optimum et tout optimum
   annoncé lui est égal. Un contre-exemple invalide l'hypothèse.
2. Un coût local défavorable ne supprime pas l'unique solution. Une contrainte
   ternaire change le résultat même avec projections binaires identiques.
3. Changer les poids empiriques peut inverser le plan préféré sans changer les
   valeurs démontrées. Une observation ferme discriminante peut les réduire.
4. Le résultat après révision concorde avec un calcul à froid. Un voisin
   indépendant reste réutilisable. Une ancienne preuve ne valide pas la nouvelle
   version, y compris après changement de contenu à révision constante.
5. Le gain éventuel en optima trouvés sur les cas couplés est à mesurer face
   au glouton et à `descend` à plafonds égaux. Mesurer aussi cas indépendants,
   coût de la preuve, explorations, latence, mémoire et croissance. Aucun
   seuil de vitesse supposé. Tester le transfert sur dialogue contrôlé et
   géométrie d'une scène synthétique en ne changeant que les entrées.

## Assemblage de plusieurs fragments

Pour les frontières partagées, les compensations partielles, les politiques
de descente et la preuve arithmétique de coût, voir
[Coopération des compositions finies](cooperation-fractale.md).

## Interface livrée

Activer la feature `composition` de `this-inert-generator`. Le module
`descent::composition` est indépendant de Brain, de This-3D et du harnais.
Le banc [fractal-transfer](../experiments/fractal-transfer/README.md) montre
deux hôtes en Rust. Un client de jeu peut également décrire des décisions de
scène sans rendre d'image dans le solveur.

```rust
use this_inert_generator::descent::composition::{Problem, Report, Session};

fn propose(session: &mut Session, input: &Problem) -> Result<Report, String> {
    let report = session.solve(input, 2_000_000)?;
    if !report.verify(input, 4_000_000) {
        return Err("rejeu insuffisant ou reçu invalide".into());
    }
    Ok(report)
}
```

* `Problem` fixe le catalogue entier et sa révision. Chaque `Pick` est un
  couple d'indices locaux à cet instantané. Une entrée de `forbidden`
  exclut une conjonction. Une `Observation` rejette au contraire chaque
  option listée séparément. `Standing::Assumed(w)` facture w à chacune de ces
  options si elle est choisie. Seul l'hôte peut fournir une prémisse ferme.
* Les contraintes de valeur entre producteurs et consommateurs doivent être
  déclarées. Un port vérifie le type nominal et l'unité fournis par l'hôte.
  Il n'infère aucune sémantique du nom d'outil. Un type commun par domaine,
  une sortie `value` par producteur, tous les sous-problèmes obligatoires.
  `Plan::order` permet de recâbler les paramètres `part_N` des usages suivants
  au producteur d'indice N. L'hôte doit encore vérifier outils et permissions.
* `Session::solve` conserve le dernier cache local par identité de problème.
  Les versions historiques appartiennent aux `Report` conservés par l'appelant.
  `snapshot()` restitue l'entrée, `proof()` l'Answer native en lecture seule,
  `evidence()` son rendu JSON. Les noms `partI=J` indexent les alternatives,
  `obsKrR` l'observation K de révision R, `answer=N` la N-ième valeur cible
  distincte en ordre lexicographique. Le JSON seul ne valide aucun effet.
* `Conclusion::Certain` porte sur le contrat déclaré, indépendamment du prix.
  `Ambiguous` contient les valeurs possibles et éventuellement l'identité
  d'une sonde discriminante. Ses partitions sont fournies par l'hôte pour
  la cible. Une mesure réelle peut rentrer à la révision suivante comme
  hypothèse pondérée. `Unknown` garde l'entrée et les éventuelles preuves
  partielles. `Impossible` exige le contrôle de la réfutation globale.
* Un `Plan` est un témoin relu, même si sa projection reste ouverte. Le prix
  du plan et `lower_bound` encadrent le minimum. `verify` exige le même
  instantané et rejoue la preuve logique à son budget initial. Un rejeu à
  froid peut nécessiter plus de crédit pour retrouver une borne obtenue sur
  plusieurs appels. Le vérificateur contrôle alors la faisabilité du témoin,
  son câblage, son prix et sa borne avec le complément disponible. Les durées
  et compteurs de travail restent des mesures locales.

### Proposition gloutonne et correction exacte

`Problem::greedy(pas)` renvoie un `Greedy` avec une affectation relue et son
coût ou deux valeurs absentes. Une abstention laisse la faisabilité ouverte.
Le champ `exhausted` signale un débit refusé, y compris si un témoin complet
était déjà disponible. Aucun certificat ni effet ne résulte de cet appel.

Le glouton adapte son travail à la structure et à la borne de coût.
Sans observation, lorsque les tuples sont disjoints en variables, la somme
des minima se corrige directement. Pour chaque tuple violé, changer une
seule partie au coût additionnel minimal suffit. Ce changement ne touche
aucun autre tuple. Si toutes ses parties ont un domaine singleton, le
glouton s'abstient. Ce chemin relit aussi le plan sur les relations sources.

Dans le cas général, le premier passage prend le choix le moins cher dans l'ordre des parties
et refuse les tuples à leur dernier argument. Il garde cette référence sur
chaque composante indépendante avant de traiter en priorité les impasses.
Si le budget permet ce premier passage complet et si le préfixe réussit,
la combinaison finale ne peut coûter davantage. Un budget insuffisant pour
ce passage peut laisser le glouton sans témoin. Une composante dont le prix
atteint déjà la somme des minima après exclusions unitaires est terminée.

Chaque domaine tient dans un masque. Un tuple dont tous les littéraux sauf
un sont forcés interdit la dernière option. Quand un domaine devient
singleton, seuls les tuples contenant l'option forcée peuvent imposer une
nouvelle exclusion ou créer un conflit. Un index de ces occurrences, créé
à la première utilisation, évite un balayage global à chaque propagation.
La compilation emprunte les tuples de l'instantané. Les rangs conservent
l'ordre lexicographique des contraintes, y compris à égalité de coûts.

Pour estimer le coût restant, prendre la somme des minima des domaines.
Si ces choix violent un tuple, au moins une partie encore libre devra
changer. Le moindre écart entre les deux meilleurs prix de ces parties
minore le surcoût. On ne cumule les écarts que sur des ensembles de parties
libres disjoints. Une même déviation pourrait sinon réparer deux tuples.
Les déviations proposées ensemble doivent satisfaire toutes les contraintes.
Avec une seule valeur mentionnée par partie, changer une valeur mentionnée
ne peut activer un nouveau tuple. On peut alors limiter la seconde lecture
aux chevauchements encore ouverts. Si le minorant partiel atteint le prix
du témoin, les coûts restants, tous positifs ou nuls, ne permettent plus
d'amélioration stricte sur cet essai.

En cas d'échec, choisir une partie impliquée dans les violations, en
privilégiant un petit domaine puis un grand écart et un grand nombre de
relations. Propager chaque option, garder tout meilleur témoin complet
et poursuivre une seule voie selon le coût estimé puis la liberté restante.
Après un examen complet des options de la première partie choisie, leurs
sous-ensembles couvrent toutes les réalisations. Le minimum des minorants
des options survivantes est un minorant global de la composante. Une
interruption au milieu de ce calcul ne permet pas de le relever. Quand
le prix du témoin atteint le minorant, tout essai supplémentaire est inutile.

Une seconde passe peut tester une fois chaque valeur restante dans chaque
essai par propagation. Elle réutilise les domaines de départ. Si chaque
partie possède une option absente de tous les tuples interdits, ce sondage
est superflu. Après propagation, fixer une option survivante ne peut à lui
seul compléter un tuple interdit. Il suffit alors de donner aux autres
parties libres leurs options absentes. Aucune valeur ne serait éliminée.

Quand le prix peut encore baisser, un balayage essaie des substitutions
strictement moins chères. Si l'une d'elles viole un tuple, tout deuxième
changement capable de réparer le plan doit modifier une autre partie de
ce tuple. Il suffit donc d'y chercher le partenaire. On vérifie les tuples
incidents aux deux nouvelles options, de toute arité, avant de changer
ensemble les deux choix. Une interruption conserve le dernier témoin
complet. Dans le glouton autonome, les échanges attendent que toutes les
composantes aient eu accès à leur budget d'anticipation. Les compteurs
`trials`, `probes` et `repairs` indiquent respectivement les options essayées,
les composantes passées au sondage renforcé et les améliorations engagées.

#### Quand élargir un échange

Un balayage complet sans progrès écarte toute amélioration à distance un
ou deux. En effet, au moins une des parties d'un tel échange doit devenir
strictement moins chère. Soit cette substitution seule est légale, soit
son premier tuple bloquant contient nécessairement la seconde partie.
Le balayage essaie tous les partenaires susceptibles d'améliorer le coût
sur ce tuple. La conclusion ne vaut ni après une interruption ni si le
témoin a changé pendant le balayage.

Si le premier balayage a modifié le témoin, un second peut donc libérer
un choix déjà visité. Si ce second balayage progresse encore, on s'arrête.
L'élargissement exige un balayage stable, au moins trois parties, un écart
au minorant et du budget. Toutes les composantes passent d'abord par les
petits échanges dans le glouton autonome.

Pour chaque partie modifiable i, fixer son alternative la moins chère et
noter gᵢ le prix actuel moins celui de cette alternative, pénalités incluses.
Pour chaque gᵢ strictement positif, construire un ensemble Cᵢ de compensations.
Parcourir les tuples que la substitution violerait. S'il n'y a pas déjà de
compensation sur un tel tuple, choisir le partenaire modifiable de plus
grand gain, même si ce gain est négatif. Abandonner l'offre en l'absence
de partenaire possible.

Regrouper les offres par ensembles Cᵢ identiques. Pour chaque groupe,
l'union U de ses parties et de ses compensations compte chaque changement
une seule fois. Le gain de cette proposition précise vaut ∑ᵢ∈U gᵢ. Si
|U| > 2 et que le gain est strictement positif, contrôler le plan virtuel
sur les tuples incidents à toutes les nouvelles options. Toute nouvelle
violation doit toucher au moins une de ces options. Les compatibilités
par paires ne suffisent donc jamais à accepter le plan. Conserver le
premier échange valide en une fois. Si une autre offre a désormais toutes
ses compensations dans U, vérifier séparément sa substitution seule. Cette
inclusion ne suffit pas à la valider, car U peut activer un nouveau tuple.
Chaque retrait ainsi libéré est vérifié une fois. Au refus ou à l'épuisement
du budget, le dernier témoin validé reste intact. Le glouton relit le résultat sur le problème source.

Le compteur `wide_trials` compte les propositions larges arrivées à ce
contrôle, y compris les refus et interruptions. `widest` donne la plus
grande largeur acceptée, zéro sans amélioration. Une seule offre par partie,
un masque de 256 bits par offre et un tri remplacent l'énumération des
sous-ensembles. Chaque lecture de tuple pour construire ou contrôler une
offre est débitée à son arité. Les mêmes tuples peuvent être relus.

#### Contre-exemples et critères de réfutation

Sur les huit sommets pondérés, l'énumération des 256 masques depuis le
plan de `abc1e6123e13073578e88f75a854cb8c0f107dcb` ne trouve qu'un seul
plan strictement meilleur dans chacun des trois cas manqués. Les indices
commencent à zéro.

| Graine | Coût avant → optimum | Distance minimale | Changement |
| --- | --- | --- | --- |
| 70002 | 26 → 24 | 1 | Retirer 0, devenu superflu après un échange. |
| 70011 | 40 → 39 | 4 | Retirer 2 et 7 économise 20. Ajouter 0 et 4 coûte 19 au total. |
| 70244 | 29 → 28 | 3 | Retirer 6 économise 13. Ajouter 0 et 3 coûte 12. |

Ces observations motivent deux prédictions vérifiables. Au budget de
512 unités comme à 1 000 000, les 256 plans doivent atteindre le prix de
l'oracle. Sur des cas supplémentaires à budget égal, contrôler toute perte
de témoin, hausse de coût, perte de borne ou de conclusion et comparer la
médiane et le p95 par lot, avec les deux versions alternées. Une réussite
sur un échantillon ne constitue pas une garantie de latence.

Pour la couverture pondérée à six sommets, le préfixe choisit {2,4,5} pour
9. Changer 4 seul rend une arête invalide. L'échange de 4 contre 3 donne
{2,3,5} pour 8. Le contrôle énumère aussi les 720 permutations, inverse
des domaines et modifie les prix. Un autre test ajoute un troisième choix,
une exclusion ternaire et une observation pondérée.

Dans `Session::solve`, la proposition concurrence le remplissage initial
de la descente native. Les rangs sont contrôlés par la question avec ses
exclusions. Seul un meilleur témoin valide peut remplacer le départ.
L'estimation n'est transmise ni au calcul de la borne certifiée ni à la
théorie. Cette politique reste incomplète. Elle peut manquer une autre
alternative par partie, des compensations partiellement communes, un
sous-groupe valide ou une suite d'échanges.

### Bornes de cette version

Par appel de plafond B, au plus ⌊B/2⌋ unités pour les plans réunis et le
solde pour `Theory`, avec la même répartition pour les crédits de contrôle.
La proposition gloutonne consomme au plus un huitième du budget des plans,
partagé entre composantes, échecs compris. Le reste est disponible pour
CDCL. `Work::greedy_steps` et `Work::search_steps` se somment. Une unité
gloutonne correspond à une option examinée ou un masque copié. L'évaluation
d'un tuple coûte son arité. Ces crédits bornent le travail algorithmique,
sans équivalence de durée entre un pas glouton et un pas CDCL.

Les plafonds secondaires natifs s'appliquent également. B = 0 n'effectue
aucune recherche. La validation, la traduction, l'indexation, le remplissage
initial natif et la relecture des affectations sont hors de ces compteurs.
Le mode strict abandonne le solveur interrompu et utilise la preuve native
RUP sans changement du mode incrémental usuel.

Le domaine comprend 1 à 256 parties, 1 à 32 variantes par partie, 2 048
variantes au total, 256 ports par partie, 8 192 tuples, 2 048 observations,
65 536 occurrences de choix dans les tuples et observations réunis, 256
sondes et 256 octets par libellé. Les limites s'appliquent avant la recherche.
Les chaînes et DAG sont itératifs à l'intérieur de ces bornes. Aucun temps
réel garanti, aucun apprentissage d'un catalogue et aucune écriture partagée.

## Qualification reproductible

Depuis la racine du dépôt, avec les fichiers de verrouillage générés ou
restaurés depuis le reçu du run correspondant.

```sh
cargo generate-lockfile
cargo generate-lockfile --manifest-path experiments/fractal-transfer/Cargo.toml
cargo test --locked -p this-inert-generator --lib --test descent
cargo test --locked -p this-inert-generator --features composition,harness --lib --test descent --test descent_tool --test resolve_harness --test guarded_repairs --test composition --test composition_oracle
cargo test --release --locked -p this-inert-generator --features composition --test composition_oracle -- --include-ignored --nocapture --test-threads=1
cargo test --locked --manifest-path experiments/fractal-transfer/Cargo.toml
```

L'oracle lit directement les produits finis de 256 graines à quatre plafonds.
Le banc ajoute 1 024 instances de même famille et 320 instances denses à
huit parties de trois options, avec 42 exclusions binaires et 56 ternaires.
Les lots denses `20000..20064` et `30000..30128` ont servi au développement.
Le lot `40000..40128` reprend la validation de la version précédente.
Un contrôle séparé ajoute 256 couvertures pondérées de huit sommets,
graines `70000..70256`, et vérifie le prix, les interruptions et l'absence de
sondage redondant. Des graphes bipartis testent la compensation partagée
avec une pénalité ou un conflit ternaire. Un test local impose des échanges
sur 5, 65 et 256 parties pour exercer les frontières de mots du masque.
La référence avant élargissement est le commit
`abc1e6123e13073578e88f75a854cb8c0f107dcb`. Les comparaisons entre versions
emploient un consommateur Rust identique, la même révision de l'oracle et
le même verrou Cargo. Après chauffe, les exécutions alternent dans les deux
ordres sur un cœur. Les temps sont mesurés autour des appels natifs seuls.
Une perte de témoin, un prix supérieur à budget égal ou un certificat
perdu se contrôlent par entrée. Le comparatif du dépôt entre méthodes
reste distinct de cette mesure entre révisions.
Le contrôle apparié compare le coût sur chaque entrée et vérifie aussi les
impossibilités. La comparaison chronométrée sépare les cas réalisables et
les impossibilités du lot de 1 024. Elle répète chaque taille structurée
21 fois. Le préfixe historique `greedy` et `descend` voient une relation à
son dernier argument. La descente peut revenir sur ses choix. Le premier
reste une référence non débitée. `greedy_plus` paie le préfixe et les essais
sur le même plafond de plan que la descente et la jointure. Seule la
jointure paie aussi la preuve de projection. Les lignes `repeat` excluent
l'amorçage du cache de la durée. Les explorations distinguent questions
locales, composantes, pas gloutons et pas CDCL. Un refus de la descente
n'expose pas le décompte de pas, signalé par un tiret. Le pic Linux `VmHWM`
inclut le processus, les données et le banc. Chaque ligne a son propre
processus. Une borne du solveur est comparée à l'optimum énuméré ou à la
formule constructive du banc, vérifiée par énumération à neuf variables.
Le contrôle de calibration déplace volontairement la fiabilité d'une source
synthétique sur quatre observations réservées, sans injecter leurs réponses.

Le workflow [fractal-composition.yml](../.github/workflows/fractal-composition.yml)
enregistre SHA, arbre, compilateur, fichiers de verrouillage et journaux.
La CI générale reste distincte. Comparer les arbres de la tête et du commit
de test GitHub avant de conclure à une validation commune.
