# Service de comptes : permissions et administration (C2b)

Le serveur `this-account-server` tient les comptes, les droits et l'administration. Cette page
décrit le modèle de permissions, l'API `/v1/admin/*` et l'amorçage du premier admin.

## Le modèle de permissions (unique)

Celui de l'Atelier (`droits.rs`) : **personne → service → rôle**. Un rôle est tenu par la
**personne** (le compte), jamais par l'appareil : retirer un rôle coupe tous ses appareils.

| Service   | Rôles / droits                                             |
|-----------|-------------------------------------------------------------|
| `account` | `admin`, `membre` (rôles de base ; tout compte naît membre) |
| `voix`    | `voix.utiliser`, `voix.cloner`                              |
| `atrium`  | `atrium.relais`                                             |
| `llm`     | `llm.utiliser`                                              |
| `forge`   | `forge.build` (**réservé** : la forge est reportée, C10)    |

Un droit s'écrit `service.rôle`. Le catalogue est `this_account::droits` (pur).

- **Persistance et décision** : l'IAM matérialisé de `this` (`src/storage/iam.rs`), dans le
  même store obrain que les comptes. Principal = id du compte, portée = service.
- **Dans les jetons** : `roles` = les rôles de base tenus ; `scopes` = les droits du service de
  l'audience (un jeton `aud=voix` ne porte que `voix.*`), tous les droits pour `aud=account`.
  Le STS relit les droits à **chaque refresh** (`AnnuaireVerification::relire_identite_pour`) :
  un retrait prend effet au refresh suivant (au plus la durée de vie du jeton d'accès).
- **Côté consommateurs** : `roles` alimente `AuthContext::User.roles` (donc `HasRole` des
  politiques de descripteur) ; les `scopes` se vérifient sans appel réseau.
- `tenant_id` = l'id du compte (locataire personnel).

## L'annuaire des services (`GET /v1/me/services`)

L'app n'a aucune configuration locale : le serveur lui remet les adresses. Seul l'**opérateur**
les règle, dans la configuration YAML du serveur (relue au démarrage ; vide par défaut) :

```yaml
services:
  - id: voix                      # a-z, 0-9, _ et -
    url: https://voix.exemple.fr  # https ; http seulement vers localhost, 127.0.0.1, [::1]
  - id: llm
    url: https://llm.exemple.fr/v1
    default_model: mon-modele     # facultatif
  - id: forge
    url: https://forge.exemple.fr
  - id: voix-secours
    url: https://voix2.exemple.fr
    audience: voix                # par défaut : l'id
```

Une adresse avec identifiants, paramètres ou fragment, une audience inconnue, un doublon ou un
champ inattendu empêchent le démarrage. L'**audience** fixe le droit exigé (non réglable) :
`voix` → `voix.utiliser`, `llm` → `llm.utiliser`, `forge` → `forge.build`, `atrium` →
`atrium.relais`. Un id qui est lui-même l'un de ces quatre noms doit garder son audience.

La réponse (jeton `aud=account`) ne liste que les services permis, sans aucun secret :

```json
{"services":[{"id":"llm","url":"https://llm.exemple.fr/v1","audience":"llm","default_model":"mon-modele"}]}
```

Le jeton s'obtient ensuite par `POST /v1/me/service-token` (`{"aud":"llm"}`). Pour `llm` et
`forge`, il n'est émis et rafraîchi qu'avec le droit (sinon 422 `account.audience_refusee`).

## Amorçage du premier admin (CLI, pas l'API)

```text
this-account-server admin grant  <config.yaml> --pseudo <pseudo> [--right account.admin]
this-account-server admin revoke <config.yaml> --pseudo <pseudo> [--right account.admin]
this-account-server admin rights <config.yaml> --pseudo <pseudo>
```

1. La personne s'inscrit normalement (téléphone + code).
2. **Serveur arrêté** (le store obrain est ouvert en verrou exclusif), l'opérateur lance
   `admin grant`. Un pseudo inconnu est refusé (aucun compte n'est créé).
3. Redémarrer, puis se reconnecter : le jeton porte `roles: ["admin", "membre"]`.

Chaque commande écrit une entrée d'audit `cli.droit.accorde` / `cli.droit.retire`.

## `/v1/admin/*`

Rôle `admin` obligatoire, relu dans l'IAM à chaque requête (403 `account.admin_requis` sinon ;
un retrait du rôle ferme la console à l'instant). Les gestes **destructeurs** exigent une
vérification d'identité de moins de 10 minutes (`ext.auth_time` du jeton, posé à la
connexion par code, jamais rafraîchi) : sinon 401 `account.reauth_requise`, et l'admin se
reconnecte. Le dernier admin actif ne peut ni se suspendre, ni se supprimer, ni perdre son
rôle (412 `account.dernier_admin`).

| Route | Geste | Ré-auth |
|-------|-------|---------|
| `GET /v1/admin/users?q=&offset=&limit=` | liste paginée, recherche (pseudo, id, identifiant) | |
| `GET /v1/admin/users/{id}` | détail (droits, identifiants masqués, appareils, identités) | |
| `POST …/{id}/suspend` | suspend, révoque toutes les sessions | oui |
| `POST …/{id}/reactivate` | réactive | |
| `DELETE …/{id}` | clôture avec rétention de 30 jours (`purge_after`), sessions et appareils révoqués | oui |
| `GET …/{id}/devices`, `DELETE …/{id}/devices/{device}` | voir, révoquer | oui (révoquer) |
| `GET …/{id}/identities`, `DELETE …/{id}/identities/{kind}/{subject}` | voir, détacher | oui (détacher) |
| `GET/POST …/{id}/rights`, `DELETE …/{id}/rights/{service.rôle}` | voir, attribuer, retirer | oui (retirer) |
| `POST …/{id}/sessions/revoke` | tout révoquer | oui |
| `GET /v1/admin/rights` | catalogue des droits | |
| `GET/POST /v1/admin/invitations`, `POST …/{id}/expire` | invitations à droits pré-attachés | |
| `GET /v1/admin/audit?action=&account=&author=&since=&until=&offset=&limit=` | journal filtrable | |
| `GET /v1/admin/verification-codes` | codes simulés en cours, par identifiant masqué | |

**Audit** : chaque geste écrit `admin.*` avec `auteur` (l'admin), `compte` (la cible) et
`details.avant` / `details.apres`. `GET /v1/admin/verification-codes` est la **seule** route
qui expose un code de vérification simulé ; sa lecture est elle-même auditée
(`admin.codes.lus`, identifiants masqués, jamais les codes).

**Invitations** : `POST /v1/admin/invitations {rights, expires_in_secs?, note?}` rend le
secret une seule fois (seul son haché est gardé). Il se présente à l'inscription
(`invitation` dans `POST /v1/auth/signup`) ou par un compte existant
(`POST /v1/me/invitation`). Usage unique ; expirée par l'échéance ou par un admin.

Limite connue : suspendre révoque les refresh et ferme `/v1/*` immédiatement, mais un jeton
d'accès `aud=voix` déjà émis reste valide jusqu'à son expiration (≤ `access_ttl_secs`) : le
service voix ne consulte pas le serveur de comptes.
