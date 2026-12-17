# Piste d'intégration (essais, jamais production)

`integration/essais` assemble les changements choisis sans modifier les PR ni `main`. Lire
[manifest.txt](manifest.txt) pour retrouver la base, les têtes exactes et l'arbre
source (hors ce dossier de documentation). Atelier et This Game épinglent le
SHA complet du commit publié, jamais le nom mobile de la branche. Le SHA
source ne qualifie ni un bundle, ni une installation.

## Rafraîchir le lot

1. Dans un clone ou worktree jetable, récupérer `main`, la branche
   `integration/essais` et les références des PR sélectionnées. Relever leurs SHA
   et vérifier leur état, leurs bases et leur ordre de dépendance. Ne pas
   réintroduire une PR déjà intégrée à `main`. Ne pas prendre automatiquement
   des PR non examinées ou provenant de contributeurs non autorisés.
2. Repartir de `main` exact. Pour une PR visant `main`, exporter son delta
   net depuis sa base commune (`git diff --binary "$base...$head"`), appliquer
   avec `git apply --index --3way`, puis committer. Pour une PR empilée,
   exporter uniquement le delta de la PR sur sa branche de base exacte.
   Distinguer une juxtaposition vérifiable d'une vraie incompatibilité :
   en cas de doute, ne pas publier. Pour ce premier lot, seul
   `crates/this-harness/src/lib.rs` a demandé de conserver simultanément
   `persistent_goal` et `persistent_guard`.
3. Vérifier le diff total, l'absence de données privées, les déclencheurs CI
   et réalisation de tests ciblés sur le nouvel arbre exact. Noter ce qui
   n'a pas été exécuté. Ne pas faire avancer le pointeur si conflit non
   résolu ou régression. Un build appareil exige également un démarrage
   vérifié sur un profil isolé/données jetables avant installation.
4. Renouveler le manifeste. S'il existe déjà un pointeur distant, créer le
   nouveau commit avec l'ancien SHA d'intégration comme premier parent et
   la nouvelle composition comme second parent (arbre = nouvelle composition +
   manifeste). Publier par push normal vers `refs/heads/integration/essais`, sans
   force ni tag. Si le distant a bougé, relire son état au lieu de
   l'écraser. Vérifier le SHA distant après le push.
5. Les CI complètes des PR continuent indépendamment. Ne pas fusionner
   `integration/essais` dans `main`, ni modifier ses règles. Pour revenir en essai,
   épingler le dernier artefact réellement vérifié et compatible avec la
   version des données, sans réécrire la branche.
