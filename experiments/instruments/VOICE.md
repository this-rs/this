# Canal, réception et actes situés

Le banc sépare deux expériences. Les mots des dialogues ne sont jamais
déduits du signal. Aucun fichier vocal, enregistrement privé, modèle de voix,
auditeur humain ou effet externe n’intervient.

## Transmission contrôlée

Chaque entrée donne deux flux PCM16 mono synchronisés, 1 600 échantillons
à 8 kHz, l'un à la source, l'autre au récepteur. Le message attendu est AB.
Chaque symbole occupe 100 ms. A et B sont des triangles de périodes 40 et
20 échantillons, à gain numérique 1 024. Le banc compte les blocs de 20 ms
où les deux flux diffèrent, indépendamment des erreurs de lecture.

Le récepteur compte les passages croissants par zéro dans chaque bloc au
dessus du seuil de crête 6 000. Il attend respectivement 4 et 8 passages.
Trois votes sur cinq suffisent par symbole. L’erreur de symbole mesure
l’intelligibilité **de ce code chez ce récepteur**. Les blocs manqués
servent d’indice temporel d’articulation. Le décalage de 40 ms en rate deux
sans casser le message. Une atténuation par deux conserve le pic spectral
mais empêche les votes. Deux substitutions donnent exactement les mêmes
échantillons reçus. Seul l’accès à la source et au plan d’intervention
permet d’attribuer l’écart à l’émetteur ou au canal dans ce modèle fermé.

Les références sont des calculs sur la grille et des annotations figées.
Avant gain, les carrés moyens sont 33,5 et 34. Pour une moyenne M après
pondération par durée et gain au carré, le niveau de référence vaut
10 000 log10(M / 32768²) arrondi en milli-dBFS. Les fenêtres de Hann de
32 ms centrées à 20 et 180 ms ont des pics attendus aux centres FFT
187,5 et 406,25 Hz. Les bandes sans centre sont exclues. Une fenêtre sans
pic compte pour un symbole spectral manqué. Le code relit le RMS via
`auditory::hear_wav` et les spectres via `analyze_wav` de #702. Un test
séparé vérifie les partitions, le refus de substitution de PCM et le
statut provisoire des hypothèses et des alignements.

## Dialogue

Les nouveaux échanges français portent sur deux balises initialement à la
base. Une demande sans couleur exige une clarification. Une correction
change la cible en conservant le lieu. Le contrôle compare séparément
l’acte proposé, l’identité désignée et les deux positions finales. Le but
peut échouer malgré un acte et une référence corrects. Les traces sont
annotées, la grammaire est fermée et le banc n'évalue pas la compréhension
libre de Brain. Aucun code ne déduit la naturalité, une intelligibilité
vocale humaine, une articulation phonétique ou une fidélité perceptive
à partir du succès technique.
