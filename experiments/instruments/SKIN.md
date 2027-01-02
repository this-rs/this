# A · Géométrie et épiderme synthétiques

Le banc [skin.rs](src/skin.rs) travaille sur deux rectangles plans de même
taille. Chaque rectangle livre quatre coins en µm dans un repère commun,
17 normales unitaires multipliées par 1 000, 17 hauteurs de relief en µm sur
le bord partagé et 8 × 16 hauteurs de microrelief au centre des cellules.
Les bords sont appariés du sud vers le nord. Les normales et les hauteurs du
bord sont des canaux observés indépendants du champ intérieur.

Les coordonnées sont bornées à ±20 000 µm et les hauteurs à ±200 µm. Un
rectangle dégénéré ou oblique, une normale de longueur incorrecte, une taille
incompatible ou un champ manquant entraînent un refus de mesure. Chaque appel
coûte une acquisition. Le calcul entier donne un résultat exact sur ces
échantillons, avec division entière vers le bas pour les rapports. L’incertitude
numérique nulle ne signifie aucune certitude sur une peau réelle.

## Oracles et critères gelés

Les valeurs attendues de chaque fixture sont écrites à partir de la construction
géométrique, sans appel à l’opérateur évalué. Les intervalles sont inclusifs et
portent uniquement sur cette résolution.

| Opérateur | Intervalle | Oracle et témoin de faute |
| --- | --- | --- |
| Écart maximal de position par coordonnée | 0–4 µm | L’écart entre segments homologues est affine. Sa norme infinie atteint son maximum à une extrémité. Décaler le rectangle droit de 30 µm donne 30. |
| Corde au carré des normales | 0–2 500 millionièmes | Le passage de [0, 0, 1000] à [600, 0, 800] donne 600² + 200² = 400 000. Une inversion donne 4 000 000. |
| Écart maximal de relief au bord | 0–4 µm | Le profil commun se soustrait exactement. Relever un seul échantillon de 25 µm donne 25. |
| Densité des creux | 600–900 millièmes par mm² | Douze creux isolés sur 2 × (2 × 4) mm² donnent 750. Doubler la hauteur physique des rectangles à coordonnées de texture constantes donne 375. |
| Pic axial de la grille | 0–200 ‰ | Douze colonnes et douze lignes distinctes ne donnent aucune paire axiale. Quatre colonnes régulièrement espacées sur trois rangées donnent 3 × 3 paires à décalage horizontal de quatre cellules, soit 9/12 = 750 ‰. |
| Variation totale discrète | 0–2 400 µm | Douze creux isolés de profondeur 40 µm ont chacun quatre flancs, donc 1 920 µm. À 80 µm de profondeur, la variation double. |

Un creux est un minimum intérieur situé au moins 20 µm sous chacun des quatre
voisins. Le voisinage franchit la couture. La densité utilise l’aire totale des
deux rectangles. L’absence de creux donne un pic nul. Le maximum des paires
alignées à un décalage positif, divisé par le nombre de creux, **estime**
la présence d’un motif périodique. Il peut manquer une grille tournée ou
signaler un alignement fortuit. Il ne prouve aucune origine du motif.

**Contrôle du lissage.** La surface entièrement lissée réduit la variation de
1 920 à 0. Seule la densité sort de son intervalle, passant de 750 à 0.
La grille régulière conserve au contraire la densité et la variation. Seul
le contrôle de périodicité la distingue de la référence. Un témoin combiné
associe cette grille et une normale inversée. Les intervalles ne se compensent
pas entre eux. La continuité entre les 17 échantillons de normale et de relief
reste inconnue.

## Points de raccordement vérifiés dans les sources

Lecture seule des révisions suivantes. Le banc ne compile et ne pilote ni
le moteur de rendu ni le magasin d’Atelier.

- **This-3D**, révision `bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8`.
  [Surface et normals](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/people/src/surface.rs#L70)
  fournissent quads, UV et normales calculées par sommets. Pour construire les
  paires aux coutures, conserver les correspondances des deux côtés avant
  tout lissage. [Flat, Texel et pictures](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/people/src/skin.rs#L476)
  permettent de distinguer couverture, position interpolée et hauteur `high`
  en mètres avant conversion en cartes RGB. `paint` renvoie `Maps` sans canal
  de hauteur métrique brut. Un adaptateur devrait donc capter les hauteurs
  en amont et calculer l’aire réelle par triangles. Pour une surface plissée,
  [Folds::height](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/surface/src/folds.rs#L781)
  dépend aussi de l’empreinte physique du point. La résolution doit suivre la
  mesure. Il faudrait qualifier cet échantillonnage sur les surfaces courbes.
- **Atelier**, révision `b552d896ba2c86b16db2eec2ef7d9083bc8aba53`.
  [scenes_relief](https://github.com/this-rs/atelier/blob/b552d896ba2c86b16db2eec2ef7d9083bc8aba53/src/scenes_relief.rs#L344)
  étend des recettes de **terrain** en maillages avec positions et normales.
  Ses hauteurs de terrain ne qualifient pas les pores. Le pont envisagé pour
  les résultats est l’outil interne [mesures](https://github.com/this-rs/atelier/blob/b552d896ba2c86b16db2eec2ef7d9083bc8aba53/src/mesures.rs#L38).
  Utiliser un environnement jetable, une série par opérateur avec unité et
  indice d’essai, et une ligne de journal portant la version, la résolution,
  l’incertitude et le verdict. La conservation et la promotion exigent des
  gestes explicites distincts. Aucune écriture n’est faite ici.
  Le [manifeste natif](https://github.com/this-rs/atelier/blob/b552d896ba2c86b16db2eec2ef7d9083bc8aba53/src-tauri/Cargo.toml#L35)
  épingle `this-3d-people` à `ffa0b1f42fe58e44f40bb96dbf3454dd37202110`
  et `this-3d-native-world` à `8e06e62c588a3bc5cd3e1fdd670f5550beffea4f`.
  Une intégration devrait vérifier séparément les contrats de ces révisions.
