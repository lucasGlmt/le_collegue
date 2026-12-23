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
telegram-too-old = Message non distribué : le message privé auquel vous répondez est trop ancien. Répondez à un message plus récent.
telegram-error-key = clé du bot refusée par Telegram
telegram-error-chat = envoi refusé par Telegram, le bot est peut-être bloqué
telegram-error-busy = ce bot est déjà utilisé par un autre programme
telegram-error-slow = trop de messages envoyés à Telegram
telegram-error-other = erreur { $status } de Telegram ({ $reason })
telegram-error-not-linked = aucune conversation n'est reliée
