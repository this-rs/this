# Mesurer la sélection d’antécédents

Expérience hors ligne. Le seul résultat du solveur est une liste de sources à inspecter dans un préfixe isolé. Le code de réponse, les autorisations et le graphe en production sont inchangés. Aucun accès au journal depuis cet exemple. Une inspection peut désigner une citation, une hypothèse ou une information périmée. Elle ne les valide jamais. Aucun exemple n’est une donnée utilisateur.

## Hypothèse testée

[llama-obrain #27](https://github.com/obrain-db/llama-obrain/pull/27) mesure le raisonnement une fois le nœud identifié. Ici on étudie ce qui précède ce calcul. Le donneur choisi est [Qwen2.5-0.5B-Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/tree/9217f5db79a29953eb74d5343926648285ec7e67). Le SHA-256 de ce fichier est vérifié avant chargement. La correspondance avec #27 porte sur la famille et la quantification. Le fichier utilisé dans #27 n’y est pas identifié par une empreinte.

1. Un instrument hors ligne lit le résidu de sortie des blocs 1, 6, 12 et 20. Il normalise chaque vecteur de token avant moyenne. Un énoncé par passage, positions et KV remis à zéro, aucun échantillonnage, aucune réponse générée. Le modèle causal exécute la passe avant. Aucun score de sortie de vocabulaire n’est lu.
2. Sur 256 phrases synthétiques sans étiquettes, chaque couche est centrée et normalisée. On moyenne leurs quatre matrices de similarité pour former G. X contient les traits du code Rust existant, pondérés par fréquence documentaire inverse et normalisés. Avec A = (XXᵀ + 0,25 I)⁻¹, la bouture conserve les indices des traits et M = A G Aᵀ. Sur un nouveau texte on calcule u = xXᵀ. La proximité de u et v est le cosinus dans M. Aucune activation du texte nouveau n’est nécessaire pour cette variante.
3. Deux témoins remplacent G par l’identité et par une permutation fixe des deux axes de G. Ce dernier contrôle perturbe les correspondances en conservant la géométrie. Les variantes directes testent les couches séparément, leur moyenne et les quatre vues ensemble. Elles nécessitent une observation hors ligne du jeu évalué.
4. Le solveur This choisit une ou deux sources distinctes. Sur chaque vue, il maximise la somme des soutiens des sources inspectées augmentée du soutien du meilleur témoin. Une égalité est départagée par la récence. En mode protégé, un emplacement reste réservé au premier choix lexical. La preuve concerne l’optimum de lecture dans le domaine proposé. Le domaine ouvert garde tous les indices et 0 pour « aucun de ces événements ». Le refus de lecture n’est pas évalué.

## Protocole avant ouverture des notes

24 dialogues indépendants de cinq tours, références étiquetées aux tours 3 à 5. Critère principal apparié sur les tours 4 et 5 nécessitant au moins une source, toutes les références présentes dans les deux inspections. Comparer graft_protected_2 à lexical_2 et aux deux témoins protégés. En complément, mesurer le plafond empirique des lectures directes, les pertes, les gains, la récence seule, le rappel d’au moins une source et celui de toutes les références individuelles. Un ensemble attendu de plus de deux éléments est un échec au critère principal. Le tour 3 est isolé car deux places couvrent tous ses antécédents. Les tours sans antécédent sont comptés séparément. Intervalles descriptifs par rééchantillonnage de 10 000 groupes de dialogues. Aucun réglage après lecture du jeu.

Une mesure de rappel ne qualifie ni l’opération à appliquer, ni la fidélité, ni le naturel. Les tours utilisateur sont figés, sans adaptation aux répliques. Le moteur de réponse ne reçoit aucun signal pendant cette expérience.

## Reproduction

Depuis la racine du dépôt avec le verrou de la campagne, Rust, Python 3.12 avec NumPy 2.3.5 et une construction partagée CPU de llama.cpp à `333ab2e26dcde7a169f85dade54aa1de3845265d`. Cible little-endian Linux. Définir LLAMA, MODEL, QUESTIONS et GOLD en chemins absolus. Ne fournir que des données de test. Utiliser un répertoire de résultats neuf. Les sources et le modèle privés d’Iris ne sont pas requis.

```sh
set -eu
export OPENBLAS_NUM_THREADS=1
d=experiments/brain-dialogue-evaluation/rhizome
out=$(mktemp -d)
cargo test --locked -p this-brain --all-features --example rhizome_recall
cargo build --locked -p this-brain --all-features --example rhizome_recall
plan="${CARGO_TARGET_DIR:-target}/debug/examples/rhizome_recall"
g++ -O2 -Wall -Wextra -Werror -std=c++17 -I"$LLAMA/include" -I"$LLAMA/ggml/include" "$d/observe.cpp" -L"$LLAMA/build/bin" -Wl,-rpath,"$LLAMA/build/bin" -lllama -lggml-base -o "$out/observe"
python3 -B "$d/branch.py" observe --observer "$out/observe" --model "$MODEL" --out "$out/train.bin"
python3 -B "$d/branch.py" fit --plan "$plan" --train "$out/train.bin" --out "$out"
for m in graft identity shuffled
do
  python3 -B "$d/branch.py" predict --plan "$plan" --metric "$out/$m.npz" --questions "$QUESTIONS" --out "$out/$m.jsonl"
done
python3 -B "$d/branch.py" observe --observer "$out/observe" --model "$MODEL" --questions "$QUESTIONS" --out "$out/test.bin"
python3 -B "$d/branch.py" predict --plan "$plan" --metric "$out/graft.npz" --questions "$QUESTIONS" --observations "$out/test.bin" --center "$out/center.npy" --out "$out/direct.jsonl"
python3 -B "$d/score.py" "$QUESTIONS" "$GOLD" "$out/"*.jsonl --out "$out"
```

QUESTIONS contient un objet JSON par ligne avec id et turns, cinq chaînes non vides. GOLD reprend les mêmes id dans le même ordre, une family et trois targets avec t, refs, status et reason. Les références sont numérotées à partir de 1 et strictement antérieures au tour. Le statut none indique une liste vide. Les reçus d’observation et les métriques sont liés à leur source par empreinte. Conserver un manifeste séparé de confiance. Les contrôles de provenance protègent des mélanges accidentels. Les métriques et les fichiers de test doivent provenir d’une source autorisée.
