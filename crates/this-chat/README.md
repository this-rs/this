# this-chat

Bibliothèque de conversation pour une interface de harnais. `Fil` consomme les événements bornés du harnais, sans transport. Les repères `Etape::Tour` correspondent aux tours effectivement annoncés ; un rejeu numéroté ne doit pas les redoubler.

## Composeur

Avec la feature `ui`, `Composeur` et `CSS_COMPOSEUR` permettent de partager le composeur texte entre des interfaces Leptos, sans importer l'application Studio ou Atelier :

- fournir le brouillon, une référence au champ, l'invitation et les signaux de disponibilité/activité ;
- brancher `on_send` sur l'envoi normal (ou la file), `on_flux` sur une intervention et `on_stop` sur l'arrêt, si l'hôte le permet ;
- fournir les vrais sélecteurs et actions de l'hôte dans `outils`, sur la même rangée que les boutons ;
- injecter `CSS_COMPOSEUR` avec les jetons de l'hôte (`--tc-ink`, `--tc-muted`, `--tc-accent`, `--tc-line`, `--tc-glass`).

Entrée envoie, Maj+Entrée insère une ligne, Cmd/Ctrl+Entrée envoie dans le flux si branché. Une composition IME n'envoie rien. Le raccourci d'arrêt, les pièces jointes, le mode vocal, l'identité, les permissions et la persistance restent pilotés par l'hôte. Le composant ne parle ni à un modèle ni à un service.
