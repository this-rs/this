# Vérifier le résultat d'un chantier épinglé

`this-exec::verification` fournit les types et le verdict, pas un orchestrateur.
PO et Atelier doivent rester propriétaires de leur stockage, de l'autorisation
du lieu, du sandbox, des commandes et du cycle de vie des worktrees.

1. L'hôte résout le dépôt et un **commit complet**, puis choisit un identifiant
   opaque de dépôt et un identifiant de lieu isolé. Il conserve le plan montré à
   la personne ; il ne recalcule pas la branche après confirmation.
2. L'hôte matérialise le lieu, vérifie le commit de départ avec
   `WorkspacePlan::matches_initial_checkout`, puis exécute selon ses droits.
   Le contrat ne crée ni ne supprime le worktree.
3. Pour vérifier le résultat, l'hôte choisit le commit à examiner et une
   tentative unique, avec des identifiants de recettes versionnés. Il conserve
   l'exclusivité du lieu ou utilise une vue immuable. Chaque reçu porte des
   observations propres de HEAD, avant et après le contrôle. « Propre » couvre
   aussi les fichiers non suivis et les autres entrées auxquelles la recette
   accède : l'hôte définit et vérifie cette fermeture, pas le crate.
4. `VerificationPlan::assess` refuse les preuves d'une autre tentative, d'un
   autre lieu, d'un commit différent ou d'une recette inconnue. Un contrôle
   obligatoire omis, sauté ou indécis ne suffit jamais à rendre le résultat
   vérifié. Un échec observé reste un échec même pour un contrôle optionnel.

Ni un reçu construit par un modèle, ni deux lectures de HEAD dans un checkout
modifiable par un autre processus ne constituent une attestation. Le contrat
ne prétend pas vérifier de signature, établir l'ascendance, déduire une
permission, empêcher une modification puis un retour intermédiaire ou
remplacer les mesures du système d'exécution. Il ne rend pas les historiques
PO automatiquement portables ; un adaptateur doit traduire leurs verdicts
sans confondre « n'a pas échoué » et « a effectivement passé ».

Le test natif utilise un vrai dépôt Git temporaire, déplace HEAD après
l'épinglage, vérifie le résultat isolé avec `git diff --check`, puis s'assure
qu'un fichier non suivi invalide le reçu. Aucun dépôt utilisateur n'est touché.
