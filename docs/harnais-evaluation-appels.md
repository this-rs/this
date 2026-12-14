# Évaluer le harnais à modèle fixé

Le `UsageLedger` du harnais enregistre les **effets et usages d'outils**.
Ce n'est pas le relevé des appels au moteur. L'adaptateur HTTP natif
`ProviderTransport::with_attempt_observer` offre un second flux, facultatif,
sans modifier la boucle portable, les événements publics ou le routage.
Il produit un `ProviderAttempt` par appel **au client**, même si l'appel
échoue avant d'atteindre le réseau ou que sa future est abandonnée.

| Élément | Source et unité |
|---|---|
| Modèle demandé et modèle nommé | Deux champs distincts, noms bornés ; un nom servi absent n'est jamais déduit. |
| Durée, premier fragment généré | Horloge monotone locale : texte, raisonnement ou outil ; un commentaire SSE seul ne compte pas comme un fragment. |
| Usage total | Comptage déclaré, seulement quand les deux valeurs prompt/complétion sont valides. Une estimation de réservation ne devient jamais une mesure. |
| Cache lu, cache créé | Détail cache lu ou compteur de préfill du moteur ; création uniquement si le fournisseur déclare explicitement `cache_creation_input_tokens`. Aucun calcul « entrée moins cache lu ». |
| Préfill, décodage | Métriques natives optionnelles, millisecondes du moteur, distinctes de la latence locale. |
| Issue | Fin du protocole, famille et statut d'un échec, ou future abandonnée. La fin n'est pas un verdict sur la tâche. |

La numérotation commence à 1 par instance du transport. L'hôte doit associer
son identifiant de run à l'instance ou au collecteur, et décider quoi
conserver. L'observateur ne reçoit ni prompt, ni réponse, ni URL, ni argument
d'outil, ni corps d'erreur. Ce n'est pas un journal de facturation, ni une
mesure des requêtes HTTP internes (p. ex. validation ou réessai du client).
Les absences restent `None`, y compris quand une plate-forme ne fournit
pas le détail cache. Aucun hôte n'est branché par défaut.

## Premier témoin exécutable

```sh
cargo test -p this-harness --features providers --test transport_moteur_simule \
  compare_a_modele_fixe_avec_preuve_et_mesures_par_appel
```

Deux bras fraîchement lancés reçoivent la même demande et le serveur nomme
le même modèle. Les deux répondent par la même version. Le vérificateur
externe au modèle n'accepte que le bras dont le journal atteste une lecture
réelle du manifeste du scénario. Ce bras exécute deux appels au modèle ;
l'autre n'en fait qu'un. Un détail de cache nul, un détail absent et un total
de jetons partiel sont différenciés.

Le transport, la socket loopback, le parseur SSE, l'outil hôte et la boucle
`Harness::send` sont réels. Le serveur **rejoue** des réponses scénarisées.
Les quantités et temps émis par le serveur sont des fixtures, non un gain
mesuré ; la latence locale n'est pas comparée par un seuil. Pour comparer
PO et Atelier, garder le même modèle et corpus, vérifier le résultat hors
du modèle, changer un seul mécanisme à la fois, puis réunir réussite,
répétition d'erreurs, durée et usage par appel. Partager l'oracle, pas le
contenu des conversations.
