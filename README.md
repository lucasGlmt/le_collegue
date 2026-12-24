# Le collègue
> Proactif agent IA

Un agent proactif agit sans qu'on lui demande, en fonction de sa mission.

## Structure

- `engine` : la lib. Un `Engine` se réveille, demande quoi faire à un `Brain`, exécute des `Skill`, note tout dans un journal, puis se rendort. On peut lui écrire à tout moment, ce qui le réveille
- `llm` : les cerveaux basés sur un LLM. `LlmBrain` fonctionne avec tout fournisseur qui implémente `Llm` ; `Mistral` (par défaut), `OpenAi` et `Anthropic` sont disponibles
- `plugins` : l'interface des plugins, qui décrivent leurs réglages et n'ont accès qu'à ce qu'on leur donne, et les connecteurs Telegram, Google Agenda, Prometheus, E-mail et MCP
- `skills` : ce que les agents savent faire, travailler sur les fichiers d'un dossier et lire des pages web
- `store` : la sauvegarde des collègues, des missions et du journal dans une base SQLite, mise à jour automatiquement à l'ouverture
- `api` : l'API. Un `Supervisor` fait tourner un agent par mission, et des routes HTTP permettent de les administrer
  - Chaque collègue a une conversation privée qui ne se termine jamais. Il s'y réveille au plus toutes les 15 minutes, ou dès qu'on lui écrit
  - On lui confie des missions en lui parlant. Créer, modifier, reprendre ou arrêter une mission demande un accord, la mettre en pause non
  - Ses notes sont sa mémoire : il y garde ce qu'on lui dit de durable, et toutes ses missions les lisent. On peut les relire, les corriger et les effacer dans l'app
  - Le canal Général (`/v1/general/messages`) écrit à tous les collègues actifs, ou seulement à ceux nommés, comme `@Ada`
  - `/v1/updates` garde la connexion ouverte et dit aussitôt ce qui a changé (Server-Sent Events). À chacun de relire ensuite ce qui l'intéresse.
- `server` : ce dont l'API a besoin pour être servie sans risque : jeton, adresse d'écoute, noms de domaine acceptés
- `protocol` : les types échangés avec l'API, partagés par le serveur et ses clients
- `typeset` : les PDF, produits à partir de documents [Typst](https://typst.app) sans rien atteindre d'autre que les fichiers du dossier de travail
- `chart` : ce que les messages contiennent d'autre que du texte, les fichiers et les graphiques. Ces derniers sont dessinés de la même façon dans l'app et sur Telegram, avec la police [Inter](chart/fonts/Inter-LICENSE)
- `client` : de quoi appeler l'API en Rust, et une fausse API (`Demo`) aux données inventées
- `app` : l'app de bureau, en gpui

## Développement

On travaille sur la branche `develop`. À chaque push, GitHub Actions (`.github/workflows/ci.yml`) vérifie le format, clippy et les tests, comme pour les pull requests.

Fusionner `develop` dans `main` met en ligne une nouvelle version. Après les mêmes vérifications, la CI construit, démarre et publie :

- l'image du conteneur, pour arm64 et amd64 : `ghcr.io/lucasglmt/le_collegue:latest`
- l'app de bureau, pour Windows et Linux (x86-64) : [app-latest](https://github.com/lucasGlmt/le_collegue/releases/tag/app-latest)

Rien n'est publié si l'une d'elles échoue.

L'app macOS se publie depuis un Mac (puce Apple), car GitHub manque souvent de machines pour elle. Une fois la CI terminée, sur `main` et au commit publié :

```bash
just publish-macos
```

Chaque nouvelle publication retire l'app macOS précédente, qui ne correspondrait plus au serveur : il faut donc relancer cette commande.

Chaque version de l'image a aussi une étiquette `sha-…`, du nom de son commit, pour y revenir.

```bash
cargo test --workspace
cargo run -p engine --example inbox
cargo doc --workspace --no-deps --open
```

Pour lancer un vrai agent, copie le modèle de configuration et mets ta clé dans `.env`, que git ignore :

```bash
cp -n .env.example .env
```

Puis :

```bash
cargo run -p llm --example agent
```

Pour un agent qui surveille un dossier et se réveille chaque minute, jusqu'à `Ctrl+C` :

```bash
cargo run -p llm --example watch -- <dossier>
```

Il se sauvegarde dans la base `.le_collegue/agents.db` et reprend où il en était au lancement suivant. Supprime cette base pour repartir de zéro.

Ces exemples envoient au fournisseur les noms des fichiers du dossier regardé (et son chemin, pour `watch`). Ils se règlent par ces variables, dans `.env` ou dans le terminal (qui est prioritaire) :

| Variable | Rôle |
|---|---|
| `LLM_PROVIDER` | `mistral` (par défaut), `openai` ou `anthropic` |
| `LLM_MODEL` | Un autre modèle que celui par défaut du fournisseur |
| `LLM_INPUT_PRICE`, `LLM_OUTPUT_PRICE` | Prix du modèle en dollars par million de tokens, lus et écrits (ex. `0.15` et `0.60`), à la place de ceux publiés. Les deux ou aucun |
| `MISTRAL_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` | La clé du fournisseur choisi |

## App de bureau

Pour travailler sur l'interface sans API ni LLM, avec une mission inventée dans chaque situation :

```bash
cargo run -p app -- --demo
```

Pour l'utiliser avec la vraie API :

```bash
cargo run -p app
```

Au démarrage, l'app vérifie sa connexion, puis s'ouvre ou demande l'adresse du serveur et sa clé privée (l'`API_TOKEN` du serveur). Ce qui marche est retenu dans le trousseau du système. « Se déconnecter », dans Administration, l'en retire. Hors de cette machine, le serveur doit être en HTTPS avec un certificat reconnu : l'app refuse d'envoyer la clé autrement.

### Installer l'app

Télécharge-la depuis la version de la même branche que ton serveur (voir Développement). Ni adresse ni clé n'y sont incluses, et elle ne lit pas `.env` : chacun saisit les siennes.

| Système | Fichier | Installation |
|---|---|---|
| macOS 13 ou plus, puce Apple | `.dmg` | Ouvre-le et glisse l'app dans Applications |
| Windows 10 ou 11 | `.zip` | Extrais `le-collegue.exe` où tu veux, il n'y a rien à installer |
| Ubuntu 24.04, Debian 13 ou plus récents | `.deb` | `sudo apt install ./le-collegue-linux-x86_64.deb` |
| Autre Linux | `.tar.gz` | Copie le contenu de `usr` dans `~/.local` |

Elle n'est pas signée par une identité vérifiée, ce qui est payant. Chaque système prévient donc à sa façon :

- macOS la bloque à la première ouverture : autorise-la dans Réglages Système > Confidentialité et sécurité > « Ouvrir quand même ». Après une mise à jour, il peut demander le mot de passe de la session pour lui rendre l'accès au trousseau
- Windows affiche « Windows a protégé votre ordinateur » : clique sur « Informations complémentaires », puis « Exécuter quand même »

`SHA256SUMS` permet de vérifier les fichiers. Sous Linux, un trousseau comme GNOME Keyring doit être présent, sinon la connexion est à saisir à chaque lancement.

Pour la fabriquer toi-même, sur le système voulu :

```bash
just app-macos
```

```bash
just app-linux
```

```bash
just app-windows
```

### Réglages de développement

En développement, `cargo run` lit `.env` et saute le formulaire si `API_TOKEN` y est. Ces variables, facultatives, passent avant le trousseau :

| Variable | Rôle |
|---|---|
| `API_TOKEN` | Le même que pour l'API. Il ouvre tout : garde-le comme un mot de passe |
| `API_URL` | L'API si elle est sur un serveur, comme `https://collegue.example.com` |
| `API_ADDRESS` | Sinon, son adresse sur cette machine, `127.0.0.1:3000` par défaut |

L'app s'ouvre sur le canal Général. Chaque collègue a son canal, avec un point orange s'il attend ton accord. Le nombre à côté d'un canal compte les messages non lus : l'API les retient, même quand l'app est fermée. Écrire un message n'approuve jamais rien : il faut cliquer sur « Approuver ».

Le bouton « + » ajoute un collègue, avec son nom, son rôle et ses consignes. Il les suit dans sa conversation et dans toutes ses missions. « Configurer », dans le menu « … » de son canal, les modifie : elles comptent dès sa prochaine décision.

Un collègue connaît ses missions. Demande-lui dans son canal d'en exécuter une ou de répondre à sa question : il la réveille tout de suite. Ce que ses missions t'écrivent, te demandent ou terminent arrive dans ce même canal, avec un lien vers la mission. Seuls les accords se donnent sur la mission elle-même.

Un travail en plusieurs étapes devient un sprint. Le collègue annonce son plan dans un message qui se met à jour : ce qui est fait, ce qui est en cours et ce qui reste. Il est alors « Occupé », mais lit toujours ce que tu lui écris, entre deux actions : tu peux le corriger ou l'arrêter. Après 100 actions d'affilée, le sprint est interrompu et il te demande s'il doit continuer.

« Administration », en bas à gauche, montre ce qui concerne tout le monde, en cinq onglets : les dépenses et les plafonds, les connecteurs, les sites toujours autorisés, l'apparence, et les réglages (la langue et le serveur).

Dans `app/src` :

- `screens` : un fichier par écran. Un écran affiche l'état et transforme les clics en actions
- `components` : les morceaux d'écrans. Ils affichent ce qu'on leur donne, sans connaître ni l'API ni l'état
- `state` : les données affichées. C'est le seul endroit qui appelle l'API, en arrière-plan
- `shell.rs` : l'écran de démarrage, qui mène au formulaire de connexion ou à l'app
- `theme` : les thèmes et l'apparence choisie, et `labels.rs` : comment les données sont dites
- `i18n.rs` et `i18n/<langue>/app.ftl` : les textes, voir ci-dessous

### Notifications

Quand l'app est derrière d'autres fenêtres, un message, une demande d'accord ou une question d'un collègue s'affiche comme une notification du système. Un clic ouvre le bon canal ou la bonne mission. Il n'y en a qu'une par collègue, la dernière, et elle disparaît une fois lue. À la première, macOS demande ton autorisation ; elles se règlent ensuite dans les réglages du système. L'app doit être ouverte : sinon, utilise Telegram.

### Textes et traductions

Aucun texte visible n'est écrit dans le code. Tous sont dans `app/i18n/<langue>/app.ftl`, au format [Fluent](https://projectfluent.org), en français et en anglais. Le ton à suivre est décrit au début de chaque fichier.

- **Changer un texte** : modifie-le dans le fichier de sa langue
- **Ajouter un texte** : écris-le dans toutes les langues, puis utilise-le avec `tr!("ma-cle", nom = valeur)`
- **Ajouter une langue** : traduis une copie du fichier anglais, puis ajoute-la à `Language` dans `i18n.rs`

Le code ne compile pas si un texte n'existe pas ou s'il lui manque une valeur. Les tests échouent si une langue est incomplète, si un texte ne sert plus, ou si un texte est resté dans le code.

L'app suit la langue du système, sauf si une autre est choisie dans Administration. Les plugins ont leurs propres textes, dans `plugins/i18n` : le serveur les envoie dans toutes les langues et l'app choisit. Sur Telegram, le bot suit la langue de Telegram.

### Apparence

Le thème, la police, sa taille et la couleur d'accent se choisissent dans Administration et s'appliquent aussitôt. Ils sont propres à chaque ordinateur, dans `appearance.json`, à côté de la langue (sur macOS, `~/Library/Application Support/le-collegue`) :

```json
{
  "version": 1,
  "theme": "catppuccin_mocha",
  "font": { "family": "Inter", "size": 15 },
  "colors": { "accent": "#7c3aed" }
}
```

Toutes les clés sont facultatives. Une valeur invalide est ignorée sans perdre les autres, et une clé inconnue est conservée. Si la police n'est pas installée, celle du système la remplace.

- **Ajouter une clé** : lis-la dans `app/src/theme/appearance.rs`, avec sa valeur par défaut, puis applique-la dans `apply` (`app/src/theme/mod.rs`)
- **Ajouter un thème** : ajoute-le à `ThemeId` dans `app/src/theme/themes.rs`. Les tests vérifient que ses textes sont assez contrastés

Les thèmes Catppuccin viennent de [gpui-component](https://github.com/longbridge/gpui-component/tree/main/themes) (Apache 2.0).

Pour ajouter un écran : un fichier dans `screens`, une variante dans `route.rs` et une ligne dans la fonction `open` de `app_view.rs`. Les boutons, champs et listes viennent de [gpui-component](https://gpui-kit.com).

## API

L'API exige un jeton secret. Ajoute-le une fois à `.env`, avec la configuration ci-dessus :

```bash
printf '\nAPI_TOKEN=%s\n' "$(openssl rand -hex 32)" >> .env
```

Puis :

```bash
cargo run -p api
```

La documentation interactive est sur <http://127.0.0.1:3000/docs>, et sa description OpenAPI sur `/openapi.json`. Les deux sont générées à partir du code des routes, et lisibles sans jeton. Pour essayer les autres routes, clique sur « Authorize » et colle le jeton.

| Variable | Rôle |
|---|---|
| `API_TOKEN` | Jeton que les clients doivent envoyer (`Authorization: Bearer …`), obligatoire, 32 caractères minimum |
| `API_ADDRESS` | Adresse d'écoute, `127.0.0.1:3000` par défaut |
| `API_HOST` | Nom de domaine de l'API si elle en a un, servi en HTTPS par un proxy, sans `https://`, ou son adresse IP dans un VPN |
| `API_DATABASE` | Base SQLite, `.le_collegue/api.db` par défaut |
| `WEB_SITES` | Sites que les agents lisent sans demander, séparés par des virgules (ex. `lemonde.fr,rust-lang.org`), aucun par défaut |
| `WORKSPACE_DIR` | Seul dossier dont les agents voient les fichiers, `.le_collegue/workspace` par défaut |

L'API ne chiffre rien elle-même : elle n'accepte donc que des adresses locales. Pour y accéder d'ailleurs, voir Conteneur.

Les agents peuvent lister, lire et créer des fichiers dans ce dossier, et en tirer des PDF (voir Documents). En remplacer un demande un accord, sauf si le collègue l'a créé lui-même et que personne ne l'a modifié depuis (c'est retenu dans `.created_by_agents.json`). Ils peuvent aussi lire des pages web publiques : avec ton accord à chaque fois, sauf sur les sites de `WEB_SITES` et ceux que tu autorises depuis l'app (« Toujours autoriser… » sur une demande, à retirer dans Administration). Une page que tu as acceptée n'est pas redemandée au même agent, tant que le serveur tourne. Pour les mails, voir E-mail. Ce qu'ils lisent est envoyé au fournisseur du LLM.

Pour ajouter un skill à tous les agents, voir `api/src/factory.rs`. Pour ajouter une route, voir `api/src/routes/mod.rs`.

### Projets

Un travail qui aboutit à un document, ou que plusieurs collègues se partagent, appartient à un projet. Le collègue l'ouvre lui-même, ou reprend celui qui existe déjà : deux projets ne peuvent pas avoir le même nom. Un projet a un historique : qui a fait quoi, et quand. Il est déduit des actions réelles, donc un collègue ne peut pas l'embellir : seules ses notes (`noted`) sont son avis.

- Tous les collègues qui travaillent sur le projet voient cet historique, avec tes demandes mot pour mot.
- Dans une conversation, le projet se referme dès que le collègue attend ton message : la suite n'y entre que s'il le rouvre.
- Pour désigner un projet sans ambiguïté, écris `/` suivi de son nom : « continue /Bilan des ventes ». Le projet s'ouvre aussitôt pour les collègues à qui tu parles. Si tu en cites plusieurs, le collègue choisit. L'app suggère les noms après `/`, et ceux des collègues après `@` dans « Général ».
- L'historique reste quand un collègue est supprimé. Supprimer un projet efface son historique, et son dossier seulement si tu le demandes.

Chaque projet a aussi un dossier dans le dossier de travail, par exemple `projets/ventes-t1-3f2a9c01/` :

| Emplacement | Contenu |
|---|---|
| `projet.md` | Tes demandes, les sources lues et les livrables. Écrit par le serveur |
| `sources/` | Une copie des fichiers lus, tels qu'ils étaient à la dernière lecture. Écrit par le serveur |
| `travail/` | Les brouillons, dont les documents Typst |
| `livrables/` | Ce qui est pour toi, dont les PDF |
| `ressources/` | Ce que tu donnes aux collègues pour expliquer le projet : consignes, exemples, documents |

Les collègues qui travaillent sur un projet savent ce que contient `ressources/`, et ont pour consigne de lire ce qui peut les aider avant de commencer. Ils ne peuvent pas modifier ce dossier. Ils lisent les textes, les PDF, les documents Word (`.docx`) et les classeurs Excel (`.xlsx`), sans leur mise en page ni leurs images : un PDF scanné ne leur dit donc rien. Un classeur trop grand (plus de 1 Mio de texte) est refusé plutôt que lu en partie.

Les collègues ne peuvent pas modifier `projet.md` ni `sources/` : le relecteur compare donc le document aux données qui ont vraiment servi. Les pages web lues sont citées, pas copiées. Un projet plus ancien reçoit son dossier à sa prochaine utilisation.

`GET /v1/projects` les liste avec leur dossier, `GET /v1/projects/{id}/history` lit un historique et `DELETE /v1/projects/{id}` supprime un projet, avec son dossier si `?files=true`. `POST /v1/projects` en crée un et `PUT /v1/projects/{id}/name` le renomme : son dossier garde son nom, car des messages peuvent citer ses fichiers.

### Workspace

`GET /v1/workspace?path=ventes` liste un dossier du workspace : fichiers, sous-dossiers, taille, date et collègue responsable. Sans `path`, c'est la racine, avec tous les projets. L'app l'affiche dans « Workspace », sous « Général » ; un projet y a deux onglets, ses fichiers et son historique.

Depuis l'app, tu peux créer, renommer et supprimer des projets, des dossiers et des fichiers, écrire un texte, et ajouter des fichiers de ton ordinateur avec le bouton ou en les déposant dans la fenêtre. À la racine d'un projet, ils vont dans `ressources/`. Rien n'est remplacé sans te demander, et supprimer un projet dans l'app supprime aussi son dossier.

| Route | Effet |
|---|---|
| `PUT /v1/files?path=…` | Enregistre un fichier de 20 Mio au plus, et n'en remplace un que si `&replace=true` |
| `POST /v1/files/move` | Déplace ou renomme un fichier ou un dossier |
| `DELETE /v1/files?path=…` | Supprime un fichier, ou un dossier avec son contenu |
| `PUT /v1/workspace?path=…` | Crée un dossier |

### Relecture

Avant de rendre un document, un collègue le fait relire par quelqu'un qui ne l'a pas fait. Le relecteur reçoit tes demandes, le document (texte et images des six premières pages) et les données qui ont servi. Il ne voit ni les messages, ni les notes, ni le brouillon de l'auteur. Il ne peut que lire, jamais modifier.

L'auteur corrige ce qui est faux, puis demande une seconde relecture. Il n'y en a jamais plus de deux de suite : ce qui reste douteux t'est signalé. Le journal garde ce que le relecteur a comparé. Une relecture demande de un à sept appels au modèle, plus chers à cause des images. Si le modèle ne sait pas lire d'images, seul le texte est relu.

### Documents

Tes collègues écrivent des documents [Typst](https://typst.app) et en font des PDF : « prépare le bilan du trimestre en PDF à partir de `modeles/rapport.typ` ». Le PDF arrive dans la conversation. Un clic l'enregistre dans Téléchargements et l'ouvre. Sur Telegram, il est envoyé comme un document.

- Tout se passe dans `WORKSPACE_DIR`, partagé par tous les collègues : mets-y tes modèles, tes images, et tes polices dans un dossier `fonts`
- Les paquets de Typst Universe (`@preview/…`) ne sont pas pris en charge
- Un document a une minute pour être produit, et les fichiers sont limités à 20 Mio

### Calculs

Pour compter, un collègue écrit un petit programme JavaScript au lieu de calculer de tête : « combien a-t-on vendu par région dans `ventes.xlsx` ? ». Le programme lit lui-même les fichiers du workspace (CSV, Excel, textes), même trop longs pour être lus en entier par le modèle. Il est gardé dans le journal, et le relecteur peut en écrire aussi pour vérifier les chiffres.

Il s'exécute sans te demander, car il ne peut que lire le workspace et répondre : pas de réseau, pas de commandes, pas d'écriture. Chaque programme a son propre processus, sans les clés du serveur, arrêté après 20 secondes ou au-delà de 256 Mio de mémoire.

### Plusieurs comptes

Google Calendar, Prometheus, E-mail et MCP acceptent plusieurs comptes : « Ajouter un compte… », dans Administration > Connecteurs, demande un nom et ses propres réglages. « Compte… » le renomme et choisit les collègues qui peuvent s'en servir, tous par défaut. Un collègue ne voit ni les outils ni les alertes des autres comptes. Telegram est fait pour toi : il n'a qu'un compte.

### E-mail

Tes collègues lisent la boîte de réception sans rien y modifier, et envoient des mails avec ton accord à chaque fois. Dans l'app, Administration > Connecteurs > E-mail > « Configurer… » : l'adresse, le mot de passe et les deux serveurs, sous la forme `hôte` ou `hôte:port` (993 et 465 par défaut). La connexion est toujours chiffrée. Gmail exige un [mot de passe d'application](https://myaccount.google.com/apppasswords). « Tester » se connecte aux deux serveurs sans rien envoyer.

Les variables `MAIL_*` des versions précédentes sont reprises une seule fois, au premier démarrage. Elles ne servent plus ensuite : tu peux toutes les retirer.

### MCP

Tes collègues utilisent les outils de n'importe quel serveur [MCP](https://modelcontextprotocol.io) joignable par HTTP. Dans l'app, Administration > Connecteurs > MCP > « Configurer… » : un nom, l'adresse et, s'il en faut un, le jeton (envoyé dans `Authorization: Bearer`).

| Service | Adresse | Jeton |
|---|---|---|
| n8n | l'adresse de production du nœud « MCP Server Trigger », une fois le workflow activé | celui de son authentification « Bearer » |
| GitHub | `https://api.githubcopilot.com/mcp/` | un [jeton d'accès personnel](https://github.com/settings/personal-access-tokens), limité aux dépôts utiles |

Aucun outil n'est donné au départ : « Outils… » choisit lesquels, et chaque utilisation te demande ton accord, sauf si tu coches « Sans demander votre accord ». N'active que les outils utiles : leur description est envoyée au LLM à chaque étape. « Tester » relit la liste des outils ; un nouvel outil reste désactivé. Ce que répondent les outils est aussi envoyé au LLM, et peut contenir des consignes écrites par d'autres : garde l'accord pour ce qui modifie quelque chose.

L'adresse peut être en `http://` pour un serveur joint par un VPN. Les serveurs qui exigent OAuth ou un en-tête particulier ne sont pas pris en charge.

### Telegram

Le canal Général peut aussi vivre dans une conversation avec un bot Telegram :

1. Sur Telegram, écris `/newbot` à @BotFather, qui te donne la clé du bot
2. Dans l'app, Administration > Connecteurs > Telegram > « Configurer… » : colle la clé, « Tester », puis « Enregistrer »
3. Clique sur « Relier », puis sur Démarrer dans Telegram

Ce que tu écris au bot arrive dans Général, et ce que tes collègues y répondent t'est envoyé, même s'ils le font en privé ou après avoir interrogé une mission. Ils peuvent aussi t'y prévenir directement, depuis une conversation privée ou une mission : « chaque matin, envoie-moi la météo sur Telegram ».

Pour écrire à un seul collègue, réponds à l'un de ses messages marqués « en privé », avec le geste « Répondre » de Telegram. Ta réponse arrive dans votre conversation privée, et la suite t'est envoyée sur Telegram jusqu'à ce que tu écrives depuis l'app. Un message écrit sans répondre va dans Général, donc à tous.

Quand un collègue a besoin de ton accord, la demande arrive aussi sur Telegram, avec son contenu exact et deux boutons, « Approuver » et « Refuser ». La première réponse compte, sur Telegram ou dans l'app, et la demande affiche ensuite ce qu'elle est devenue. Un contenu trop long pour un message est joint en fichier. Qui a accès à ton compte Telegram peut donc donner ces accords : protège-le, par exemple avec la validation en deux étapes.

Les messages que tu écris dans l'app ne sont pas recopiés sur Telegram. Le bot n'écoute que la conversation reliée. Les graphiques y sont envoyés en images, et les fichiers en documents. Ces messages passent par les serveurs de Telegram, et la clé du bot est enregistrée dans la base du serveur.

### Google Agenda

Tes collègues peuvent consulter ton agenda (« je suis libre quand jeudi ? ») et y ajouter des événements, avec ton accord à chaque fois. Ils y accèdent par un compte de service : un compte technique, gratuit, avec lequel tu partages l'agenda.

1. Sur [Google Cloud](https://console.cloud.google.com), crée un projet, puis active [l'API Google Calendar](https://console.cloud.google.com/apis/library/calendar-json.googleapis.com)
2. Dans [Comptes de service](https://console.cloud.google.com/iam-admin/serviceaccounts), crée un compte, sans aucun rôle. Ouvre-le, puis Clés > Ajouter une clé > JSON : un fichier est téléchargé
3. Dans [Google Agenda](https://calendar.google.com), ouvre les paramètres de ton agenda, puis partage-le avec l'adresse du compte (`client_email` dans le fichier). Choisis « Apporter des modifications aux événements », ou « Voir tous les détails » pour la lecture seule
4. Dans l'app, Administration > Connecteurs > Google Calendar > « Configurer… » : ton adresse Gmail, puis tout le contenu du fichier. « Tester », puis « Enregistrer »

Supprime ensuite le fichier : il donne accès à l'agenda. La clé est enregistrée dans la base du serveur. Le titre, le lieu et l'heure des événements consultés sont envoyés au fournisseur du modèle. Les collègues n'invitent personne, et ne modifient ni ne suppriment rien. Les heures sont celles du serveur (`TZ`).

### Prometheus

Tes collègues peuvent chercher une métrique, l'interroger en PromQL et consulter les alertes, sans rien pouvoir modifier. Dans l'app, Administration > Connecteurs > Prometheus > « Configurer… » : son adresse, telle que le serveur du Collègue la voit, comme `http://10.0.0.1:9090`. Si les deux tournent dans des conteneurs du même réseau Docker, c'est `http://prometheus:9090`. Les mots de passe ne sont pas pris en charge.

- « Chaque matin à 9 h, résume l'utilisation de mon logiciel, avec un graphique »
- « Quand une alerte se déclenche, cherche la cause et préviens-moi »

Les seuils restent dans Prometheus : sans [règles d'alerte](https://prometheus.io/docs/prometheus/latest/configuration/alerting_rules/), aucun réveil. Alertmanager n'est pas nécessaire. Les métriques consultées sont envoyées au fournisseur du modèle.

### Réveils

Un agent choisit quand il se réveille. Il peut aussi suivre des signaux : le serveur regarde chaque minute s'il y a du nouveau, sans rien demander au LLM, et ne réveille que les agents concernés. Il suffit de le demander à un collègue : « préviens-moi quand Paul m'écrit », « prépare-moi un point avant chaque rendez-vous ».

| Signal | Quand |
|---|---|
| `new_mail` | un mail arrive dans la boîte de réception, si un compte E-mail est configuré |
| `event_soon` | un événement de l'agenda commence dans moins de 30 minutes |
| `calendar_changed` | un événement des 3 prochains mois est ajouté, modifié ou supprimé par quelqu'un d'autre qu'un collègue |
| `alert_firing` | une alerte de Prometheus se déclenche |
| `alert_resolved` | une alerte de Prometheus a cessé depuis 5 minutes |

Ce qui arrive pendant que le serveur est arrêté est signalé à son redémarrage. Chaque signal suivi coûte au moins une demande au LLM : un agent qui suit les mails se réveille à chaque arrivée, même pour une publicité.

### Engagements et point du jour

Quand un collègue dit « je te l'envoie jeudi », il note cet engagement, avec le moment de s'y mettre et l'échéance. Le serveur le réveille à ces deux moments, puis une fois par jour tant qu'il est en retard. Les engagements en cours sont affichés dans son canal privé, au-dessus du champ de texte.

Un collègue peut aussi proposer de lui-même. C'est désactivé au départ : choisis l'heure dans « Configurer », ou avec `PUT /v1/colleagues/{id}/round`. Du lundi au vendredi, à cette heure, il regarde les missions, les projets, ses engagements et les fichiers. Pendant ce point du jour :

- il lit et prend des notes, mais ne peut rien faire d'autre ;
- il envoie un message au plus, ou aucun s'il n'a rien d'utile à proposer ;
- il s'arrête après 10 actions, et son plafond de dépenses s'applique.

Il n'y en a pas ce jour-là s'il est occupé à cette heure, ou si le serveur redémarre plus de 2 heures après. L'heure est celle du serveur.

### Dépenses

L'API note ce que consomme chaque demande au LLM, et l'estime en dollars d'après les prix publiés du modèle. L'app l'affiche dans « Administration » : par jour, par collègue et par mission.

On peut y donner un plafond mensuel à un collègue, pour sa conversation et toutes ses missions. Une fois le plafond atteint, il prévient et s'arrête jusqu'au mois prochain, ou jusqu'à ce qu'on le change. Sa dernière demande peut le dépasser un peu.

Les prix sont dans `llm/src/price.rs`. Pour un modèle qui n'y est pas, ou si un prix a changé, règle `LLM_INPUT_PRICE` et `LLM_OUTPUT_PRICE`. Sans prix, les demandes sont comptées mais pas leur coût, et les plafonds sont refusés.

### Sauvegardes

Le serveur copie sa base une fois par jour dans `backups/`, à côté d'elle (`.le_collegue/backups/api-2026-12-24.db`, ou `/data/backups/` dans le conteneur), et garde les 14 dernières copies. Il en fait aussi une avant chaque mise à jour qui change la base (`api.db.v14-….bak`) ; celles-là ne sont jamais supprimées.

Pour revenir à une copie : arrête le serveur, supprime `api.db-wal` et `api.db-shm` s'ils existent, remplace `api.db` par la copie, puis redémarre. Ce qui a été fait depuis est perdu.

Ces copies sont sur le même disque et ne contiennent pas les fichiers du workspace : copie aussi le dossier ailleurs de temps en temps. Elles contiennent les mêmes secrets que la base, comme les mots de passe des comptes.

## Conteneur

L'image contient l'API. Elle est publiée sur `ghcr.io/lucasglmt/le_collegue` (voir Développement), à mettre à la place de `le-collegue` dans les commandes suivantes. Pour la construire toi-même :

```bash
docker build -t le-collegue .
```

L'image est faite pour le type de processeur de la machine qui la construit : construis-la sur le serveur, ou ajoute `--platform linux/amd64` depuis un Mac récent pour un serveur classique (c'est plus long). S'il manque de la mémoire, ajoute `--build-arg JOBS=2`.

Les réglages viennent de `.env`, qui n'est jamais copié dans l'image. Les `-e` remplacent les siens s'il contient ces variables :

```bash
docker run -d --name le-collegue --restart unless-stopped --stop-timeout 20 \
  --env-file .env -e API_ADDRESS=0.0.0.0:3000 \
  -e API_DATABASE=/data/api.db -e WORKSPACE_DIR=/data/workspace -e TZ=Europe/Paris \
  -p 127.0.0.1:3000:3000 -v le-collegue:/data \
  --read-only --cap-drop ALL --security-opt no-new-privileges \
  le-collegue
```

- Dans `.env`, n'entoure pas les valeurs de guillemets : Docker les garderait
- Garde `127.0.0.1:` devant le port : sans lui, Docker l'ouvre à tout le réseau, sans chiffrement
- La base et les fichiers des agents sont dans le volume `le-collegue`, à sauvegarder. Le programme tourne sans être root : si tu montes un dossier à la place, donne-le à l'utilisateur 65532
- `TZ` est le fuseau horaire des agents, UTC par défaut

Pour y accéder avec l'app de bureau, mets devant un proxy qui chiffre et transmet le nom demandé, comme Caddy :

```
collegue.example.com {
    reverse_proxy 127.0.0.1:3000
}
```

Ajoute `-e API_HOST=collegue.example.com` à la commande `docker run`, puis connecte l'app à `collegue.example.com`.

À travers un VPN qui chiffre déjà, comme WireGuard, le proxy est inutile. Pour un serveur à l'adresse `10.8.0.1` du VPN, publie le port sur elle seule (`-p 10.8.0.1:3000:3000`), ajoute `-e API_HOST=10.8.0.1`, puis connecte l'app à `http://10.8.0.1:3000`, avec `http://` et le port. Ne le fais pas sur un simple réseau local ou Wi-Fi : le jeton y serait lisible.

Sans nom de domaine ni VPN, passe par un tunnel SSH et connecte l'app à `localhost` :

```bash
ssh -N -L 3000:127.0.0.1:3000 <serveur>
```
