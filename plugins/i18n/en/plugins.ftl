# Texts of the plugins in English. See app/i18n/en/app.ftl for the tone.
#
# An error ends a sentence of the app: no capital letter nor period.

error-no-answer = { $host } is not responding
error-invalid-address = invalid address
error-forbidden-address = { $plugin } is not allowed to reach this address

telegram-description = Your colleagues in a conversation with your bot.
telegram-key = Bot token
telegram-key-help = Send /newbot to @BotFather on Telegram to get it.
telegram-answers = @{ $bot } is responding.
telegram-tested = @{ $bot } is responding and sent you a message.
telegram-test = Test successful: Le Collègue is linked to this conversation.
telegram-to-link = Open @{ $bot } and press Start
telegram-linked = Linked to @{ $bot }
telegram-welcome = Conversation linked. Your messages now arrive in General. To write to a single colleague, reply to one of its private messages.
telegram-only-text = Only text messages are supported.
telegram-from = { $author }: { $text }
telegram-from-private = { $author }, in private: { $text }
telegram-too-old = Message not delivered: the private message that you reply to is too old. Reply to a more recent one.
telegram-error-key = Telegram rejected the bot token
telegram-error-chat = Telegram refused to send the message, the bot may be blocked
telegram-error-busy = this bot is already used by another program
telegram-error-slow = too many messages sent to Telegram
telegram-error-other = Telegram error { $status } ({ $reason })
telegram-error-not-linked = no conversation is linked
