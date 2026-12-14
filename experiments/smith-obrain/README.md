# Pilote natif : un calcul exact relié à Obrain

Depuis la racine du dépôt, sur Linux/macOS, avec Git et le toolchain Rust du
projet :

```sh
./experiments/smith-obrain/check.sh
```

Le test crée deux bases jetables sous une racine fraîche, puis les nettoie.
Le premier lancement peut télécharger les dépendances épinglées ; Obrain cible
le commit `46417f42bd85ecc5520e2d6d5492ef2700eafd68`. Ce paquet vit dans un
workspace Cargo indépendant. Sans la feature `native-obrain`, il ne compile
ni cible ni dépendances ; il ne fait pas partie du workspace principal.
Aucun déploiement, serveur, modèle, token ou réseau n'est nécessaire pour
l'exécution du test une fois la compilation terminée.

## Ce qui est vérifié

1. Un transport scripté fait réellement demander `exact_smith` à
   `Harness::send`, avec la matrice entière 2×3 de `rectangular.json`.
   Son certificat donne la diagonale [2, 4]. Le sink natif reçoit un
   `SmithWitness`, et non un texte du modèle. La vérification publique contrôle
   ses bornes et son identité, et le host rejoue les opérations séparément.
2. La destination est fournie au sink par le host, pas par l'outil. Un
   argument fictif `graph` est refusé avant d'appeler le sink. Le pilote
   exige une nouvelle racine et n'ouvre jamais de base préexistante en écriture.
3. Une transaction lie une vérification à cinq artefacts typés : entrée,
   certificat, hypothèses, vérificateur et résultat. Les identifiants sont
   déterminés par le contenu et séparés par domaine. Deux publications du même
   témoin donnent six nœuds, cinq liens et les mêmes identifiants. Le harnais
   confirme seulement après le commit ; il ne réinjecte pas le graphe ni les
   opérations du certificat dans le contexte du modèle.
4. Après fermeture, une réouverture Obrain strictement en lecture seule
   vérifie chaque artefact et chaque lien, puis compare le résultat exact à
   `expected.json`. Un conflit sur le dernier artefact, alors que les cinq
   autres écritures sont en attente, fait annuler la transaction : après
   réouverture seul le nœud de contrôle subsiste, sans lien ajouté. Le harnais
   indique alors que l'enregistrement n'a pas été confirmé.

Il s'agit d'un pilote **mono-écrivain** en base jetable, pas d'une autorisation
ou d'un connecteur Atelier/PO. Les digests établissent l'identité de contenu,
pas l'autorité du producteur. Ni concurrence, ni interruption du processus
pendant un commit, ni rétention du graphe ne sont garanties par ce test.
L'isolation d'un vrai espace de noms, les autorisations, les limites de
stockage et la politique de rétention appartiennent à l'hôte. La projection
GQL reste générique : le schéma et le vérificateur Smith sont dans
l'adaptateur, pas dans Obrain ni dans la forme des relations.
