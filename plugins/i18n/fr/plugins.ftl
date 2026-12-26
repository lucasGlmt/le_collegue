# Textes des plugins en français. Voir app/i18n/fr/app.ftl pour le ton.
#
# Une erreur complète une phrase de l'app : ni majuscule, ni point.

error-no-answer = { $host } ne répond pas
error-invalid-address = adresse invalide
error-forbidden-address = { $plugin } n'est pas autorisé à joindre cette adresse

telegram-description = Vos collègues dans une conversation avec votre bot.
telegram-key = Clé du bot
telegram-key-help = Envoyez /newbot à @BotFather sur Telegram pour l'obtenir.
telegram-answers = @{ $bot } répond.
telegram-tested = @{ $bot } répond et vous a envoyé un message.
telegram-test = Test réussi : Le Collègue est bien relié à cette conversation.
telegram-to-link = Ouvrez @{ $bot } et appuyez sur Démarrer
telegram-linked = Relié à @{ $bot }
telegram-welcome = Conversation reliée. Vos messages arrivent désormais dans Général. Pour écrire à un seul collègue, répondez à l'un de ses messages privés.
telegram-only-text = Seuls les messages écrits sont pris en charge.
telegram-from = { $author } : { $text }
telegram-from-private = { $author }, en privé : { $text }
telegram-file-not-sent = Le fichier { $name } n'a pas pu être envoyé. Ouvrez-le depuis l'app.
telegram-too-old = Message non distribué : le message privé auquel vous répondez est trop ancien. Répondez à un message plus récent.
telegram-approve = Approuver
telegram-deny = Refuser
telegram-pressed = Réponse reçue
telegram-approved = Approuvé
telegram-denied = Refusé
telegram-outdated = Demande expirée
telegram-deny-reason = refusé
telegram-account = Compte « { $account } ». { $text }
telegram-approval = { $kind ->
    [read_web_page] { $author } demande à lire cette page :
    [send_mail] { $author } demande à envoyer cet e-mail :
    [create_file] { $author } demande à créer ce fichier :
    [replace_file] { $author } demande à modifier ce fichier :
    [create_mission] { $author } propose cette nouvelle mission :
    [change_mission] { $author } propose un nouvel objectif pour « { $mission } » :
    [resume_mission] { $author } propose de reprendre cette mission :
    [cancel_mission] { $author } propose d'arrêter définitivement cette mission :
    [add_event] { $author } demande à ajouter cet événement à votre agenda :
    [create_issue] { $author } demande à créer cette issue sur GitHub :
    [comment_issue] { $author } demande à publier ce commentaire sur GitHub :
    [close_issue] { $author } demande à fermer cette issue sur GitHub :
    [reopen_issue] { $author } demande à rouvrir cette issue sur GitHub :
    [label_issue] { $author } demande à changer les étiquettes de cette issue sur GitHub :
   *[other] { $author } demande à utiliser { $skill } avec ces données :
}
telegram-field = { $field ->
    [repository] Dépôt :
    [number] Issue ou pull request :
    [comment] Commentaire :
    [title] Titre :
    [description] Description :
    [event_start] Début :
    [event_end] Fin :
    [to] Destinataires :
    [cc] Copie :
    [subject] Objet :
    [reply_to] Réponse à l'e-mail :
    [text] Texte :
    [file] Fichier :
    [content] Contenu :
    [address] Adresse :
    [start] À partir du caractère :
    [issue] Issue :
    [reason] Raison :
    [duplicate_of] Doublon de l'issue :
    [labels_added] Étiquettes ajoutées :
    [labels_removed] Étiquettes retirées :
   *[other] { $field } :
}
telegram-reason = { $reason ->
    [completed] Terminée
   *[not_planned] Non prévue
}
telegram-field-empty = (vide)
telegram-approval-file = demande.txt
telegram-approval-attached = Le contenu complet est dans le fichier ci-dessus.
telegram-approval-too-long = Trop long pour Telegram : répondez depuis l'app.
telegram-error-key = clé du bot refusée par Telegram
telegram-error-chat = envoi refusé par Telegram, le bot est peut-être bloqué
telegram-error-busy = ce bot est déjà utilisé par un autre programme
telegram-error-slow = trop de messages envoyés à Telegram
telegram-error-other = erreur { $status } de Telegram ({ $reason })
telegram-error-not-linked = aucune conversation n'est reliée

google-key = Clé du compte de service
google-key-help = Le contenu du fichier JSON téléchargé depuis Google Cloud.
google-error-key = clé invalide, collez tout le contenu du fichier JSON
google-error-refused = clé refusée par Google

calendar-description = Vos collègues consultent votre agenda et y ajoutent des événements avec votre accord.
calendar-id = Adresse de l'agenda
calendar-id-help = Votre adresse Gmail, pour votre agenda principal.
calendar-ready = Accès à l'agenda « { $name } »
calendar-read-only = Accès à l'agenda « { $name } », en lecture seule
calendar-error-off = l'API Google Calendar n'est pas activée dans votre projet Google Cloud
calendar-error-rights = accès refusé, vérifiez les droits de { $account } sur cet agenda
calendar-error-not-shared = agenda introuvable, partagez-le avec { $account }
calendar-error-slow = trop de demandes envoyées à Google
calendar-error-other = erreur { $status } de Google ({ $reason })

prometheus-description = Vos collègues consultent vos métriques et réagissent aux alertes.
prometheus-url = Adresse de Prometheus
prometheus-url-help = Par exemple http://10.0.0.1:9090
prometheus-ready = Prometheus { $version } répond
prometheus-error-password = Prometheus demande un mot de passe, ce qui n'est pas pris en charge
prometheus-error-unknown = réponse inattendue, vérifiez l'adresse de Prometheus
prometheus-error-other = refus de Prometheus ({ $reason })

mail-description = Vos collègues lisent vos e-mails et en envoient avec votre accord.
mail-address = Adresse e-mail
mail-address-help = Les e-mails sont envoyés depuis cette adresse.
mail-password = Mot de passe
mail-password-help = Gmail exige un mot de passe d'application.
mail-imap = Serveur de réception (IMAP)
mail-imap-help = Par exemple imap.gmail.com
mail-smtp = Serveur d'envoi (SMTP)
mail-smtp-help = Par exemple smtp.gmail.com
mail-user = Identifiant
mail-user-help = S'il est différent de l'adresse.
mail-ready = Connecté à { $address }
mail-error-address = « { $text } » n'est pas une adresse e-mail
mail-error-server = « { $text } » n'est pas un serveur, indiquez par exemple imap.gmail.com
mail-error-refused = identifiant ou mot de passe refusé par { $host }

mcp-description = Vos collègues utilisent les outils d'un autre service, comme n8n ou GitHub.
mcp-url = Adresse du serveur MCP
mcp-url-help = Par exemple https://api.githubcopilot.com/mcp/
mcp-token = Jeton
mcp-token-help = Envoyé au serveur comme « Bearer ».
mcp-ready = { $count ->
    [0] Connecté, aucun outil proposé
    [one] Connecté, { $count } outil proposé
   *[other] Connecté, { $count } outils proposés
}
mcp-error-token = jeton manquant ou refusé
mcp-error-unknown = aucun serveur MCP ne répond à cette adresse
mcp-error-other = refus du serveur ({ $reason })

github-description = Vos collègues suivent vos dépôts, lisent issues, code et CI, et écrivent avec votre accord.
github-repositories = Dépôts
github-repositories-help = Par exemple moi/mon-app, moi/mon-site ({ $max } au plus). Les autres restent inaccessibles.
github-token = Jeton d'accès
github-token-help = Un jeton à droits limités, créé dans Settings > Developer settings > Fine-grained tokens.
github-ready = Accès à { $names }
github-error-none = indiquez au moins un dépôt
github-error-many = { $max } dépôts au plus
github-error-name = dépôt mal écrit : { $name }
github-error-repository = dépôt { $name } introuvable, ou non autorisé par ce jeton
github-error-token = jeton refusé par GitHub, il est peut-être expiré
github-error-rights = droits du jeton insuffisants pour cette action
github-error-not-found = introuvable sur GitHub, ou non autorisé par ce jeton
github-error-moved = dépôt renommé ou déplacé, corrigez son nom
github-error-slow = trop de demandes envoyées à GitHub
github-error-other = erreur { $status } de GitHub ({ $reason })
