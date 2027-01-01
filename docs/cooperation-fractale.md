# Coopération des compositions finies

Étude préalable sur la tête `e6719cd23ea434f1c5ac59e7a0287d9b97cb02ee`
de [#722](https://github.com/this-rs/this/pull/722). Les contrats de
[composition](composition-fractale.md), de vérification, d'incertitude et
de coût continuent de s'appliquer.

## De la frontière à la décision globale

Une fractale expose une famille de sous-problèmes et une projection. Une
bouture propose une réalisation. Une lentille ajoute des relations ou des
observations à la même famille. Le modèle est fini. Pour le fragment f,
noter I_f ses parties privées, B_f la frontière partagée et R_f sa relation
complète de faisabilité. La frontière inclut les producteurs communs, les
arguments de relations traversantes et les dépendances lues par les ports.
Un port impose un type et un ordre de calcul. Toute restriction sur les
valeurs transmises doit figurer dans R_f.

Une solution x est dans la jointure naturelle des R_f. Les copies d'une
partie partagée doivent désigner le même domaine révisé et la même option,
après traduction des indices locaux. Il faut une seule réalisation par
partie. Une observation partagée est débitée une fois par option pénalisée.
Deux déclarations incompatibles sous la même identité invalident l'entrée.
Une dépendance conditionnelle peut être modélisée par une option inactive
de prix nul et des relations entre l'activation et ses utilisateurs.

À frontière fixée b, la fonction utile est
m_f(b) = min { coût sur I_f | (x_I,b) ∈ R_f }, avec +∞ si la fibre est vide.
Si les intérieurs sont indépendants à frontière donnée, minimiser sur b
la somme de ces fonctions et du coût des variables communes compté une
seule fois suffit. Figer séparément l'argument minimisant chaque m_f perd
des solutions. Les projections par paires peuvent même être toutes
réalisables et la jointure vide. Le solveur conserve les relations entières,
résout les composantes couplées et projette la réponse sur toutes les
réalisations fermes, y compris les plus chères.

Une variation d'échelle, d'option, de prix ou de producteur, le retrait ou
l'ajout d'un tuple, une modification d'observation ou de lecture amont
rouvrent le composant touché et ses consommateurs. À entrée égale, seuls
les optimums certifiés sont réutilisables. Les hypothèses de travail sont
éphémères. Les preuves et les vues locales précédentes restent vérifiables
sur leur version. Le reçu d'assemblage lie aussi l'ordre et le contenu de
tous les fragments, y compris les lectures qui ne changent pas le minimum.
La concurrence est celle des affectations, sans exécution parallèle ni
effet persistant.

## Diagnostic indépendant de la version de départ

Sur les 4 096 couvertures pondérées de huit variables (graines 200000 à
204095), 49 plans restent sous-optimaux à un million d'unités, sans
épuisement du crédit. Écart cumulé de 146. Pour une couverture X et un
minimum Y, les retraits D = X ∖ Y doivent être indépendants, sinon une
arête perd ses deux extrémités. Chaque retrait i impose Cᵢ = voisins(i) ∖ X.
Les poids étant strictement positifs, Y ∖ X est exactement l'union des Cᵢ
pour i dans D. Ajouter J à des retraits déjà acceptés I coûte en plus
le prix de (⋃ⱼ∈J Cⱼ) ∖ (⋃ᵢ∈I Cᵢ), moins les économies sur J ∖ I, sous
réserve que les retraits soient compatibles.

L'énumération des masques explique pourquoi élargir le rayon ne suffit pas.
Sur les 49 écarts, 43 impliquent plusieurs supports de compensation
distincts pour le minimum le plus proche. Dans 30 cas, prendre toutes les
économies couvertes par le support du minimum viole une contrainte.
L'union des compensations et le choix des offres compatibles sont deux
opérations différentes. Ces propriétés du diagnostic ne sont ni des seuils
de recherche ni des hypothèses sur les autres consommateurs.

## Généralisation envisagée et hypothèses réfutables

Partir d'un témoin complet x, proposer une alternative par partie et noter
gᵢ le prix de xᵢ moins celui de l'alternative, pénalités comprises. Une
substitution positive peut requérir des compensations de gain négatif.
Placer ensemble les offres dont les changements se recoupent, sans exiger
l'égalité des supports. Une union U a pour gain exact Σᵢ∈U gᵢ et ajouter
V ne rapporte que Σᵢ∈V∖U gᵢ. Une économie isolément déficitaire peut donc
participer à une amélioration. Le gain courant augmenté de toutes les
économies positives encore accessibles majore le gain des prolongements
de cette proposition. Il ne borne jamais les autres options du problème.
Un tuple interdit déjà fixé sur des choix irrévocables invalide tous les
prolongements qui les gardent. Les autres conflits peuvent être réparés.
Seul un témoin entièrement vérifié peut remplacer le précédent.

1. Le coût d'un même producteur et d'une même observation ne doit pas
   dépendre du nombre de fragments les référençant. Un conflit à trois
   doit rester visible après assemblage et changement d'échelle.
2. À budget égal, aucun plan du glouton de départ ne doit disparaître ou
   renchérir pendant la coopération. Contrôler chaque entrée, y compris
   les cas impossibles et les interruptions. Mesurer aussi les différences
   de bornes et de preuves entre les modes de descente.
3. La coopération devrait récupérer des écarts sur les 49 cas. Vérifier
   séparément les nouvelles graines, les relations non binaires et les
   deux consommateurs. Conserver les échecs et les coûts de coordination.
4. La descente exacte sans proposition et la coopération ont le même
   plafond global et le même budget de preuve. Une égalité avec l'oracle
   observée pendant un essai ne produit aucun certificat. Tout coût
   certifié différent de l'oracle, toute admission fausse, toute ancienne
   preuve admise sur une autre version réfute la méthode.
