# Reprise native locale : première tranche de #547

Le port opt-in `this_harness::native_recall` (feature native `providers`)
utilise le point d'entrée `/jspace/inject_knowledge` de
[llama-obrain](https://github.com/obrain-db/llama-obrain/blob/4da667dc4a914c86191c8b28253dec5ebcc5f73b/tools/server/server-context.cpp#L8225-L8391).
Il ne change pas `ProviderTransport` ni les autres providers.

L'hôte apporte une preuve déjà sélectionnée dans Obrain et autorisée pour
l'identité, l'espace, la session et la révision du tour. La référence doit
désigner un état extrait par **son** moteur local compatible. Le port compare
cette liaison au résultat d'une lecture courante avant l'appel puis à sa fin.
Cette deuxième lecture empêche de rendre une réponse déjà périmée ; elle ne
rend pas atomique une écriture ultérieure, ni n'annule un appel déjà parti.
L'hôte qui publie un résultat après cette étape doit conserver la validation
au moment de la publication si son stockage le permet.

Cet appel ponctuel envoie seulement la référence, la question et la limite
de génération. La réponse doit déclarer `state_imported: true`, zéro appel et
zéro jeton décodé pour le préfixe, une longueur d'état positive et des temps
d'import/de suffixe renseignés. Une réponse HTTP 200 sans ce reçu n'est pas
une preuve. Un import confirmé ne prouve ni une qualité de rappel ni une
latence cible. Aucun appel réseau n'est déclenché par le modèle, aucune
permission n'est transmise, aucune relance texte ou distante n'est implicite.
Les adresses sont loopback uniquement, sans proxy ni redirection. Cela ne
remplace pas un service local de confiance et mono-propriétaire.

Validation : `cargo test -p this-harness --features providers --test native_recall`
utilise un vrai échange HTTP avec un moteur simulé et couvre le reçu,
les refus, l'isolation de la liaison et une correction avant retour.
Pour la qualification du moteur réel, fournir une adresse locale et la
composante hexadécimale d'une référence issue d'une extraction du moteur :

```sh
THIS_JSPACE_ADDR=127.0.0.1:8080 THIS_JSPACE_REF=… \
  cargo test -p this-harness --features providers --test native_recall \
  live_llama_obrain_receipt -- --ignored
```

Ce test ne journalise pas la question, le texte ni la référence. Toujours
utiliser un état et une question synthétiques. Extraire l’état sur le même
moteur : le SHA llama-obrain cité ci-dessus sait consommer une référence
seule, contrairement au build commun #4 (tête 6f3115e à la rédaction),
qui exige `fact_text`. Ne pas ajouter de texte pour faire passer ce test.
Cette tranche ne sélectionne
pas elle-même dans Obrain, n'intègre pas encore le port dans la boucle
automatique du harnais, et ne porte ni les masques par tête ni les banques KV
d'Obrain Chat. Ces points et la mesure d'archive longue restent distincts.
