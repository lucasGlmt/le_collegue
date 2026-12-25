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

[Téléchargez-la](https://github.com/lucasGlmt/le_collegue/releases/tag/app-latest), puis saisissez l'adresse du serveur et votre jeton. Ils sont gardés dans le trousseau du système.

| Système | Installation |
|---|---|
| macOS 13 ou plus, puce Apple | Ouvrez le `.dmg` et glissez l'app dans Applications |
| Windows 10 ou 11 | Extrayez le `.zip` |
| Ubuntu 24.04, Debian 13 ou plus | `sudo apt install ./le-collegue-linux-x86_64.deb` |
| Autre Linux | Copiez le contenu de `usr` dans `~/.local` |

L'app n'est pas signée. À la première ouverture :

- **macOS** : Réglages Système > Confidentialité et sécurité > « Ouvrir quand même »
- **Windows** : « Informations complémentaires », puis « Exécuter quand même »

## Surveiller

`/metrics` donne à [Prometheus](https://prometheus.io) la mémoire du serveur, les temps de réponse de l'API et des modèles, les tokens et le coût par modèle. Écrivez votre jeton dans un fichier que Prometheus peut lire :

```yaml
scrape_configs:
  - job_name: le-collegue
    authorization:
      credentials_file: /etc/prometheus/le-collegue-token
    static_configs:
      - targets: ['le-collegue:3000']
```

`le-collegue` est ici le nom du conteneur, s'il partage un réseau Docker avec Prometheus. La mémoire n'est mesurée que sous Linux. Quelques requêtes utiles :

| À surveiller | Requête |
|---|---|
| Mémoire | `process_resident_memory_bytes{job="le-collegue"}` |
| Tokens par modèle, sur un jour | `sum by (model, kind) (increase(le_collegue_llm_tokens_total[1d]))` |
| Coût par modèle, sur un jour | `sum by (model) (increase(le_collegue_llm_cost_dollars_total[1d]))` |
| Réponse des modèles, 95 % des cas | `histogram_quantile(0.95, sum by (model, le) (rate(le_collegue_llm_request_duration_seconds_bucket[1h])))` |
| Réponse de l'API, 95 % des cas | `histogram_quantile(0.95, sum by (route, le) (rate(le_collegue_http_request_duration_seconds_bucket[5m])))` |
| Agents arrêtés par une erreur | `le_collegue_stopped_agents > 0` |

## Sauvegarder

Le serveur copie sa base chaque jour dans `/data/backups` et garde les 14 dernières copies. Elles sont sur le même disque, sans les fichiers du workspace : copiez aussi le volume `le-collegue` ailleurs.

Pour revenir à une copie, arrêtez le serveur, supprimez `api.db-wal` et `api.db-shm`, remplacez `api.db` par la copie, puis redémarrez.
