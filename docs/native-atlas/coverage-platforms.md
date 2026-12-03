# Couverture non-Apple — taxonomie anti-oubli

Plan PO : `83144009-8ed6-41fc-86b8-6a3c391a1ede` · base code `b8ccc97e` · sources datées du 03/12/2026.

Le registre [coverage-platforms.json](coverage-platforms.json) contient **50 domaines / 204 cas** : Android mobile et surfaces (Wear, Auto projeté, AAOS installé, TV, XR, ChromeOS), Windows, Linux, web, embarqué/RTOS, QNX/AUTOSAR/AGL, protocoles et tiers. Ce sont des cas distincts avec axes, exigences et recette de vérification, **pas** des résultats de banc OS ni un mandat d’implémentation.

- **Sources :** 138 URLs distinctes ; réemploi explicite de la base de 285 références, complété par des sources primaires pour les branches nouvelles. Le statut de lecture et la date restent dans chaque domaine.
- **Liens :** surface_ids relus contre les 77 surfaces existantes ; QNX et AUTOSAR restent sans surface existante, limitation nommée plutôt qu’ID inventé.
- **Statuts :** gap=183, known_contract=1, partial=7, unreviewed=13. `known_contract` signifie contrat pur connu, jamais matériel qualifié ; `partial` reste un sous-ensemble explicite.
- **Import :** racine `ecosystem: other`, IDs stables `domaine.cas`, aucun import ou changement de base effectué par cet auteur. Le coordinateur porte l’import MCP PO et les liens au code réel.
- **Version récente/incertaine :** gap explicite (XR/lunettes, permissions Android, desktop windowing, ESP Rust unstable, AGL master, releases AUTOSAR, profils fournisseurs). Revalider SDK, OS, BSP, matériel et distribution avant tout lot.
- **Limites :** pas d’exhaustivité des OEM/API/SDK fermés ; pas de contrôle d’actionneur, de permission, de signature ou d’installation. Le précédent contrat 22/85 et ses tests ne prouve pas ces ports.

Contrôles exécutés : JSON parsable, IDs uniques, 3–6 cas par domaine, statuts autorisés, champs sources complets HTTPS, axes/exigences/incertitudes non vides et références surface existantes. Aucun test Cargo, API native, appareil ou action physique exécuté.

## Dettes de catalogue, à ne pas masquer

Les extractions AOSP et W3C Permissions / Permissions Policy sont tenues séparément par le coordinateur dans `coverage-catalogs.json` : elles ne sont pas refaites ici et ne prouvent aucun backend ni éligibilité tiers. Restent notamment les catalogues complets **Windows Win32/WinRT/manifest/API contracts**, matrices **OEM** (TV, Android/AAOS, Harmony/OpenHarmony), APIs sous licence des consoles, **drivers/BSP/SoC et releases embarquées**, interfaces/versions des backends portail Linux. Les catalogues **Apple** relèvent de l’inventaire Apple séparé et ne sont pas déclarés couverts par ce fichier.

L’import doit conserver ces dettes et les cas `gap`/`unreviewed`, pas les transformer en feux verts. Une future API, un SDK mobile récent ou une entrée de catalogue demeure une question de version, rôle, distribution et support réel.
