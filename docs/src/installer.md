# Installer

Le serveur fait tourner vos collègues. L'app de bureau, ou Telegram, sert à leur parler.

## Le serveur

Il faut Docker et une clé chez Mistral, OpenAI ou Anthropic. Créez un fichier `.env`, sans guillemets autour des valeurs :

```bash
LLM_PROVIDER=mistral
MISTRAL_API_KEY=votre-clé
# Au moins 32 caractères : openssl rand -hex 32
API_TOKEN=votre-jeton
```

`LLM_PROVIDER` désigne le modèle par défaut. Ajoutez la clé d'autres fournisseurs (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`) pour [choisir aussi leurs modèles](utiliser.md#choisir-un-modèle) dans l'app.

Puis lancez le serveur :

```bash
docker run -d --name le-collegue --restart unless-stopped --stop-timeout 20 \
  --env-file .env -e TZ=Europe/Paris \
  -p 127.0.0.1:3000:3000 -v le-collegue:/data \
  --read-only --cap-drop ALL --security-opt no-new-privileges \
  ghcr.io/lucasglmt/le_collegue:latest
```

`TZ` est le fuseau horaire de vos collègues. Les autres réglages sont décrits dans [`.env.example`](https://github.com/lucasGlmt/le_collegue/blob/develop/.env.example).

> Le jeton donne tous les droits : gardez-le comme un mot de passe.

## Y accéder d'ailleurs

Le serveur ne chiffre rien lui-même. Gardez `127.0.0.1:` devant le port, puis choisissez une solution :

- **Un domaine** : ajoutez `-e API_HOST=collegue.example.com`, et mettez devant un proxy HTTPS, comme Caddy :

  ```text
  collegue.example.com {
      reverse_proxy 127.0.0.1:3000
  }
  ```

- **Un VPN**, comme WireGuard : publiez le port sur son adresse (`-p 10.8.0.1:3000:3000`), ajoutez `-e API_HOST=10.8.0.1`, et connectez l'app à `http://10.8.0.1:3000`
- **Un tunnel SSH** : `ssh -N -L 3000:127.0.0.1:3000 <serveur>`, et connectez l'app à `localhost:3000`

## L'app

[Téléchargez-la](https://github.com/lucasGlmt/le_collegue/releases/latest), puis saisissez l'adresse du serveur et votre jeton. Ils sont gardés dans le trousseau du système.

| Système | Installation |
|---|---|
| macOS 13 ou plus, puce Apple | Ouvrez le `.dmg` et glissez l'app dans Applications |
| Windows 10 ou 11 | Extrayez le `.zip` |
| Ubuntu 24.04, Debian 13 ou plus | `sudo apt install ./le-collegue-linux-x86_64.deb` |
| Autre Linux | Copiez le contenu de `usr` dans `~/.local` |

L'app n'est pas signée. À la première ouverture :

- **macOS** : Réglages Système > Confidentialité et sécurité > « Ouvrir quand même »
- **Windows** : « Informations complémentaires », puis « Exécuter quand même »

## Mettre à jour

L'app et le serveur ont le même numéro de version, comme `1.4.2`. Ils se comprennent tant que le premier chiffre est le même. Mettez toujours le serveur à jour avant l'app : elle vous prévient s'il est trop ancien.

| Image | Ce que vous recevez |
|---|---|
| `le_collegue:1` | Les nouveautés, toujours compatibles avec votre app |
| `le_collegue:1.4` | Les corrections seulement |
| `le_collegue:1.4.2` | Toujours la même version |
| `le_collegue:latest` | La dernière version, même incompatible |
| `le_collegue:next` | Les versions encore en test, à ne pas utiliser avec vos vraies données |

L'app vous prévient quand une nouvelle version existe : elle le demande à GitHub une fois par jour, ce qui se désactive dans Administration > Réglages. Les changements sont décrits avec [chaque version](https://github.com/lucasGlmt/le_collegue/releases).

Une fois mise à niveau, la base n'est plus lisible par une version plus ancienne : pour revenir en arrière, reprenez aussi une [copie](#sauvegarder).

## Sauvegarder

Le serveur copie sa base chaque jour dans `/data/backups` et garde les 14 dernières copies. Elles sont sur le même disque, sans les fichiers du workspace : copiez aussi le volume `le-collegue` ailleurs.

Pour revenir à une copie, arrêtez le serveur, supprimez `api.db-wal` et `api.db-shm`, remplacez `api.db` par la copie, puis redémarrez.
