# Utiliser

## Parler à vos collègues

Le bouton « + » ajoute un collègue, avec son rôle et ses consignes. Écrivez-lui dans son canal, ou à tous dans « Général ». Là, `@Ada` ne s'adresse qu'à Ada.

Demandez les choses simplement :

- « Chaque lundi, fais-moi un point sur les ventes »
- « Préviens-moi quand Paul m'écrit »
- « Mets cette mission en pause »

Ce qu'il doit retenir, dites-le-lui aussi. Vous pouvez relire et corriger sa mémoire depuis son canal.

Pour lui donner un fichier, déposez-le dans la conversation, collez-le dans votre message ou cliquez sur le trombone. Une capture d'écran copiée se colle aussi. Il est rangé dans `pieces-jointes/`, 20 Mo au maximum.

**Plus vite, au clavier** : `Cmd+P` (`Ctrl+P` sur Windows et Linux) ouvre la palette de commandes, où que vous soyez. « @Ada vérifie les chiffres de /Bilan des ventes » part dans le canal privé d'Ada sans changer d'écran. Si vous nommez plusieurs collègues, le message va dans « Général ». La palette ouvre aussi un canal, une page ou une mission par son nom.

## Donner votre accord

Un collègue vous demande avant d'envoyer un mail, de créer une mission, de remplacer un fichier qui n'est pas de lui ou de lire un site inconnu. Un point orange signale qu'il attend. La page « Demandes » réunit tout ce qui attend une réponse, les questions comprises : vous voyez exactement ce que chacun veut faire, et répondez sur place.

Écrire un message n'approuve jamais rien : il faut cliquer sur « Approuver », dans l'app ou sur Telegram. « Toujours autoriser » vaut pour un site, et se retire dans Administration.

## Travailler sur un projet

Un travail qui aboutit à un document a son projet, avec un dossier et un historique. Vos collègues l'ouvrent eux-mêmes. Écrivez `/` suivi de son nom pour en parler : « continue /Bilan des ventes ».

Déposez dans `ressources/` ce qui explique le projet. Les résultats arrivent dans `livrables/`.

Vos collègues lisent les textes, les PDF, Word, Excel et PowerPoint, et regardent les images PNG et JPEG, comme une capture d'écran, si leur modèle en est capable. Les PDF scannés ne sont pas lus.

Cliquez sur un fichier pour le voir. Word et PowerPoint n'affichent que leur texte : téléchargez-les pour la mise en page.

## Obtenir un document

« Prépare le bilan du trimestre en PDF à partir de `ventes.xlsx`. »

Un autre agent relit le document et compare les chiffres aux données avant qu'il vous soit rendu. Ce qui reste douteux vous est signalé. Pour un modèle à votre image, ajoutez un document [Typst](https://typst.app) au workspace, et vos polices dans `fonts/`.

## Les laisser agir

Un collègue choisit quand il se réveille. Il peut aussi réagir à un mail, à un rendez-vous ou à une alerte, une fois le [connecteur](connecter.md) configuré.

S'il vous promet quelque chose pour jeudi, il le note et s'y tient. Ses engagements sont affichés dans son canal.

Pour qu'il propose de lui-même, choisissez l'heure de son point du jour dans « Configurer ». Du lundi au vendredi, il regarde où en est le travail, et ne vous écrit que s'il a une idée utile.

## Les mettre en congé

Dans Administration, « Congés » met un collègue au repos jusqu'à une date, ou jusqu'à nouvel ordre. Il est alors « Absent du bureau » : plus de réponse, de mission ni de point du jour, donc plus aucune dépense. Ce que vous lui écrivez en privé l'attend, et il reprend là où il en était à son retour.

Sans aucun signe de vous pendant 5 jours, tous vos collègues se mettent en congé, pour ne rien dépenser en votre absence. « Général » vous le signale, et un message les fait revenir, dans l'app ou sur Telegram. La durée se règle au même endroit.

## Choisir un modèle

Chaque collègue a un modèle habituel, réglé dans « Configurer ». Pour un travail précis, prenez-en un autre à tout moment : sous le champ de message pour une conversation, ou sur la page d'une mission. Par exemple un modèle économique au quotidien, et un plus puissant pour réfléchir ou coder.

Le changement vaut dès la prochaine étape, et pour ce travail seulement : les autres gardent le modèle habituel. L'app propose les modèles des fournisseurs dont la clé est [sur le serveur](installer.md#le-serveur), avec leur prix.

## Exécuter des commandes sur votre ordinateur

Un collègue peut vous proposer une commande à exécuter sur votre propre ordinateur, par exemple pour regarder l'espace disque ou lancer un script. C'est désactivé au départ : autorisez-le dans Administration › Réglages, sur chaque ordinateur concerné.

- Chaque commande attend votre accord, et n'est exécutée que par l'app où vous l'approuvez. Elle n'est pas proposée sur Telegram.
- Elle a tous vos droits, part de votre dossier personnel et s'arrête après 5 minutes. Le serveur n'accède pas à vos fichiers autrement.
- Ce qu'elle affiche est envoyé au fournisseur du modèle : évitez ce qui montre des mots de passe.
- « Commandes interdites » liste celles qui sont refusées d'office, comme `sudo` ou `rm`. C'est un garde-fou contre les erreurs, pas une protection totale : une commande peut être déguisée. Lisez toujours ce que vous approuvez, et refusez ce que vous ne comprenez pas.

## Maîtriser les dépenses

Administration montre le coût estimé par jour, par collègue et par mission. Donnez un plafond mensuel à un collègue : une fois atteint, il vous prévient et s'arrête.

« Budget… » limite aussi ce que tous vos collègues dépensent ensemble chaque mois. Vous êtes prévenu une fois à 80 % du budget (un pourcentage que vous pouvez changer), dans l'app et sur Telegram, puis tout s'arrête quand il est atteint. Les dernières demandes en cours peuvent le dépasser un peu.

Suivre une boîte mail très remplie coûte plus cher, car chaque mail le réveille.

## Ce qui sort de votre serveur

Ce que vos collègues lisent est envoyé au fournisseur du modèle choisi : fichiers, mails, pages web et réponses des connecteurs. Le reste ne quitte pas votre serveur, sauf ce qui passe par vos connecteurs.
