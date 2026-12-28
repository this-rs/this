# Mémoire conversationnelle : du geste humain à la requête du moteur

La feature `obrain-cognitive` branche les lois synaptiques natives d’Obrain
dans l’adaptateur `ObrainConversationMemory`. Le harnais n’attend pas un appel
`decay` du moteur d’inférence : il redemande le rappel à chaque tour du modèle,
puis construit une requête éphémère. Le modèle peut être local, sur un DGX ou
derrière une API HTTP sans déplacer la base avec lui.

## Qui fait quoi ?

| Couche | Responsabilité | N’accorde pas |
| --- | --- | --- |
| Hôte (Atelier ou autre) | Identités et périmètre, sources encore autorisées, geste humain, consentements et destinations | Des droits par simple changement de provider, persona ou appareil |
| Adaptateur This | Journal des relations explicites, sélection des échanges et projection scoped à la lecture | Une utilité prouvée pour toute source exposée |
| Obrain / `obrain-cognitive` | Persistance et primitives natives de synapse, décroissance et diffusion | Une politique produit ou un verdict humain |
| `this-harness` | Rappel par tour, formatage borné et construction de `Request` | Une réplication de base ni une attribution automatique |
| Transport / moteur | Envoi de la requête et réponse du modèle | L’autorité d’écrire dans la mémoire |

L’autorité est **logique**, par source et famille : « local par défaut » ne
signifie pas « forcément sur l’iPhone ». Lire une source distante n’autorise
pas à la modifier. Le placement du provider ne définit pas le scope mémoire.

## Chemin existant

1. L’hôte fournit une `ConversationIdentity` et les sources originales. Le port
   mémoire contrôle le périmètre et la visibilité actuelle des échanges.
2. Un `MemoryFeedback` explicite relie **deux messages** : `Useful` ou `Rejected`.
   Le même identifiant rejoué à l’identique n’ajoute pas un second signal ; une
   charge divergente est refusée. Ce geste humain ne nécessite ni modèle servi
   identifié, ni reçu d’exposition, ni routeur.
3. Au rappel, This reconstruit les relations admissibles du périmètre et applique
   les lois natives d’Obrain au temps de lecture. Les sources sont filtrées
   **avant** classement et propagation ; un pont non autorisé ne doit pas servir
   de détour vers un autre souvenir.
4. Le classement direct (lexical et, si configuré, sémantique) est complété par
   les associations. Quelques ancres et voisins sont prioritaires ; ce n’est
   pas un score universel d’utilité. Le résultat est remis en ordre de lecture.
5. `Harness` rappelle la mémoire au tour suivant et transmet les extraits retenus
   dans la `Request`, sans les transformer en transcript permanent. Une nouvelle
   lecture ne renforce pas les associations.

Voir [le port](../crates/this-harness/src/conversation_memory.rs),
[la boucle du harnais](../crates/this-harness/src/session.rs),
[l’adaptateur](../src/memoire_conversation.rs) et
[la projection](../src/memoire_synaptique.rs).

L'attribution d'une parole à un locuteur, et sa correction, sont décrites dans
[memoire-attribution-locuteurs.md](memoire-attribution-locuteurs.md).

## Temps, bornes et compatibilité

- Demi-vie : **30 jours** ; fenêtre du journal projeté : **120 jours**, au plus
  **2 048 événements** admissibles. La projection est reconstruite à la lecture ;
  aucun cron iOS ou RPC du provider n’est nécessaire à sa fraîcheur.
- Le temps d’origine d’un geste est conservé lors d’un rejeu. Les tests peuvent
  fournir un temps explicite aux helpers internes, sans ajouter de port public.
- La projection conversationnelle ne lit pas une énergie cognitive globale pour
  partager des poids entre scopes. Elle n’active pas automatiquement un moteur
  cognitif global en arrière-plan.
- La loi séquentielle et son clamp sont conservés. Le départage legacy des
  événements de même seconde utilise leur `NodeId` **dans la base source**.
  Cela ne prouve pas une convergence entre bases : changer ce tri exige un
  format/protocole et une migration explicites.
- Les affirmations structurées restent une autre famille : la décroissance
  d’une association ne rend pas une affirmation fausse. Le classement des notes,
  les embeddings et les politiques de routage ne deviennent pas cette projection.

## Frontières à ne pas confondre

**Contexte transmis n’est pas utilité corroborée.** Ni une citation du modèle,
ni une fin de run réussie, ni la présence d’un extrait dans le prompt ne créent
un `MemoryFeedback`. Le harnais n’émet pas de retour mémoire automatiquement
depuis les rappels, affirmations ou réponses du modèle.

L’attribution automatique future demanderait une provenance liée aux fragments
effectivement retenus, une livraison admise et un vérificateur indépendant. Le
port humain existant n’impose pas ces preuves à une personne qui juge deux
messages. Une provenance de livraison éphémère n’est pas un journal durable.

Une inférence HTTP distante n’est pas une synchronisation mémoire. Un harness
ou port mémoire distant et une réplication entre bases sont des choix distincts,
avec autorisation et protocole propres. Les protections d’une route appairée
relèvent de l’hôte et ne doivent pas être élargies pour « connecter le decay ».

## Qualification reproductible

```sh
cargo test -p this-rs --lib --features obrain-cognitive memoire_synaptique
cargo test -p this-rs --lib --features obrain-cognitive memoire_conversation
cargo test -p this-harness --test memoire_conversation
```

Ces tests qualifient des fixtures locales et un transport témoin, pas un modèle
de production. Une validation sur appareil doit relever séparément le SHA de
l’application, le pin du framework, la route réellement utilisée et la requête
transmise, sans exposer de mémoire privée ou de secret. Elle n’est pas remplacée
par une version d’application, une revue de code ou un test sur Mac.

## Projection opt-in des gestes renforcés

`ObrainConversationMemory::with_synaptic_reflexes()` garde l'observation et
l'archive intactes, mais cesse de transmettre les échanges bruts dans le
rappel automatique. Les décisions courantes conservent leur chemin normal.
Un hôte peut inscrire un `AssertionKind::Practice`, extrait d'une source
humaine attestée, puis renforcer l'association de cette source avec une
expérience pertinente via le même `MemoryFeedback` explicite (pas un second
journal et pas une liste de règles spécifiques aux tâches).

À chaque requête, le rappel lexical ou vectoriel amorce les sources autorisées.
La diffusion Obrain existante, avec décroissance, limites de propagation et
signaux signés, peut donner du relief à la source d'une pratique courante.
Cette source ne peut pas amorcer sa propre activation. Au plus deux gestes
en sortent, en ordre d'activation, avec leur provenance ; une contre-preuve
abaisse le poids, sans ajouter un interdit en texte au prompt. La même
confirmation rejouée conserve un seul effet. Les versions remplacées et les
sources masquées lors du filtrage ne sont pas projetées. La version d'un
geste est relue après les appels asynchrones de rappel, de sorte qu'une
correction validée pendant cette phase prévaut. La projection est volatile
même au placement `Persisted` : un geste ne reste pas dans le
préfixe au prochain tour si sa source n'est plus applicable.

C'est une première tranche **assistée par retour humain**, pas une preuve
d'amélioration spontanée d'un modèle ni un mécanisme d'octroi de droits.
Un succès rapporté par un modèle, ou le simple fait d'avoir rappelé un
document, ne renforce rien. Un futur vérificateur de résultats d'outils doit
porter une provenance et un verdict indépendants avant de nourrir la même
boucle. L'hôte doit activer cette projection et appliquer ses filtres de
sources ; aucun appel Atelier n'est changé automatiquement. L'API d'archive
et les contrôles d'outil restent indépendants de la projection.

```sh
cargo test -p this-rs --no-default-features --features obrain-cognitive --test reflexes_synaptiques
```
Le témoin compare le premier **appel d'outil réel du harnais** avant et après
réouverture en utilisant un transport scripté ; il ne mesure pas un gain
statistique sur des modèles réels.
