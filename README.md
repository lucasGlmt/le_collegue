# Le collègue
> Proactif agent IA

Un agent proactif agit sans qu'on lui demande, en fonction de sa mission.

## Structure

- `engine` : la lib. Un `Engine` se réveille, demande quoi faire à un `Brain`, exécute des `Skill`, note tout dans un journal, puis se rendort
- `llm` : les cerveaux basés sur un LLM. `LlmBrain` fonctionne avec tout fournisseur qui implémente `Llm` ; `Mistral` (par défaut), `OpenAi` et `Anthropic` sont disponibles
- `api` : le binaire, encore vide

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

Il se sauvegarde dans `.le_collegue/` et reprend où il en était au lancement suivant. Supprime son fichier pour repartir de zéro.

Ces exemples envoient au fournisseur les noms des fichiers du dossier regardé. Ils se règlent par ces variables, dans `.env` ou dans le terminal (qui est prioritaire) :

| Variable | Rôle |
|---|---|
| `LLM_PROVIDER` | `mistral` (par défaut), `openai` ou `anthropic` |
| `LLM_MODEL` | Un autre modèle que celui par défaut du fournisseur |
| `MISTRAL_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` | La clé du fournisseur choisi |
