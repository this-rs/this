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

Le plafond de 30 millions de pas concerne chaque appel à `Session::solve`.
Les requêtes Brain et le calcul des maillages préparent les données en amont.
Aucun outil proposé par le plan n'est exécuté. Le journal reste en mémoire.
