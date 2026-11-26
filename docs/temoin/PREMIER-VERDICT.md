# Témoin — premier verdict (archive AVANT transformation)

Ce fichier archive le PREMIER verdict du témoin `tests/temoin_learning_persistant.rs`,
capturé avant toute transformation ultérieure (inventaire des primitives natives).

## Identité de la mesure

- **SHA (HEAD)** : `e89dd48fb0d20fc04ff81040bb87f1da9089842e` (branche `feat/learning-persistant-temoin`)
- **Base** : `dfc44a77` (feat/cognition-sans-mots-cles), obrain `7a795370`
- **Commande** : `cargo test --features obrain,objects-toolbox --test temoin_learning_persistant -- --nocapture`
- **Exit code** : `0`
- **Résultat** : 7 tests passés, 0 échec.

## Sortie MESURÉE

```
MESURÉ (avant fermeture) : a=(succès 89, échecs 15, énergie 1), b=(succès 1, échecs 5, énergie 0), engrammes 110
MESURÉ (après réouverture) : a=(succès 89, échecs 15, énergie 1), b=(succès 1, échecs 5, énergie 0)
MESURÉ (influence) : moyen(a)=0.8490566037735848, moyen(b)=0.25, décision=a/m1
```

## Ce que ce verdict mesure (et ce qu'il ne mesure PAS)

- **CONTRÔLE (Beta-Bernoulli)** : `succès`/`échecs` par bras sur l'arête `synapse`,
  Beta dérivé (`alpha = 1+succès`, `beta = 1+échecs`). C'est la référence de contrôle,
  un décompte fidèle — PAS une énergie.
- **Énergie cognitive** : `boost_node_energy_f32(±0.1)` sur la colonne d'énergie du
  substrat. ⚠️ Cette conversion récompense→énergie est ARBITRAIRE (audit) : l'existence
  d'une primitive énergétique ne définit pas la loi d'apprentissage. Ce n'est PAS la loi
  du témoin ; la valeur `1`/`0` n'est là que parce que la colonne sature.
- **Utilité** : calculée par le scoreur (Thompson), jamais persistée.
- **Récompense** : l'issue observée (`Stop::Done`→succès, `Stop::Failed`→échec), un FAIT.

## Limite explicite

La `énergie 1/0` est SATURÉE (loi Q1.15 du substrat), donc elle ne distingue pas finement
les bras. Le CONTRÔLE Beta-Bernoulli (`89/15` vs `1/5`) est la mesure granulaire. Toute
transformation ultérieure (brancher les primitives natives inventoriées) sera mesurée
contre ce verdict.
