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
telegram-file-not-sent = The file { $name } could not be sent. Open it from the app.
telegram-too-old = Message not delivered: the private message that you reply to is too old. Reply to a more recent one.
telegram-approve = Approve
telegram-deny = Deny
telegram-pressed = Reply received
telegram-approved = Approved
telegram-denied = Denied
telegram-outdated = Request expired
telegram-deny-reason = denied
telegram-account = Account “{ $account }”. { $text }
telegram-approval = { $kind ->
    [read_web_page] { $author } asks to read this page:
    [send_mail] { $author } asks to send this email:
    [create_file] { $author } asks to create this file:
    [replace_file] { $author } asks to change this file:
    [create_mission] { $author } suggests this new mission:
    [change_mission] { $author } suggests a new objective for “{ $mission }”:
    [resume_mission] { $author } suggests resuming this mission:
    [cancel_mission] { $author } suggests permanently stopping this mission:
    [add_event] { $author } asks to add this event to your calendar:
    [create_issue] { $author } asks to create this issue on GitHub:
    [comment_issue] { $author } asks to post this comment on GitHub:
    [close_issue] { $author } asks to close this issue on GitHub:
    [reopen_issue] { $author } asks to reopen this issue on GitHub:
    [label_issue] { $author } asks to change the labels of this issue on GitHub:
   *[other] { $author } asks to use { $skill } with this data:
}
telegram-field = { $field ->
    [repository] Repository:
    [number] Issue or pull request:
    [comment] Comment:
    [title] Title:
    [description] Description:
    [event_start] Start:
    [event_end] End:
    [to] To:
    [cc] Cc:
    [subject] Subject:
    [reply_to] Reply to email:
    [text] Text:
    [file] File:
    [content] Content:
    [address] Address:
    [start] From character:
    [issue] Issue:
    [reason] Reason:
    [duplicate_of] Duplicate of issue:
    [labels_added] Labels added:
    [labels_removed] Labels removed:
   *[other] { $field }:
}
telegram-reason = { $reason ->
    [completed] Completed
   *[not_planned] Not planned
}
telegram-field-empty = (empty)
telegram-approval-file = request.txt
telegram-approval-attached = The whole content is in the file above.
telegram-approval-too-long = Too long for Telegram: reply from the app.
telegram-error-key = Telegram rejected the bot token
telegram-error-chat = Telegram refused to send the message, the bot may be blocked
telegram-error-busy = this bot is already used by another program
telegram-error-slow = too many messages sent to Telegram
telegram-error-other = Telegram error { $status } ({ $reason })
telegram-error-not-linked = no conversation is linked

google-key = Service account key
google-key-help = The content of the JSON file downloaded from Google Cloud.
google-error-key = invalid key, paste the whole content of the JSON file
google-error-refused = Google rejected the key

calendar-description = Your colleagues read your calendar, and add events with your approval.
calendar-id = Calendar address
calendar-id-help = Your Gmail address, for your main calendar.
calendar-ready = Access to the calendar "{ $name }"
calendar-read-only = Access to the calendar "{ $name }", read-only
calendar-error-off = the Google Calendar API is not enabled in your Google Cloud project
calendar-error-rights = access denied, check what { $account } is allowed to do in this calendar
calendar-error-not-shared = calendar not found, share it with { $account }
calendar-error-slow = too many requests sent to Google
calendar-error-other = Google error { $status } ({ $reason })

prometheus-description = Your colleagues read your metrics and react to alerts.
prometheus-url = Prometheus address
prometheus-url-help = For example http://10.0.0.1:9090
prometheus-ready = Prometheus { $version } is responding
prometheus-error-password = Prometheus asks for a password, which is not supported
prometheus-error-unknown = unexpected answer, check the address of Prometheus
prometheus-error-other = Prometheus refused ({ $reason })

mail-description = Your colleagues read your emails, and send some with your approval.
mail-address = Email address
mail-address-help = Emails are sent from this address.
mail-password = Password
mail-password-help = Gmail requires an app password.
mail-imap = Incoming server (IMAP)
mail-imap-help = For example imap.gmail.com
mail-smtp = Outgoing server (SMTP)
mail-smtp-help = For example smtp.gmail.com
mail-user = Username
mail-user-help = If it is not the address.
mail-ready = Connected to { $address }
mail-error-address = “{ $text }” is not an email address
mail-error-server = “{ $text }” is not a server, enter for example imap.gmail.com
mail-error-refused = username or password rejected by { $host }

mcp-description = Your colleagues use the tools of another service, such as n8n or GitHub.
mcp-url = Address of the MCP server
mcp-url-help = For example https://api.githubcopilot.com/mcp/
mcp-token = Token
mcp-token-help = Sent to the server as “Bearer”.
mcp-ready = { $count ->
    [0] Connected, no tool offered
    [one] Connected, { $count } tool offered
   *[other] Connected, { $count } tools offered
}
mcp-error-token = the token is missing or rejected
mcp-error-unknown = no MCP server responds at this address
mcp-error-other = the server refused ({ $reason })

github-description = Your colleagues follow your repositories, read issues, code and CI, and write with your approval.
github-repositories = Repositories
github-repositories-help = For example me/my-app, me/my-site ({ $max } at most). The others can't be reached.
github-token = Access token
github-token-help = A token with limited rights, created in Settings > Developer settings > Fine-grained tokens.
github-ready = Access to { $names }
github-error-none = give at least one repository
github-error-many = { $max } repositories at most
github-error-name = this is not a repository: { $name }
github-error-repository = the repository { $name } does not exist, or this token does not give access to it
github-error-token = GitHub rejected the token, it may have expired
github-error-rights = the rights of the token are not enough for this
github-error-not-found = not found on GitHub, or this token does not give access to it
github-error-moved = the repository was renamed or moved, change its name
github-error-slow = too many requests sent to GitHub
github-error-other = error { $status } of GitHub ({ $reason })
