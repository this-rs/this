# Pilote de reprise : garantie et limites à l'intégration

Le port `this_harness::durable` est une admission écrite avant dispatch
et un checkpoint de conversation, pas le rejeu d'une pile d'exécution.

1. L'hôte acquitte une mutation de file **seulement** après le commit.
   Un message provisoire ne doit pas parvenir à un pump qui avance
   librement pendant un CAS asynchrone. L'hôte doit tenir la file
   admissible séparée ou interposer une barrière de dispatch. Le port
   `save_queue` persiste la capture : il ne fournit pas cette barrière.
   Si l'écriture échoue, l'ancien état durable est la référence ; ne pas
   envoyer, acquitter ou dupliquer le message provisoire.
2. Après `admit`, armer une fois la collecte pour ce même Harness via
   `arm_receipts`, puis appeler le chemin d'exécution normal. Le
   collecteur privé de l'instance suit la génération effectivement
   exécutée et observe tous les objectifs successifs, même si le
   `Recorder` diagnostique ordinaire ne publie que le dernier arrêt.
   Un résultat propre de l'objectif suivant ne blanchit pas une
   interruption, un effet inconnu ou une délégation du pilote.
3. `take_receipt` ne rend qu'un reçu immuable de ce pump terminé ;
   impossible de le charger d'un JSON ou d'un `Run` arbitraire.
   `finish_clean` le relie au principal, au périmètre, à la conversation,
   à l'admission monotone, à l'instance et à sa génération. Un ancien
   reçu du même fil ne clôt rien de plus récent ; une autre instance ou
   un enfant n'écrit pas dans le collecteur parent. Un échec du CAS
   n'avale pas le reçu : l'hôte le conserve pour diagnostic. Cela ne
   dispense pas l'hôte de vérifier la durabilité et la corrélation des
   résultats externes dont ce harnais n'a pas l'autorité.

## Taille et pièces jointes

La limite de **8 Mio de JSON** est globale. Six Mio binaires en base64
occupent déjà huit Mio avant les champs, le reste de la file ou
l'historique. Une première admission trop grosse rend `TooLarge` et
n'écrit rien. Une conclusion propre peut elle-même faire dépasser la
limite après l'effet : dans ce cas `finish_clean` rend aussi `TooLarge`,
et laisse exactement l'ancien checkpoint `InFlight`. Ni les médias ni
l'historique ne sont supprimés pour transformer ce cas en succès.

Le prochain raccord doit utiliser des pièces durables à identifiants
opaques (le type `ImageSource::Ref` existe déjà), autorisées par le
même hôte à la résolution, jamais un chemin distribué à la WebView. Un
corps de réponse volumineux doit rester dans un journal terminal
durable corrélé à l'admission ; le checkpoint compact peut alors
référencer ce journal par identifiant et empreinte. La publication
finale doit vérifier l'existence durable, l'empreinte, la révision et le
périmètre ; aucune réparation automatique d'un effet douteux. Un
artefact absent bloque la reprise, au lieu de changer le contexte ou
de rejouer l'effet. Cette référence terminale et la validation
applicative ne sont pas implémentées par ce pilote.
