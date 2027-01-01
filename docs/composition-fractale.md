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

Un plafond global de pas CDCL se répartit entre optimisation et certification,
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
