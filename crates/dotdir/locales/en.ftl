# Clickable status bar warning. Opens a confirmation without changing trust.
git-trust-status = Git: Trust Repository…

# Tooltip on the ownership warning. $path is the full repository root.
git-trust-tip = Another user owns { $path }. Click to review Git trust.

# Title of the dialog asking permission to add a Git ownership exception.
git-trust-title = Trust this repository in Git?

# Warning before adding $path to the user's Git configuration. Keep safe.directory literal.
git-trust-detail = Another user owns this repository.

    { $path }

    Trust it only if you trust everyone who can change it. Git may use its configuration and run hooks. This adds the path to your global Git safe.directory list. DotDir workspace trust stays unchanged.

# Default button that dismisses the Git trust dialog without making changes.
git-trust-cancel = Cancel

# Button that permanently adds this repository to the user's Git safe.directory list.
git-trust-confirm = Trust Repository

# Trust rejected because the path is unsafe or cannot be represented in Git configuration.
git-trust-path = Cannot safely trust this repository path.

# The repository disappeared or changed while the dialog was open.
git-trust-changed = Repository changed. Refresh before trusting it.

# Git executable could not start. $error is a system diagnostic.
git-trust-launch = Could not start Git: { $error }

# Git failed to write the global trust list. $error comes from Git.
git-trust-write = Could not update Git configuration: { $error }

# Configuration was written but status still failed. $error is the provider diagnostic.
git-trust-retry = Git configuration updated, but status is still unavailable: { $error }

# Tab title and tooltip. $repo is a folder name or path.
scm-title = Source Control · { $repo }

# Tooltip explaining incoming and outgoing commit counts. Fetch is a menu action.
scm-tracking = Counts reflect the last fetch. Use Repository → Fetch to check the remote.

# Failed status scan. $error is the Git provider's diagnostic.
scm-error = Could not read Git status. { $error }

# Shown when Source Control is opened outside a supported repository.
scm-no-provider = No Source Control provider found for this folder. Enable a source control provider in Extensions.

# Status page when the provider or folder is missing. F11 opens Extensions.
scm-unavailable = Repository status unavailable. Check the folder and enable its source control provider in F11.

# Placeholder in the multiline commit message editor.
scm-message = Commit message

# Short status during an operation that blocks commits.
scm-busy = Working…

# Commit disabled until conflicting files are resolved and staged.
scm-conflicts = Resolve and stage conflicts before committing.

# Status when Git reports no local changes.
scm-clean = Working tree is clean.

# Hint when there are local changes but none staged.
scm-stage = Stage changes to commit.

# Workspace trust is separate from the Git ownership exception.
scm-trust = Commit requires workspace trust because Git may run hooks.

# Disabled commit button when the index is empty.
scm-commit = Commit staged

# Commit button. $count is the number of staged files.
scm-commit-count = Commit staged · { $count }

# F1 command to open Source Control for the active folder.
scm-open = Source Control: Open

# F1 command to choose automatic Git fetch settings.
scm-configure-fetch = Git: Configure Auto Fetch

# File panel gutter tooltip and screen reader status for conflict Git entries. Folders summarize descendants.
git-gutter-conflict = Git · Merge conflict

# File panel gutter tooltip and screen reader status for deleted Git entries. Folders summarize descendants.
git-gutter-deleted = Git · Deleted

# File panel gutter tooltip and screen reader status for added Git entries. Folders summarize descendants.
git-gutter-added = Git · Added

# File panel gutter tooltip and screen reader status for untracked Git entries. Folders summarize descendants.
git-gutter-untracked = Git · Untracked

# File panel gutter tooltip and screen reader status for renamed Git entries. Folders summarize descendants.
git-gutter-renamed = Git · Renamed

# File panel gutter tooltip and screen reader status for modified Git entries. Folders summarize descendants.
git-gutter-modified = Git · Modified

# File panel gutter tooltip and screen reader status for mixed Git entries. Folders summarize descendants.
git-gutter-mixed = Git · Multiple change types

# Screen reader label for the Git button at the end of a panel. $branch is the branch name, $count the change count and $tracking optional ahead/behind arrows with counts.
panel-git-open = Open Source Control for { $branch }. Changes: { $count }{ $tracking }

# Heading for display language and theme settings.
settings-appearance = Appearance

# Label of the dropdown for the app interface, independent of the file language.
language-title = Display Language

# F1 command opening the list of interface languages.
language-command = Configure Display Language

# Language option that follows the operating system and clears the saved override.
language-system = System Default

# Help below the language dropdown. Translation coverage is partial.
language-help = Restart DotDir to apply changes. Untranslated text appears in English.

# Marks the selected item in a list of preferences.
preference-current = Current

# Prompt to restart all windows after a language change.
language-restart-title = Restart DotDir to change the display language?

# Shown after saving. $language is the chosen language name or the system default label.
language-restart-detail = Saved your selection ({ $language }). Restart all DotDir windows now or apply it the next time you open DotDir.

# Dismiss the prompt and keep the saved language for the next launch.
language-later = Restart Later

# Restart all DotDir windows after checking for unsaved work.
language-restart-now = Restart Now

# Error title when the selected language could not be saved.
language-save-error = Could not save the display language

# Restart was blocked because changes in at least one window cannot be restored.
language-restart-unsaved = Save or close changes that cannot be restored before restarting DotDir.

# Editor tab for a missing local file. $name is the filename still open in memory.
tab-deleted = { $name } (deleted)
