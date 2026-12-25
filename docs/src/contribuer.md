# Contribuer

## Lancer le projet

L'app avec des données inventées, sans serveur ni clé :

```bash
cargo run -p app -- --demo
```

Le serveur, une fois votre clé et `API_TOKEN` dans `.env` :

```bash
cp -n .env.example .env
cargo run -p api
```

Ses routes sont documentées sur <http://127.0.0.1:3000/docs>. `cargo run -p app` s'y connecte avec le même `.env`.

## S'y retrouver

| Crate | Rôle |
|---|---|
| `engine` | La boucle d'un agent : décider, agir, noter, se rendormir |
| `llm` | Les modèles de langage |
| `skills` | Ce que les agents savent faire |
| `plugins` | Les connecteurs |
| `store` | La base SQLite |
| `api`, `server` | Le serveur HTTP et sa protection |
| `protocol`, `client` | Les types échangés, et de quoi appeler l'API |
| `app` | L'app de bureau, avec gpui |
| `typeset`, `chart` | Les PDF et les graphiques |
| `documents` | La lecture des PDF, Word, Excel et PowerPoint |

Le détail est dans le code : `cargo doc --workspace --no-deps --open`.

## Proposer un changement

Partez de `develop`. Avant la pull request :

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Les textes de l'app sont dans `app/i18n/<langue>/app.ftl`, jamais dans le code. Les tests vérifient que chaque langue est complète.

## Publier une version

Tout le projet a un seul numéro, dans `Cargo.toml`. Le début des messages de commit décide du suivant : `fix:` donne 1.4.3, `feat:` 1.5.0 et `feat!:` 2.0.0.

`main` contient la version en production, `develop` la prochaine. Il faut `gh` et [git-cliff](https://git-cliff.org).

1. **Prévoir** : une [milestone](https://github.com/lucasGlmt/le_collegue/milestones) porte le numéro de la version, comme `1.5.0`, et contient ses issues
2. **Développer** : sur `develop`, les commits citent les issues qu'ils terminent, comme `Closes #28`
3. **Tester** : `just candidate` publie la `1.5.0-rc.1`, sans toucher à la version stable. À partir de là, `develop` ne reçoit que des corrections, testées dans une `rc.2`
4. **Publier** : `just release` ouvre la pull request vers `main`. Une fois fusionnée, la CI publie la `1.5.0` et ferme la milestone, et GitHub ferme les issues citées

`just release` vous prévient si une issue de la milestone n'est pas terminée, ou si le code n'est pas celui de la dernière candidate. Une fois la CI terminée, `just publish-macos` ajoute l'app macOS, depuis `develop` pour une candidate et `main` sinon.

Pour essayer la dernière candidate à côté de votre serveur, avec ses propres données :

```bash
docker run -d --name le-collegue-test --pull always \
  --env-file .env -e TZ=Europe/Paris \
  -p 127.0.0.1:3001:3000 -v le-collegue-test:/data \
  ghcr.io/lucasglmt/le_collegue:next
```

Ne lui donnez pas une copie de vos vraies données : ses collègues utiliseraient aussi vos mails et votre Telegram.

Un test compare l'API à celle de la dernière version, dans `api/openapi.json`. S'il échoue, les apps déjà installées ne marcheraient plus : gardez ce qu'elles utilisent ou, si c'est voulu, changez le premier chiffre dans `Cargo.toml`.

## Modifier cette documentation

Elle est dans `docs/src`. Avec [mdBook](https://rust-lang.github.io/mdBook/), `mdbook serve docs --open` l'affiche pendant que vous écrivez.

Dites quoi faire, pas comment c'est fait. Une page a 100 lignes au plus : `docs/check.sh` le vérifie.
