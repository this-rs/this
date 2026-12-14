# Arithmétique exacte : un outil optionnel du harnais

`this_harness::exact_smith::SmithTool::default()` calcule, sans modèle ni accès
externe, les invariants d'une présentation entière. Un hôte choisit de l'exposer
via `Toolboxes::with`. Aucune permission n'est élargie et aucun nouvel outil
n'apparaît dans les hôtes existants par défaut.

```text
exact_smith({"matrix":[[4,0],[0,6]]})
→ diagonale [2,12], rang 2, identifiant du témoin
```

Le conoyau est alors ℤ/2 ⊕ ℤ/12, parce que les opérations de lignes et de colonnes
sont inversibles sur ℤ. La diagonale seule n'atteste rien. Dans le témoin
`smith/v1`, la matrice d'origine et toutes les opérations élémentaires sont
rejouées. Le résultat doit être diagonal, positif ou nul, avec des zéros en fin
et chaque élément non nul divisant le suivant. L'identifiant `smith:…` lie la
matrice, le résultat et sa trace sous un domaine de hachage versionné. Ce n'est
pas l'identifiant d'une conversation, d'une preuve générale ou d'un droit d'accès.

## Limites et comportement

- Matrices rectangulaires non vides, au plus 8 × 8 et coefficients entiers de
  valeur absolue ≤ 1 000 000. Les facteurs d'opérations et la diagonale sont des
  chaînes décimales ; un passage en JavaScript ne doit pas les arrondir.
- Travail borné à 512 opérations et arithmétique vérifiée ; aucun certificat
  partiel en cas de dépassement. La forme normale existe au-delà, mais cette
  implantation ne prétend pas résoudre tous les cas de grande taille.
- Le modèle reçoit un résumé. L'hôte reçoit le témoin structuré complet. Un
  hôte peut installer `SmithTool::with_evidence` et un `SmithEvidenceSink`
  pour ranger automatiquement les témoins validés, sans ajouter Obrain comme
  dépendance au harnais. Le destinataire, la portée, la persistance effective
  et la déduplication transactionnelle sont de la responsabilité du sink. Le
  modèle ne peut ni les choisir ni s'attribuer une validation. Si le sink ne
  confirme pas, le harnais ne promet pas que le témoin a été rangé.

## Vérification de bout en bout

```sh
cargo test -p this-harness --test exact_smith
printf '%s\n' '[[4,0],[0,6]]' | cargo run -q -p this-harness --example smith_witness
```

L'exemple passe vraiment par `Harness::send`, avec un transport scripté et un
sink de capture. Aucun compte, modèle réseau ni base de production requise.
Le JSON produit peut être transmis au vérificateur de l'hôte ; il ne suffit
jamais d'accepter un identifiant ou un statut fourni à l'avance. En aval,
conserver des arêtes typées entre entrée, énoncé, hypothèses, vérificateur et
témoin, et refaire le contrôle après relecture de la base.

Ce calcul ne découvre pas une factorisation de Fourier ni une preuve de
l'hypothèse de Riemann. C'est l'étape qui généralise le témoin des modules
cycliques à des matrices de relations entières.
