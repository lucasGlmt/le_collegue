# Connecter

Tout se passe dans l'app : Administration > Connecteurs > « Configurer… ». « Tester » vérifie vos réglages avant de les enregistrer.

Sauf Telegram, chaque connecteur accepte plusieurs comptes. « Compte… » choisit quels collègues s'en servent.

## Telegram

1. Dans Telegram, écrivez `/newbot` à @BotFather, qui vous donne une clé
2. Collez-la dans l'app et enregistrez
3. Cliquez sur « Relier », puis sur Démarrer dans Telegram

Vos messages au bot vont dans « Général ». Pour répondre à un seul collègue, utilisez « Répondre » sur son message privé. Les demandes d'accord arrivent avec deux boutons : protégez votre compte Telegram par la validation en deux étapes.

## E-mail

Il faut l'adresse, le mot de passe, et les serveurs IMAP et SMTP. Gmail exige un [mot de passe d'application](https://myaccount.google.com/apppasswords).

Vos collègues lisent la boîte de réception sans rien y modifier. Chaque envoi demande votre accord.

## Google Agenda

L'accès passe par un compte de service, gratuit :

1. Sur [Google Cloud](https://console.cloud.google.com), créez un projet et activez [l'API Google Calendar](https://console.cloud.google.com/apis/library/calendar-json.googleapis.com)
2. Dans [Comptes de service](https://console.cloud.google.com/iam-admin/serviceaccounts), créez un compte sans rôle, puis une clé JSON
3. Dans [Google Agenda](https://calendar.google.com), partagez votre agenda avec l'adresse `client_email` du fichier
4. Dans l'app, donnez votre adresse Gmail et le contenu du fichier, puis supprimez-le

Ajouter un événement demande votre accord. Vos collègues ne modifient et ne suppriment rien.

## GitHub

1. Créez un [jeton à droits limités](https://github.com/settings/personal-access-tokens/new), réservé aux dépôts voulus
2. Donnez-lui la lecture sur Actions, Contents, Issues et Pull requests, ou l'écriture sur les deux derniers pour que vos collègues puissent écrire
3. Dans l'app, donnez les dépôts, comme `moi/mon-app`, et le jeton

Vos collègues lisent issues, pull requests, fichiers, commits et logs de CI. Ils peuvent réagir seuls à un échec de CI, une issue, une pull request ou un commentaire. Créer, commenter, fermer, rouvrir ou étiqueter une issue demande votre accord, et se fait à votre nom. Les pull requests restent à vous : ils peuvent seulement les commenter.

## Prometheus

Donnez son adresse, telle que votre serveur la voit, comme `http://prometheus:9090`. Les mots de passe ne sont pas pris en charge.

Vos collègues consultent les métriques et les alertes, sans rien modifier. Les seuils restent dans vos règles Prometheus.

## MCP

Tout serveur [MCP](https://modelcontextprotocol.io) joignable par HTTP convient. Donnez un nom, l'adresse et, s'il le faut, un jeton.

| Service | Adresse | Jeton |
|---|---|---|
| n8n | celle du nœud « MCP Server Trigger », une fois le workflow activé | celui de son authentification « Bearer » |
| GitHub, pour d'autres outils que ceux du connecteur | `https://api.githubcopilot.com/mcp/` | un [jeton d'accès personnel](https://github.com/settings/personal-access-tokens) |

Aucun outil n'est actif au départ : choisissez-les dans « Outils… ». Gardez la demande d'accord pour ceux qui modifient quelque chose. OAuth n'est pas pris en charge.
