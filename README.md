# Le collègue
> Proactif agent IA

Un agent proactif agit sans qu'on lui demande, en fonction de sa mission.

## Structure

- `engine` : la lib. Un `Engine` se réveille, demande quoi faire à un `Brain`, exécute des `Skill`, note tout dans un journal, puis se rendort
- `llm` : les cerveaux basés sur un LLM. `LlmBrain` fonctionne avec tout fournisseur qui implémente `Llm` ; `Mistral` (par défaut), `OpenAi` et `Anthropic` sont disponibles
- `skills` : ce que les agents savent faire, travailler sur les fichiers d'un dossier et lire des pages web
- `store` : la sauvegarde des collègues, des missions et du journal dans une base SQLite, mise à jour automatiquement à l'ouverture
- `api` : le serveur. Un `Supervisor` fait tourner un agent par mission, et des routes HTTP permettent de les administrer

## Développement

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
| `MISTRAL_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` | La clé du fournisseur choisi |

## API

Avec la même configuration dans `.env` :

```bash
cargo run -p api
```

La documentation interactive est sur <http://127.0.0.1:3000/docs>, et sa description OpenAPI sur `/openapi.json`. Les deux sont générées à partir du code des routes.

| Variable | Rôle |
|---|---|
| `API_ADDRESS` | Adresse d'écoute, `127.0.0.1:3000` par défaut |
| `API_DATABASE` | Base SQLite, `.le_collegue/api.db` par défaut |
| `WEB_SITES` | Sites que les agents lisent sans demander, séparés par des virgules (ex. `lemonde.fr,rust-lang.org`), aucun par défaut |
| `WORKSPACE_DIR` | Seul dossier dont les agents voient les fichiers, `.le_collegue/workspace` par défaut |

L'API n'a pas d'authentification : elle n'accepte que des adresses locales.

Les agents peuvent lister, lire et créer des fichiers dans ce dossier. En remplacer un demande un accord, sauf si le collègue l'a créé lui-même et que personne ne l'a modifié depuis (c'est retenu dans `.created_by_agents.json`). Ils peuvent aussi lire des pages web publiques : avec ton accord à chaque fois, sauf sur les sites de `WEB_SITES`. Ce qu'ils lisent est envoyé au fournisseur du LLM.

Pour ajouter un skill à tous les agents, voir `api/src/factory.rs`. Pour ajouter une route, voir `api/src/routes/mod.rs`.
