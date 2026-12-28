# Attribuer une parole à un locuteur

Lot B de [#465](https://github.com/this-rs/this/issues/465). La mémoire conversationnelle
sait à qui une parole est attribuée, à quel degré, et garde la trace des corrections.

## Ce que le contrat sépare

Avant, une parole portait un seul champ : `ConversationMessageSource::author`, une chaîne
libre. Le même champ servait à dire « c'est la personne et non l'agent », à nommer quelqu'un
et à porter une hypothèse de reconnaissance. Quatre choses sont maintenant distinctes :

| Quoi | Où | Qui le décide |
|---|---|---|
| Le rôle dans la conversation | `MemoryExchange::user` et `assistant` | le harnais, à l'observation |
| La piste : une voix distinguée dans une capture, sans nom | `SpeakerTrack` | l'hôte |
| La personne durable | `SpeakerPerson` (`id` stable, `name` affiché) | l'hôte |
| Le degré de reconnaissance | `SpeakerRecognition` : `unknown`, `candidate`, `confirmed` | l'hôte |

`SpeechSegment` rattache la parole à son morceau de capture, en positions d'échantillons : le
jeton de session et le compteur du flux micro macOS, ou la capture et les positions des tranches
`SpeechAudio` sur iOS (voir [MICROPHONE-STREAM.md](../crates/this-device-tauri/MICROPHONE-STREAM.md)).

Une attribution ne change jamais le rôle. La personne attribuée n'est pas l'identité qui écrit
dans la mémoire (`ConversationIdentity`) et ne reçoit aucune permission.

## Une chaîne de versions à côté de l'échange

L'échange observé n'est pas réécrit : `source.author` reste ce que l'hôte avait fourni. Chaque
attribution est une version (`SpeechAttribution`) d'une chaîne propre à la parole.

- L'hôte demande une révision avec `SpeechAttributionRevision`, en donnant le rang qu'il tient
  pour courant (`expected_revision`, 0 pour une première attribution).
- Le port refuse si la parole n'existe pas dans le périmètre, ou si une autre révision est passée
  entre-temps : deux corrections concurrentes ne s'écrasent pas, la seconde est refusée.
- Le même geste rejoué à l'identique rend `Replayed` et n'écrit rien.
- `speech_attribution_history` rend toute la chaîne, première version comprise.

La première attribution ne peut être écrite qu'une fois l'échange observé, donc à la clôture de
l'objectif. Avant, le port refuse (`parole absente du périmètre`) et l'hôte réessaie.

## Ce que le modèle voit

Au rappel, le harnais demande au port l'attribution courante des paroles qu'il vient de rappeler
(souvenirs et décisions), sous la même échéance que le rappel.

Une parole **avec** attribution est rendue sans `source.author` et avec `speaker` :

```json
{"user": "Je prends le train de 8 h demain.", "source": {"id": "m1"},
 "speaker": {"state": "confirmed", "revision": 2, "person": "Noé", "person_id": "p-noe", "track": "voix-a"}}
```

En mode compact, `person_id` est omis : deux personnes de même nom ne s'y distinguent plus, à
l'hôte de leur donner des noms différents. L'en-tête du bloc gagne une phrase qui explique
`speaker`, `candidate` et `unknown`.

Une parole **sans** attribution est rendue comme avant, à l'octet près, et l'en-tête ne change
pas. Un port qui ne déclare pas `supports_speech_attribution` n'est jamais interrogé.

Si l'attribution ne peut pas être lue, le souvenir n'est pas montré ce tour-là et l'hôte reçoit
`rappel de la discussion indisponible (…)`. Montrer la parole avec son auteur d'origine serait
pire : une correction l'a peut-être remplacé.

Une correction se montre même quand le souvenir est déjà dans le fil (composition par socle) :
l'attribution fait partie de la forme d'origine du souvenir.

## Côté hôte

```rust
let outcome = harness
    .attribute_speech(&SpeechAttributionRevision {
        identity,                    // l'identité qui écrit
        message: MemoryMessageRef { conversation: "salon".into(), id: "m1".into() },
        expected_revision: 1,        // la version que l'hôte a lue
        track: Some(SpeakerTrack { capture: "capture-7".into(), track: "voix-a".into() }),
        segment: None,
        recognition: SpeakerRecognition::Confirmed {
            person: SpeakerPerson { id: "p-noe".into(), name: "Noé".into() },
        },
        attested_by: "la personne s'est nommée".into(),
        at_ms,
        reason: Some("l'empreinte avait proposé Lina".into()),
    })
    .await?;
```

Le harnais contrôle le geste avant le port (identité dans son périmètre, champs bornés, personne
nommée) et borne l'attente à `RECORDER_TIMEOUT_MS`. Un délai dépassé rend l'écriture
indéterminée : rejouer le même geste dit si elle était passée.

Ni le modèle ni un rappel ne déclenchent ce geste. `attested_by` nomme la source de l'hôte.

## Dans Obrain

`ObrainConversationMemory` tient les attributions ([`src/memoire_locuteur.rs`](../src/memoire_locuteur.rs)).
Chaque version est un nœud `:ThisSpeechAttribution`, rattaché à la parole par la même empreinte
que l'échange. La chaîne est relue et contrôlée à chaque lecture (rangs sans trou, même parole,
même périmètre) ; une chaîne incohérente est une erreur, jamais une attribution au hasard.

Les bornes de l'hôte s'appliquent : fils autorisés (`with_conversations`), visibilité de la
parole (`with_source_filter`, demandée avant l'écriture et revérifiée sous le verrou), graphe en
lecture seule ou en écriture partagée refusé.

Mesuré en release sur une machine partagée à deux cœurs, stores de 256, 1 024 et 4 096 échanges
portant 384, 1 536 et 6 144 attributions :

| Échanges | Lire l'attribution de 8 paroles (p50 / p95) | Rappel seul (p50) | Écrire une attribution |
|---|---|---|---|
| 256 | 35 µs / 50 µs | 0,52 ms | 1,5 ms |
| 1 024 | 35 µs / 52 µs | 2,1 ms | 2,0 ms |
| 4 096 | 36 µs / 54 µs | 8,8 ms | 3,8 à 4,3 ms |

La lecture ajoutée à chaque tour ne dépend pas de la taille du store. L'écriture est un geste de
l'hôte, hors du tour.

## Essais

| Garantie | Essai |
|---|---|
| Deux locuteurs, une attribution erronée puis corrigée, le rappel nomme la bonne personne après redémarrage | `tests/memoire_conversation_backend.rs` : `deux_locuteurs_une_correction_et_le_rappel_apres_redemarrage` |
| Chaîne, rejeu, correction concurrente refusée, parole absente, isolation par périmètre et par entité, après réouverture | `une_attribution_corrigee_survit_a_la_reouverture_dans_son_seul_perimetre` |
| Fils autorisés, visibilité, store partagé | `l_hote_borne_ce_qui_peut_etre_attribue_et_un_store_partage_n_ecrit_rien` |
| Même parcours par la boucle du harnais, port en mémoire vive | `crates/this-harness/tests/attribution_locuteurs.rs` |
| Sans attribution, la requête est celle d'avant | `sans_attribution_la_requete_est_celle_d_avant` |
| Attribution illisible : souvenir retiré, hôte prévenu | `une_attribution_illisible_retire_le_souvenir_et_le_dit` |
| Un état écrit par une version future se lit `unknown` | `un_etat_futur_se_lit_inconnu_et_jamais_confirme` |

Les essais ont été éprouvés par 23 défauts introduits un à un dans le code (11 dans le harnais,
12 dans le port Obrain). Vingt et un faisaient échouer la suite d'emblée. Les deux autres ont
fait ajouter un contrôle : l'ordre des versions rendues par un port, et la validation de la
révision par le magasin Obrain quand il est appelé sans le port.

## Non fait

- **Aucun hôte n'est branché.** Atelier fournit toujours `author` seul ; son pont natif doit
  appeler `attribute_speech` après l'observation et à chaque correction (this-rs/atelier#239).
- **Le tour en cours ne porte pas le locuteur.** Le contrat couvre la mémoire et le rappel. Dire
  au modèle qui parle maintenant reste à l'hôte, dans son invite.
- **Pas d'attribution avant l'observation de l'échange.** L'hôte garde le résultat de sa
  reconnaissance jusqu'à la clôture de l'objectif.
- **Les croyances** (`BeliefOrigin::Person`) gardent la source d'origine ; leur historique ne
  suit pas l'attribution.
- **Le rappel d'un objectif durable** (`persistent_goal`) rend les échanges bruts à l'hôte, qui
  lit l'attribution lui-même avec `speech_attributions`.
- **Rien n'est reconnu ici** : ni empreinte, ni diarisation. Le contrat reçoit ce que l'hôte atteste.
