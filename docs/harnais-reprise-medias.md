# Témoin natif : reprendre des références à des médias durables

Ce témoin n'introduit aucun API de blobs, résolveur de production ou accès
au filesystem dans le harnais. Il compose le vrai Harness avec le magasin
POSIX et une **doublure stricte** d'autorité / de transport. Les octets sont
synthétiques, pas des images décodées par un modèle. Aucune réconciliation
terminale n'est faite et aucun ancien InFlight n'est effacé.

```sh
cargo test -p this-rs --features harness-recovery --test durable_media_recovery -- --nocapture
```

Deux objets de 4 Mio donnent chacun 5 592 408 octets en base64, soit
11 184 816 octets cumulés avant l'enveloppe JSON. Dépasser le budget
de checkpoint de 8 Mio ne demande donc pas une image hors de la limite
de 5 Mio par pièce du résolveur Atelier. Deux références opaques, leur
message et l'enveloppe donnent **448 octets** sur disque dans le témoin.

Chaque cas démarre un vrai processus. Il écrit les deux artefacts avec
la primitive durable, puis le checkpoint via `FileRecoveryStore`, et
sort sans destructeurs. Le parent relit les identifiants dans le
checkpoint, construit un Harness neuf et tente une admission. Le
transport témoin vérifie la portée et la révision actuelles, lit un
descripteur borné à 5 Mio + 1 octet sans suivre un lien, et compare
longueur et SHA-256. Un seul cas transmet les deux pièces à la
doublure de livraison : les cinq contrôles (absence, lien inaccessible,
substitution de même taille sous le même ID, révision révoquée, même
empreinte permise dans un autre espace) donnent zéro livraison.
La file durable conserve ses deux références et l'admission InFlight
reste inchangée, qu'une livraison simulée ait réussi ou non.

## Frontière Atelier et PO

Sur Atelier `68b4f5b1`, `src-tauri/src/images.rs` résout déjà
`ImageSource::Ref` et garde le plafond 5 Mio par image. Son mode
normal peut cependant remplacer une référence manquante par une
mention et poursuivre. **Ce fallback ne convient pas à un dispatch
durable qui exige la pièce exacte.** Le `BlobStore::put` natif
synchronise le fichier temporaire avant son rename, mais pas le
répertoire après la publication ; les méthodes `get` et `has`
reçoivent l'empreinte sans écrire une preuve de droit de conversation.
Réutiliser la représentation Ref, pas un digest nu comme autorisation,
ni le chemin d'une pièce dans la WebView. L'autorisation et la
publication doivent relever d'un hôte authentifié.

Pour PO, le rattachement doit garder le payload de file complet
(identifiants, références, pièces jointes, ordre) et ne pas le réduire
à du texte. Le stockage de l'artefact, l'autorisation de le résoudre et
sa référence durable forment une barrière avant l'accusé de réception.
Vérifier encore la version au dispatch ; des pièces manquantes ou
corrigées bloquent la reprise sans être supprimées du checkpoint.

## Journal terminal envisagé, non implémenté

Un résultat propre trop gros pourrait être sauvegardé séparément, puis
rattaché par un reçu terminal immuable de l'hôte. Il doit nommer la
clé d'autorité, la révision initiale stable de l'admission, l'identité
du pump, le jeu de reçus d'effets durables, et l'identifiant, la longueur
et l'empreinte du résultat. Commiter les artefacts et ce journal avant
l'accusé terminal. Le checkpoint courant doit encore désigner cette
même admission au CAS ; sa révision de file peut avoir changé. Ni un
ancien reçu du même fil, ni le texte d'un modèle, ni une empreinte
seule ne permettent de déverrouiller un InFlight.

Témoins à ajouter avant intégration : périmètre et révision relus au
commit, autre admission du même fil, crash avant journal complet,
crash après journal complet avant CAS, puis publication du même
résultat **sans réexécuter** le fournisseur ou l'effet. Ne pas
résoudre automatiquement un effet inconnu, tronquer le transcript ou
appliquer ce protocole au stockage de production sans ces preuves.
