# Réserve conditionnelle et coût de composition

Extension explicite de [la réserve de raffinement](INTERFACE.md). Le contrat
initial à six lectures garde ses trois régimes. La nouvelle API protège les
exclusions du local au même budget que la référence fournie. Elle garde le
même crédit calibré et la même fonction objectif que la v1.

```rust
let guard = learned.with_conditional_reserve(&reference, fallible_id)?;
let mut journal = Journal::new(study)?;
journal.step_scoped(Some(&guard), |probe| {
    // Une seule observation, après sélection. L'hôte vérifie sa portée.
    match instrument.read(probe) {
        Ok(sample) => Ok(sample),
        Err(r) if r.proves_missing_shared_input() => Err(Refusal::Factor(r.proof)),
        Err(r) => Err(Refusal::Probe(r.proof)),
    }
})?;
```

L'instrument de ce fragment illustre le rôle de l'hôte. Le solveur accepte
aussi `step_observed`, qui limite chaque refus à la sonde achetée. Le local
accepte `step_scoped(None, ...)` pour exploiter la même preuve sans crédit.

## Quand libérer le budget

Soit U l'ensemble des mondes encore compatibles avec le préfixe et P ceux
où le facteur est inaccessible pendant **toute cette étude**. Après un achat
refusé, la transition ordinaire conserve le rétablissement possible et
enregistre la sonde perdue. Un reçu couvrant le facteur entier permet
ensuite d'intersecter ce résultat avec P. Les autres sondes du facteur
deviennent inadmissibles. Les hypothèses sur sa valeur restent intactes.
La contrainte locale est vérifiée dans chaque monde restant. Une stratégie
viable sur U reste viable sur ce sous-ensemble, où une meilleure continuation
peut apparaître. Dans P, une nouvelle interrogation du même facteur ne
sépare aucun monde. La retirer ne réduit donc pas le pouvoir de distinction.
Si toutes les sondes sont interdites, l'étude peut terminer avec du crédit.

Le score à la racine reste celui des refus de portée inconnue. Aucun plan
ne présume qu'il recevra un certificat. La table comprend les sous-ensembles
permanents même quand aucune deuxième sonde ne permettrait de les révéler.
Une absence incompatible avec les observations déjà payées sous réserve
provoque un échec débité. Le contrat concerne des entrées immuables et
indépendantes. Évolution de l'état, autre produit, autre budget ou retrait
d'observation exigent de refaire l'étude.

## Coût et relecture

- La préparation résout et vérifie une seule fois la sélection native d'un
  préfixe virtuel commun. Chaque réponse possible garde sa projection propre.
  Le compteur des achats virtuels inclut chaque branche. Les pas et vérifications
  de sélection ne sont comptés qu'une fois par préfixe.
- En ligne, une seule reconstruction du préfixe sert à évaluer toutes les
  candidatures d'une sélection. Les sondes non viables passent dans
  `alternatives.excluded` avec leurs bornes, avant de générer les contraintes
  et les variantes des méthodes. L'indice du plan porte sur `pool`, l'identité
  de la sonde reste `probe`. Les interdictions v1 restent rejouables.
- Le manifeste OBrain distingue `conditional-reserve/1` et
  `refinement-reserve/1`. Chaque refus de facteur conserve sa source et
  `factor_wide: true`. À la reprise, l'hôte doit vérifier ensemble source,
  portée, état immuable et version contre le reçu du producteur, avant tout
  nouvel achat. Le journal vérifie la cohérence interne et rejoue les choix.
  Il ne peut pas authentifier seul une déclaration externe.
- Les pas incluent sélection et projection certifiées. Ils ne mesurent ni
  les copies, le traitement des masques, la sérialisation, les contrôles
  hors sélection ou le coût des capteurs, ni une durée CPU. Garder les
  coûts de préparation séparés et publier le nombre d'utilisations.
