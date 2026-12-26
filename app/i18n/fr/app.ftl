# Textes de l'app en français.
#
# Ton : vouvoiement, phrases courtes et neutres. Pas de « je », de « ça » ni
# d'abréviations. Un bouton est un verbe à l'infinitif, suivi de « … » s'il ouvre
# une fenêtre. Une réussite se dit en une phrase au passé : « Mission arrêtée. »

## Commun

add = Ajouter
cancel = Annuler
save = Enregistrer
saving = Enregistrement…
start = Démarrer
starting = Démarrage…
test = Tester
remove = Retirer
remove-ask = Retirer…
remove-question = Retirer { $name } ?
connecting = Connexion…
loading = Chargement…
sending = Envoi…
demo = Démonstration
general = Général
missions = Missions
mission = Mission
administration = Administration
colleague = Collègue
colleagues = Collègues
a-colleague = Un collègue
unknown-colleague = Collègue inconnu
no-colleague = Sans collègue
journal = Journal
notes = Notes

## Formats

decimal-separator = ,
money = { $amount } $
money-tiny = moins de 0,01 $
# Voir https://docs.rs/jiff/latest/jiff/fmt/strtime
hour-format = %H:%M
time-format = %d/%m/%Y à %H:%M
today = Aujourd'hui
yesterday = Hier
weekday = { $day ->
    [1] Lundi
    [2] Mardi
    [3] Mercredi
    [4] Jeudi
    [5] Vendredi
    [6] Samedi
   *[7] Dimanche
}
month = { $month ->
    [1] janvier
    [2] février
    [3] mars
    [4] avril
    [5] mai
    [6] juin
    [7] juillet
    [8] août
    [9] septembre
    [10] octobre
    [11] novembre
   *[12] décembre
}
date = { $weekday } { $day ->
    [1] 1er
   *[other] { $day }
} { $month }
date-with-year = { $date } { $year }

## Connexion

sign-in = Connexion
sign-in-action = Se connecter
server-address = Adresse du serveur
server-address-example = collegue.example.com
private-key = Clé privée
retry = Réessayer
change-server = Changer de serveur
sign-out = Se déconnecter
sign-out-ask = Se déconnecter…
sign-out-question = Se déconnecter ?
sign-out-help = La clé privée sera retirée du trousseau et devra être saisie à nouveau. Vos collègues continueront de travailler sur le serveur.
keychain-unreadable = Lecture du trousseau impossible. Veuillez saisir à nouveau vos informations de connexion.
keychain-unwritable = Enregistrement dans le trousseau impossible. La connexion devra être saisie au prochain lancement.
keychain-kept = La clé privée n'a pas pu être retirée du trousseau. Supprimez-y vous-même l'entrée « le-collegue ».
connection-invalid-address = Adresse invalide. Exemples attendus : collegue.example.com, ou http://10.8.0.1:3000 à travers un VPN.
connection-unreachable = { $address } ne répond pas. Vérifiez l'adresse, votre connexion et le certificat HTTPS du serveur.
connection-unreachable-vpn = { $address } ne répond pas. À travers un VPN, essayez { $plain }.
connection-unreachable-local = { $address } ne répond pas. Vérifiez que l'API est lancée.
connection-unauthorized = Clé privée refusée par le serveur.
connection-invalid-response = { $address } ne renvoie pas la réponse attendue. Vérifiez qu'il s'agit bien d'un serveur Le Collègue, dans la même version que l'app.

## Erreurs

error-invalid-address = Adresse de l'API invalide. Hors de cette machine et d'un VPN, elle doit commencer par https://.
error-unreachable = Le serveur ne répond pas.
error-unauthorized = Clé privée refusée par le serveur. Déconnectez-vous depuis Administration pour en changer.
error-invalid-response = Réponse inattendue du serveur. L'app et le serveur n'ont peut-être pas la même version.
error-plugin = Échec du connecteur : { $reason }.
# { $code } vient du serveur, { $message } est en anglais.
error-refused = { $code ->
    [forbidden_host] Le serveur refuse cette adresse. Indiquez-la dans son réglage API_HOST, sans http:// ni port, puis recréez-le.
    [unknown_mission] Cette mission n'existe plus.
    [unknown_colleague] Ce collègue n'existe plus.
    [invalid_colleague] Nom vide ou consignes trop longues.
    [invalid_mission] L'objectif de la mission est vide.
    [invalid_transition] Action impossible dans l'état actuel de la mission.
    [invalid_message] Message vide ou trop long.
    [mission_over] Cette mission est terminée.
    [nothing_pending] Cette demande n'est plus en attente.
    [outdated_request] Cette demande a changé entre-temps.
    [unknown_note] Cette note n'existe plus.
    [memory_full] Nombre maximal de notes atteint. Supprimez-en une pour continuer.
    [protected_note] Cette note ne peut pas être modifiée.
    [invalid_note] Note vide ou trop longue.
    [unknown_file] Ce fichier n'existe plus, ou ne peut pas être lu.
    [unknown_folder] Ce dossier n'existe plus, ou ne peut pas être lu.
    [unknown_project] Ce projet n'existe plus.
    [name_taken] Ce nom est déjà utilisé.
    [invalid_project] Nom vide ou trop long (80 caractères au maximum).
    [file_exists] Ce nom est déjà utilisé dans ce dossier.
    [file_reserved] Cet élément est géré par le serveur.
    [file_too_big] Fichier trop volumineux (20 Mo au maximum).
    [invalid_file] Ce nom ne peut pas être utilisé.
    [file_changed] Ce fichier a changé depuis son ouverture. Copiez votre texte, puis rouvrez-le.
    [not_a_text] Ce fichier n'est pas un texte.
    [invalid_site] Ce site ne peut pas être autorisé.
    [unknown_plugin] Ce connecteur n'existe pas sur le serveur.
    [invalid_account] Ce nom est déjà utilisé, ou trop long.
    [invalid_settings] Configuration incomplète ou invalide.
    [invalid_blocked_commands] Écrivez une commande par ligne, 200 au plus. L'étoile n'est possible qu'à la fin.
    [invalid_budget] Choisissez un pourcentage entre 1 et 99.
    [invalid_idle_days] Choisissez entre 1 et 365 jours.
    [invalid_leave] Le retour ne peut pas être avant demain.
    [unknown_price] Le prix du modèle est inconnu : aucun plafond ne peut s'appliquer.
    [unknown_model] Ce modèle n'est plus proposé par le serveur.
    [agent_stopped] Ce collègue est arrêté à la suite d'une erreur. Consultez les journaux du serveur.
    [internal] Erreur interne du serveur. Consultez ses journaux.
   *[other] Demande refusée par le serveur : { $message }
}
unknown-argument = argument inconnu : { $argument }
startup-error = Erreur : { $error }

## Collègues

add-colleague = Ajouter un collègue
new-colleague = Nouveau collègue
configure-colleague = Configurer { $name }
colleague-name = Nom
colleague-name-example = Ada
colleague-create = Créer
colleague-created = { $name } a rejoint vos collègues.
instructions = Rôle et consignes
instructions-example = Vous êtes comptable. Vérifiez chaque chiffre deux fois.
instructions-help = Facultatif. S'applique à toutes ses conversations et missions. Pour une tâche ponctuelle ou régulière, créez plutôt une mission.
round = Point du jour
round-never = Jamais
round-help = Du lundi au vendredi, regarde où en est le travail et vous fait une proposition s'il y a lieu.
colleague-saved = Réglages enregistrés.
promise-due = pour le { $time }
promise-late = en retard depuis le { $time }
instructions-too-long = Consignes trop longues : { $length } caractères, pour { $max } au maximum.
name-taken = { $name } existe déjà.
delete = Supprimer
delete-ask = Supprimer…
deleting = Suppression…
delete-question = Supprimer { $name } ?
delete-help = Votre conversation et ses messages dans Général seront définitivement supprimés.{ $missions ->
    [0] { "" }
    [one] { " " }Sa mission en cours sera conservée, sans collègue.
   *[other] { " " }Ses { $missions } missions en cours seront conservées, sans collègue.
}
colleague-deleted = { $name } a été supprimé de vos collègues.

## Conversations

general-help = Tous vos collègues, ou @Nom pour un seul
write = Écrire un message
write-help = Entrée pour envoyer, Maj + Entrée pour aller à la ligne
send = Envoyer
attach = Joindre des fichiers
pasted-image = Capture { $time }
detach = Retirer
actions = Actions
configure = Configurer
memory = Mémoire
no-message = Aucun message.
say-hello = Dites bonjour à { $name }.
last-message = Aller au dernier message
older-messages = Messages plus anciens
conversation-paused = Conversation en pause. Vos messages seront lus à la reprise, depuis « Journal » dans le menu.
conversation = Conversation avec { $name }
file-saved = { $name } enregistré dans Téléchargements
file-not-saved = Enregistrement impossible : { $reason }
image = { "[" }image : { $name }]
unheard = Message non distribué : aucun collègue concerné n'est actif.

## Demandes d'accord

human-requests = Demandes
no-request = Personne n'attend de réponse de votre part.

approve = Approuver
deny = Refuser
denied = refusé
trust = Toujours autoriser { $site }
trusted = { $site } est désormais autorisé pour tous vos collègues.
approval = { $skill ->
    [read_web_page] { $name } demande à lire cette page :
    [send_mail] { $name } demande à envoyer cet e-mail :
    [create_file] { $name } demande à créer ce fichier :
    [replace_file] { $name } demande à modifier ce fichier :
    [create_mission] { $name } propose cette nouvelle mission :
    [add_event] { $name } demande à ajouter cet événement à votre agenda :
    [create_issue] { $name } demande à créer cette issue sur GitHub :
    [comment_issue] { $name } demande à publier ce commentaire sur GitHub :
    [close_issue] { $name } demande à fermer cette issue sur GitHub :
    [reopen_issue] { $name } demande à rouvrir cette issue sur GitHub :
    [label_issue] { $name } demande à changer les étiquettes de cette issue sur GitHub :
    [run_on_computer] { $name } demande à exécuter cette commande sur cet ordinateur :
   *[other] { $name } demande à utiliser { $skill } avec ces données :
}
approval-field = { $field ->
    [repository] Dépôt
    [number] Issue ou pull request
    [comment] Commentaire
    [title] Titre
    [description] Description
    [event_start] Début
    [event_end] Fin
    [to] Destinataires
    [cc] Copie
    [subject] Objet
    [reply_to] Réponse à l'e-mail
    [text] Texte
    [file] Fichier
    [content] Contenu
    [address] Adresse
    [start] À partir du caractère
    [issue] Issue
    [reason] Raison
    [duplicate_of] Doublon de l'issue
    [labels_added] Étiquettes ajoutées
    [labels_removed] Étiquettes retirées
    [command] Commande
   *[other] { $field }
}
approval-reason = { $reason ->
    [completed] Terminée
   *[not_planned] Non prévue
}
command-notice = Elle s'exécute avec tous vos droits. Le modèle lit ce qu'elle affiche.
command-refused = Pour approuver cette commande, autorisez d'abord cet ordinateur dans Administration › Réglages.
approval-field-empty = (vide)
approval-account = Compte « { $account } ». { $text }
approval-change-mission = { $name } propose un nouvel objectif pour « { $mission } » :
approval-resume-mission = { $name } propose de reprendre cette mission :
approval-cancel-mission = { $name } propose d'arrêter définitivement cette mission :

## Mémoire

memory-title = Mémoire de { $name }
memory-help = Prise en compte dans votre conversation et toutes ses missions. S'enrichit aussi au fil de vos échanges.
memory-empty = Aucune note. Ajoutez ici ce que { $name } doit retenir.
memory-count = { $count } sur { $max }
note-title = Sujet
note-title-example = Style des résumés
note-text = À retenir
note-text-example = Des résumés courts, sans jargon.
note-help = { $name } suivra cette note sans pouvoir la modifier.
note-edit = Modifier
note-saved = Note enregistrée.
note-deleted = Note supprimée.
note-delete-question = Supprimer « { $title } » ?
note-delete-help = { $name } n'en tiendra plus compte, ni ici ni dans ses missions.
note-title-too-long = Sujet trop long : { $max } caractères au maximum.
note-text-too-long = Texte trop long : { $max } caractères au maximum.
noted-by = Noté par { $name } le { $time }
noted-by-you = Noté par vous le { $time }
note-author-agent = Rédigée par le collègue
note-author-human = Rédigée par vous

## Missions

new-mission = Nouvelle mission
no-mission = Aucune mission.
objective = Objectif
objective-example = Chaque lundi à 9 h, résumer l'actualité du blog de Rust
objective-help = Précisez ce qu'il faut faire et, si besoin, à quel moment. La mission démarre aussitôt.
mission-not-started = Mission créée, mais non démarrée. Réessayez depuis sa page.
mission-named = Mission : { $objective }
back = Retour
older-entries = Entrées plus anciennes
pause = Mettre en pause
resume = Reprendre
stop = Arrêter
stop-ask = Arrêter…
stop-question = Arrêter définitivement cette mission ?
stop-help = Cette mission ne pourra pas être reprise. Son journal sera conservé.
assign = Confier la mission
assign-ask = Confier à…
assign-change = Changer…
assign-nobody = Aucun collègue
assign-help = Le journal et les notes de la mission seront conservés.
answer = Répondre
your-answer = Votre réponse
deny-reason = Motif du refus (facultatif)
question = { $name } vous demande :

mission-started = Mission démarrée.
mission-paused = Mission mise en pause.
mission-resumed = Mission reprise.
mission-stopped = Mission arrêtée.
mission-assigned = Mission confiée.
mission-assigned-to = Mission confiée à { $name }.
mission-unassigned = Mission retirée à son collègue.
approval-given = Demande approuvée.
approval-denied = Demande refusée.
answer-sent = Réponse envoyée.
change-saved = Modification enregistrée.

status = { $status ->
    [draft] Brouillon
    [pending] Prête
    [active] Active
    [paused] En pause
    [completed] Terminée
   *[cancelled] Arrêtée
}
away = Absent du bureau
away-until = Absent du bureau, de retour le { $day }
everyone-away = Les collègues sont en congé. Envoyez un message pour les réactiver.
conversation-away = { $name } est en congé. Vos messages seront lus à son retour.
state-stopped = Arrêt sur erreur, voir les journaux du serveur
notification-general = { $name } dans Général
state-thinking = Réflexion en cours…
state-busy = Occupé · { $step }
sprint-step = Étape { $step } sur { $count }
sprint = Sprint
state-sleeping = En veille jusqu'au { $time }
state-approval = En attente de votre accord
state-answer = En attente de votre réponse
state-idle = En attente d'un message

## Journal

# Les noms viennent du serveur : ceux qui sont inconnus sont montrés tels quels.
skill = { $name ->
    [list_files] Parcourir des fichiers
    [read_file] Lire un fichier
    [look_at_image] Regarder une image
    [create_file] Créer un fichier
    [create_pdf] Créer un PDF
    [replace_file] Modifier un fichier
    [replace_own_file] Modifier un fichier
    [list_mails] Parcourir les e-mails
    [read_mail] Lire un e-mail
    [send_mail] Envoyer un e-mail
    [notify_human] Envoyer une notification
    [run_on_computer] Exécuter une commande sur votre ordinateur
    [run_script] Exécuter un calcul
    [read_web_page] Lire une page web
    [read_trusted_page] Lire une page web
    [run_mission] Lancer une mission
    [create_mission] Créer une mission
    [change_mission] Modifier une mission
    [pause_mission] Mettre une mission en pause
    [resume_mission] Reprendre une mission
    [cancel_mission] Arrêter une mission
    [list_events] Consulter l'agenda
    [add_event] Ajouter un événement à l'agenda
    [list_metrics] Chercher une métrique
    [query_metrics] Consulter les métriques
    [list_alerts] Consulter les alertes
    [find_issues] Chercher sur GitHub
    [read_issue] Lire une issue ou une pull request
    [read_diff] Lire des changements de code
    [list_ci_runs] Consulter la CI
    [read_ci_log] Lire les logs de la CI
    [list_commits] Consulter les commits
    [read_repository] Lire un fichier sur GitHub
    [create_issue] Créer une issue sur GitHub
    [comment_issue] Commenter sur GitHub
    [close_issue] Fermer une issue sur GitHub
    [reopen_issue] Rouvrir une issue sur GitHub
    [label_issue] Changer les étiquettes d'une issue
   *[other] { $name }
}
with-account = { $text } ({ $account })
activity-times = { $activity } (x { $count })
event-skill-succeeded = { $skill } : réussi
event-skill-failed = { $skill } : échec
event-approval-requested = { $skill } : accord demandé
event-approval-granted = { $skill } : accord donné
event-approval-denied = { $skill } : accord refusé
event-asked = Question posée
event-answered = Réponse reçue
event-human-said = Votre message
event-requested = Demandé dans la conversation
event-agent-said = Message du collègue
event-mission-approval = { $mission } : accord demandé ({ $skill })
event-mission-completed = { $mission } : terminée
event-mission-budget = { $mission } : { $budget }
event-note-saved = Note enregistrée : { $title }
event-note-deleted = Note supprimée : { $title }
event-note-rejected = Note refusée : { $title }
event-promise = { $change ->
    [kept] Engagement tenu : { $title }
    [dropped] Engagement abandonné : { $title }
   *[made] Engagement pris : { $title }
}
event-round = Point du jour
event-sprint = Sprint, étape { $step } sur { $count } : { $title }
event-sprint-done = Sprint terminé
event-sprint-stopped = Sprint interrompu
event-mission-sprint = { $mission } : { $sprint }
event-brain-failed = Échec du modèle
event-step-limit = Trop d'actions consécutives : pause forcée
event-slept = En veille jusqu'au { $time }
event-idled = En attente d'un message
event-followed = Se réveillera pour : { $signals }
event-unfollowed = Ne suit plus rien
event-signaled = Réveil : { $signal }
signal = { $name ->
    [new_mail] nouveau mail
    [event_soon] rendez-vous proche
    [calendar_changed] agenda modifié
    [alert_firing] nouvelle alerte
    [alert_resolved] alerte terminée
    [ci_failed] échec de la CI
    [issue_opened] nouvelle issue
    [pull_request_opened] nouvelle pull request
    [new_comment] nouveau commentaire
   *[other] { $name }
}
event-project-opened = Projet : { $name }
event-project-noted = Note sur le projet
event-review-started = Relecture en cours
event-reviewer-read = Lu par le relecteur
event-reviewed = { $count ->
    [0] Relu : aucun problème
    [one] Relu : { $count } problème
   *[other] Relu : { $count } problèmes
}
event-review-stopped = Relecture non faite
event-assigned = Confiée à { $name }
event-unassigned = Retirée à son collègue
event-redefined = Nouvel objectif
event-completed = Mission terminée
out-of-budget = Plafond de dépenses atteint : arrêt jusqu'au { $time }

report-approval = Accord nécessaire : { $skill }.
report-completed = Mission terminée. { $summary }
report-budget = Plafond de dépenses atteint : arrêt jusqu'au { $time }. Vous pouvez le modifier dans Administration.

## Administration

tab-spending = Dépenses
tab-leaves = Congés
tab-connectors = Connecteurs
tab-sites = Sites
tab-settings = Réglages

spending-help = Les montants sont des estimations hors taxes : seule la facture du fournisseur fait foi.
this-month = Ce mois-ci
last-days = 30 derniers jours
by-colleague = Par collègue, ce mois-ci
costliest-missions = Missions les plus coûteuses, ce mois-ci
deleted-colleagues = Collègues supprimés
day-cost = { $day } : { $cost }
highest-cost = Maximum : { $cost }
requests = { $count ->
    [0] Aucune requête au modèle
    [one] 1 requête au modèle
   *[other] { $count } requêtes au modèle
}
unknown-price = Le prix du modèle est inconnu pour certaines requêtes : le total est incomplet. Définissez LLM_INPUT_PRICE et LLM_OUTPUT_PRICE sur le serveur.

budget-title = Budget du mois
budget-ask = Budget…
budget-none = Aucun budget
budget-help = Pour tous les collègues réunis. Une fois le budget atteint, ils s'arrêtent tous jusqu'au mois suivant. Laissez vide pour ne pas limiter.
budget-alert-label = Alerte, en pourcentage du budget
budget-alert-none = Aucune alerte
budget-alert-help = Vous êtes prévenu une fois par mois, dans l'app et sur Telegram s'il est relié.
budget-alert-invalid = Choisissez un pourcentage entre 1 et 99.
budget-saved = Budget enregistré.
budget-removed = Budget supprimé.
budget-near = Le budget du mois est bientôt atteint : { $spent } sur { $monthly }.
budget-reached = Le budget du mois est atteint : { $spent } sur { $monthly }. Vos collègues s'arrêtent jusqu'au mois prochain, ou jusqu'à ce que vous l'augmentiez dans Administration.

cap-ask = Plafond…
cap-title = Plafond de { $name }
cap-label = Dollars par mois
cap-none = Aucun plafond
cap-help = S'applique à sa conversation et à toutes ses missions. Une fois le plafond atteint, il s'arrête jusqu'au mois suivant. Laissez vide pour ne pas limiter.
cap-invalid = Montant invalide. Exemples : 5 ou 2,50.
cap-saved = Plafond enregistré.
cap-removed = Plafond supprimé.
cap-reached = Plafond atteint : arrêt jusqu'au mois prochain
cap-usage = { $cost } sur { $cap }

plugin-set-up = Configurer…
plugin-link = Relier
plugin-saved = { $name } est configuré.
plugin-removed = Connecteur retiré.
plugin-remove-help = Sa configuration sera supprimée du serveur et devra être saisie à nouveau.
plugin-failed = En panne, nouvel essai automatique : { $reason }
plugin-off = Compte non configuré. Retirez-le, puis ajoutez-le à nouveau.

# Le nom d'un connecteur, puis celui du compte.
account-named = { $plugin } · { $name }
account-add = Ajouter un compte…
account-change = Compte…
account-name = Nom du compte
account-access = Collègues autorisés
account-for-all = Tous les collègues
account-for = Réservé à : { $names }
account-for-nobody = Aucun collègue autorisé
account-saved = Compte modifié.
setting-optional = { $label } (facultatif)
tools = Outils…
tools-used = { $count ->
    [0] Aucun outil activé
    [one] { $count } outil activé
   *[other] { $count } outils activés
}
tools-saved = Outils modifiés.
tool-free = Sans demander votre accord

leaves = Congés
leaves-help = Un collègue en congé ne fait plus rien : ni réponse, ni mission, ni point du jour. Il reprend là où il en était à son retour.
leaves-nobody = Aucun collègue
auto-leave = Congé automatique
auto-leave-days = { $days ->
    [one] Après { $days } jour sans vous
   *[other] Après { $days } jours sans vous
}
auto-leave-never = Jamais
auto-leave-help = Si vous n'ouvrez pas l'app et n'écrivez rien pendant ce temps, tous vos collègues se mettent en congé. Un message suffit à les faire revenir, sauf ceux que vous avez mis en congé.
auto-leave-saved = Congé automatique enregistré.
present = Au travail
leave-start = Mettre en congé
leave-end = Faire revenir
leave-endless = Jusqu'à nouvel ordre
leave-until = De retour le { $day }
leave-started = { $name } est en congé.
leave-ended = { $name } est de retour.

sites = Sites toujours autorisés
sites-none = Aucun site
site-removed = Site retiré.
site-remove-help = Votre accord sera de nouveau demandé avant de lire { $site }.

language = Langue
language-system = Langue du système
language-unsaved = La langue n'a pas pu être enregistrée. Elle devra être choisie au prochain lancement.

server = Serveur
setup-model = Modèle par défaut
setup-price = Prix
setup-price-value = { $input } en entrée, { $output } en sortie, par million de tokens
setup-price-unknown = Inconnu
setup-sites = Sites lus sans accord
setup-sites-none = Aucun
setup-version = Version de l'API
setup-help = Ces réglages se modifient dans le fichier .env du serveur. Pour proposer les modèles d'un autre fournisseur, ajoutez-y sa clé.

## Workspace

workspace = Workspace
projects = Projets
folders = Dossiers
files = Fichiers
history = Historique
file-name = Nom
file-kind = Type
file-owner = Responsable
file-changed = Modifié
file-size = Taille
new-project = Nouveau projet
new-folder = Nouveau dossier
new-text = Nouveau document
add-files = Ajouter des fichiers
adding-files = Envoi…
rename = Renommer
rename-title = Renommer { $name }
edit-text = Modifier
name-with-slash = Un nom ne peut pas contenir / ni \.
file-delete-help = La suppression est définitive.
folder-delete-help = Le dossier et tout ce qu'il contient seront définitivement supprimés.
project-delete-help = Son historique et tous ses fichiers seront définitivement supprimés.
file-deleted = { $name } a été supprimé.
files-added = { $count ->
    [one] { $count } fichier ajouté
   *[other] { $count } fichiers ajoutés
}
file-not-added = { $name } n'a pas été ajouté : { $reason }
files-replace-question = { $count ->
    [one] Remplacer { $name } ?
   *[other] Remplacer { $count } fichiers ?
}
files-replace-help = Déjà dans ce dossier : { $names }. Leur contenu actuel sera perdu.
files-replace = Remplacer
changed-at = Modifié : { $when }
date-format = %d/%m/%Y
size-bytes = { $size } o
size-kilobytes = { $size } Ko
size-megabytes = { $size } Mo
folder-empty = Aucun fichier
preview-failed = Aperçu impossible. Téléchargez le fichier pour l'ouvrir.
preview-empty = Cette feuille est vide.
preview-slide = Diapositive { $number }
download = Télécharger
files-omitted = { $count ->
    [one] { $count } autre élément non affiché
   *[other] { $count } autres éléments non affichés
}
file-pdf = PDF
file-spreadsheet = Tableur
file-document = Document
file-slides = Présentation
file-text = Texte
file-typst = Document Typst
file-image = Image
file-audio = Audio
file-video = Vidéo
file-archive = Archive
file-code = Données ou code
file-font = Police
file-other = Fichier
you = Vous
reviewer = Relecteur
project-requested = Demande
project-answered = Réponse : { $question }
project-joined = A rejoint le projet
project-planned = Étapes prévues
project-step-finished = Étape terminée
project-step-stopped = Étape abandonnée
project-said = Message
project-used = { $name ->
    [list_files] Fichiers parcourus
    [read_file] Fichier lu
    [create_file] Fichier créé
    [create_pdf] PDF créé
    [replace_file] Fichier modifié
    [replace_own_file] Fichier modifié
    [send_mail] E-mail envoyé
    [read_mail] E-mail lu
    [run_on_computer] Commande exécutée sur votre ordinateur
    [run_script] Calcul exécuté
    [read_web_page] Page web lue
    [read_trusted_page] Page web lue
   *[other] { skill }
}
project-sent-to-review = Relecture demandée
project-reviewed = { $count ->
    [0] Aucun problème
    [one] { $count } problème
   *[other] { $count } problèmes
}

## Apparence

tab-appearance = Apparence
theme = Thème
theme-classic-dark = Classique sombre
theme-classic-white = Classique clair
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
font = Police
font-system = Police du système
font-missing = { $name } n'est pas installée.
font-smaller = Réduire le texte
font-larger = Agrandir le texte
search = Rechercher
accent = Couleur d'accent
reset = Rétablir
appearance-unsaved = L'apparence n'a pas pu être enregistrée. Elle devra être choisie au prochain lancement.

## Modèles

model = Modèle
model-help = Utilisé dans sa conversation et ses missions, sauf celles où vous en choisissez un autre.
model-choose = Changer de modèle
model-default = Par défaut : { $name }
model-usual = Habituel : { $name }
model-unavailable = { $name } (indisponible)
model-prices = Prix par million de tokens, en entrée / en sortie
model-changed = Modèle modifié. Il servira dès la prochaine étape.
provider = { $id ->
    [openai] OpenAI
    [mistral] Mistral
    [anthropic] Anthropic
   *[other] { $id }
}
model-price = { $input } / { $output }

## Palette de commandes

palette = Palette de commandes
palette-example = @Ada fais le point sur /projet, ou le nom d'une page
palette-help = @ collègue · / projet · ↑ ↓ choisir · Entrée valider · Échap fermer
palette-incomplete = Écrivez votre message après @Nom.
palette-nothing = Rien à ce nom. Pour écrire à un collègue, commencez par @.
send-to = Envoyer à { $name }
send-general = Envoyer dans Général
sending-to = Envoi à { $name }…
sending-general = Envoi dans Général…

## Versions

setup-app-version = Version de l'app
server-outdated = Le serveur (version { $server }) est plus ancien que l'app ({ $app }). Mettez-le à jour : certaines fonctions peuvent manquer.
incompatible-server = Ce serveur (version { $server }) est trop ancien pour l'app ({ $app }). Mettez le serveur à jour.
incompatible-server-unknown = Ce serveur est trop ancien pour l'app ({ $app }). Mettez le serveur à jour.
incompatible-app = L'app ({ $app }) est trop ancienne pour ce serveur (version { $server }). Téléchargez la nouvelle app.
release-new = La version { $version } est disponible
release-see = Voir la version
release-ready = Téléchargez la nouvelle app pour en profiter.
release-server-first = Mettez d'abord votre serveur à jour (il est en { $server }), puis l'app.
release-incompatible = Elle ne marche pas avec votre serveur actuel ({ $server }) : mettez-le à jour en même temps que l'app.
computer = Cet ordinateur
computer-allow = Laisser mes collègues demander à exécuter des commandes ici
computer-help = Chaque commande attend votre accord dans cette app, tant qu'elle est ouverte. Ce qu'elle affiche est envoyé au fournisseur du modèle.
computer-question = Autoriser les commandes sur cet ordinateur ?
computer-warning = Une commande approuvée agit avec tous vos droits : elle peut lire, modifier ou supprimer vos fichiers. N'approuvez que ce que vous comprenez.
computer-confirm = Autoriser
computer-unsaved = Ce choix ne sera pas gardé après la fermeture de l'app.
blocked-ask = { $count ->
    [0] Commandes interdites : aucune…
   *[other] Commandes interdites ({ $count })…
}
blocked-title = Commandes interdites
blocked-help = Une par ligne, comme « sudo » ou « git push ». Une étoile à la fin remplace n'importe quelle suite. Elles sont refusées sans même vous être proposées. C'est un garde-fou contre les erreurs : une commande peut être déguisée, lisez toujours ce que vous approuvez.
blocked-saved = Commandes interdites enregistrées.

releases = Nouvelles versions
releases-look = Me prévenir quand une nouvelle version existe
releases-help = L'app le demande à GitHub une fois par jour, sans rien envoyer sur vous ni sur votre serveur.
releases-unsaved = Ce choix ne pourra pas être retenu pour la prochaine fois.
