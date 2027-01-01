# Iris et la clarification d’un projet

Le [protocole gelé](clarification.json) au commit `0d9178d` reprend le
préfixe 9 du [premier banc](README.md). Chaque question repart du même
graphe que les autres questions de son groupe. Aucun tour de test ne
fournit de contexte aux suivants. Les vues antérieures restent inchangées.

## Deux contrats de lecture

L’hôte active les features `monitor,lab-dialogue` de This Brain. En plus de
`monitor::register`, il doit appeler `monitor::register_reference` avec une
capacité autorisée avant `turn_observed`. La capture contient alors les
identifiants des directives d’intérêt immédiatement antérieures au dernier
épisode de projet. Le capteur reste inactif dans le rejeu historique.

| Suite au bassin et au paravent | Acte émis | `iris.budget/1` | `iris.reference/1` |
|---|---|---:|---:|
| Est-ce compatible avec 39 euros ? | `goal_spec_query` | 2 | 1 |
| Et avec 39 euros ? | `goal_ask` | refus | 1 |
| Pour le premier objectif, est-ce compatible avec 39 euros ? | `goal_spec_query` | 1 | 0 |

Le budget indique une somme compatible (1), excessive (0) ou de portée
ambiguë (2). La référence décrit une demande de clarification du projet (1)
ou un projet sélectionné (0). Le même entier a donc des sens différents.

Le [capteur](../../crates/this-brain/src/monitor.rs) vérifie la projection
du tour, ses effets, le préfixe et l’ancre, ainsi que l’absence d’exécution
et d’autorité. Il couvre les suivis immédiats d’un épisode de projet. Une
portée ambiguë demande plusieurs racines. Un `goal_ask` exige au moins deux
racines éligibles de la bonne version et leurs témoins ouverts dans la
preuve de liaison. Une sélection exige les preuves de rétention et de
version de la racine. Le producteur de confiance exécute le dialogue natif
avec contrôle du graphe. Le capteur ne certifie pas un JSON d’origine libre.

## Rejeu et résultat

Depuis la racine de This, avec les dépendances en cache, lancer

```sh
cargo test --locked --offline -p this-brain --no-default-features \
  --features monitor,lab-dialogue --test monitor
cargo test --locked --offline --manifest-path experiments/live-observations/Cargo.toml \
  --example clarification
cargo run --locked --offline --manifest-path experiments/live-observations/Cargo.toml \
  --example clarification > /tmp/iris-reference.json
```

Le [banc](examples/clarification.rs) fournit aux sept mécanismes les trois
descripteurs annotés du stimulus, à savoir le nombre de projets, l’ellipse
et la désignation explicite. Le solveur choisit trois lectures parmi cinq
via `diagnose_series`. Les prévisions des quatre questions réservées sont
enregistrées avant leur lecture et avant comparaison avec les annotations
de référence. Le diagnostic reste conditionnel, sans promotion. En comptant
les contrôles et les refus, le banc acquiert 24 reçus, dont les trois déjà
payés pour la recherche.

Le solveur choisit successivement les cas 1, 2 et 3 du tableau, avec
`Diversify`, puis `Refute` et `Refine` ensemble, puis `Diversify`.
La sélection et la projection totalisent 4 114 pas et 1 038 contrôles.
Cet ordre coïncide avec celui du fichier. Ce banc ne permet donc pas de
conclure à un avantage sur la lecture séquentielle des trois premiers cas.
Les neuf lectures de référence exploitables concordent chacune avec leur
annotation dans `Monitor::challenge`.

Le mécanisme retenu, `unbound`, prévoit une clarification lorsque plusieurs
projets sont présents sans projet désigné. Les quatre prévisions réservées
concordent avec le tour observé et l’annotation, sans erreur ni abstention.
Sur douze tours, le capteur de référence refuse trois lectures et celui du
budget sept. Sur les cinq lectures communes, aucun désaccord après projection
du code budgétaire 2 vers la clarification.

Les trois refus de référence délimitent la mesure. « Finalement, 12. »
déclenche aussi `goal_ask`, mais demande la dimension d’une quantité.
Le devis à 192,20 euros du premier banc reste sans décision budgétaire
exploitable. « Merci ! » n’établit aucun projet. Ces refus ne valident
aucune réponse d’Iris. L’expérience mesure la sélection d’une règle sur
des attributs fournis et quelques formulations françaises. Elle ne démontre
ni leur extraction depuis le texte libre ni un gain de justesse budgétaire.
