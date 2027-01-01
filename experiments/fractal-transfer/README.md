# Transfert de la composition native

Depuis la racine de This, lancer `cargo test --manifest-path experiments/fractal-transfer/Cargo.toml`.
Ce workspace isolé importe les crates locales du solveur et de Brain. Il utilise
`this-3d-lattice` à la révision `07c073fc851797b4f25e66dcfb5f8c4d5fa072d2`.

* **Dialogue contrôlé.** `lab_turn` reçoit des énoncés, une implication, une
  préférence et deux objectifs. Le banc extrait le prédicat après « déterminer
  qui » et interroge chaque sujet du catalogue sur le même préfixe vérifié.
  Chaque prédicat laisse deux sujets. Leur combinaison désigne Aube, puis Brume
  après deux corrections. Les conclusions portent sur les déclarations du
  journal. Un verdict manquant bloque la construction du problème. Les
  variantes de formulation ont un coût et un référent, sans génération de texte.
* **Corde suspendue.** Pour trois accélérations et trois rayons, 8 000 pas
  de 1 ms de `Lattice::step` puis `Skin::follow` fournissent les dimensions
  du maillage arrondies au millimètre. Une vérification statique indépendante
  compare la somme des allongements à la flèche. Le rayon commun intervient
  dans la largeur et dans la position de la pointe. Une estimation bruitée
  influence le plan. À dépassement imposé de 12 mm au-delà de la longueur
  au repos, des largeurs imposées de 4, 8 et 12 mm déterminent respectivement
  10, 8 et 6 m/s² dans cette grille finie. Le test s'arrête au maillage,
  avant la rastérisation.

Dans `tests/transfer.rs`, chaque appel à `Session::solve` dispose de 30 millions de pas.
Les requêtes Brain et le calcul des maillages préparent les données en amont.
Aucun outil proposé par le plan n'est exécuté. Le journal reste en mémoire.

## Fragments et politiques de résolution

`tests/cooperative.rs` compare le problème complet et ses fragments avec
`Session::compose`. Pour obtenir les coûts, les projections et les compteurs
par politique, lancer depuis la racine du dépôt

```sh
cargo test --manifest-path experiments/fractal-transfer/Cargo.toml --test cooperative -- --nocapture --test-threads=1
```

* **Trois missions simultanées.** Les trois paires ont chacune une affectation
  possible. Ensemble elles demandent une personne de plus que les deux
  disponibles. Après une correction du journal de Brain, Clara devient
  indispensable au chant. Une autre correction rouvre le choix entre les
  trois personnes. L'oracle examine les six permutations et leurs prix.
  `compose_semantics` relit les capacités documentées avec une contrainte
  de cardinalité par personne. Seule l'affectation nécessaire peut être
  formulée comme telle. Le banc fournit les phrases candidates.
* **Nappe en chute libre.** Chaque instant donne un fragment sur les mêmes
  quatre inconnues (accélération, hauteur, épaisseur, origine du repère).
  Les cotes imposées portent sur les sommets du maillage SceneV2 arrondis
  au millimètre. L'oracle énumère 72 configurations par calcul entier.
  À 100 et 200 ms, les cotes 195 et 105 mm déterminent ensemble 6 m/s².
  Trois configurations subsistent. Le prix synthétique additionne la hauteur
  initiale et l'épaisseur en millimètres. La simulation rejoue le plan retenu
  avec sa position et son repère. Le contrôle passe de 2 × 2 à 4 × 4 nœuds
  et de deux à quatre instants. Remplacer 105 par 115 mm rend la paire
  impossible, bien que chaque cote reste réalisable isolément.

Ce fichier accorde 6 millions de pas par appel complet et la moitié à
chaque glouton autonome. Les pas de coordination sont inclus dans le budget de recherche du plan.
Les trois politiques complètes démarrent à froid. Une session supplémentaire
assemble les vues et vérifie les changements de révision. Ces cas finis
contrôlent les témoins et les preuves. Le comptage des pas ne mesure aucune
latence.

## Contrôles sur le cumul Brain, solveur et physique

Le [test de consolidation](tests/consolidation.rs) utilise les trois politiques de résolution à froid, puis sur révision. Il reçoit directement le type `Problem` produit par le témoin physique. Toute deuxième copie de la crate du solveur rendrait ces types incompatibles. Le [contrôle Cargo](check_sources.py) vérifie en plus les sources résolues dans chaque workspace.

* Dans Brain, l'ordre de présentation de deux événements varie. Les identités proviennent des épisodes du journal antérieurs à une demande ambiguë. La précision apportée après une interruption doit sélectionner l'événement nommé. Le test ajoute au solveur une contrainte explicite sur cette identité, indépendamment de la sélection du lecteur. La retirer rouvre la projection. La certitude est conditionnelle à cette contrainte.
* Pour les deux campagnes du témoin OPERA, chaque lecture a sa propre vue. Une copie de la même exposition ne double ni le prix ni la pénalité. Un changement de révision dans une seule copie invalide la jointure. Trois hypothèses restent admissibles malgré les écarts de prix.

Le dialogue historique conserve la demande de concision. Brain la représente désormais par un épisode social. Le banc rejoue le préfixe et vérifie l'identité de cet épisode et son nœud `brief_replies` avant d'utiliser la préférence pour tarifer les formulations. Le contrôle porte sur une demande de style unique.

Depuis ce dossier, avec les dépendances résolues et le verrou de la qualification en place, lancer

```sh
python3 check_sources.py --transfer
cargo test --locked -- --test-threads=1
```
