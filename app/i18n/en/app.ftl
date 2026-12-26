# Texts of the app in English, also used for what other languages lack.
#
# Tone: short and neutral sentences. No "I", contractions nor slang. A button is a
# verb, followed by "…" if it opens a dialog. A success is a sentence in the past:
# "Mission stopped."

## Common

add = Add
cancel = Cancel
save = Save
saving = Saving…
start = Start
starting = Starting…
test = Test
remove = Remove
remove-ask = Remove…
remove-question = Remove { $name }?
connecting = Connecting…
loading = Loading…
sending = Sending…
demo = Demo
general = General
missions = Missions
mission = Mission
administration = Administration
colleague = Colleague
colleagues = Colleagues
a-colleague = A colleague
unknown-colleague = Unknown colleague
no-colleague = No colleague
journal = Journal
notes = Notes

## Formats

decimal-separator = .
money = ${ $amount }
money-tiny = less than $0.01
# See https://docs.rs/jiff/latest/jiff/fmt/strtime
hour-format = %H:%M
time-format = %b %-d, %Y at %H:%M
today = Today
yesterday = Yesterday
weekday = { $day ->
    [1] Monday
    [2] Tuesday
    [3] Wednesday
    [4] Thursday
    [5] Friday
    [6] Saturday
   *[7] Sunday
}
month = { $month ->
    [1] January
    [2] February
    [3] March
    [4] April
    [5] May
    [6] June
    [7] July
    [8] August
    [9] September
    [10] October
    [11] November
   *[12] December
}
date = { $weekday }, { $month } { $day }
date-with-year = { $date }, { $year }

## Sign-in

sign-in = Sign in
sign-in-action = Sign in
server-address = Server address
server-address-example = collegue.example.com
private-key = Private key
retry = Try again
change-server = Change server
sign-out = Sign out
sign-out-ask = Sign out…
sign-out-question = Sign out?
sign-out-help = The private key will be removed from the keychain and will have to be entered again. Your colleagues will keep working on the server.
keychain-unreadable = The keychain could not be read. Please enter your sign-in details again.
keychain-unwritable = The keychain could not be updated. You will have to sign in again next time.
keychain-kept = The private key could not be removed from the keychain. Delete the "le-collegue" entry yourself.
connection-invalid-address = Invalid address. Expected something like collegue.example.com, or http://10.8.0.1:3000 through a VPN.
connection-unreachable = { $address } is not responding. Check the address, your connection and the HTTPS certificate of the server.
connection-unreachable-vpn = { $address } is not responding. Through a VPN, try { $plain }.
connection-unreachable-local = { $address } is not responding. Check that the API is running.
connection-unauthorized = The server rejected this private key.
connection-invalid-response = { $address } did not answer as expected. Check that it is a Le Collègue server, of the same version as the app.

## Errors

error-invalid-address = Invalid API address. Outside this machine and a VPN, it must start with https://.
error-unreachable = The server is not responding.
error-unauthorized = The server rejected the private key. Sign out from Administration to change it.
error-invalid-response = Unexpected answer from the server. The app and the server may have different versions.
error-plugin = Connector failure: { $reason }.
# { $code } comes from the server, { $message } is in English.
error-refused = { $code ->
    [forbidden_host] The server rejects this address. Set it as its API_HOST, without http:// nor port, then recreate it.
    [unknown_mission] This mission no longer exists.
    [unknown_colleague] This colleague no longer exists.
    [invalid_colleague] The name is empty or the instructions are too long.
    [invalid_mission] The objective of the mission is empty.
    [invalid_transition] This is not possible in the current state of the mission.
    [invalid_message] The message is empty or too long.
    [mission_over] This mission is over.
    [nothing_pending] This request is no longer pending.
    [outdated_request] This request has changed in the meantime.
    [unknown_note] This note no longer exists.
    [memory_full] Maximum number of notes reached. Delete one to continue.
    [protected_note] This note cannot be changed.
    [invalid_note] The note is empty or too long.
    [unknown_file] This file no longer exists, or cannot be read.
    [unknown_folder] This folder no longer exists, or can't be read.
    [unknown_project] This project no longer exists.
    [name_taken] This name is already used.
    [invalid_project] Empty name, or too long (80 characters at most).
    [file_exists] This name is already used in this folder.
    [file_reserved] This item is managed by the server.
    [file_too_big] File too big (20 MB at most).
    [invalid_file] This name cannot be used.
    [file_changed] This file has changed since it was opened. Copy your text, then open it again.
    [not_a_text] This file is not a text.
    [invalid_site] This site cannot be allowed.
    [unknown_plugin] This connector does not exist on the server.
    [invalid_account] This name is already used, or too long.
    [invalid_settings] Incomplete or invalid configuration.
    [invalid_blocked_commands] Write one command per line, 200 at most. A star is only possible at the end.
    [invalid_budget] Choose a percentage between 1 and 99.
    [invalid_idle_days] Choose between 1 and 365 days.
    [invalid_leave] They cannot be back before tomorrow.
    [unknown_price] The price of the model is unknown: no limit can apply.
    [unknown_model] The server no longer offers this model.
    [agent_stopped] This colleague stopped after an error. See the server logs.
    [internal] Internal server error. See the server logs.
   *[other] The server refused the request: { $message }
}
unknown-argument = unknown argument: { $argument }
startup-error = Error: { $error }

## Colleagues

add-colleague = Add a colleague
new-colleague = New colleague
configure-colleague = Configure { $name }
colleague-name = Name
colleague-name-example = Ada
colleague-create = Create
colleague-created = { $name } joined your colleagues.
instructions = Role and instructions
instructions-example = You are an accountant. Check every figure twice.
instructions-help = Optional. Applies to all of their conversations and missions. For a one-off or recurring task, create a mission instead.
round = Daily round
round-never = Never
round-help = Monday to Friday, looks at where the work stands and makes a suggestion if there is one worth making.
colleague-saved = Settings saved.
promise-due = due { $time }
promise-late = late since { $time }
instructions-too-long = Instructions are too long: { $length } characters, { $max } at most.
name-taken = { $name } already exists.
delete = Delete
delete-ask = Delete…
deleting = Deleting…
delete-question = Delete { $name }?
delete-help = Your conversation and their messages in General will be permanently deleted.{ $missions ->
    [0] { "" }
    [one] { " " }Their ongoing mission will be kept, without a colleague.
   *[other] { " " }Their { $missions } ongoing missions will be kept, without a colleague.
}
colleague-deleted = { $name } was removed from your colleagues.

## Conversations

general-help = All your colleagues, or @Name for a single one
write = Write a message
write-help = Enter to send, Shift + Enter for a new line
send = Send
attach = Attach files
pasted-image = Screenshot { $time }
detach = Remove
actions = Actions
configure = Configure
memory = Memory
no-message = No messages.
say-hello = Say hello to { $name }.
last-message = Go to the latest message
older-messages = Older messages
conversation-paused = Conversation paused. Your messages will be read once it is resumed, from "Journal" in the menu.
conversation = Conversation with { $name }
file-saved = { $name } saved in Downloads
file-not-saved = This file could not be saved: { $reason }
image = { "[" }image: { $name }]
unheard = Message not delivered: no matching colleague is active.

## Approval requests

human-requests = Requests
no-request = Nobody waits for an answer from you.
approve = Approve
deny = Deny
denied = denied
trust = Always allow { $site }
trusted = { $site } is now allowed for all your colleagues.
approval = { $skill ->
    [read_web_page] { $name } asks to read this page:
    [send_mail] { $name } asks to send this email:
    [create_file] { $name } asks to create this file:
    [replace_file] { $name } asks to change this file:
    [create_mission] { $name } suggests this new mission:
    [add_event] { $name } asks to add this event to your calendar:
    [create_issue] { $name } asks to create this issue on GitHub:
    [comment_issue] { $name } asks to post this comment on GitHub:
    [close_issue] { $name } asks to close this issue on GitHub:
    [reopen_issue] { $name } asks to reopen this issue on GitHub:
    [label_issue] { $name } asks to change the labels of this issue on GitHub:
    [run_on_computer] { $name } asks to run this command on this computer:
   *[other] { $name } asks to use { $skill } with this data:
}
approval-field = { $field ->
    [repository] Repository
    [number] Issue or pull request
    [comment] Comment
    [title] Title
    [description] Description
    [event_start] Start
    [event_end] End
    [to] To
    [cc] Cc
    [subject] Subject
    [reply_to] Reply to email
    [text] Text
    [file] File
    [content] Content
    [address] Address
    [start] From character
    [issue] Issue
    [reason] Reason
    [duplicate_of] Duplicate of issue
    [labels_added] Labels added
    [labels_removed] Labels removed
    [command] Command
   *[other] { $field }
}
approval-reason = { $reason ->
    [completed] Completed
   *[not_planned] Not planned
}
command-notice = It runs with all your rights. The model reads what it prints.
command-refused = To approve this command, first allow this computer in Administration › Settings.
approval-field-empty = (empty)
approval-account = Account “{ $account }”. { $text }
approval-change-mission = { $name } suggests a new objective for "{ $mission }":
approval-resume-mission = { $name } suggests resuming this mission:
approval-cancel-mission = { $name } suggests permanently stopping this mission:

## Memory

memory-title = Memory of { $name }
memory-help = Used in your conversation and all of their missions. It also grows as you talk.
memory-empty = No notes. Add here what { $name } should remember.
memory-count = { $count } of { $max }
note-title = Subject
note-title-example = Style of summaries
note-text = To remember
note-text-example = Short summaries, without jargon.
note-help = { $name } will follow this note without being able to change it.
note-edit = Edit
note-saved = Note saved.
note-deleted = Note deleted.
note-delete-question = Delete "{ $title }"?
note-delete-help = { $name } will no longer take it into account, here or in missions.
note-title-too-long = The subject is too long: { $max } characters at most.
note-text-too-long = The text is too long: { $max } characters at most.
noted-by = Noted by { $name } on { $time }
noted-by-you = Noted by you on { $time }
note-author-agent = Written by the colleague
note-author-human = Written by you

## Missions

new-mission = New mission
no-mission = No missions.
objective = Objective
objective-example = Every Monday at 9:00, summarize the news from the Rust blog
objective-help = Describe what to do and, if needed, when. The mission starts right away.
mission-not-started = Mission created, but not started. Try again from its page.
mission-named = Mission: { $objective }
back = Back
older-entries = Older entries
pause = Pause
resume = Resume
stop = Stop
stop-ask = Stop…
stop-question = Permanently stop this mission?
stop-help = This mission cannot be resumed afterwards. Its journal will be kept.
assign = Assign the mission
assign-ask = Assign to…
assign-change = Change…
assign-nobody = No colleague
assign-help = The journal and notes of the mission will be kept.
answer = Answer
your-answer = Your answer
deny-reason = Reason for denying (optional)
question = { $name } asks you:

mission-started = Mission started.
mission-paused = Mission paused.
mission-resumed = Mission resumed.
mission-stopped = Mission stopped.
mission-assigned = Mission assigned.
mission-assigned-to = Mission assigned to { $name }.
mission-unassigned = Mission left without a colleague.
approval-given = Request approved.
approval-denied = Request denied.
answer-sent = Answer sent.
change-saved = Change saved.

status = { $status ->
    [draft] Draft
    [pending] Ready
    [active] Active
    [paused] Paused
    [completed] Completed
   *[cancelled] Stopped
}
away = Away from office
away-until = Away from office, back on { $day }
everyone-away = Your colleagues are on leave. Send a message to call them back.
conversation-away = { $name } is on leave, and will read your messages once back.
state-stopped = Stopped by an error, see the server logs
notification-general = { $name } in General
state-thinking = Thinking…
state-busy = Busy · { $step }
sprint-step = Step { $step } of { $count }
sprint = Sprint
state-sleeping = Asleep until { $time }
state-approval = Waiting for your approval
state-answer = Waiting for your answer
state-idle = Waiting for a message

## Journal

# Names come from the server: unknown ones are shown as they are.
skill = { $name ->
    [list_files] Browse files
    [read_file] Read a file
    [look_at_image] Look at an image
    [create_file] Create a file
    [create_pdf] Create a PDF
    [replace_file] Change a file
    [replace_own_file] Change a file
    [list_mails] Browse emails
    [read_mail] Read an email
    [send_mail] Send an email
    [notify_human] Send a notification
    [run_on_computer] Run a command on your computer
    [run_script] Run a calculation
    [read_web_page] Read a web page
    [read_trusted_page] Read a web page
    [run_mission] Run a mission
    [create_mission] Create a mission
    [change_mission] Change a mission
    [pause_mission] Pause a mission
    [resume_mission] Resume a mission
    [cancel_mission] Stop a mission
    [list_events] Check the calendar
    [add_event] Add an event to the calendar
    [list_metrics] Look for a metric
    [query_metrics] Read metrics
    [list_alerts] Read alerts
    [find_issues] Search on GitHub
    [read_issue] Read an issue or a pull request
    [read_diff] Read changes of code
    [list_ci_runs] Check the CI
    [read_ci_log] Read the logs of the CI
    [list_commits] Check the commits
    [read_repository] Read a file on GitHub
    [create_issue] Create an issue on GitHub
    [comment_issue] Comment on GitHub
    [close_issue] Close an issue on GitHub
    [reopen_issue] Reopen an issue on GitHub
    [label_issue] Change the labels of an issue
   *[other] { $name }
}
with-account = { $text } ({ $account })
activity-times = { $activity } (x { $count })
event-skill-succeeded = { $skill }: succeeded
event-skill-failed = { $skill }: failed
event-approval-requested = { $skill }: approval requested
event-approval-granted = { $skill }: approved
event-approval-denied = { $skill }: denied
event-asked = Question asked
event-answered = Answer received
event-human-said = Your message
event-requested = Requested in the conversation
event-agent-said = Message from the colleague
event-mission-approval = { $mission }: approval requested ({ $skill })
event-mission-completed = { $mission }: completed
event-mission-budget = { $mission }: { $budget }
event-note-saved = Note saved: { $title }
event-note-deleted = Note deleted: { $title }
event-note-rejected = Note rejected: { $title }
event-promise = { $change ->
    [kept] Promise kept: { $title }
    [dropped] Promise given up: { $title }
   *[made] Promise made: { $title }
}
event-round = Daily round
event-sprint = Sprint, step { $step } of { $count }: { $title }
event-sprint-done = Sprint done
event-sprint-stopped = Sprint given up
event-mission-sprint = { $mission }: { $sprint }
event-brain-failed = Model failure
event-step-limit = Too many actions in a row: forced pause
event-slept = Asleep until { $time }
event-idled = Waiting for a message
event-followed = Will wake up for: { $signals }
event-unfollowed = No longer follows anything
event-signaled = Woken up: { $signal }
signal = { $name ->
    [new_mail] new mail
    [event_soon] event coming up
    [calendar_changed] calendar changed
    [alert_firing] new alert
    [alert_resolved] alert over
    [ci_failed] failure of the CI
    [issue_opened] new issue
    [pull_request_opened] new pull request
    [new_comment] new comment
   *[other] { $name }
}
event-project-opened = Project: { $name }
event-project-noted = Note on the project
event-review-started = Review in progress
event-reviewer-read = Read by the reviewer
event-reviewed = { $count ->
    [0] Reviewed: no problem
    [one] Reviewed: { $count } problem
   *[other] Reviewed: { $count } problems
}
event-review-stopped = Review not done
event-assigned = Assigned to { $name }
event-unassigned = Left without a colleague
event-redefined = New objective
event-completed = Mission completed
out-of-budget = Spending limit reached: stopped until { $time }

report-approval = Approval needed: { $skill }.
report-completed = Mission completed. { $summary }
report-budget = Spending limit reached: stopped until { $time }. You can change it in Administration.

## Administration

tab-spending = Spending
tab-leaves = Leave
tab-connectors = Connectors
tab-sites = Sites
tab-settings = Settings

spending-help = Amounts are estimates before tax: only the invoice of the provider is authoritative.
this-month = This month
last-days = Last 30 days
by-colleague = By colleague, this month
costliest-missions = Costliest missions, this month
deleted-colleagues = Deleted colleagues
day-cost = { $day }: { $cost }
highest-cost = Highest: { $cost }
requests = { $count ->
    [0] No requests to the model
    [one] 1 request to the model
   *[other] { $count } requests to the model
}
unknown-price = The price of the model is unknown for some requests: the total is incomplete. Set LLM_INPUT_PRICE and LLM_OUTPUT_PRICE on the server.

budget-title = Monthly budget
budget-ask = Budget…
budget-none = No budget
budget-help = For all colleagues together. Once the budget is reached, they all stop until the next month. Leave empty for no limit.
budget-alert-label = Alert, as a percentage of the budget
budget-alert-none = No alert
budget-alert-help = You are told once a month, in the app and on Telegram if it is linked.
budget-alert-invalid = Choose a percentage between 1 and 99.
budget-saved = Budget saved.
budget-removed = Budget removed.
budget-near = The budget of the month is almost spent: { $spent } of { $monthly }.
budget-reached = The budget of the month is spent: { $spent } of { $monthly }. Your colleagues stop until next month, or until you raise it in Administration.

cap-ask = Limit…
cap-title = Limit for { $name }
cap-label = Dollars per month
cap-none = No limit
cap-help = Applies to the conversation and all missions. Once the limit is reached, the colleague stops until the next month. Leave empty for no limit.
cap-invalid = Invalid amount. Examples: 5 or 2.50.
cap-saved = Limit saved.
cap-removed = Limit removed.
cap-reached = Limit reached: stopped until next month
cap-usage = { $cost } of { $cap }

plugin-set-up = Configure…
plugin-link = Link
plugin-saved = { $name } is configured.
plugin-removed = Connector removed.
plugin-remove-help = Its configuration will be deleted from the server and will have to be entered again.
plugin-failed = Not working, trying again automatically: { $reason }
plugin-off = Account not configured. Remove it, then add it again.

# The name of a connector, then the one of the account.
account-named = { $plugin } · { $name }
account-add = Add an account…
account-change = Account…
account-name = Account name
account-access = Allowed colleagues
account-for-all = All colleagues
account-for = Only for: { $names }
account-for-nobody = No colleague allowed
account-saved = Account changed.
setting-optional = { $label } (optional)
tools = Tools…
tools-used = { $count ->
    [0] No tool enabled
    [one] { $count } tool enabled
   *[other] { $count } tools enabled
}
tools-saved = Tools changed.
tool-free = Without asking for your approval

leaves = Leave
leaves-help = A colleague on leave does nothing: no reply, no mission, no daily review. Once back, they pick up where they left off.
leaves-nobody = No colleagues
auto-leave = Automatic leave
auto-leave-days = { $days ->
    [one] After { $days } day without you
   *[other] After { $days } days without you
}
auto-leave-never = Never
auto-leave-help = If you neither open the app nor write anything for that long, all your colleagues go on leave. A message is enough to call them back, except those you sent on leave.
auto-leave-saved = Automatic leave saved.
present = At work
leave-start = Send on leave
leave-end = Call back
leave-endless = Until further notice
leave-until = Back on { $day }
leave-started = { $name } is on leave.
leave-ended = { $name } is back.

sites = Sites always allowed
sites-none = No sites
site-removed = Site removed.
site-remove-help = Your approval will be requested again before reading { $site }.

language = Language
language-system = System language
language-unsaved = The language could not be saved. You will have to choose it again next time.

server = Server
setup-model = Default model
setup-price = Price
setup-price-value = { $input } for input, { $output } for output, per million tokens
setup-price-unknown = Unknown
setup-sites = Sites read without approval
setup-sites-none = None
setup-version = API version
setup-help = These settings are changed in the .env file of the server. To offer the models of another provider, add its key there.

## Workspace

workspace = Workspace
projects = Projects
folders = Folders
files = Files
history = History
file-name = Name
file-kind = Type
file-owner = Owner
file-changed = Modified
file-size = Size
new-project = New project
new-folder = New folder
new-text = New document
add-files = Add files
adding-files = Sending…
rename = Rename
rename-title = Rename { $name }
edit-text = Edit
name-with-slash = A name cannot contain / or \.
file-delete-help = This cannot be undone.
folder-delete-help = The folder and all it contains will be permanently deleted.
project-delete-help = Its history and all its files will be permanently deleted.
file-deleted = { $name } was deleted.
files-added = { $count ->
    [one] { $count } file added
   *[other] { $count } files added
}
file-not-added = { $name } was not added: { $reason }
files-replace-question = { $count ->
    [one] Replace { $name }?
   *[other] Replace { $count } files?
}
files-replace-help = Already in this folder: { $names }. Their current content will be lost.
files-replace = Replace
changed-at = Modified: { $when }
date-format = %Y-%m-%d
size-bytes = { $size } B
size-kilobytes = { $size } KB
size-megabytes = { $size } MB
folder-empty = No file
preview-failed = No preview. Download the file to open it.
preview-empty = This sheet is empty.
preview-slide = Slide { $number }
download = Download
files-omitted = { $count ->
    [one] { $count } more item not shown
   *[other] { $count } more items not shown
}
file-pdf = PDF
file-spreadsheet = Spreadsheet
file-document = Document
file-slides = Presentation
file-text = Text
file-typst = Typst document
file-image = Image
file-audio = Audio
file-video = Video
file-archive = Archive
file-code = Data or code
file-font = Font
file-other = File
you = You
reviewer = Reviewer
project-requested = Request
project-answered = Answer: { $question }
project-joined = Joined the project
project-planned = Planned steps
project-step-finished = Step finished
project-step-stopped = Step given up
project-said = Message
project-used = { $name ->
    [list_files] Files browsed
    [read_file] File read
    [create_file] File created
    [create_pdf] PDF created
    [replace_file] File changed
    [replace_own_file] File changed
    [send_mail] Email sent
    [read_mail] Email read
    [run_on_computer] Command run on your computer
    [run_script] Calculation run
    [read_web_page] Web page read
    [read_trusted_page] Web page read
   *[other] { skill }
}
project-sent-to-review = Review requested
project-reviewed = { $count ->
    [0] No problem
    [one] { $count } problem
   *[other] { $count } problems
}

## Appearance

tab-appearance = Appearance
theme = Theme
theme-classic-dark = Classic dark
theme-classic-white = Classic light
theme-catppuccin-latte = Catppuccin Latte
theme-catppuccin-frappe = Catppuccin Frappé
theme-catppuccin-macchiato = Catppuccin Macchiato
theme-catppuccin-mocha = Catppuccin Mocha
theme-nord = Nord
theme-dracula = Dracula
theme-dracula-alucard = Dracula Alucard
theme-ayu-light = Ayu Light
theme-ayu-mirage = Ayu Mirage
theme-ayu-dark = Ayu Dark
font = Font
font-system = System font
font-missing = { $name } is not installed.
font-smaller = Smaller text
font-larger = Larger text
search = Search
accent = Accent color
reset = Reset
appearance-unsaved = The appearance could not be saved. You will have to choose it again next time.

## Models

model = Model
model-help = Used in its conversation and missions, except those where you choose another one.
model-choose = Change model
model-default = Default: { $name }
model-usual = Usual: { $name }
model-unavailable = { $name } (unavailable)
model-prices = Price per million tokens, input / output
model-changed = Model changed. It will be used from the next step.
provider = { $id ->
    [openai] OpenAI
    [mistral] Mistral
    [anthropic] Anthropic
   *[other] { $id }
}
model-price = { $input } / { $output }

## Command palette

palette = Command palette
palette-example = @Ada sum up /project, or the name of a page
palette-help = @ colleague · / project · ↑ ↓ choose · Enter confirm · Esc close
palette-incomplete = Write your message after @Name.
palette-nothing = Nothing has this name. To write to a colleague, start with @.
send-to = Send to { $name }
send-general = Send in General
sending-to = Sending to { $name }…
sending-general = Sending in General…

## Versions

setup-app-version = Version of the app
server-outdated = The server (version { $server }) is older than the app ({ $app }). Update it: some features may be missing.
incompatible-server = This server (version { $server }) is too old for the app ({ $app }). Update the server.
incompatible-server-unknown = This server is too old for the app ({ $app }). Update the server.
incompatible-app = The app ({ $app }) is too old for this server (version { $server }). Download the new app.
release-new = Version { $version } is available
release-see = See this version
release-ready = Download the new app to use it.
release-server-first = Update your server first (it has the version { $server }), then the app.
release-incompatible = It does not work with your current server ({ $server }): update it along with the app.
computer = This computer
computer-allow = Let my colleagues ask to run commands here
computer-help = Each command waits for your approval in this app, while it is open. What it prints is sent to the provider of the model.
computer-question = Allow commands on this computer?
computer-warning = An approved command acts with all your rights: it can read, change or delete your files. Only approve what you understand.
computer-confirm = Allow
computer-unsaved = This choice will not be kept once the app is closed.
blocked-ask = { $count ->
    [0] Forbidden commands: none…
   *[other] Forbidden commands ({ $count })…
}
blocked-title = Forbidden commands
blocked-help = One per line, such as "sudo" or "git push". A star at the end stands for anything. They are refused without even being shown to you. This guards against mistakes: a command can be disguised, so always read what you approve.
blocked-saved = Forbidden commands saved.

releases = New versions
releases-look = Tell me when there is a new version
releases-help = The app asks GitHub once a day, without sending anything about you nor your server.
releases-unsaved = This choice can't be kept for the next time.
