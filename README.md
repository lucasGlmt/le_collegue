<div align="center">

<img src="app/icon.svg" alt="" width="96">

# Le Collègue

**Des agents IA qui travaillent avec vous, sans attendre qu'on leur demande.**

[![CI](https://github.com/lucasGlmt/le_collegue/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/lucasGlmt/le_collegue/actions/workflows/ci.yml)
[![Licence Apache 2.0](https://img.shields.io/badge/licence-Apache_2.0-blue)](LICENCE)

[Fonctionnalités](#fonctionnalités) · [Installation](#installation) · [Documentation](https://lucasglmt.github.io/le_collegue/) · [Contribuer](#contribuer)

</div>

Le Collègue fait tourner des agents sur votre serveur. Vous leur parlez comme à des collègues, depuis une app de bureau ou Telegram. Ils mènent leurs missions seuls, se réveillent quand il le faut et vous demandent votre accord avant toute action sensible.

> « Chaque matin à 9 h, résume les alertes de la nuit, avec un graphique. »
>
> « Préviens-moi quand Paul m'écrit. »
>
> « Prépare le bilan du trimestre en PDF à partir de `ventes.xlsx`. »

## Fonctionnalités

- **Proactifs** : ils suivent vos mails, votre agenda ou vos alertes, et tiennent leurs engagements
- **Sous contrôle** : envoyer un mail ou remplacer un de vos fichiers demande votre accord, et tout est noté dans un journal
- **À plusieurs** : un canal commun, des conversations privées et des projets partagés
- **De vrais livrables** : des PDF relus par un autre agent, des calculs faits par des programmes isolés
- **Connectés** : e-mail, Google Agenda, GitHub, Prometheus, Telegram et tout serveur MCP joignable par HTTP
- **Dépenses visibles** : le coût de chaque collègue, avec un plafond mensuel si vous le voulez
- **Au choix** : Mistral, OpenAI ou Anthropic, et un modèle différent par collègue, conversation ou mission

Vos données restent sur votre serveur, sauf ce que les agents lisent, qui est envoyé au fournisseur du modèle, et ce qui passe par les connecteurs que vous activez.

## Installation

### 1. Le serveur

Il faut Docker et une clé chez l'un des trois fournisseurs. Créez un fichier `.env` :

```bash
LLM_PROVIDER=mistral
MISTRAL_API_KEY=votre-clé
# Au moins 32 caractères : openssl rand -hex 32
API_TOKEN=votre-jeton
```

Puis lancez le serveur :

```bash
docker run -d --name le-collegue --restart unless-stopped \
  --env-file .env -e TZ=Europe/Paris \
  -p 127.0.0.1:3000:3000 -v le-collegue:/data \
  ghcr.io/lucasglmt/le_collegue:latest
```

Il n'est joignable que depuis cette machine, et ne chiffre rien lui-même. Pour y accéder d'ailleurs, mettez devant un proxy HTTPS comme Caddy et ajoutez `-e API_HOST=votre-domaine`. Ne publiez jamais le port directement sur Internet. Le [guide](https://lucasglmt.github.io/le_collegue/installer.html#y-accéder-dailleurs) détaille aussi le VPN et le tunnel SSH.

Les autres réglages sont décrits dans [`.env.example`](.env.example).

### 2. L'app

Téléchargez-la pour [macOS (puce Apple), Windows ou Linux](https://github.com/lucasGlmt/le_collegue/releases/latest), puis connectez-la à `localhost:3000` avec votre jeton. Elle n'est pas signée : votre système vous préviendra à la première ouverture.

- **macOS** : Réglages Système > Confidentialité et sécurité > « Ouvrir quand même »
- **Windows** : « Informations complémentaires », puis « Exécuter quand même »

## Contribuer

Les [issues](https://github.com/lucasGlmt/le_collegue/issues) et les pull requests, vers `develop`, sont bienvenues. Le projet est écrit en Rust. Pour voir l'app avec des données inventées, sans serveur ni clé :

```bash
cargo run -p app -- --demo
```

Avant de proposer un changement :

```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

## Licence

[Apache 2.0](LICENCE)
