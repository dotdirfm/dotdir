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

# Appearance · label.
appearance-label-system-default = System Default

# Appearance · label.
appearance-label-built-in-file-icons = Built-in file icons

# Appearance · label.
appearance-label-load-color-theme-from-path = Load color theme from path…

# Appearance · label.
appearance-label-load-file-icon-theme-from-path = Load file icon theme from path…

# Appearance · choose keymap.
appearance-choose-keymap-dotdir-default = DotDir Default

# Appearance · choose keymap.
appearance-choose-keymap-keyboard-shortcut-profile = Keyboard Shortcut Profile

# Appearance · choose wheel sensitivity.
appearance-choose-wheel-sensitivity-file-panel-wheel-sensitivity = File Panel Wheel Sensitivity

# Appearance · choose interface font.
appearance-choose-interface-font-interface-font = Interface Font

# Appearance · choose icon theme.
appearance-choose-icon-theme-file-icon-theme = File Icon Theme

# Appearance · pick appearance.
appearance-pick-appearance-file-icon-theme = File Icon Theme

# Appearance · pick appearance.
appearance-pick-appearance-color-theme = Color Theme

# Appearance · apply preference choice.
appearance-apply-preference-choice-change-keyboard-shortcut-profile = Change Keyboard Shortcut Profile

# Appearance · apply preference choice.
appearance-apply-preference-choice-change-file-panel-wheel-sensitivity = Change File Panel Wheel Sensitivity

# Appearance · load icon choice.
appearance-load-icon-choice-loading-file-icon-theme = Loading file icon theme…

# Appearance · prompt icon theme.
appearance-prompt-icon-theme-load-file-icon-theme = Load file icon theme

# Appearance · prompt icon theme.
appearance-prompt-icon-theme-enter-the-extension-folder-containing-package-json = Enter the extension folder containing package.json and its icon assets.

# Appearance · clear icon theme.
appearance-clear-icon-theme-could-not-set-file-icons = Could Not Set File Icons

# Appearance · clear icon theme.
appearance-clear-icon-theme-using-built-in-file-icons = Using built-in file icons

# Appearance · prompt color theme.
appearance-prompt-color-theme-load-vs-code-color-theme = Load VS Code Color Theme

# Appearance · prompt color theme.
appearance-prompt-color-theme-enter-a-theme-file-or-an = Enter a theme file or an unpacked VS Code extension folder.

# Appearance · choose color theme.
appearance-choose-color-theme-vs-code-color-themes = VS Code Color Themes

# Appearance · load color theme.
appearance-load-color-theme-loading-color-theme = Loading color theme…

# Appearance · use builtin theme.
appearance-use-builtin-theme-could-not-set-color-theme = Could Not Set Color Theme

# Command state · filtered commands.
command-state-filtered-commands-extension = Extension

# Debug sessions · debug modal.
debug-sessions-debug-modal-continue = Continue

# Debug sessions · debug modal.
debug-sessions-debug-modal-step-over = Step Over

# Debug sessions · debug modal.
debug-sessions-debug-modal-step-into = Step Into

# Debug sessions · debug modal.
debug-sessions-debug-modal-step-out = Step Out

# Debug sessions · debug modal.
debug-sessions-debug-modal-stop-debugging = Stop Debugging

# Debug sessions · debug modal.
debug-sessions-debug-modal-variables = Variables

# Debug sessions · debug modal.
debug-sessions-debug-modal-debug-sessions-and-call-stack = Debug Sessions and Call Stack

# Debug sessions · debug modal.
debug-sessions-debug-modal-no-active-debug-sessions = No active debug sessions

# Debug sessions · debug modal.
debug-sessions-debug-modal-filter-frames-output-and-actions = Filter frames, output and actions

# Desktop update ui · desktop action.
desktop-update-ui-desktop-action-application-updates-are-disabled-in-settings = Application updates are disabled in Settings.

# Desktop update ui · desktop action.
desktop-update-ui-desktop-action-no-downloaded-update-use-download-update = No downloaded update. Use Download Update first.

# Desktop update ui · start desktop check.
desktop-update-ui-start-desktop-check-an-update-check-is-already-running = An update check is already running.

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-could-not-check-for-dotdir-updates = Could not check for DotDir updates

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-dotdir-is-up-to-date = DotDir is up to date.

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-restart-and-update = Restart and Update

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-download = Download

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-downloads = Downloads

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-release-notes = Release Notes

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-later = Later

# Desktop update ui · poll desktop update.
desktop-update-ui-poll-desktop-update-dotdir-updates = DotDir Updates

# Dialogs · prompt file transfer.
dialogs-prompt-file-transfer-rename-or-move = Rename or move

# Dialogs · prompt file transfer.
dialogs-prompt-file-transfer-move = Move

# Dialogs · prompt file transfer.
dialogs-prompt-file-transfer-copy = Copy

# Dialogs · prompt.
dialogs-prompt-cannot-access-selection = Cannot access selection

# Dialogs · prompt create archive.
dialogs-prompt-create-archive-archive = Archive

# Dialogs · accept create archive.
dialogs-accept-create-archive-file-operation = File operation

# Dialogs · accept create archive.
dialogs-accept-create-archive-create-archive = Create Archive

# Dialogs · show modal.
dialogs-show-modal-search-commands-to-add = Search commands to add

# Document format · format from menu.
document-format-format-from-menu-format-code-with = Format Code With

# Document format · format from menu.
document-format-format-from-menu-choose-a-formatter-for-this-operation = Choose a formatter for this operation

# Document format · run native source action.
document-format-run-native-source-action-no-import-changes = No import changes

# Document format · run native source action.
document-format-run-native-source-action-source-action = Source Action

# Document format · run native source action.
document-format-run-native-source-action-applying-changes = Applying changes…

# Document format · format active document.
document-format-format-active-document-formatting-applied = Formatting applied

# Document format · format active document.
document-format-format-active-document-formatter-returned-no-changes = Formatter returned no changes

# Document format · format active document.
document-format-format-active-document-formatting = Formatting

# Document service · snapshot.
document-service-snapshot-no-open-document = No open document

# Document service · set selection.
document-service-set-selection-invalid-selection-range = Invalid selection range

# Document service · watch.
document-service-watch-too-many-document-subscriptions = Too many document subscriptions

# Editor assistance · empty message.
editor-assistance-empty-message-searching-for-symbols = Searching for symbols…

# Editor assistance · empty message.
editor-assistance-empty-message-enter-a-symbol-name-to-search = Enter a symbol name to search the workspace

# Editor assistance · empty message.
editor-assistance-empty-message-no-matching-options = No matching options

# Editor assistance · update signature.
editor-assistance-update-signature-no-signature-help-at-the-cursor = No signature help at the cursor

# Editor assistance · update signature.
editor-assistance-update-signature-signature-help = Signature Help

# Editor assistance · open symbols.
editor-assistance-open-symbols-go-to-symbol-in-workspace = Go to Symbol in Workspace

# Editor assistance · open symbols.
editor-assistance-open-symbols-go-to-symbol-in-file = Go to Symbol in File

# Editor assistance · open symbols.
editor-assistance-open-symbols-type-a-symbol-name = Type a symbol name

# Editor assistance · update symbol search.
editor-assistance-update-symbol-search-find-symbols = Find Symbols

# Editor assistance · jump to symbol.
editor-assistance-jump-to-symbol-go-to-symbol = Go to Symbol

# Errors · error.
errors-error-error = Error

# Extension documents · poll callback.
extension-documents-poll-callback-continue-only-if-you-expected-this = Continue only if you expected this request.

# Extension documents · poll callback.
extension-documents-poll-callback-cancel = Cancel

# Extension documents · poll callback.
extension-documents-poll-callback-open = Open

# Extension listing · queue extension.
extension-listing-queue-extension-command-worker-busy = Command worker busy

# File launch · button.
file-launch-button-open-anyway = Open Anyway

# File launch · button.
file-launch-button-source-in-new-terminal = Source in New Terminal

# File launch · button.
file-launch-button-run-in-new-terminal = Run in New Terminal

# File launch · button.
file-launch-button-source = Source

# File launch · button.
file-launch-button-run = Run





# File launch · request shell file.
file-launch-request-shell-file-source-script = Source Script?

# File launch · request shell file.
file-launch-request-shell-file-run-program = Run Program?

# Floating · render floating.
floating-render-floating-settings = Settings

# Floating · render floating.
floating-render-floating-extensions = Extensions

# Floating · render floating.
floating-render-floating-move-to-left-panel = Move to Left Panel

# Floating · render floating.
floating-render-floating-move-to-right-panel = Move to Right Panel

# Floating · render floating.
floating-render-floating-restore = Restore

# Floating · render floating.
floating-render-floating-maximize = Maximize

# Floating · render floating.
floating-render-floating-close = Close

# Git diff · new.
git-diff-new-first-parent = First parent

# Git diff · new.
git-diff-new-commit-branch-or-tag = Commit, branch or tag

# Git diff · poll.
git-diff-poll-git-comparison-worker-stopped = Git comparison worker stopped

# Git diff · render git diff.
git-diff-render-git-diff-from = From

# Git diff · render git diff.
git-diff-render-git-diff-to = To

# Git diff · render git diff.
git-diff-render-git-diff-compare = Compare

# Git diff · render git diff.
git-diff-render-git-diff-refresh = Refresh

# Git diff · render git diff.
git-diff-render-git-diff-back = Back

# Git diff · render git diff.
git-diff-render-git-diff-loading-comparison = Loading comparison…

# Git diff · render git diff.
git-diff-render-git-diff-parent-commit = Parent commit

# Git diff · render git diff.
git-diff-render-git-diff-previous = Previous

# Git diff · render git diff.
git-diff-render-git-diff-next = Next

# Git diff · render git diff.
git-diff-render-git-diff-no-differences = No differences.

# Guest window · guest window call.
guest-window-guest-window-call-a-terminal-needs-a-trusted-workspace = A terminal needs a trusted workspace

# Inlay hints · update inlay hints.
inlay-hints-update-inlay-hints-inlay-hints = Inlay hints

# Language interactions · resize selection.
language-interactions-resize-selection-no-selection-range-provider = No selection range provider

# Modal actions · accept modal.
modal-actions-accept-modal-cancelling-the-operation-before-closing = Cancelling the operation before closing…

# Modal actions · accept modal.
modal-actions-accept-modal-error = Error

# Native commands · timeout.
native-commands-timeout-guest-service-timed-out-after-dispatch = Guest service timed out after dispatch. The outcome is unknown.

# Native commands · timeout.
native-commands-timeout-guest-service-expired-before-dispatch = Guest service expired before dispatch

# Native git · auto fetch label.
native-git-auto-fetch-label-auto-fetch-restricted = Auto Fetch · Restricted

# Native git · auto fetch label.
native-git-auto-fetch-label-auto-fetch-off = Auto Fetch · Off

# Native git · poll auto fetch.
native-git-poll-auto-fetch-authentication-failed-auto-fetch-paused-until-a = Authentication failed. Auto-fetch paused until a successful manual remote operation or re-enabling auto-fetch.

# Native git · poll auto fetch.
native-git-poll-auto-fetch-auto-fetch-failed-will-retry-after-the = Auto-fetch failed. Will retry after the configured interval.

# Native git · offer auto fetch.
native-git-offer-auto-fetch-would-you-like-dotdir-to-periodically = Would you like DotDir to periodically run `git fetch` in trusted repositories?

# Native git · offer auto fetch.
native-git-offer-auto-fetch-this-updates-incoming-and-outgoing-commit = This updates incoming and outgoing commit counts without changing your working files. Change this anytime with F1 → Git: Configure Auto Fetch.

# Native git · offer auto fetch.
native-git-offer-auto-fetch-yes = Yes

# Native git · offer auto fetch.
native-git-offer-auto-fetch-no = No

# Native git · offer auto fetch.
native-git-offer-auto-fetch-ask-me-later = Ask Me Later

# Native panels · enqueue native.
native-panels-enqueue-native-panel-provider-unavailable = Panel provider unavailable

# Native panels · enqueue native.
native-panels-enqueue-native-refreshing-panel-try-the-action-again = Refreshing panel. Try the action again.

# Native panels · enqueue native.
native-panels-enqueue-native-panel-action-already-in-progress = Panel action already in progress

# Native panels · poll native panels.
native-panels-poll-native-panels-provider-unavailable = Provider unavailable

# Native viewer · new.
native-viewer-new-sample-text = Sample text

# Native viewer · load.
native-viewer-load-viewer-disabled-or-workspace-access-denied = Viewer disabled or workspace access denied

# Native viewer · render.
native-viewer-render-loading = Loading…

# Native viewer · render.
native-viewer-render-save-cell = Save cell

# Native viewer · render.
native-viewer-render-cancel = Cancel

# Native viewer · render.
native-viewer-render-previous = Previous

# Native viewer · render.
native-viewer-render-next = Next

# Native viewer · render.
native-viewer-render-refresh = Refresh

# Native viewer · render.
native-viewer-render-apply = Apply

# Native viewer · render.
native-viewer-render-select-a-writable-cell-to-edit = Select a writable cell to edit it.

# Native viewer · render.
native-viewer-render-read-only = Read-only

# Node ui · run node job.
node-ui-run-node-job-checking-node-js = Checking Node.js…

# Node ui · download node.
node-ui-download-node-downloading-node-js-and-verifying-the-release = Downloading Node.js and verifying the release signature…

# Node ui · pick node.
node-ui-pick-node-select-official-node-archive = Select official Node archive

# Node ui · pick node.
node-ui-pick-node-select-node-executable = Select Node executable

# Node ui · list node versions.
node-ui-list-node-versions-loading-compatible-versions = Loading compatible versions…

# Node ui · save mirror.
node-ui-save-mirror-enter-an-https-distribution-url-without = Enter an HTTPS distribution URL without credentials, query or fragment.

# Node ui · save mirror.
node-ui-save-mirror-saved-the-default-distribution-source = Saved the default distribution source.

# Node ui · prefer node.
node-ui-prefer-node-updated-runtime-preference = Updated runtime preference.

# Node ui · node detail.
node-ui-node-detail-checking-installed-versions = Checking installed versions…

# Node ui · node detail.
node-ui-node-detail-no-compatible-runtime-installed = No compatible runtime installed

# Node ui · node detail.
node-ui-node-detail-manage-node-js = Manage Node.js…

# Node ui · runtime row.
node-ui-runtime-row-use-automatic-selection = Use automatic selection

# Node ui · runtime row.
node-ui-runtime-row-prefer = Prefer

# Node ui · runtime row.
node-ui-runtime-row-confirm-removal = Confirm removal

# Node ui · runtime row.
node-ui-runtime-row-remove = Remove

# Node ui · runtime row.
node-ui-runtime-row-no-assigned-extensions = No assigned extensions

# Node ui · render node dialog.
node-ui-render-node-dialog-no-compatible-runtime-is-installed-you = No compatible runtime is installed. You can skip setup and keep the extension installed.

# Node ui · render node dialog.
node-ui-render-node-dialog-dotdir-prefers-the-newest-compatible-installed = DotDir prefers the newest compatible installed version. A preferred executable takes precedence when it matches.

# Node ui · render node dialog.
node-ui-render-node-dialog-checking-installed-versions = Checking installed versions…

# Node ui · render node dialog.
node-ui-render-node-dialog-no-node-js-executables-found = No Node.js executables found.

# Node ui · render node dialog.
node-ui-render-node-dialog-clear-unavailable-preferred-executable = Clear unavailable preferred executable

# Node ui · render node dialog.
node-ui-render-node-dialog-install-into-dotdir = Install into DotDir

# Node ui · render node dialog.
node-ui-render-node-dialog-distribution-url-official-source-or-https = Distribution URL (official source or HTTPS mirror)

# Node ui · render node dialog.
node-ui-render-node-dialog-use-official-source = Use official source

# Node ui · render node dialog.
node-ui-render-node-dialog-save-as-default = Save as default

# Node ui · render node dialog.
node-ui-render-node-dialog-automatic-latest-compatible-lts-preferred = Automatic (latest compatible LTS preferred)

# Node ui · render node dialog.
node-ui-render-node-dialog-automatic = Automatic

# Node ui · render node dialog.
node-ui-render-node-dialog-download = Download

# Node ui · render node dialog.
node-ui-render-node-dialog-offline-archive = Offline archive…

# Node ui · render node dialog.
node-ui-render-node-dialog-select-executable = Select executable…

# Node ui · render node dialog.
node-ui-render-node-dialog-skip = Skip

# Node ui · render node dialog.
node-ui-render-node-dialog-close = Close

# Node ui · render node dialog.
node-ui-render-node-dialog-for-offline-installation-place-shasums256-txt-and = For offline installation, place SHASUMS256.txt and SHASUMS256.txt.sig beside the official archive.

# Notebooks · receive notebook.
notebooks-receive-notebook-notebooks-require-a-trusted-workspace = Notebooks require a trusted workspace

# Notebooks · book modal.
notebooks-book-modal-save-changes = Save changes

# Notebooks · book modal.
notebooks-book-modal-save-notebook = Save notebook

# Notebooks · book modal.
notebooks-book-modal-close-notebook = Close notebook

# Notebooks · book modal.
notebooks-book-modal-notebook-cells-and-outputs = Notebook Cells and Outputs

# Notebooks · book modal.
notebooks-book-modal-no-open-notebooks = No open notebooks

# Notebooks · book modal.
notebooks-book-modal-filter-cells-and-output = Filter cells and output

# Notebooks · notebook action.
notebooks-notebook-action-edit-cell = Edit Cell

# Opening · open system location.
opening-open-system-location-open-with-system-default-requires-a = Open with System Default requires a local file or folder.

# Opening · open system location.
opening-open-system-location-this-is-a-macos-application-bundle = This is a macOS application bundle.

# Opening · request system open.
opening-request-system-open-run-program = Run Program?

# Opening · request system open.
opening-request-system-open-open-suspicious-file = Open Suspicious File?

# Opening · install presentation.
opening-install-presentation-the-requested-viewer-is-no-longer = The requested viewer is no longer available.

# Project settings · native language command.
project-settings-native-language-command-native-project = Native project

# Project settings · native language command.
project-settings-native-language-command-inferred-project = Inferred project

# Project settings · native language command.
project-settings-native-language-command-native-language-project = Native language project

# Prompt ui · heading.
prompt-ui-heading-select-an-option = Select an option

# Prompt ui · heading.
prompt-ui-heading-enter-a-value = Enter a value

# Prompt ui · prompt button.
prompt-ui-prompt-button-back = ← Back

# Prompt ui · prompt content.
prompt-ui-prompt-content-value = Value

# Prompt ui · prompt content.
prompt-ui-prompt-content-no-matching-options = No matching options

# Prompt ui · prompt content.
prompt-ui-prompt-content-cancel = Cancel

# Prompt ui · prompt content.
prompt-ui-prompt-content-ok = OK

# Reference panels · pick collection.
reference-panels-pick-collection-no-saved-collections-use-save-as = No saved collections. Use Save As in a temporary panel.

# Reference panels · pick collection.
reference-panels-pick-collection-open-saved-collection = Open Saved Collection

# Reference panels · forget collection.
reference-panels-forget-collection-forget-saved-collection = Forget saved collection

# Reference panels · temp command.
reference-panels-temp-command-save-collection-as = Save collection as

# Reference panels · temp command.
reference-panels-temp-command-only-references-are-saved-changes-to = Only references are saved. Changes to this collection are saved automatically.

# Reference panels · temp command.
reference-panels-temp-command-could-not-transfer-files = Could Not Transfer Files

# References · title.
references-title-references = References

# References · filter.
references-filter-filter-results-by-path = Filter results by path

# References · editor menu.
references-editor-menu-go-to-definition = Go to Definition

# References · editor menu.
references-editor-menu-go-to-declaration = Go to Declaration

# References · editor menu.
references-editor-menu-find-all-references = Find All References

# References · editor menu.
references-editor-menu-show-code-actions = Show Code Actions

# References · editor menu.
references-editor-menu-format-code = Format Code

# References · editor menu.
references-editor-menu-format-code-with = Format Code With…

# References · editor menu.
references-editor-menu-cut = Cut

# References · editor menu.
references-editor-menu-copy = Copy

# References · editor menu.
references-editor-menu-paste = Paste

# References · editor menu.
references-editor-menu-select-all = Select All

# References · export all button.
references-export-all-button-send-all-results-to-temporary-panel = Send all results to Temporary Panel

# References · render references.
references-render-references-searching = Searching…

# References · render references.
references-render-references-loading-references = Loading references…

# References · render references.
references-render-references-send-visible-results-to-temporary-panel = Send visible results to Temporary Panel

# References · render references.
references-render-references-collapse-all = Collapse all

# References · render references.
references-render-references-expand-all = Expand all

# References · render references.
references-render-references-reveal-in-opposite-panel = Reveal in opposite panel

# References · visit reference.
references-visit-reference-the-archive-changed-or-disappeared-refresh = The archive changed or disappeared. Refresh the search results.

# Repository menu · new.
repository-menu-new-new-branch-name = New branch name

# Repository menu · new.
repository-menu-new-stash-message-optional = Stash message (optional)

# Repository menu · repository action.
repository-menu-repository-action-save-or-close-unsaved-editors-in = Save or close unsaved editors in this repository before changing the working tree.

# Repository menu · repository action.
repository-menu-repository-action-reading-repository = Reading repository…

# Repository menu · repository action.
repository-menu-repository-action-git-operation-completed = Git operation completed.

# Repository menu · render repository menu.
repository-menu-render-repository-menu-back-to-changes = Back to changes

# Repository menu · render repository menu.
repository-menu-render-repository-menu-refresh = Refresh

# Repository menu · render repository menu.
repository-menu-render-repository-menu-repository-unavailable-try-refresh = Repository unavailable. Try Refresh.

# Repository menu · render repository menu.
repository-menu-render-repository-menu-cancel = Cancel

# Repository menu · render repository menu.
repository-menu-render-repository-menu-push = Push

# Repository menu · render repository menu.
repository-menu-render-repository-menu-drop-stash = Drop stash

# Repository menu · render repository menu.
repository-menu-render-repository-menu-repository-actions-require-workspace-trust-because = Repository actions require workspace trust because Git can run hooks and helpers.

# Repository menu · render repository menu.
repository-menu-render-repository-menu-remotes = Remotes

# Repository menu · render repository menu.
repository-menu-render-repository-menu-no-remotes-configured = No remotes configured.

# Repository menu · render repository menu.
repository-menu-render-repository-menu-fetch = Fetch

# Repository menu · render repository menu.
repository-menu-render-repository-menu-pull-fast-forward = Pull (fast-forward)

# Repository menu · render repository menu.
repository-menu-render-repository-menu-publish = Publish…

# Repository menu · render repository menu.
repository-menu-render-repository-menu-push-304 = Push…

# Repository menu · render repository menu.
repository-menu-render-repository-menu-stash = Stash

# Repository menu · render repository menu.
repository-menu-render-repository-menu-stash-with-untracked = Stash with untracked

# Repository menu · render repository menu.
repository-menu-render-repository-menu-stashes = Stashes

# Repository menu · render repository menu.
repository-menu-render-repository-menu-apply = Apply

# Repository menu · render repository menu.
repository-menu-render-repository-menu-pop = Pop

# Repository menu · render repository menu.
repository-menu-render-repository-menu-drop = Drop…

# Repository menu · render repository menu.
repository-menu-render-repository-menu-branches = Branches

# Repository menu · render repository menu.
repository-menu-render-repository-menu-create-and-switch = Create and switch

# Repository menu · render repository menu.
repository-menu-render-repository-menu-current = ✓ Current

# Repository menu · render repository menu.
repository-menu-render-repository-menu-switch = Switch

# Repository menu · render repository menu.
repository-menu-render-repository-menu-remote-branches = Remote branches

# Repository menu · render repository menu.
repository-menu-render-repository-menu-track-and-switch = Track and switch

# Resource menus · explorer resources.
resource-menus-explorer-resources-go-to-parent-folder = Go to Parent Folder

# Resource menus · explorer resources.
resource-menus-explorer-resources-open = Open

# Resource menus · explorer resources.
resource-menus-explorer-resources-view = View

# Resource menus · explorer resources.
resource-menus-explorer-resources-edit = Edit

# Resource menus · explorer resources.
resource-menus-explorer-resources-copy-path = Copy Path

# Resource menus · explorer resources.
resource-menus-explorer-resources-copy = Copy…

# Resource menus · explorer resources.
resource-menus-explorer-resources-move = Move…

# Resource menus · explorer resources.
resource-menus-explorer-resources-rename = Rename…

# Resource menus · explorer resources.
resource-menus-explorer-resources-new-folder = New Folder…

# Resource menus · explorer resources.
resource-menus-explorer-resources-move-to-trash = Move to Trash…

# Reviews · review update.
reviews-review-update-reply = Reply…

# Run · run.
run-run-go-to-folder = Go to Folder

# Run · run.
run-run-enter-a-folder-archive-or-filesystem = Enter a folder, archive, or filesystem URI.

# Run · run.
run-run-new-folder = New Folder

# Run · run.
run-run-open-create-file = Open / Create File

# Run · run.
run-run-rename = Rename

# Run · run.
run-run-path-copied = Path copied

# App commands · run app command.
app-commands-run-app-command-change-vim-mode = Change Vim Mode

# App commands · run app command.
app-commands-run-app-command-organization-policies = Organization Policies

# App commands · run app command.
app-commands-run-app-command-ok = OK

# App commands · run app command.
app-commands-run-app-command-debug-build = Debug build

# App commands · run app command.
app-commands-run-app-command-release-build = Release build

# Editor commands · run editor command.
editor-commands-run-editor-command-could-not-save-inlay-hint-preference = Could Not Save Inlay Hint Preference

# Escape · run escape.
escape-run-escape-cancelling-workspace-edit = Cancelling workspace edit…

# File ops · run file operation.
file-ops-run-file-operation-delete-archive-entries = Delete Archive Entries

# File ops · run file operation.
file-ops-run-file-operation-delete-remote-entries = Delete Remote Entries

# File ops · run file operation.
file-ops-run-file-operation-delete-permanently = Delete Permanently

# File ops · run file operation.
file-ops-run-file-operation-move-to-trash = Move to Trash

# View commands · run view command.
view-commands-run-view-command-file-operation = File operation

# Save participants · run save participant.
save-participants-run-save-participant-document-or-workspace-changed-during-save = Document or workspace changed during save. Save again to write your edits.

# Save participants · run save participant.
save-participants-run-save-participant-save-participants = Save participants

# Saving · resolve external change.
saving-resolve-external-change-save-as = Save as

# Saving · resolve external change.
saving-resolve-external-change-destination-filename = Destination filename

# Command palette or toolbar action.
action-text = Text

# Command palette or toolbar action.
action-regular-expression = Regular expression

# Command palette or toolbar action.
action-hex-bytes = Hex bytes

# Semantic highlights · update semantic highlights.
semantic-highlights-update-semantic-highlights-semantic-highlighting = Semantic highlighting

# Service availability · state.
service-availability-state-no-compatible-host-for-this-declaration = No compatible host for this declaration.

# Service availability · state.
service-availability-state-this-version-is-not-installed = This version is not installed.

# Service availability · service availability.
service-availability-service-availability-package-verification-failed = Package verification failed.

# Service availability · service availability.
service-availability-service-availability-update-this-extension-to-use-its = Update this extension to use its services.

# Service availability · service availability.
service-availability-service-availability-enable-this-extension-to-use-its = Enable this extension to use its services.

# Service availability · service availability.
service-availability-service-availability-install-and-enable-vs-code-compatibility = Install and enable VS Code Compatibility.

# Service availability · service availability.
service-availability-service-availability-disabled-in-restricted-mode = Disabled in Restricted Mode.

# Service availability · service availability.
service-availability-service-availability-no-active-registration-for-this-service = No active registration for this service.

# Service availability · service availability.
service-availability-service-availability-host-permissions = Host permissions

# Service availability · service availability.
service-availability-service-availability-runtime = Runtime

# Settings controls · submit field.
settings-controls-submit-field-could-not-save-setting = Could Not Save Setting

# Settings controls · setting control.
settings-controls-setting-control-item = Item

# Settings controls · setting control.
settings-controls-setting-control-value = Value

# Settings controls · setting control.
settings-controls-setting-control-reset = Reset

# Settings controls · setting control.
settings-controls-setting-control-remove = Remove

# Settings controls · setting control.
settings-controls-setting-control-add-item = Add item

# Settings controls · json edit button.
settings-controls-json-edit-button-edit-in-settings-json = Edit in settings.json

# Settings controls · scalar control.
settings-controls-scalar-control-save = Save

# Settings controls · scalar control.
settings-controls-scalar-control-cancel = Cancel

# Settings controls · scalar control.
settings-controls-scalar-control-add-item = Add item…

# Settings controls · scalar control.
settings-controls-scalar-control-select = Select…

# Settings controls · scalar control.
settings-controls-scalar-control-edit = Edit…

# Settings controls · render.
settings-controls-render-setting-options = Setting options

# Settings json · reveal json setting.
settings-json-reveal-json-setting-could-not-locate-setting = Could Not Locate Setting

# Settings json · open json setting.
settings-json-open-json-setting-could-not-open-workspace-settings = Could Not Open Workspace Settings

# Settings json · open json setting.
settings-json-open-json-setting-could-not-open-settings-json = Could Not Open settings.json

# Settings page · label.
settings-page-label-text-editor = Text Editor

# Settings page · label.
settings-page-label-terminal = Terminal

# Settings page · label.
settings-page-label-application-updates = Application Updates

# Settings page · label.
settings-page-label-extensions = Extensions

# Settings page · new.
settings-page-new-search-settings-or-filter-by-lang-rust = Search settings or filter by @lang:rust

# Settings page · change setting.
settings-page-change-setting-could-not-save-setting = Could Not Save Setting

# Settings page · settings tree.
settings-page-settings-tree-settings-categories = Settings categories

# Settings page · render settings page.
settings-page-render-settings-page-search-settings = Search settings

# Settings page · render settings page.
settings-page-render-settings-page-user = User

# Settings page · render settings page.
settings-page-render-settings-page-workspace = Workspace

# Settings page · render settings page.
settings-page-render-settings-page-search-results = Search results

# Settings page · render settings page.
settings-page-render-settings-page-ignored-in-restricted-mode = Ignored in Restricted Mode

# Settings page · render settings page.
settings-page-render-settings-page-workspace-override = Workspace override

# Settings page · render settings page.
settings-page-render-settings-page-user-override = User override

# Settings page · render settings page.
settings-page-render-settings-page-inherited-from-profile-workspace-settings = Inherited from profile workspace settings

# Settings page · render settings page.
settings-page-render-settings-page-no-default = No default

# Settings page · render settings page.
settings-page-render-settings-page-locked-by-organization-policy = Locked by organization policy

# Settings page · render settings page.
settings-page-render-settings-page-reset = Reset

# Settings page · render settings page.
settings-page-render-settings-page-no-matching-settings = No matching settings

# Shared text · detach conflict.
shared-text-detach-conflict-concurrent-edits-in-another-window-this = Concurrent edits in another window. This copy was kept separately.

# Source control · title.
source-control-title-conflicts = Conflicts

# Source control · title.
source-control-title-staged-changes = Staged changes

# Source control · title.
source-control-title-changes = Changes

# Source control · poll history.
source-control-poll-history-history-worker-stopped = History worker stopped.

# Source control · run git.
source-control-run-git-save-or-close-the-unsaved-editor = Save or close the unsaved editor before discarding this file.

# Source control · run git.
source-control-run-git-committed-staged-changes = Committed staged changes

# Source control · render source control.
source-control-render-source-control-source-control = Source Control

# Source control · render source control.
source-control-render-source-control-refresh-git-status = Refresh Git status

# Source control · render source control.
source-control-render-source-control-repository-actions = Repository actions

# Source control · render source control.
source-control-render-source-control-incoming-counts-use-the-last-fetched = Incoming counts use the last fetched upstream.

# Source control · render source control.
source-control-render-source-control-unstage = Unstage

# Source control · render source control.
source-control-render-source-control-stage = Stage

# Source control · render source control.
source-control-render-source-control-back = Back

# Source control · render source control.
source-control-render-source-control-cancel = Cancel

# Source control · render source control.
source-control-render-source-control-move-to-trash = Move to Trash

# Source control · render source control.
source-control-render-source-control-discard-changes = Discard changes

# Source control · render source control.
source-control-render-source-control-stage-all-saved-changes = Stage all saved changes

# Source control · scm list options.
source-control-scm-list-options-view-and-sort-changes = View and sort changes

# Source control · scm list options.
source-control-scm-list-options-view-as-list = View as list

# Source control · scm list options.
source-control-scm-list-options-view-as-tree = View as tree

# Source control · scm list options.
source-control-scm-list-options-sort-by-name = Sort by name

# Source control · scm list options.
source-control-scm-list-options-sort-by-path = Sort by path

# Source control · scm list options.
source-control-scm-list-options-sort-by-status = Sort by status

# Source control · render source history.
source-control-render-source-history-recent-commits = Recent commits

# Source control · render source history.
source-control-render-source-history-compare-revisions = Compare revisions

# Source control · render source history.
source-control-render-source-history-no-commits-yet = No commits yet.

# Source control · render source history.
source-control-render-source-history-loading-history = Loading history…

# Source control · source row.
source-control-source-row-untracked = Untracked

# Source control · source row.
source-control-source-row-added = Added

# Source control · source row.
source-control-source-row-modified = Modified

# Source control · source row.
source-control-source-row-deleted = Deleted

# Source control · source row.
source-control-source-row-renamed = Renamed

# Source control · source row.
source-control-source-row-conflict = Conflict

# Source control · source row.
source-control-source-row-multiple-changes = Multiple changes

# Source control · source row.
source-control-source-row-unsaved = Unsaved

# Source control · source row.
source-control-source-row-open-file = Open file

# Source control · source row.
source-control-source-row-stage-or-unstage-hunks = Stage or unstage hunks

# Source control · source row.
source-control-source-row-unstage-file = Unstage file

# Source control · source row.
source-control-source-row-move-file-to-trash = Move file to Trash…

# Source control · source row.
source-control-source-row-discard-changes = Discard changes…

# Source control · source row.
source-control-source-row-stage-file = Stage file

# Source control provider · run external source control.
source-control-provider-run-external-source-control-enable-this-source-control-extension-in = Enable this Source Control extension in Extensions.

# Source control provider · run external source control.
source-control-provider-run-external-source-control-save-or-close-unsaved-editors-in = Save or close unsaved editors in this working copy first.

# Source control provider · run external source control.
source-control-provider-run-external-source-control-operation-completed = Operation completed.

# Source control provider · render external source control.
source-control-provider-render-external-source-control-update-working-copy = Update working copy

# Source control provider · render external source control.
source-control-provider-render-external-source-control-refresh-changes = Refresh changes

# Source control provider · render external source control.
source-control-provider-render-external-source-control-working = Working…

# Source control provider · render external source control.
source-control-provider-render-external-source-control-enable-this-source-control-extension-in = Enable this Source Control extension in Extensions.

# Source control provider · render external source control.
source-control-provider-render-external-source-control-review-workspace-trust = Review workspace trust…

# Source control provider · render external source control.
source-control-provider-render-external-source-control-back-to-changes = Back to changes

# Source control provider · render external source control.
source-control-provider-render-external-source-control-no-differences = No differences.

# Source control provider · render external source control.
source-control-provider-render-external-source-control-cancel = Cancel

# Source control provider · render external source control.
source-control-provider-render-external-source-control-revert = Revert

# Source control provider · render external source control.
source-control-provider-render-external-source-control-commit-message = Commit message

# Source control provider · render external source control.
source-control-provider-render-external-source-control-commit-working-copy = Commit working copy

# Source control provider · render external source control.
source-control-provider-render-external-source-control-working-copy-is-clean = Working copy is clean.

# Source control provider · render external source control.
source-control-provider-render-external-source-control-recent-revisions = Recent revisions

# Source control provider · render external source control.
source-control-provider-render-external-source-control-load-history = Load history

# Source control provider · external file row.
source-control-provider-external-file-row-add-to-version-control = Add to version control

# Source control provider · external file row.
source-control-provider-external-file-row-schedule-missing-path-for-deletion = Schedule missing path for deletion

# Source control provider · external file row.
source-control-provider-external-file-row-revert-changes = Revert changes…

# Startup · new.
startup-new-search-extensions = Search extensions

# Startup · new.
startup-new-e-g-rs-or-src-rs = e.g. *.rs or src/**/*.rs

# Startup · new.
startup-new-type-filename = Type filename…

# Startup · new.
startup-new-search-text = Search text

# Symbol commands · request symbol.
symbol-commands-request-symbol-rename-symbol = Rename Symbol

# Symbol commands · request symbol.
symbol-commands-request-symbol-enter-the-new-name-for-this = Enter the new name for this symbol across the project.

# Symbol commands · request symbol.
symbol-commands-request-symbol-find-references = Find References

# Symbol commands · request symbol.
symbol-commands-request-symbol-go-to-implementation = Go to Implementation

# Symbol commands · request symbol.
symbol-commands-request-symbol-go-to-declaration = Go to Declaration

# Symbol commands · request symbol.
symbol-commands-request-symbol-go-to-type-definition = Go to Type Definition

# Symbol commands · show symbol locations.
symbol-commands-show-symbol-locations-implementations = Implementations

# Symbol commands · show symbol locations.
symbol-commands-show-symbol-locations-declarations = Declarations

# Symbol commands · show symbol locations.
symbol-commands-show-symbol-locations-type-definitions = Type definitions

# Symbol commands · apply prepared imports.
symbol-commands-apply-prepared-imports-could-not-apply-file-edits = Could Not Apply File Edits

# Task picker · pick guest task.
task-picker-pick-guest-task-tasks-require-a-trusted-workspace = Tasks require a trusted workspace

# Task picker · pick guest task.
task-picker-pick-guest-task-run-task = Run Task

# Task picker · pick guest task.
task-picker-pick-guest-task-choose-a-task-to-run = Choose a task to run

# Terminal commands · clear terminal.
terminal-commands-clear-terminal-could-not-clear-saved-terminal-output = Could not clear saved terminal output

# Terminal commands · remove terminal.
terminal-commands-remove-terminal-could-not-update-saved-terminals = Could not update saved terminals

# Terminal commands · execute shell.
terminal-commands-execute-shell-shell-commands-require-a-local-folder = Shell commands require a local folder

# Terminal commands · execute shell.
terminal-commands-execute-shell-start-another-session-now-or-wait = Start another session now, or wait to run this command automatically when the current shell is ready.

# Terminal commands · execute shell.
terminal-commands-execute-shell-this-session-cannot-queue-another-command = This session cannot queue another command. Start another session to run it now.

# Terminal commands · execute shell.
terminal-commands-execute-shell-terminal-is-busy = Terminal is busy

# Terminal commands · run shell line.
terminal-commands-run-shell-line-shell-commands-require-a-local-folder = Shell commands require a local folder

# Text search · new.
text-search-new-leave-empty-to-delete-matches = Leave empty to delete matches

# Text search · new.
text-search-new-or-rs-src-toml = { "*  or  *.rs;src/**/*.toml" }

# Text search · find form.
text-search-find-form-custom-path = Custom path

# Text search · find form.
text-search-find-form-file-masks = File masks

# Text search · find form.
text-search-find-form-match-case-in-names = Match case in names

# Text search · find form.
text-search-find-form-treat-file-names-literally = Treat file names literally

# Text search · find form.
text-search-find-form-exclude-paths = Exclude paths

# Text search · find form.
text-search-find-form-include-subfolders = Include subfolders

# Text search · find form.
text-search-find-form-search-in-archives = Search in archives

# Text search · find form.
text-search-find-form-follow-symbolic-links = Follow symbolic links

# Text search · find form.
text-search-find-form-skip-hidden-entries = Skip hidden entries

# Text search · find form.
text-search-find-form-respect-ignore-files = Respect ignore files

# Text search · find form.
text-search-find-form-match-case-in-text = Match case in text

# Text search · find form.
text-search-find-form-whole-words = Whole words

# Text search · find form.
text-search-find-form-regular-expression-use-r-n-for-line = Regular expression. Use \r?\n for line breaks or (?s) for dot across lines.

# Text search · find form.
text-search-find-form-search-for-hex-bytes-e-g-00 = Search for hex bytes, e.g. 00 FF

# Text search · find form.
text-search-find-form-containing-optional = Containing (optional)

# Text search · find form.
text-search-find-form-show-replacement-field = Show replacement field

# Text search · find form.
text-search-find-form-replace-with = Replace with

# Text search · find form.
text-search-find-form-preserve-case = Preserve case

# Text search · find form.
text-search-find-form-include-matching-folders = Include matching folders

# Text search · find form.
text-search-find-form-encoding = Encoding

# Text search · find form.
text-search-find-form-first-match-per-file = First match per file

# Text search · find form.
text-search-find-form-start-in = Start in

# Text search · find form.
text-search-find-form-count-only = Count only

# Text search · search status.
text-search-search-status-searching = Searching…

# Text search · search controls.
text-search-search-controls-skipped = Skipped…

# Text search · search controls.
text-search-search-controls-refresh = Refresh

# Text search · search controls.
text-search-search-controls-stop = Stop

# Text search · replacement preview.
text-search-replacement-preview-read-only-match = Read-only match

# Text search · replacement preview.
text-search-replacement-preview-select-a-match-to-preview-the = Select a match to preview the replacement.

# Text search · replacement preview.
text-search-replacement-preview-apply = Apply

# Text search · replacement preview.
text-search-replacement-preview-cancel = Cancel

# Text search · replacement preview.
text-search-replacement-preview-replace-this-match = Replace this match

# Text search · replacement preview.
text-search-replacement-preview-replace-listed-matches-in-this-file = Replace listed matches in this file…

# Text search · replacement preview.
text-search-replacement-preview-replace-all-listed-editable-matches = Replace all listed editable matches…

# Text search · search scopes.
text-search-search-scopes-current-folder = Current folder

# Text search · search scopes.
text-search-search-scopes-panel-root = Panel root

# Text search · search scopes.
text-search-search-scopes-parent-folder = Parent folder

# Text search · search scopes.
text-search-search-scopes-opposite-panel = Opposite panel

# Text search · search scopes.
text-search-search-scopes-selected-folders = Selected folders

# Tick · process messages.
tick-process-messages-could-not-set-file-icons = Could Not Set File Icons

# Tick · process messages.
tick-process-messages-could-not-set-color-theme = Could Not Set Color Theme

# Tick · process messages.
tick-process-messages-could-not-save-setting = Could Not Save Setting

# Tick · process messages.
tick-process-messages-invalid-workspace-settings = Invalid Workspace Settings

# Tick · tick.
tick-tick-workspace-trust = Workspace Trust

# Tick · tick.
tick-tick-could-not-update-saved-terminals = Could not update saved terminals

# Tick · tick.
tick-tick-operation-completed = Operation completed

# Directory · handle directory message.
directory-handle-directory-message-could-not-list-folder = Could Not List Folder

# Opened · handle opened message.
opened-handle-opened-message-could-not-open-file = Could Not Open File

# Saved · handle saved message.
saved-handle-saved-message-save-cancelled-your-edits-are-still = Save cancelled. Your edits are still open.

# Saved · handle saved message.
saved-handle-saved-message-could-not-save-file = Could Not Save File

# Saved · handle saved message.
saved-handle-saved-message-could-not-reload-settings = Could Not Reload Settings

# Saved · handle hex saved message.
saved-handle-hex-saved-message-could-not-save-file = Could Not Save File

# Timeline · render.
timeline-render-no-history-entries-to-show = No history entries to show.

# Command palette or toolbar action.
action-icons-only = Icons only

# Command palette or toolbar action.
action-labels-beside-icons = Labels beside icons

# Command palette or toolbar action.
action-labels-below-icons = Labels below icons

# Command palette or toolbar action.
action-text-only = Text only

# Command palette or toolbar action.
action-hide-toolbar = Hide toolbar

# Toolbar · view switcher.
toolbar-view-switcher-view = View

# Toolbar · view switcher.
toolbar-view-switcher-sort = Sort

# Toolbar · update button.
toolbar-update-button-restart-to-update-dotdir = Restart to update DotDir

# Toolbar · render toolbar.
toolbar-render-toolbar-presentation = Presentation

# Toolbar · render toolbar.
toolbar-render-toolbar-switch-presentation = Switch presentation

# Toolbar · render toolbar.
toolbar-render-toolbar-more-actions = More actions

# Label for the Customize Toolbar dropdown that selects how actions and their labels are displayed.
toolbar-editor-display = Display mode

# Customize Toolbar tab that selects actions for the Files scope for editing.
toolbar-editor-scope-files = Files

# Customize Toolbar tab that selects actions for the Archive scope for editing.
toolbar-editor-scope-archive = Archive

# Customize Toolbar tab that selects actions for the Remote files scope for editing.
toolbar-editor-scope-remote = Remote files

# Customize Toolbar tab that selects actions for the Virtual panel scope for editing.
toolbar-editor-scope-virtual = Virtual panel

# Customize Toolbar tab that selects actions for the Temporary panel scope for editing.
toolbar-editor-scope-temporary = Temporary panel

# Customize Toolbar tab that selects actions for the File references scope for editing.
toolbar-editor-scope-references = File references

# Customize Toolbar tab that selects actions for the Editor scope for editing.
toolbar-editor-scope-editor = Editor

# Customize Toolbar tab that selects actions for the Viewer scope for editing.
toolbar-editor-scope-viewer = Viewer

# Customize Toolbar tab that selects actions for the Binary viewer scope for editing.
toolbar-editor-scope-bytes = Binary viewer

# Customize Toolbar tab that selects actions for the Hex editor scope for editing.
toolbar-editor-scope-hex = Hex editor

# Customize Toolbar tab that selects actions for the Images scope for editing.
toolbar-editor-scope-images = Images

# Customize Toolbar tab that selects actions for the Video scope for editing.
toolbar-editor-scope-video = Video

# Customize Toolbar tab that selects actions for the Source control scope for editing.
toolbar-editor-scope-source-control = Source control

# Customize Toolbar tab that selects actions for the Terminal scope for editing.
toolbar-editor-scope-terminal = Terminal

# Customize Toolbar tab that selects actions for the Other scope for editing.
toolbar-editor-scope-other = Other

# Customize Toolbar tab that selects actions shared across all panels for editing.
toolbar-editor-scope-everywhere = Everywhere

# Toolbar · toolbar editor.
toolbar-toolbar-editor-restore-defaults = Restore Defaults

# Toolbar · toolbar editor.
toolbar-toolbar-editor-drop-here = Drop here

# Toolbar · toolbar editor.
toolbar-toolbar-editor-cancel = Cancel

# Toolbar · toolbar editor.
toolbar-toolbar-editor-done = Done

# Toolbar · toolbar editor.
toolbar-toolbar-editor-click-to-add-or-remove-an = Click to add or remove an action. Drag to reorder.

# Transfers · transfer offers.
transfers-transfer-offers-plain-text = Plain Text

# Transfers · transfer offers.
transfers-transfer-offers-drop-as = Drop As

# Transfers · transfer offers.
transfers-transfer-offers-paste-as = Paste As

# Update ui · check updates.
update-ui-check-updates-checking-registries = Checking registries…

# Update ui · poll updates.
update-ui-poll-updates-extension-updates-disabled-by-organization-policy = Extension updates disabled by organization policy

# Update ui · poll updates.
update-ui-poll-updates-update-ready-waiting-for-language-documents = Update ready. Waiting for language documents and extension commands to close.

# Update ui · update prompt.
update-ui-update-prompt-a-node-js-download-is-needed = A Node.js download is needed

# Update ui · update prompt.
update-ui-update-prompt-download-and-update = Download and Update

# Update ui · update prompt.
update-ui-update-prompt-keep-current-version = Keep Current Version

# Update ui · update prompt.
update-ui-update-prompt-disable-extension = Disable Extension

# Update ui · update prompt.
update-ui-update-prompt-remember-my-choice-for-this-extension = Remember my choice for this extension

# Update ui · update settings controls.
update-ui-update-settings-controls-extension-updates = Extension updates

# Update ui · update settings controls.
update-ui-update-settings-controls-check-for-extension-updates = Check for extension updates

# Update ui · update settings controls.
update-ui-update-settings-controls-automatically-install-updates = Automatically install updates

# Window lifecycle · request close tab.
window-lifecycle-request-close-tab-wait-for-the-save-to-finish = Wait for the save to finish

# Window lifecycle · request close tab.
window-lifecycle-request-close-tab-unsaved-changes = Unsaved changes

# Window lifecycle · request close other tabs.
window-lifecycle-request-close-other-tabs-wait-for-pending-saves-before-closing = Wait for pending saves before closing tabs

# Window lifecycle · request close other tabs.
window-lifecycle-request-close-other-tabs-unsaved-changes = Unsaved changes

# Window lifecycle · request close other tabs.
window-lifecycle-request-close-other-tabs-discard-unsaved-changes-in-the-other = Discard unsaved changes in the other tabs?

# Window lifecycle · request close window.
window-lifecycle-request-close-window-respond-to-or-cancel-the-pending = Respond to or cancel the pending file prompt before closing this window.

# Window lifecycle · request close window.
window-lifecycle-request-close-window-wait-for-the-extension-installation-to = Wait for the extension installation to finish before closing this window.

# Window lifecycle · request close window.
window-lifecycle-request-close-window-wait-for-pending-saves-before-closing = Wait for pending saves before closing

# Window lifecycle · request close window.
window-lifecycle-request-close-window-local-text-drafts-will-be-restored = Local text drafts will be restored. Discard other unsaved changes and cancel active operations?

# Window lifecycle · request close window.
window-lifecycle-request-close-window-discard-unsaved-buffers-and-cancel-any = Discard unsaved buffers and cancel any active operation in this window?

# Window lifecycle · request close window.
window-lifecycle-request-close-window-close-window = Close Window

# Window lifecycle · finish close window.
window-lifecycle-finish-close-window-could-not-preserve-window-session = Could not preserve window session

# Window lifecycle · exit application.
window-lifecycle-exit-application-finish-or-cancel-pending-operations-before = Finish or cancel pending operations before quitting DotDir.

# Window lifecycle · exit application.
window-lifecycle-exit-application-save-or-close-changes-that-cannot = Save or close changes that cannot be restored before updating.

# Window lifecycle · exit application.
window-lifecycle-exit-application-discard-unsaved-changes-that-cannot-be = Discard unsaved changes that cannot be restored across all windows?

# Window lifecycle · exit application.
window-lifecycle-exit-application-restart-to-update = Restart to Update

# Window lifecycle · exit application.
window-lifecycle-exit-application-quit-dotdir = Quit DotDir

# Window lifecycle · exit application.
window-lifecycle-exit-application-could-not-preserve-window-sessions = Could not preserve window sessions

# Window lifecycle · exit application.
window-lifecycle-exit-application-could-not-install-dotdir-update = Could not install DotDir update

# Workspace trust · follow definition trust.
workspace-trust-follow-definition-trust-could-not-trust-definition-workspace = Could Not Trust Definition Workspace

# Workspace trust · trust reviewed folder.
workspace-trust-trust-reviewed-folder-could-not-trust-folder = Could Not Trust Folder

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-you-trust-this-folder = You trust this folder

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-you-are-in-restricted-mode = You are in Restricted Mode

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-restricted-mode = Restricted Mode

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-browse-edit-and-save-files = Browse, edit, and save files.

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-extensions-run-only-when-they-declare = Extensions run only when they declare support. Some features and workspace settings are restricted.

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-trusted-folder = Trusted Folder

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-enabled-language-servers-and-extension-commands = Enabled language servers and extension commands can run.

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-project-tools-and-build-scripts-can = Project tools and build scripts can execute code with your permissions.

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-automatically-trust-external-workspaces-reached-by = Automatically trust external workspaces reached by Go to Definition

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-workspace-trust = Workspace Trust

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-trust-the-parent-folder-and-all = Trust the parent folder and all its subfolders

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-continue-in-restricted-mode = Continue in Restricted Mode

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-trust-parent-folder = Trust Parent Folder

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-trust-folder = Trust Folder

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-extensions-in-restricted-mode = Extensions in Restricted Mode

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-limited = Limited

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-disabled = Disabled

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-no-enabled-extensions-are-limited-or = No enabled extensions are limited or disabled by Restricted Mode.

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-trusted-folders = Trusted folders

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-trust-expires-after-180-days-of = Trust expires after 180 days of inactivity. DotDir keeps up to 500 recently used folders.

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-no-trusted-folders = No trusted folders.

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-remove = Remove

# Workspace trust · render workspace trust.
workspace-trust-render-workspace-trust-could-not-remove-trusted-folder = Could Not Remove Trusted Folder

# Command palette or toolbar action.
action-remove-references = Remove references

# Command palette or toolbar action.
action-add-to-temporary-panel = Add to Temporary Panel

# Command palette or toolbar action.
action-calculate-current-folder-size = Calculate Current Folder Size

# Command palette or toolbar action.
action-calculate-folder-size = Calculate Folder Size

# Command palette or toolbar action.
action-extract-archive = Extract Archive

# Command palette or toolbar action.
action-copy-remote-entries = Copy Remote Entries

# Command palette or toolbar action.
action-delete-remote-entries = Delete Remote Entries

# Command palette or toolbar action.
action-delete-archive-entries = Delete Archive Entries

# Command palette or toolbar action.
action-disable-line-wrap = Disable Line Wrap

# Command palette or toolbar action.
action-enable-line-wrap = Enable Line Wrap

# Command palette or toolbar action.
action-hide-keystrokes = Hide Keystrokes

# Command palette or toolbar action.
action-customize-toolbar = Customize Toolbar…

# Command palette or toolbar action.
action-keep-preview-tab = Keep Preview Tab

# Command palette or toolbar action.
action-show-all-commands = Show All Commands

# Command palette or toolbar action.
action-show-keystrokes = Show Keystrokes

# Command palette or toolbar action.
action-duplicate-tab = Duplicate Tab

# Command palette or toolbar action.
action-jump-to = Jump To…

# Command palette or toolbar action.
action-open-left-panel-menu = Open Left Panel Menu

# Command palette or toolbar action.
action-open-right-panel-menu = Open Right Panel Menu

# Command palette or toolbar action.
action-rename-save-file = Rename / Save File

# Command palette or toolbar action.
action-view-file = View File

# Command palette or toolbar action.
action-edit-file = Edit File

# Command palette or toolbar action.
action-view-as-hex = View as Hex

# Command palette or toolbar action.
action-view-as-dump = View as Dump

# Command palette or toolbar action.
action-edit-as-hex = Edit as Hex

# Command palette or toolbar action.
action-copy-to-opposite-panel = Copy to Opposite Panel

# Command palette or toolbar action.
action-remove-quarantine = Remove Quarantine

# Command palette or toolbar action.
action-insert-file-name-into-command-line = Insert File Name into Command Line

# Command palette or toolbar action.
action-insert-full-path-into-command-line = Insert Full Path into Command Line

# Command palette or toolbar action.
action-copy-path = Copy Path

# Command palette or toolbar action.
action-remote-connections = Remote Connections

# Command palette or toolbar action.
action-copy-item-under-cursor = Copy Item Under Cursor

# Command palette or toolbar action.
action-rename-move = Rename/Move

# Command palette or toolbar action.
action-move-to-opposite-panel = Move to Opposite Panel

# Command palette or toolbar action.
action-new-folder = New Folder

# Command palette or toolbar action.
action-move-to-trash = Move to Trash

# Command palette or toolbar action.
action-delete-permanently = Delete Permanently

# Command palette or toolbar action.
action-preferences-color-theme = Preferences: Color Theme…

# Command palette or toolbar action.
action-preferences-keyboard-shortcut-profile = Preferences: Keyboard Shortcut Profile…

# Command palette or toolbar action.
action-preferences-toggle-vim-mode = Preferences: Toggle Vim Mode

# Command palette or toolbar action.
action-preferences-customize-file-icons = Preferences: Customize File Icons…

# Command palette or toolbar action.
action-preferences-file-icon-theme = Preferences: File Icon Theme…

# Command palette or toolbar action.
action-git-configure-auto-fetch = Git: Configure Auto Fetch

# Command palette or toolbar action.
action-source-control-open = Source Control: Open

# Command palette or toolbar action.
action-workspaces-manage-workspace-trust = Workspaces: Manage Workspace Trust

# Command palette or toolbar action.
action-dotdir-show-organization-policies = DotDir: Show Organization Policies

# Command palette or toolbar action.
action-dotdir-about = DotDir: About

# Command palette or toolbar action.
action-dotdir-check-for-updates = DotDir: Check for Updates

# Command palette or toolbar action.
action-dotdir-download-update = DotDir: Download Update

# Command palette or toolbar action.
action-dotdir-restart-to-update = DotDir: Restart to Update

# Command palette or toolbar action.
action-dotdir-show-release-notes = DotDir: Show Release Notes

# Command palette or toolbar action.
action-extensions-check-for-updates = Extensions: Check for Updates

# Command palette or toolbar action.
action-extensions-update-all-extensions = Extensions: Update All Extensions

# Command palette or toolbar action.
action-developer-manage-node-js-runtimes = Developer: Manage Node.js Runtimes

# Command palette or toolbar action.
action-settings = Settings

# Command palette or toolbar action.
action-new-window = New Window

# Command palette or toolbar action.
action-quit-dotdir = Quit DotDir

# Command palette or toolbar action.
action-close-window = Close Window

# Command palette or toolbar action.
action-extensions = Extensions

# Command palette or toolbar action.
action-open-saved-collection = Open Saved Collection

# Command palette or toolbar action.
action-save-temporary-collection-as = Save Temporary Collection As

# Command palette or toolbar action.
action-new-temporary-panel = New Temporary Panel

# Command palette or toolbar action.
action-send-to-temporary-panel = Send to Temporary Panel

# Command palette or toolbar action.
action-reveal-original-in-opposite-panel = Reveal Original in Opposite Panel

# Command palette or toolbar action.
action-selection-show-summary = Selection: Show Summary

# Command palette or toolbar action.
action-switch-focus-between-panel-and-terminal = Switch Focus Between Panel and Terminal

# Command palette or toolbar action.
action-toggle-terminal-visibility = Toggle Terminal Visibility

# Command palette or toolbar action.
action-switch-panel = Switch Panel

# Command palette or toolbar action.
action-cursor-up = Cursor Up

# Command palette or toolbar action.
action-cursor-down = Cursor Down

# Command palette or toolbar action.
action-previous-column = Previous Column

# Command palette or toolbar action.
action-next-column = Next Column

# Command palette or toolbar action.
action-first-entry = First Entry

# Command palette or toolbar action.
action-last-entry = Last Entry

# Command palette or toolbar action.
action-previous-page = Previous Page

# Command palette or toolbar action.
action-next-page = Next Page

# Command palette or toolbar action.
action-open-folder-in-new-tab = Open Folder in New Tab

# Command palette or toolbar action.
action-open-folder-in-new-tab-in = Open Folder in New Tab in Opposite Panel

# Command palette or toolbar action.
action-notebooks-show-cells-and-outputs = Notebooks: Show Cells and Outputs

# Command palette or toolbar action.
action-debug-show-sessions-and-call-stack = Debug: Show Sessions and Call Stack

# Command palette or toolbar action.
action-testing-show-test-explorer = Testing: Show Test Explorer

# Command palette or toolbar action.
action-terminal-new-terminal = Terminal: New Terminal…

# Command palette or toolbar action.
action-terminal-select-default-shell = Terminal: Select Default Shell…

# Command palette or toolbar action.
action-run-in-terminal = Run in Terminal

# Command palette or toolbar action.
action-source-in-current-shell = Source in Current Shell

# Command palette or toolbar action.
action-open-with-system-default = Open with System Default

# Command palette or toolbar action.
action-open-entry = Open Entry

# Command palette or toolbar action.
action-go-to-parent-folder = Go to Parent Folder

# Command palette or toolbar action.
action-go-to-home-folder = Go to Home Folder

# Command palette or toolbar action.
action-refresh-folder = Refresh Folder

# Command palette or toolbar action.
action-toggle-hidden-files = Toggle Hidden Files

# Command palette or toolbar action.
action-new-folder-tab = New Folder Tab

# Command palette or toolbar action.
action-close-tab = Close Tab

# Command palette or toolbar action.
action-next-tab = Next Tab

# Command palette or toolbar action.
action-mark-unmark-entry = Mark / Unmark Entry

# Command palette or toolbar action.
action-mark-entry-and-move-down = Mark Entry and Move Down

# Command palette or toolbar action.
action-select-group = Select Group…

# Command palette or toolbar action.
action-unselect-group = Unselect Group…

# Command palette or toolbar action.
action-mark-all-entries = Mark All Entries

# Command palette or toolbar action.
action-select-down = Select Down

# Command palette or toolbar action.
action-select-up = Select Up

# Command palette or toolbar action.
action-select-to-previous-column = Select to Previous Column

# Command palette or toolbar action.
action-select-to-next-column = Select to Next Column

# Command palette or toolbar action.
action-select-to-first-entry = Select to First Entry

# Command palette or toolbar action.
action-select-to-last-entry = Select to Last Entry

# Command palette or toolbar action.
action-select-to-previous-page = Select to Previous Page

# Command palette or toolbar action.
action-select-to-next-page = Select to Next Page

# Command palette or toolbar action.
action-go-to-folder = Go to Folder

# Command palette or toolbar action.
action-replace-in-files = Replace in Files

# Command palette or toolbar action.
action-find-in-files = Find in Files

# Command palette or toolbar action.
action-find-files = Find Files

# Command palette or toolbar action.
action-open-create-file = Open / Create File

# Command palette or toolbar action.
action-create-archive = Create Archive…

# Command palette or toolbar action.
action-save-file = Save File

# Command palette or toolbar action.
action-navigate-back = Navigate Back

# Command palette or toolbar action.
action-navigate-forward = Navigate Forward

# Command palette or toolbar action.
action-toggle-line-wrap = Toggle Line Wrap

# Command palette or toolbar action.
action-toggle-line-numbers = Toggle Line Numbers

# Command palette or toolbar action.
action-native-language-server-show-project-status = Native Language Server: Show Project Status

# Command palette or toolbar action.
action-native-language-server-restart = Native Language Server: Restart

# Command palette or toolbar action.
action-organize-imports = Organize Imports

# Command palette or toolbar action.
action-sort-imports = Sort Imports

# Command palette or toolbar action.
action-remove-unused-imports = Remove Unused Imports

# Command palette or toolbar action.
action-expand-selection = Expand Selection

# Command palette or toolbar action.
action-shrink-selection = Shrink Selection

# Command palette or toolbar action.
action-timeline-show-file-history = Timeline: Show File History

# Command palette or toolbar action.
action-timeline-show-workspace-history = Timeline: Show Workspace History

# Command palette or toolbar action.
action-toggle-line-comment = Toggle Line Comment

# Command palette or toolbar action.
action-toggle-block-comment = Toggle Block Comment

# Command palette or toolbar action.
action-language-format-document = Language: Format Document

# Command palette or toolbar action.
action-language-format-selection = Language: Format Selection

# Command palette or toolbar action.
action-language-toggle-inlay-hints = Language: Toggle Inlay Hints

# Command palette or toolbar action.
action-language-signature-help = Language: Signature Help

# Command palette or toolbar action.
action-language-go-to-symbol-in-file = Language: Go to Symbol in File

# Command palette or toolbar action.
action-language-go-to-symbol-in-workspace = Language: Go to Symbol in Workspace

# Command palette or toolbar action.
action-language-go-to-implementation = Language: Go to Implementation

# Command palette or toolbar action.
action-language-go-to-declaration = Language: Go to Declaration

# Command palette or toolbar action.
action-language-go-to-type-definition = Language: Go to Type Definition

# Command palette or toolbar action.
action-language-change-color-format = Language: Change Color Format

# Command palette or toolbar action.
action-language-show-incoming-calls = Language: Show Incoming Calls

# Command palette or toolbar action.
action-language-show-outgoing-calls = Language: Show Outgoing Calls

# Command palette or toolbar action.
action-language-show-supertypes = Language: Show Supertypes

# Command palette or toolbar action.
action-language-show-subtypes = Language: Show Subtypes

# Command palette or toolbar action.
action-language-find-all-references = Language: Find All References

# Command palette or toolbar action.
action-language-rename-symbol = Language: Rename Symbol

# Command palette or toolbar action.
action-language-go-to-definition = Language: Go to Definition

# Command palette or toolbar action.
action-language-trigger-inline-suggestion = Language: Trigger Inline Suggestion

# Command palette or toolbar action.
action-language-next-inline-suggestion = Language: Next Inline Suggestion

# Command palette or toolbar action.
action-language-previous-inline-suggestion = Language: Previous Inline Suggestion

# Command palette or toolbar action.
action-language-show-completions = Language: Show Completions

# Command palette or toolbar action.
action-cancel-close = Cancel / Close

# Command palette or toolbar action.
action-image-viewer-previous = Image Viewer: Previous

# Command palette or toolbar action.
action-image-viewer-next = Image Viewer: Next

# Command palette or toolbar action.
action-media-play-pause = Media: Play / Pause

# Command palette or toolbar action.
action-media-reload = Media: Reload

# Command palette or toolbar action.
action-open-current-folder-in-opposite-panel = Open Current Folder in Opposite Panel

# Command palette or toolbar action.
action-toggle-brief-details-view = Toggle Brief / Details View

# Command palette or toolbar action.
action-large-icons-view = Large Icons View

# Command palette or toolbar action.
action-details-view = Details View

# Command palette or toolbar action.
action-finder-columns-view = Finder Columns View

# Command palette or toolbar action.
action-brief-view = Brief View

# Command palette or toolbar action.
action-sort-by-name = Sort by Name

# Command palette or toolbar action.
action-sort-by-size = Sort by Size

# Command palette or toolbar action.
action-sort-by-modified-date = Sort by Modified Date

# Command palette or toolbar action.
action-sort-by-extension = Sort by Extension

# Command palette or toolbar action.
action-preview-in-opposite-panel = Preview in Opposite Panel

# Command palette or toolbar action.
action-edit-in-opposite-panel = Edit in Opposite Panel

# Command palette or toolbar action.
action-toggle-file-panels = Toggle File Panels

# Command palette or toolbar action.
action-focus-command-line = Focus Command Line

# Command palette or toolbar action.
action-name = Name

# Command palette or toolbar action.
action-extension = Extension

# Command palette or toolbar action.
action-size = Size

# Command palette or toolbar action.
action-modified = Modified

# Configuration · builtin.
configuration-builtin-hot-exit = Hot Exit

# Configuration · builtin.
configuration-builtin-keep-unsaved-local-text-and-untitled = Keep unsaved local text and untitled tabs in the profile database. Drafts contain the full text and are not encrypted by DotDir.

# Configuration · builtin.
configuration-builtin-map-filename-or-path-patterns-to = Map filename or path patterns to language IDs. For example, map *.configdata to json.

# Configuration · builtin.
configuration-builtin-default-text-encoding-for-local-files = Default text encoding for local files. A byte order mark takes precedence.

# Configuration · builtin.
configuration-builtin-allowed-extensions = Allowed Extensions

# Configuration · builtin.
configuration-builtin-allow-extensions-by-id-publisher-or = Allow extensions by ID, publisher or wildcard. A machine policy takes precedence. Use true, false, stable or an array of exact versions.

# Configuration · builtin.
configuration-builtin-cursor-style = Cursor Style

# Configuration · builtin.
configuration-builtin-choose-the-cursor-shape-for-the = Choose the cursor shape for the command line and terminal.

# Configuration · builtin.
configuration-builtin-cursor-blinking = Cursor Blinking

# Configuration · builtin.
configuration-builtin-blink-the-cursor-in-the-command = Blink the cursor in the command line and terminal.

# Configuration · builtin.
configuration-builtin-restore-terminals = Restore Terminals

# Configuration · builtin.
configuration-builtin-reopen-shell-tabs-after-a-normal = Reopen shell tabs after a normal exit. Scrollback, command history and drafts are saved locally and may contain sensitive text. Running processes cannot be resumed.

# Configuration · builtin.
configuration-builtin-integrated-shell-prompt = Integrated Shell Prompt

# Configuration · builtin.
configuration-builtin-use-the-command-line-as-the = Use the command line as the prompt in new supported interactive shells.

# Configuration · builtin.
configuration-builtin-shell-integration = Shell Integration

# Configuration · builtin.
configuration-builtin-load-shell-integration-hooks-in-new = Load shell integration hooks in new terminals.

# Configuration · builtin.
configuration-builtin-shell-prompt-templates = Shell Prompt Templates

# Configuration · builtin.
configuration-builtin-default-shell = Default Shell

# Configuration · builtin.
configuration-builtin-executable-for-new-terminals-use-terminal = Executable for new terminals. Use Terminal: Select Default Shell in F1 to choose an installed shell, or leave empty for the system default.

# Configuration · builtin.
configuration-builtin-extension-log-level = Extension Log Level

# Configuration · builtin.
configuration-builtin-update-mode = Update Mode

# Configuration · builtin.
configuration-builtin-official-releases-download-stable-updates-periodic = Official releases download stable updates periodically, at startup only, manually, or never. Restart to install.

# Configuration · builtin.
configuration-builtin-check-interval-hours = Check Interval (hours)

# Configuration · builtin.
configuration-builtin-show-update-notifications = Show Update Notifications

# Configuration · builtin.
configuration-builtin-change-indicators = Change Indicators

# Configuration · builtin.
configuration-builtin-show-source-control-changes-in-the = Show source control changes in the left gutter, on the right scrollbar, or both in the text editor and viewer.

# Configuration · builtin.
configuration-builtin-customize-semantic-highlighting-colors-and-styles = Customize semantic highlighting colors and styles.

# Configuration · builtin.
configuration-builtin-enable-semantic-highlighting-or-follow-the = Enable semantic highlighting or follow the current theme.

# Configuration · builtin.
configuration-builtin-extension-id-to-use-for-formatting = Extension ID to use for formatting, or a native language provider ID. Leave unset to use the first available formatter.

# Configuration · builtin.
configuration-builtin-map-file-patterns-to-custom-editor = Map file patterns to custom editor view types. Use default for the built-in editor.

# Configuration · builtin.
configuration-builtin-number-of-spaces-displayed-for-a = Number of spaces displayed for a tab.

# Configuration · builtin.
configuration-builtin-insert-spaces-when-indenting = Insert spaces when indenting.

# Configuration · builtin.
configuration-builtin-show-line-numbers-in-the-editor = Show line numbers in the editor.

# Configuration · builtin.
configuration-builtin-format-the-document-using-its-active = Format the document using its active formatter when saving.

# Configuration · builtin.
configuration-builtin-compare-numbers-in-file-names-by = Compare numbers in file names by value (file2 before file11).

# Configuration · builtin.
configuration-builtin-show-codelens-actions-beside-lines-of = Show CodeLens actions beside lines of code.

# Configuration · builtin.
configuration-builtin-show-inline-hints-from-the-language = Show inline hints from the language server.

# Configuration · builtin.
configuration-builtin-show-inferred-variable-types = Show inferred variable types.

# Configuration · builtin.
configuration-builtin-show-inferred-parameter-types = Show inferred parameter types.

# Configuration · builtin.
configuration-builtin-show-inferred-return-types = Show inferred return types.

# Configuration · builtin.
configuration-builtin-show-inferred-property-types = Show inferred property types.

# Configuration · builtin.
configuration-builtin-show-inferred-enum-member-values = Show inferred enum member values.

# Configuration · builtin.
configuration-builtin-hide-redundant-variable-type-hints = Hide redundant variable type hints.

# Configuration · builtin.
configuration-builtin-hide-redundant-parameter-names = Hide redundant parameter names.

# Configuration · builtin.
configuration-builtin-show-parameter-name-hints-for-javascript = Show parameter name hints for JavaScript and TypeScript.

# Display name · name warning.
display-name-name-warning-name-contains-characters-that-reverse-the = Name contains characters that reverse the displayed text

# Display name · name warning.
display-name-name-warning-name-contains-control-characters = Name contains control characters

# Display name · name warning.
display-name-name-warning-name-contains-invisible-characters = Name contains invisible characters

# Display name · name warning.
display-name-name-warning-name-is-not-valid-unicode-some = Name is not valid Unicode; some characters cannot be shown

# Display name · launch risk.
display-name-launch-risk-it-is-marked-as-executable-so = It is marked as executable, so the system may run it as a program.

# Extension progress · render.
extension-progress-render-cancel = Cancel

# Hex view · new.
hex-view-new-hex-offset = Hex offset

# Hex view · new.
hex-view-new-enter-a-hexadecimal-offset-within-the = Enter a hexadecimal offset within the file

# Hex view · render byte inspector.
hex-view-render-byte-inspector-byte = Byte —

# Hex view · render byte inspector.
hex-view-render-byte-inspector-1-byte = 1 byte

# Hex view · render byte inspector.
hex-view-render-byte-inspector-integer-width = Integer width

# Hex view · render byte inspector.
hex-view-render-byte-inspector-little-endian = Little endian

# Hex view · render byte inspector.
hex-view-render-byte-inspector-big-endian = Big endian

# Hex view · render byte inspector.
hex-view-render-byte-inspector-byte-order = Byte order

# Hex view · render byte inspector.
hex-view-render-byte-inspector-not-enough-bytes = Not enough bytes

# Hex view · render.
hex-view-render-empty-file = Empty file

# Hex view · render.
hex-view-render-saving = Saving…

# Hex view · render.
hex-view-render-read-only = Read only

# Hex view · render.
hex-view-render-1-modified-byte-f2-to = 1 modified byte · F2 to save

# Hex view · render.
hex-view-render-type-hex-digits-to-overwrite-bytes = Type hex digits to overwrite bytes

# Hex view · render.
hex-view-render-dump-viewer = Dump viewer

# Hex view · render.
hex-view-render-hex-viewer = Hex viewer

# Hex view · render.
hex-view-render-hex-editor = Hex editor

# Hex view · render.
hex-view-render-loading-bytes = Loading bytes…

# Hex view · render.
hex-view-render-file-position = File position

# Marketplace · extension marketplace.
marketplace-extension-marketplace-expected-a-publisher-name-extension-id = Expected a publisher.name extension ID

# Marketplace · extension marketplace.
marketplace-extension-marketplace-extension-marketplace = Extension Marketplace

# Marketplace · extension marketplace.
marketplace-extension-marketplace-an-extension = An extension

# Marketplace · extension marketplace.
marketplace-extension-marketplace-cancel = Cancel

# Marketplace · extension marketplace.
marketplace-extension-marketplace-install = Install

# Marketplace · extension marketplace.
marketplace-extension-marketplace-extension-installation-cancelled = Extension installation cancelled

# Marketplace · extension marketplace.
marketplace-extension-marketplace-another-extension-operation-is-in-progress = Another extension operation is in progress

# Marketplace · play market video.
marketplace-play-market-video-the-video-codec-could-not-be = The video codec could not be loaded.

# Marketplace · confirm extension uninstall.
marketplace-confirm-extension-uninstall-your-vs-code-extensions-will-stay = Your VS Code extensions will stay installed, but their code cannot run until you reinstall VS Code Compatibility.

# Marketplace · confirm extension uninstall.
marketplace-confirm-extension-uninstall-remove-vs-code-compatibility-update = Remove VS Code Compatibility update?

# Marketplace · confirm extension uninstall.
marketplace-confirm-extension-uninstall-cancel = Cancel

# Marketplace · confirm extension uninstall.
marketplace-confirm-extension-uninstall-remove-update = Remove Update

# Marketplace · confirm extension uninstall.
marketplace-confirm-extension-uninstall-uninstall = Uninstall

# Marketplace · confirm extension package.
marketplace-confirm-extension-package-installation-blocked = Installation blocked

# Marketplace · choose vsix.
marketplace-choose-vsix-installation-blocked = Installation blocked

# Marketplace · choose vsix.
marketplace-choose-vsix-select-a-dotdirext-or-vsix-package = Select a .dotdirext or .vsix package

# Marketplace · choose vsix.
marketplace-choose-vsix-could-not-select-extension-package = Could Not Select Extension Package

# Marketplace · handle marketplace.
marketplace-handle-marketplace-could-not-uninstall-extension = Could Not Uninstall Extension

# Marketplace · handle marketplace.
marketplace-handle-marketplace-could-not-enable-installed-extensions = Could Not Enable Installed Extensions

# Marketplace · market readme.
marketplace-market-readme-video = Video

# Marketplace · market readme.
marketplace-market-readme-loading-video = Loading video…

# Marketplace · market readme.
marketplace-market-readme-close-video = Close video

# Marketplace · market readme.
marketplace-market-readme-play-video = Play video

# Marketplace · market readme.
marketplace-market-readme-open-video = Open video ↗

# Marketplace · market readme.
marketplace-market-readme-open-in-browser = Open in browser ↗

# Marketplace · render marketplace.
marketplace-render-marketplace-retry = Retry

# Marketplace · render marketplace.
marketplace-render-marketplace-previous = Previous

# Marketplace · render marketplace.
marketplace-render-marketplace-next = Next

# Marketplace · render marketplace.
marketplace-render-marketplace-registry-page = Registry page ↗

# Marketplace · render marketplace.
marketplace-render-marketplace-use-color-theme = Use Color Theme…

# Marketplace · render marketplace.
marketplace-render-marketplace-use-file-icons = Use File Icons

# Marketplace · render marketplace.
marketplace-render-marketplace-retry-details = Retry details

# Marketplace · render marketplace.
marketplace-render-marketplace-update = Update

# Marketplace · render marketplace.
marketplace-render-marketplace-install = Install

# Marketplace · render marketplace.
marketplace-render-marketplace-enable = Enable

# Marketplace · render marketplace.
marketplace-render-marketplace-disable = Disable

# Marketplace · render marketplace.
marketplace-render-marketplace-extensions = Extensions

# Marketplace · render marketplace.
marketplace-render-marketplace-bundled = Bundled

# Marketplace · render marketplace.
marketplace-render-marketplace-installing = Installing…

# Marketplace · render marketplace.
marketplace-render-marketplace-update-available = Update available

# Marketplace · render marketplace.
marketplace-render-marketplace-installed = Installed

# Marketplace · render marketplace.
marketplace-render-marketplace-searching = Searching…

# Marketplace · render marketplace.
marketplace-render-marketplace-organization-extensions = Organization extensions

# Marketplace · render marketplace.
marketplace-render-marketplace-popular-on-open-vsx = Popular on Open VSX

# Marketplace · render marketplace.
marketplace-render-marketplace-search-extensions = Search extensions

# Marketplace · render marketplace.
marketplace-render-marketplace-organization = Organization

# Marketplace · render marketplace.
marketplace-render-marketplace-check-now = Check Now

# Marketplace · render marketplace.
marketplace-render-marketplace-update-all = Update All

# Marketplace · render marketplace.
marketplace-render-marketplace-apply-and-restart-extensions = Apply and Restart Extensions

# Marketplace · render marketplace.
marketplace-render-marketplace-no-extensions-found = No extensions found

# Marketplace · render market detail.
marketplace-render-market-detail-select-an-extension-to-see-its = Select an extension to see its details.

# Marketplace · render market detail.
marketplace-render-market-detail-registry-page = Registry page ↗

# Marketplace · render market detail.
marketplace-render-market-detail-use-color-theme = Use Color Theme…

# Marketplace · render market detail.
marketplace-render-market-detail-use-file-icons = Use File Icons

# Marketplace · render market detail.
marketplace-render-market-detail-could-not-load-file-icon-theme = Could Not Load File Icon Theme

# Marketplace · render market detail.
marketplace-render-market-detail-details = Details

# Marketplace · render market detail.
marketplace-render-market-detail-features = Features

# Marketplace · render market detail.
marketplace-render-market-detail-loading-details = Loading details…

# Marketplace · render market detail.
marketplace-render-market-detail-retry-details = Retry details

# Marketplace · render market features.
marketplace-render-market-features-this-extension-declares-no-features = This extension declares no features.

# Marketplace · render market features.
marketplace-render-market-features-loading-features = Loading features…

# Marketplace · render market features.
marketplace-render-market-features-retry = Retry

# Marketplace · render market features.
marketplace-render-market-features-service-availability = Service availability

# Marketplace · render market features.
marketplace-render-market-features-unsupported = Unsupported

# Marketplace · render market features.
marketplace-render-market-features-blocked = Blocked

# Marketplace · render market features.
marketplace-render-market-features-available = Available

# Marketplace · render market features.
marketplace-render-market-features-declared = Declared

# Marketplace · render market features.
marketplace-render-market-features-partial-support = Partial support

# Marketplace · market install controls.
marketplace-market-install-controls-bundled-with-dotdir-updated-with = Bundled with DotDir · Updated with the application

# Marketplace · market install controls.
marketplace-market-install-controls-vs-code-compatibility-installed = VS Code Compatibility · Installed

# Marketplace · market install controls.
marketplace-market-install-controls-vs-code-compatibility-setup-required = VS Code Compatibility · Setup required

# Marketplace · market install controls.
marketplace-market-install-controls-package-verification-failed-check-the-approved = Package verification failed. Check the approved version and SHA-256, then uninstall and reinstall the approved package.

# Marketplace · market install controls.
marketplace-market-install-controls-this-version-uses-an-incompatible-provider = This version uses an incompatible provider. Update the extension to activate it.

# Marketplace · market install controls.
marketplace-market-install-controls-disabled-in-this-profile-choose-enable = Disabled in this profile. Choose Enable to activate it.

# Marketplace · market install controls.
marketplace-market-install-controls-disabled-by-workspace-trust-review-this = Disabled by Workspace Trust. Review this folder in Manage Workspace Trust.

# Marketplace · market install controls.
marketplace-market-install-controls-installing = Installing…

# Marketplace · market install controls.
marketplace-market-install-controls-auto-update = Auto Update

# Marketplace · market install controls.
marketplace-market-install-controls-requires-node-js-update = Requires Node.js update

# Marketplace · market install controls.
marketplace-market-install-controls-automatic-node-downloads-reset = Automatic Node downloads · Reset

# Marketplace · market install controls.
marketplace-market-install-controls-keep-on-node-change-reset = Keep on Node change · Reset

# Marketplace · market install controls.
marketplace-market-install-controls-install-another-version = Install Another Version…

# Marketplace · market install controls.
marketplace-market-install-controls-loading-versions = Loading versions…

# Marketplace · market install controls.
marketplace-market-install-controls-install = Install

# Marketplace · market install controls.
marketplace-market-install-controls-install-with-runtime = Install with runtime

# Marketplace · market install controls.
marketplace-market-install-controls-this-signed-update-runs-vs-code = This signed update runs VS Code extensions with your user permissions.

# Marketplace · market install controls.
marketplace-market-install-controls-unavailable-for-this-platform = Unavailable for this platform

# Marketplace · market install controls.
marketplace-market-install-controls-uninstalling = Uninstalling…

# Marketplace · market install controls.
marketplace-market-install-controls-uninstall = Uninstall

# Marketplace · market install controls.
marketplace-market-install-controls-enable = Enable

# Marketplace · market install controls.
marketplace-market-install-controls-disable = Disable

# Marketplace · market install controls.
marketplace-market-install-controls-keep-this-adapter-enabled-to-run = Keep this adapter enabled to run VS Code extensions.

# Media · load current.
media-load-current-loading-video = Loading video…

# Media · load current.
media-load-current-loading-image = Loading image…

# Media · set image.
media-set-image-image-to = Image · ← / → to navigate

# Media · set error.
media-set-error-media-unavailable = Media unavailable

# Media · set native.
media-set-native-image-to = Image · ← / → to navigate

# Media · set native.
media-set-native-video-space-to-play-pause = Video · Space to play/pause · ← / → to navigate

# Media · set native.
media-set-native-the-video-could-not-be-loaded = The video could not be loaded. Its format or codec may not be supported.

# Media · arrow.
media-arrow-previous-media = Previous media

# Media · arrow.
media-arrow-next-media = Next media

# Media · render.
media-render-this-image-could-not-be-decoded = This image could not be decoded.

# Media · render.
media-render-open-externally = Open externally

# Model · label.
model-label-brief = Brief

# Model · label.
model-label-large-icons = Large icons

# Model · label.
model-label-details = Details

# Model · label.
model-label-columns = Columns

# Operations · title.
operations-title-copy = Copy

# Operations · title.
operations-title-download = Download

# Operations · title.
operations-title-upload = Upload

# Operations · title.
operations-title-move = Move

# Operations · title.
operations-title-move-to-trash = Move to Trash

# Operations · title.
operations-title-remove-quarantine = Remove Quarantine

# Operations · title.
operations-title-delete-permanently = Delete Permanently

# Operations · title.
operations-title-extract-archive = Extract Archive

# Operations · title.
operations-title-delete-archive-entries = Delete Archive Entries

# Operations · title.
operations-title-delete-remote-entries = Delete Remote Entries

# Operations · title.
operations-title-rename = Rename

# Operations · title.
operations-title-create-folder = Create Folder

# Operations · title.
operations-title-create-file = Create File

# Operations · title.
operations-title-create-archive = Create Archive

# Operations · spawn located.
operations-spawn-located-working = Working…

# Panel menu · location actions.
panel-menu-location-actions-same-path-as-opposite-panel = Same Path as Opposite Panel

# Panel menu · location actions.
panel-menu-location-actions-home-folder = Home Folder

# Panel menu · location actions.
panel-menu-location-actions-enter-path = Enter Path…

# Panel menu · location actions.
panel-menu-location-actions-save-current-folder-as = Save Current Folder As…

# Panel menu · panel menu items.
panel-menu-panel-menu-items-bookmarks = Bookmarks

# Panel menu · panel menu items.
panel-menu-panel-menu-items-mounted-drives = Mounted Drives

# Panel menu · confirm unmount.
panel-menu-confirm-unmount-unmount-drive = Unmount drive?

# Panel menu · confirm unmount.
panel-menu-confirm-unmount-cancel = Cancel

# Panel menu · confirm unmount.
panel-menu-confirm-unmount-unmount = Unmount

# Panel menu · select panel menu item.
panel-menu-select-panel-menu-item-save-current-folder-as = Save Current Folder As

# Panel menu · render panel menu.
panel-menu-render-panel-menu-go-to = Go To

# Panel menu · render panel menu.
panel-menu-render-panel-menu-jump-to = Jump To

# Panel menu · render panel menu.
panel-menu-render-panel-menu-jump-to-453 = Jump to

# Panel menu · render panel menu.
panel-menu-render-panel-menu-jump-to-456 = Jump to

# Panel menu · render panel menu.
panel-menu-render-panel-menu-previous-match = Previous match

# Panel menu · render panel menu.
panel-menu-render-panel-menu-next-match = Next match

# Panel menu · render panel menu.
panel-menu-render-panel-menu-use-regular-expression = Use regular expression

# Panel menu · render panel menu.
panel-menu-render-panel-menu-unavailable-for-this-tab = Unavailable for this tab

# Panels · kind.
panels-kind-parent = Parent

# Panels · kind.
panels-kind-link = Link

# Panels · kind.
panels-kind-folder = Folder

# Panels · kind.
panels-kind-file = File

# Panels · panel item.
panels-panel-item-loading = Loading

# Panels · panel item.
panels-panel-item-loading-305 = Loading…

# Panels · panel item.
panels-panel-item-loading-322 = Loading…

# Panels · render directory.
panels-render-directory-scroll-columns-left = Scroll columns left

# Panels · render directory.
panels-render-directory-scroll-columns-right = Scroll columns right

# Panels · render directory.
panels-render-directory-name = Name

# Panels · render directory.
panels-render-directory-size = Size

# Panels · render directory.
panels-render-directory-kind = Kind

# Panels · render directory.
panels-render-directory-modified = Modified

# Panels · render directory.
panels-render-directory-loading = Loading…

# Panels · render directory.
panels-render-directory-up = Up

# Panels · render directory.
panels-render-directory-restricted-mode-manage-workspace-trust = Restricted Mode. Manage Workspace Trust

# Panels · render directory.
panels-render-directory-restricted-mode = Restricted Mode

# Panels · render directory.
panels-render-directory-review-folder-trust-to-enable-restricted = Review folder trust to enable restricted extensions and workspace settings.

# Remote connections · title.
remote-connections-title-edit-connection = Edit Connection

# Remote connections · title.
remote-connections-title-new-connection = New Connection

# Remote connections · edit remote connection.
remote-connections-edit-remote-connection-remote-connection = Remote Connection

# Remote connections · save remote connection.
remote-connections-save-remote-connection-remote-connection = Remote Connection

# Remote connections · save remote connection.
remote-connections-save-remote-connection-could-not-save-connection = Could Not Save Connection

# Remote connections · remove remote connection.
remote-connections-remove-remote-connection-could-not-remove-connection = Could Not Remove Connection

# Remote connections · remove remote credential.
remote-connections-remove-remote-credential-could-not-remove-saved-credential = Could Not Remove Saved Credential

# Remote connections · render remote connections.
remote-connections-render-remote-connections-install-and-enable-remote-connections-in = Install and enable Remote Connections in F11 → .dir to connect. Saved profiles stay here.

# Remote connections · render remote connections.
remote-connections-render-remote-connections-connect = Connect

# Remote connections · render remote connections.
remote-connections-render-remote-connections-edit = Edit…

# Remote connections · render remote connections.
remote-connections-render-remote-connections-new-connection = New Connection…

# Remote connections · render remote connections.
remote-connections-render-remote-connections-connection-name = Connection name

# Remote connections · render remote connections.
remote-connections-render-remote-connections-remove-connection = Remove Connection

# Remote connections · render remote connections.
remote-connections-render-remote-connections-back = Back

# Remote connections · render remote connections.
remote-connections-render-remote-connections-save-and-connect = Save and Connect

# Remote connections · render remote connections.
remote-connections-render-remote-connections-not-encrypted-anyone-on-the-network = Not encrypted: anyone on the network can read the password and files.

# Remote connections · render remote connections.
remote-connections-render-remote-connections-send-the-password-without-encryption = Send the password without encryption

# Remote connections · render remote connections.
remote-connections-render-remote-connections-saving = Saving…

# Command palette or toolbar action.
action-find-in-document = Find in Document

# Command palette or toolbar action.
action-actual-size = Actual Size

# Command palette or toolbar action.
action-code-actions = Code Actions

# Command palette or toolbar action.
action-clear-screen = Clear Screen

# Command palette or toolbar action.
action-undo = Undo

# Command palette or toolbar action.
action-redo = Redo

# Command palette or toolbar action.
action-new-terminal = New Terminal

# Command palette or toolbar action.
action-presentation = Presentation

# Command palette or toolbar action.
action-media = Media

# Command palette or toolbar action.
action-hex = Hex

# Command palette or toolbar action.
action-dump = Dump

# Command palette or toolbar action.
action-automatic = Automatic

# Command palette or toolbar action.
action-zoom-in = Zoom In

# Command palette or toolbar action.
action-zoom-out = Zoom Out

# Command palette or toolbar action.
action-fit = Fit

# Command palette or toolbar action.
action-stage-all-saved-changes = Stage All Saved Changes

# Command palette or toolbar action.
action-refresh = Refresh

# Command palette or toolbar action.
action-repository = Repository…

# Command palette or toolbar action.
action-history = History

# Command palette or toolbar action.
action-commit-staged = Commit Staged

# Command palette or toolbar action.
action-separator = Separator

# Command palette or toolbar action.
action-flexible-space = Flexible Space

# Command palette or toolbar action.
action-panel-actions = Panel Actions

# Toolbar layout · compact label.
toolbar-layout-compact-label-stage-all = Stage All

# Toolbar layout · compact label.
toolbar-layout-compact-label-find = Find

# Toolbar layout · compact label.
toolbar-layout-compact-label-back = Back

# Toolbar layout · compact label.
toolbar-layout-compact-label-forward = Forward

# Toolbar layout · compact label.
toolbar-layout-compact-label-up = Up

# Toolbar layout · compact label.
toolbar-layout-compact-label-new = New

# Toolbar layout · compact label.
toolbar-layout-compact-label-folder = Folder

# Toolbar layout · compact label.
toolbar-layout-compact-label-rename = Rename

# Toolbar layout · compact label.
toolbar-layout-compact-label-view = View

# Toolbar layout · compact label.
toolbar-layout-compact-label-edit = Edit

# Toolbar layout · compact label.
toolbar-layout-compact-label-extract = Extract

# Toolbar layout · compact label.
toolbar-layout-compact-label-copy = Copy

# Toolbar layout · compact label.
toolbar-layout-compact-label-move = Move

# Toolbar layout · compact label.
toolbar-layout-compact-label-remove = Remove

# Toolbar layout · compact label.
toolbar-layout-compact-label-terminate = Terminate

# Toolbar layout · compact label.
toolbar-layout-compact-label-delete = Delete

# Toolbar layout · compact label.
toolbar-layout-compact-label-trash = Trash

# Toolbar layout · compact label.
toolbar-layout-compact-label-archive = Archive

# Toolbar layout · compact label.
toolbar-layout-compact-label-search = Search

# Toolbar layout · compact label.
toolbar-layout-compact-label-commands = Commands

# Toolbar layout · compact label.
toolbar-layout-compact-label-settings = Settings

# Toolbar layout · compact label.
toolbar-layout-compact-label-terminal = Terminal

# Toolbar layout · compact label.
toolbar-layout-compact-label-extensions = Extensions

# Toolbar layout · compact label.
toolbar-layout-compact-label-format = Format

# Toolbar layout · compact label.
toolbar-layout-compact-label-wrap = Wrap

# Toolbar layout · compact label.
toolbar-layout-compact-label-lines = Lines

# Toolbar layout · compact label.
toolbar-layout-compact-label-previous = Previous

# Toolbar layout · compact label.
toolbar-layout-compact-label-next = Next

# Toolbar layout · compact label.
toolbar-layout-compact-label-refresh = Refresh

# Toolbar layout · compact label.
toolbar-layout-compact-label-play-pause = Play / Pause

# Toolbar layout · compact label.
toolbar-layout-compact-label-definition = Definition

# Toolbar layout · compact label.
toolbar-layout-compact-label-references = References

# Toolbar layout · compact label.
toolbar-layout-compact-label-save = Save

# Dialogs · import checkbox.
dialogs-import-checkbox-update-imports = Update imports

# Dialogs · render path input.
dialogs-render-path-input-history = History

# Dialogs · render path input.
dialogs-render-path-input-folders = Folders

# Dialogs · render path input.
dialogs-render-path-input-files-and-folders = Files and folders

# Dialogs · render transfer options.
dialogs-render-transfer-options-symbolic-links = Symbolic links

# Dialogs · render transfer options.
dialogs-render-transfer-options-multiple-destinations = Multiple destinations

# Dialogs · render transfer options.
dialogs-render-transfer-options-also-ask-about-read-only-files = Also ask about read-only files

# Dialogs · render transfer options.
dialogs-render-transfer-options-copy-permissions = Copy permissions

# Dialogs · render transfer options.
dialogs-render-transfer-options-copy-extended-attributes = Copy extended attributes

# Dialogs · render transfer options.
dialogs-render-transfer-options-disable-write-cache = Disable write cache

# Dialogs · render transfer options.
dialogs-render-transfer-options-produce-sparse-files = Produce sparse files

# Dialogs · render transfer options.
dialogs-render-transfer-options-use-copy-on-write-if-possible = Use copy-on-write if possible

# Dialogs · render transfer options.
dialogs-render-transfer-options-use-file-filter = Use file filter

# Dialogs · render transfer options.
dialogs-render-transfer-options-file-filter = File filter

# Dialogs · render transfer options.
dialogs-render-transfer-options-ask = Ask

# Dialogs · render transfer options.
dialogs-render-transfer-options-overwrite = Overwrite

# Dialogs · render transfer options.
dialogs-render-transfer-options-skip = Skip

# Dialogs · render transfer options.
dialogs-render-transfer-options-rename = Rename

# Dialogs · render transfer options.
dialogs-render-transfer-options-append = Append

# Dialogs · render transfer options.
dialogs-render-transfer-options-resume = Resume

# Dialogs · render transfer options.
dialogs-render-transfer-options-only-newer-files = Only newer files

# Dialogs · render transfer options.
dialogs-render-transfer-options-destination = Destination

# Dialogs · render transfer options.
dialogs-render-transfer-options-separate-paths-with-commas-or-semicolons = Separate paths with commas or semicolons. Quote names containing either separator.

# Dialogs · render transfer options.
dialogs-render-transfer-options-existing-files = Existing files

# Dialogs · render transfer options.
dialogs-render-transfer-options-remove-quarantine-from-copies = Remove quarantine from copies

# Dialogs · render transfer options.
dialogs-render-transfer-options-copy-options-apply-when-moving-between = Copy options apply when moving between volumes.

# Dialogs · render transfer options.
dialogs-render-transfer-options-always-copy-link = Always copy link

# Dialogs · render transfer options.
dialogs-render-transfer-options-smart = Smart

# Dialogs · render transfer options.
dialogs-render-transfer-options-always-copy-target = Always copy target

# Dialogs · render transfer options.
dialogs-render-transfer-options-keep-links-within-the-selection-and = Keep links within the selection and copy the contents of external targets. Check that no link points at private files.

# Dialogs · dialog close.
dialogs-dialog-close-close = Close

# Dialogs · market page.
dialogs-market-page-extension-tools = Extension Tools…

# Dialogs · market page.
dialogs-market-page-install-from-file = Install from File…

# Dialogs · market page.
dialogs-market-page-installing-vsix = Installing VSIX…

# Dialogs · market page.
dialogs-market-page-another-installation-is-running = Another installation is running

# Dialogs · render modal.
dialogs-render-modal-workspace-trust = Workspace Trust

# Dialogs · render modal.
dialogs-render-modal-customize-toolbar = Customize Toolbar

# Dialogs · render modal.
dialogs-render-modal-commands = Commands

# Dialogs · render modal.
dialogs-render-modal-create-archive = Create Archive

# Dialogs · render modal.
dialogs-render-modal-unlock-archive = Unlock Archive

# Dialogs · render modal.
dialogs-render-modal-select-an-option = Select an option

# Dialogs · render modal.
dialogs-render-modal-remote-connections = Remote Connections

# Dialogs · render modal.
dialogs-render-modal-extension-tools = Extension Tools

# Dialogs · render modal.
dialogs-render-modal-node-js-runtimes = Node.js Runtimes

# Dialogs · render modal.
dialogs-render-modal-install-this-extension-in-dotdir = Install this extension in DotDir?

# Dialogs · render modal.
dialogs-render-modal-extension-logs = Extension Logs

# Dialogs · render modal.
dialogs-render-modal-replace-in-files = Replace in Files

# Dialogs · render modal.
dialogs-render-modal-find-in-files = Find in Files

# Dialogs · render modal.
dialogs-render-modal-the-file-was-removed-by-an = The file was removed by an external program. Recreate it?

# Dialogs · render modal.
dialogs-render-modal-the-destination-already-exists-replace-it = The destination already exists. Replace it?

# Dialogs · render modal.
dialogs-render-modal-the-file-was-changed-by-an = The file was changed by an external program. Save?

# Dialogs · render modal.
dialogs-render-modal-editor = Editor

# Dialogs · render modal.
dialogs-render-modal-force-quit-this-process = Force quit this process?

# Dialogs · render modal.
dialogs-render-modal-item-is-in-use = Item is in use

# Dialogs · render modal.
dialogs-render-modal-file-already-exists = File already exists

# Dialogs · render modal.
dialogs-render-modal-incorrect-password-try-again = Incorrect password. Try again.

# Dialogs · render modal.
dialogs-render-modal-archive-password = Archive password

# Dialogs · render modal.
dialogs-render-modal-skip-archive = Skip archive

# Dialogs · render modal.
dialogs-render-modal-skip-all-locked = Skip all locked

# Dialogs · render modal.
dialogs-render-modal-cancel = Cancel

# Dialogs · render modal.
dialogs-render-modal-unlock = Unlock

# Dialogs · render modal.
dialogs-render-modal-format = Format

# Dialogs · render modal.
dialogs-render-modal-output-file = Output file

# Dialogs · render modal.
dialogs-render-modal-search = Search

# Dialogs · render modal.
dialogs-render-modal-no-available-commands = No available commands

# Dialogs · render modal.
dialogs-render-modal-cell-source = Cell source

# Dialogs · render modal.
dialogs-render-modal-collection-name = Collection name

# Dialogs · render modal.
dialogs-render-modal-filename = Filename

# Dialogs · render modal.
dialogs-render-modal-theme-path = Theme path

# Dialogs · render modal.
dialogs-render-modal-location = Location

# Dialogs · render modal.
dialogs-render-modal-bookmark-name = Bookmark name

# Dialogs · render modal.
dialogs-render-modal-folder-name = Folder name

# Dialogs · render modal.
dialogs-render-modal-new-name = New name

# Dialogs · render modal.
dialogs-render-modal-minutes = Minutes

# Dialogs · render modal.
dialogs-render-modal-megabytes = Megabytes

# Dialogs · render modal.
dialogs-render-modal-process-multiple-names = Process multiple names

# Dialogs · render modal.
dialogs-render-modal-separate-names-with-commas-or-semicolons = Separate names with commas or semicolons. Quote names containing either separator.

# Dialogs · render modal.
dialogs-render-modal-don-t-ask-again-before-running-programs = Don't ask again before running programs

# Dialogs · render modal.
dialogs-render-modal-delete-permanently = Delete Permanently

# Dialogs · render modal.
dialogs-render-modal-move-to-trash = Move to Trash

# Dialogs · render modal.
dialogs-render-modal-delete-entries = Delete Entries

# Dialogs · render modal.
dialogs-render-modal-discard-changes = Discard Changes

# Dialogs · render modal.
dialogs-render-modal-close-anyway = Close Anyway

# Dialogs · render modal.
dialogs-render-modal-quit-anyway = Quit Anyway

# Dialogs · render modal.
dialogs-render-modal-restart-anyway = Restart Anyway

# Dialogs · render modal.
dialogs-render-modal-confirm = Confirm

# Dialogs · render modal.
dialogs-render-modal-ok = OK

# Dialogs · render modal.
dialogs-render-modal-browse-logs = Browse Logs

# Dialogs · render modal.
dialogs-render-modal-temporary-panel = Temporary Panel

# Dialogs · render modal.
dialogs-render-modal-new-temporary-panel = New Temporary Panel

# Dialogs · render modal.
dialogs-render-modal-open-saved-collection = Open Saved Collection

# Dialogs · render modal.
dialogs-render-modal-send-to-temporary-panel = Send to Temporary Panel

# Dialogs · render modal.
dialogs-render-modal-view-selected-file = View selected file

# Dialogs · render modal.
dialogs-render-modal-bundled-extension = Bundled extension

# Dialogs · render modal.
dialogs-render-modal-disable = Disable

# Dialogs · render modal.
dialogs-render-modal-enable = Enable

# Dialogs · render modal.
dialogs-render-modal-back-to-extensions = Back to Extensions

# Dialogs · render modal.
dialogs-render-modal-reload-extensions = Reload Extensions

# Dialogs · render modal.
dialogs-render-modal-no-extension-output-yet = No extension output yet

# Dialogs · render modal.
dialogs-render-modal-reset-search-options = Reset search options

# Dialogs · render modal.
dialogs-render-modal-preview = Preview

# Dialogs · render modal.
dialogs-render-modal-find = Find

# Dialogs · render modal.
dialogs-render-modal-install-with-runtime = Install with runtime

# Dialogs · render modal.
dialogs-render-modal-install = Install

# Dialogs · render modal.
dialogs-render-modal-yes = Yes

# Dialogs · render modal.
dialogs-render-modal-save-as = Save as…

# Dialogs · render modal.
dialogs-render-modal-back = Back

# Dialogs · render modal.
dialogs-render-modal-force-quit-and-retry = Force quit and retry

# Dialogs · render modal.
dialogs-render-modal-close-any-app-using-this-item = Close any app using this item, then retry. Windows did not identify a process.

# Dialogs · render modal.
dialogs-render-modal-these-processes-may-be-using-the = These processes may be using the item. Close the relevant app, then retry.

# Dialogs · render modal.
dialogs-render-modal-force-quit-and-retry-1664 = Force quit and retry…

# Dialogs · render modal.
dialogs-render-modal-retry = Retry

# Dialogs · render modal.
dialogs-render-modal-overwrite = Overwrite

# Dialogs · render modal.
dialogs-render-modal-skip = Skip

# Dialogs · render modal.
dialogs-render-modal-overwrite-all = Overwrite All

# Dialogs · render modal.
dialogs-render-modal-skip-all = Skip All

# Dialogs · render overlay.
dialogs-render-overlay-ok = OK

# Dialogs · render overlay.
dialogs-render-overlay-cancelling = Cancelling…

# Dialogs · render overlay.
dialogs-render-overlay-cancel = Cancel

# Dialogs · render overlay.
dialogs-render-overlay-saving-file = Saving File

# Panels · render pane.
panels-render-pane-extensions = Extensions

# Panels · render pane.
panels-render-pane-settings = Settings

# Panels · render pane.
panels-render-pane-preview = Preview

# Panels · render pane.
panels-render-pane-unsaved-changes = Unsaved changes

# Panels · render pane.
panels-render-pane-preview-tab-double-click-to-keep = Preview tab; double-click to keep

# Panels · render pane.
panels-render-pane-permanent-tab = Permanent tab

# Panels · render pane.
panels-render-pane-left-panel-actions = Left panel actions

# Panels · render pane.
panels-render-pane-right-panel-actions = Right panel actions

# Panels · render pane.
panels-render-pane-choose-location = Choose location

# Panels · render pane.
panels-render-pane-loading-preview = Loading preview…

# Panels · render pane.
panels-render-pane-select-a-file-to-preview = Select a file to preview

# Panels · render pane.
panels-render-pane-saving = Saving…

# Panels · render pane.
panels-render-pane-read-only = Read only

# Panels · render pane.
panels-render-pane-modified-f2-s-to = Modified · F2 / ⌘S to save

# Panels · render pane.
panels-render-pane-modified-f2-ctrl-s-to = Modified · F2 / Ctrl+S to save

# Panels · render pane.
panels-render-pane-saved = Saved

# Panels · render pane.
panels-render-pane-manage-workspace-trust = Manage Workspace Trust

# Panels · render pane.
panels-render-pane-restricted-mode = Restricted Mode

# Panels · render pane.
panels-render-pane-select-file-language = Select file language

# Panels · render pane.
panels-render-pane-retry = Retry

# Panels · render pane.
panels-render-pane-show-editor = Show Editor

# Panels · render pane.
panels-render-pane-new-view = New View

# Panels · render pane.
panels-render-pane-save = Save

# Panels · render pane.
panels-render-pane-save-a-copy = Save a Copy…

# Panels · render pane.
panels-render-pane-undo = Undo

# Panels · render pane.
panels-render-pane-redo = Redo

# Panels · render pane.
panels-render-pane-revert = Revert

# Panels · render pane.
panels-render-pane-back-up = Back Up

# Panels · tab context menu.
panels-tab-context-menu-open-as-floating-panel = Open as Floating Panel

# Panels · tab context menu.
panels-tab-context-menu-copy-path = Copy Path

# Panels · tab context menu.
panels-tab-context-menu-path-copied = Path copied

# Panels · tab context menu.
panels-tab-context-menu-open-in-new-window = Open in New Window

# Panels · tab context menu.
panels-tab-context-menu-close = Close

# Panels · tab context menu.
panels-tab-context-menu-close-other-tabs = Close Other Tabs

# Settings · native settings.
settings-native-settings-node-js-runtimes = Node.js runtimes

# Settings · native settings.
settings-native-settings-manage-runtimes-and-mirror = Manage runtimes and mirror…

# Settings · native settings.
settings-native-settings-load-vs-code-color-theme = Load VS Code Color Theme…

# Settings · native settings.
settings-native-settings-show-hidden-files = Show hidden files

# Settings · native settings.
settings-native-settings-ask-before-running-programs-and-scripts = Ask before running programs and scripts

# Settings · native settings.
settings-native-settings-active-pane-presentation = Active pane presentation

# Settings · native settings.
settings-native-settings-system-default = System Default

# Settings · native settings.
settings-native-settings-archive-password-cache-off = Archive password cache · Off

# Settings · native settings.
settings-native-settings-archive-password-cache = Archive Password Cache

# Settings · native settings.
settings-native-settings-enter-how-many-minutes-to-remember = Enter how many minutes to remember a password, or 0 to ask on the next operation.

# Settings · native settings.
settings-native-settings-remote-archive-cache-off = Remote archive cache · Off

# Settings · native settings.
settings-native-settings-remote-archive-cache = Remote Archive Cache

# Settings · native settings.
settings-native-settings-enter-the-largest-remote-archive-to = Enter the largest remote archive to keep locally in megabytes, or 0 to disable the cache.

# Settings · native settings.
settings-native-settings-keyboard-shortcut-profile = Keyboard Shortcut Profile…

# Settings · native settings.
settings-native-settings-vim-mode-in-text-editors = Vim mode in text editors

# Settings · native settings.
settings-native-settings-edit-keybindings-json = Edit keybindings.json

# Settings · icon theme controls.
settings-icon-theme-controls-load-icon-theme = Load icon theme…

# Settings · icon theme controls.
settings-icon-theme-controls-use-built-in-icons = Use built-in icons

# Splitters · render terminal splitter.
splitters-render-terminal-splitter-resize-terminal = Resize terminal

# Splitters · render panel splitter.
splitters-render-panel-splitter-resize-file-panels = Resize file panels

# Terminal panel · close terminal tab.
terminal-panel-close-terminal-tab-close-terminal = Close Terminal

# Terminal panel · close terminal tab.
terminal-panel-close-terminal-tab-this-terminal-has-running-or-pending = This terminal has running or pending work. Closing it may interrupt the command and removes its saved history.

# Terminal panel · render terminal.
terminal-panel-render-terminal-copy = Copy

# Terminal panel · render terminal.
terminal-panel-render-terminal-clear = Clear

# Terminal panel · render terminal.
terminal-panel-render-terminal-new-terminal = New Terminal

# Viewer presentation · label.
viewer-presentation-label-viewer = Viewer

# Viewer presentation · label.
viewer-presentation-label-archive = Archive

# Viewer presentation · label.
viewer-presentation-label-automatic = Automatic

# Viewer presentation · label.
viewer-presentation-label-text = Text

# Viewer presentation · label.
viewer-presentation-label-hex = Hex

# Viewer presentation · label.
viewer-presentation-label-dump = Dump

# Viewer presentation · label.
viewer-presentation-label-video = Video

# Viewer presentation · label.
viewer-presentation-label-image = Image

# Virtual panel · pending.
virtual-panel-pending-waiting-for-provider = Waiting for provider

# Virtual panel · empty.
virtual-panel-empty-name = Name

# Virtual panel · open filter.
virtual-panel-open-filter-filter-all-columns = Filter all columns

# Virtual panel · render listing.
virtual-panel-render-listing-flat-list = Flat list

# Virtual panel · render listing.
virtual-panel-render-listing-tree = Tree

# Virtual panel · render listing.
virtual-panel-render-listing-forget = Forget…

# Virtual panel · render listing.
virtual-panel-render-listing-filter = Filter

# Virtual panel · render listing.
virtual-panel-render-listing-columns = Columns

# Virtual panel · render listing.
virtual-panel-render-listing-refresh = Refresh

# Virtual panel · render listing.
virtual-panel-render-listing-filter-all-columns = Filter all columns

# Virtual panel · render listing.
virtual-panel-render-listing-previous = Previous

# Virtual panel · render listing.
virtual-panel-render-listing-next = Next

# Virtual panel · render listing.
virtual-panel-render-listing-close = Close

# Virtual panel · render listing.
virtual-panel-render-listing-no-items = No items

# Folder summary. $count excludes folders and $size is the total formatted file size.
panel-files = { $count ->
    [one] { $count } file, { $size }
   *[other] { $count } files, { $size }
    }

# Selection summary. $count is the number of marked items and $size is their formatted total size.
panel-marked = { $count } marked · { $size }

# Folder size status. $size is the formatted size.
panel-current = Current folder · { $size }

# Accessible panel header. $title names the folder.
panel-column = Column: { $title }

# Accessible header button. $label is the column name.
panel-sort = Sort by { $label }

# Editor footer. $status is the editor state and $error the original disk error.
tab-reload-error = { $status } · Could not reload: { $error }

# Font picker button. $name is the current font.
settings-font = Interface Font · { $name }…

# Font size control. $size is in pixels.
settings-font-size = Font size: { $size } px

# Wheel sensitivity picker. $percent is a percentage.
settings-wheel = File Panel Wheel Sensitivity · { $percent }%…

# Password retention button. $minutes is the cache duration.
settings-archive = Archive password cache · { $minutes } min

# Cache limit button. $size is the limit in megabytes.
settings-remote = Remote archive cache · { $size } MB

# Transfer dialog. $count counts selected files and directories.
transfer-count = Selected items: { $count }

# Busy terminal prompt. Choose whether to queue the command, cancel it or use another session.
busy-new = New Session

# Busy terminal prompt. Choose whether to queue the command, cancel it or use another session.
busy-cancel = Cancel

# Busy terminal prompt. Choose whether to queue the command, cancel it or use another session.
busy-wait = Wait

# Settings label for files.associations.
setting-file-associations = File Associations

# Settings label for files.encoding.
setting-encoding = Encoding

# Settings label for editor.semanticTokenColorCustomizations.
setting-semantic-token-colors = Semantic Token Colors

# Settings label for editor.semanticHighlighting.enabled.
setting-semantic-highlighting = Semantic Highlighting

# Settings label for editor.defaultFormatter.
setting-default-formatter = Default Formatter

# Settings label for workbench.editorAssociations.
setting-editor-associations = Editor Associations

# Settings label for editor.tabSize.
setting-tab-size = Tab Size

# Settings label for editor.insertSpaces.
setting-insert-spaces = Insert Spaces

# Settings label for editor.lineNumbers.
setting-line-numbers = Line Numbers

# Settings label for editor.formatOnSave.
setting-format-on-save = Format on Save

# Settings label for dotdir.files.numericSort.
setting-numeric-sort = Numeric Sort

# Settings label for dotdir.files.sortGroups.
setting-sort-groups = Sort Groups

# Settings label for editor.codeLens.
setting-codelens = CodeLens

# Settings label for editor.inlayHints.enabled.
setting-inlay-hints = Inlay Hints

# Settings label for js/ts.inlayHints.variableTypes.enabled.
setting-variable-types = Variable Types

# Settings label for js/ts.inlayHints.parameterTypes.enabled.
setting-parameter-types = Parameter Types

# Settings label for js/ts.inlayHints.functionLikeReturnTypes.enabled.
setting-return-types = Return Types

# Settings label for js/ts.inlayHints.propertyDeclarationTypes.enabled.
setting-property-types = Property Types

# Settings label for js/ts.inlayHints.enumMemberValues.enabled.
setting-enum-values = Enum Values

# Settings label for js/ts.inlayHints.variableTypes.suppressWhenTypeMatchesName.
setting-hide-redundant-variable-types = Hide Redundant Variable Types

# Settings label for js/ts.inlayHints.parameterNames.suppressWhenArgumentMatchesName.
setting-hide-redundant-parameter-names = Hide Redundant Parameter Names

# Settings label for js/ts.inlayHints.parameterNames.enabled.
setting-parameter-names = Parameter Names

# Command palette category for commands supplied by extensions.
extension-kind = Extension

# Built-in media viewer in the extension list.
media-title = Image & Video Viewer

# Description of the built-in media extension.
media-description = Preview images and videos in local folders and archives.

# Description of the built-in temporary panel extension.
temporary-description = Collect files from different folders without duplicating them.

# Panel location menu action to open a collection of references.
temporary-create = New Temporary Panel

# Repository menu. $seconds is the fetch interval for all remotes.
fetch-all = Auto Fetch · all, every { $seconds }s

# Repository menu. $seconds is the interval for the default remote.
fetch-default = Auto Fetch · every { $seconds }s

# Run confirmation. $name is the displayed file path.
shell-run = Run “{ $name }” in the current terminal?

# Run confirmation. $name is the displayed file path.
shell-run-new = Run “{ $name }” in a new terminal?

# Source confirmation. $name is the script path.
shell-source = Source “{ $name }” in the current terminal?

# Source confirmation. $name is the script path.
shell-source-new = Source “{ $name }” in a new terminal?

# Warning about sourcing a script in the shell.
shell-warning = This executes the file inside the shell. It can change variables, functions and shell settings, or exit the session.

# Explanation for opening another session.
shell-busy = The current terminal is busy or has no confirmed shell prompt. Its input will be left untouched.

# F3 failed to read the deleted file from the current Git commit.
deleted-preview-unavailable = Cannot preview this deletion. Git must have a committed text version of 4 MB or less.

# App · VSCODE RUNNING.
app-vscode-running-running-vs-code-extension = Running VS Code extension…

# App · OPERATION CANCELLED.
operation-cancelled-retained = Operation cancelled. Completed changes are retained.

# App · language title.
app-language-title-plain-text = Plain Text

# App · language title.
app-language-title-json-with-comments = JSON with Comments

# App · pick file language.
app-pick-file-language-automatic = Automatic

# Search engine · ENCODINGS.
search-engine-encodings-automatic = Automatic

# Presets · schema.
presets-schema-automatic = Automatic

# App · pick file language.
app-pick-file-language-use-language-detection = Use language detection

# App · pick file language.
app-pick-file-language-select-language = Select Language

# App · pick file language.
app-pick-file-language-select-language-for-this-file = Select Language for This File

# App · pick file language.
app-pick-file-language-search-languages = Search languages

# Extension documents · handle guest service.
extension-documents-handle-guest-service-extension-is-not-loaded = Extension is not loaded

# Extension documents · handle guest service.
guest-debug-trust-required = Debugging requires a trusted workspace

# Extension documents · extension document request.
document-debug-trust-required = Debugging requires a trusted workspace

# Extension documents · poll callback.
extension-documents-poll-callback-extension-unavailable-for-this-link = Extension unavailable for this link

# Extension documents · extension document request.
document-watch-unavailable = Document watch is not available on this host

# Extension documents · extension document request.
extension-documents-extension-document-request-workspace-edit = Workspace Edit

# Extension host · handle vscode.
extension-host-handle-vscode-workspace-edit = Workspace Edit

# Extension documents · extension document request.
extension-documents-extension-document-request-workspace-changed = Workspace changed

# Extension documents · extension document request.
extension-documents-extension-document-request-folder-unavailable = Folder unavailable

# Extension documents · extension document request.
workspace-folder-duplicate-or-unavailable = Duplicate or unavailable workspace folder

# Extension documents · extension document request.
compare-open-documents-first = Open both text documents before comparing

# Extension documents · extension document request.
extension-documents-extension-document-request-comparison-replaced = Comparison replaced

# Extension documents · extension document request.
extension-documents-extension-document-request-document-is-no-longer-open = Document is no longer open

# Extension documents · extension document request.
document-unknown-language = Unknown language identifier

# Extension documents · extension document request.
document-cannot-reopen-untitled = Cannot reopen an untitled document

# Extension documents · extension document request.
document-encoding-pending-edits = Save or discard edits before changing encoding

# Extension documents · open extension document.
extension-documents-open-extension-document-invalid-document-uri = Invalid document URI

# Extension documents · open extension document.
extension-documents-open-extension-document-untitled = Untitled

# Extension documents · open extension document.
document-invalid-untitled-name = Invalid untitled document name

# Extension documents · open extension document.
document-local-or-untitled-required = Expected a local file or untitled URI

# Extension documents · open extension document.
extension-documents-open-extension-document-cannot-decode-document = Cannot decode document

# Extension documents · open extension document.
document-changed-reopening = Document changed while reopening

# Extension documents · open extension document.
extension-documents-open-extension-document-expected-a-text-file = Expected a text file

# Extension documents · choose document destination.
extension-documents-choose-document-destination-save-as = Save As

# Extension documents · choose document destination.
save-as-destination-already-open = That file is already open for editing.

# Extension documents · publish editors.
extension-documents-publish-editors-settings = Settings

# Open vsx features · features.
open-vsx-features-features-settings = Settings

# Extension documents · publish editors.
extension-documents-publish-editors-loading = Loading

# Extension documents · refresh comparison.
extension-documents-refresh-comparison-comparison-closed = Comparison closed

# Extension host · report extension error.
extension-host-report-extension-error-dotdir-extensions = DotDir extensions

# Marketplace · render marketplace.
marketplace-render-marketplace-dotdir-extensions = DotDir extensions

# Extension host · toggle vscode extension.
extension-settings-update-failed = Could Not Update Extension Settings

# Extension host · invoke vscode.
extension-host-invoke-vscode-select-a-local-file-first = Select a local file first

# Extension host · report vscode error.
extension-host-report-vscode-error-vs-code-commands = VS Code commands

# Extension host · handle vscode.
extension-host-handle-vscode-vs-code-commands = VS Code commands

# Extension host · report vscode error.
extension-host-report-vscode-error-vs-code-extension = VS Code Extension

# Extension host · handle extension window.
extension-host-handle-extension-window-no-active-language-host = No active language host

# Extension host · handle extension window.
extension-document-no-owner = Document request has no enabled owner in this host

# Extension host · handle vscode.
extension-host-handle-vscode-user-settings = User Settings

# Extension host · handle vscode.
extension-host-handle-vscode-workspace-settings = Workspace Settings

# Extension host · handle vscode.
extension-host-handle-vscode-vs-code-extension-edit-rejected-because = VS Code extension edit rejected because the buffer changed or the edit was invalid

# Extension terminals · editor title.
extension-terminals-editor-title-terminal = Terminal

# Extension terminals · terminal event.
extension-terminal-trust-required = Extension terminals require a trusted workspace

# Extension terminals · terminal event.
extension-terminals-terminal-event-extension = Extension

# Extension terminals · pick shell.
extension-terminals-pick-shell-system-default = System Default

# Extension terminals · pick shell.
extension-terminals-pick-shell-default-shell = Default Shell

# Extension terminals · pick shell.
extension-terminals-pick-shell-select-default-shell = Select Default Shell

# Extension terminals · pick shell.
extension-terminals-pick-shell-new-terminal = New Terminal

# Extension terminals · pick shell.
extension-terminals-pick-shell-search-shells-by-name-or-path = Search shells by name or path

# Extension terminals · provider response.
extension-terminals-provider-response-open-link = Open link

# File rules · action.
file-rules-action-select = Select

# File rules · action.
file-rules-action-unselect = Unselect

# File rules · group form.
file-rules-group-form-choose-preset = Choose preset

# File rules · group form.
file-rules-group-form-define-reusable-presets-in-settings = Define reusable presets in Settings → Sort Groups.

# File rules · group form.
file-rules-group-form-file-masks-blank-matches-all-separate = File masks (blank matches all, separate with ; or ,)

# File rules · group form.
file-rules-group-form-exclude-masks = Exclude masks

# File rules · group form.
file-rules-group-form-match-case = Match case

# File rules · group form.
file-rules-group-form-type = Type

# File rules · group form.
file-rules-group-form-hidden = Hidden

# File rules · group form.
file-rules-group-form-read-only = Read-only

# File rules · group form.
file-rules-group-form-executable = Executable

# File rules · group form.
file-rules-group-form-minimum-bytes = Minimum bytes

# File rules · group form.
file-rules-group-form-maximum-bytes = Maximum bytes

# Filesystem service · resolve path.
filesystem-service-resolve-path-invalid-file-uri = Invalid file URI

# Filesystem service · resolve path.
filesystem-service-resolve-path-no-workspace-folder-is-active = No workspace folder is active

# Filesystem service · resolve path.
filesystem-service-resolve-path-invalid-local-file-uri = Invalid local file URI

# Filesystem service · provider read.
filesystem-service-provider-read-invalid-provider-file-contents = Invalid provider file contents

# Filesystem service · read text.
filesystem-service-read-text-file-is-not-valid-utf-8 = File is not valid UTF-8

# Filesystem service · rename.
filesystem-service-rename-cannot-transfer-between-local-and-provider = Cannot transfer between local and provider files

# Filesystem service · copy.
filesystem-service-copy-cannot-transfer-between-local-and-provider = Cannot transfer between local and provider files

# Filesystem service · transfer paths.
filesystem-cross-provider-transfer = Cannot transfer between local and provider files

# Filesystem service · begin write.
filesystem-service-begin-write-workspace-is-not-trusted = Workspace is not trusted

# Filesystem service · guest filesystem request.
filesystem-service-guest-filesystem-request-extension-access-revoked = Extension access revoked

# Filesystem service · guest filesystem request.
filesystem-unsupported-request = Unsupported filesystem request

# Search engine · MODES.
search-engine-modes-text = Text

# Search engine · MODES.
search-engine-modes-regular-expression = Regular expression

# Search engine · MODES.
search-engine-modes-hex-bytes = Hex bytes

# Search engine · ENCODINGS.
search-engine-encodings-try-common-encodings = Try common encodings

# Search engine · publish.
search-engine-publish-stopped = Stopped

# Search engine · publish.
search-engine-publish-first-10-000-matches = First 10,000 matches

# Search engine · publish.
search-engine-publish-complete = Complete

# Search engine · publish.
search-engine-publish-searching = Searching…

# Text search · MASK HELP.
text-search-mask-help-separate-masks-with-or = Separate masks with ; or , and quote names containing either. Use ↑ ↓ for history and Shift+Delete to remove an entry.

# Text search · EXCLUDE HELP.
text-search-exclude-help-use-masks-such-as-target-log-or = Use masks such as target;*.log or src/generated/**. Matching folders are skipped.

# Text search · CONTENT HELP.
text-search-content-help-leave-empty-to-search-by-name = Leave empty to search by name. Use ↑ ↓ for history and Shift+Delete to remove an entry.

# Lsp messages · handle lsp notice.
lsp-messages-handle-lsp-notice-the-document-changed-open-code-actions = The document changed. Open Code Actions again.

# Lsp messages · handle lsp notice.
lsp-messages-handle-lsp-notice-code-action = Code Action

# Lsp messages · handle lsp notice.
lsp-messages-handle-lsp-notice-could-not-update-imports = Could Not Update Imports

# Manifest · read extension.
manifest-read-extension-view = View

# Manifest · read extension.
manifest-read-extension-chat = Chat

# Manifest · read extension.
manifest-read-extension-tasks = Tasks

# Manifest · read extension.
manifest-read-extension-open-with = Open With

# File drag · render.
file-drag-render-move = Move

# File drag · render.
file-drag-render-copy = Copy

# File drag · finish file drop.
file-drag-finish-file-drop-could-not-transfer-files = Could Not Transfer Files

# Git client · call.
git-client-call-repository-scan-failed = Repository scan failed

# Git client · call.
git-client-call-repository-read-failed = Repository read failed

# Git client · call.
git-client-call-repository-operation-interrupted-outcome-unknown-refresh = Repository operation interrupted. Outcome unknown. Refresh before retrying

# Hex view · INTEGER WIDTHS.
hex-view-integer-widths-1-byte = 1 byte

# Hex view · INTEGER WIDTHS.
hex-view-integer-widths-2-bytes = 2 bytes

# Hex view · INTEGER WIDTHS.
hex-view-integer-widths-4-bytes = 4 bytes

# Hex view · INTEGER WIDTHS.
hex-view-integer-widths-8-bytes = 8 bytes

# Hover · hover popup.
hover-hover-popup-error = Error

# Hover · hover popup.
hover-hover-popup-warning = Warning

# Hover · hover popup.
hover-hover-popup-information = Information

# Hover · hover popup.
hover-hover-popup-hint = Hint

# Lsp · response result.
lsp-response-result-language-server-request-failed = Language server request failed

# Responses · handle message.
responses-handle-message-host-service-unavailable = Host service unavailable

# Responses · handle message.
responses-handle-message-extension-activation-failed = Extension activation failed

# Marketplace · render market detail.
marketplace-render-market-detail-pre-release = { " " } ·  Pre-release

# Media mpv · render.
media-mpv-render-play = Play

# Media mpv · render.
media-mpv-render-pause = Pause

# Media mpv · render.
media-mpv-render-loading-video = Loading video…

# Media mpv · render.
media-mpv-render-volume = Volume

# Media native · playback status.
media-native-playback-status-this-media-format-or-codec-is = This media format or codec is not supported by macOS

# Native language · external.
native-language-external-language-services-disabled = Language services disabled

# Operations · begin.
operations-begin-another-extension-operation-is-in-progress = Another extension operation is in progress

# Open vsx features · services.
open-vsx-features-services-invalid-native-declaration = Invalid native declaration

# Open vsx features · services.
open-vsx-features-services-extension-adapter = Extension adapter

# Open vsx features · services.
open-vsx-features-services-vs-code-browser = VS Code · Browser

# Open vsx features · words.
open-vsx-features-words-tree-sitter-grammars = Tree-sitter Grammars

# Open vsx features · bundled.
open-vsx-features-bundled-read-and-write = Read and write

# Open vsx features · features.
open-vsx-features-features-read-and-write = Read and write

# Open vsx features · bundled.
open-vsx-features-bundled-read-and-create = Read and create

# Open vsx features · features.
open-vsx-features-features-read-and-create = Read and create

# Open vsx features · bundled.
open-vsx-features-bundled-read-only = Read only

# Open vsx features · bundled.
open-vsx-features-bundled-videos = Videos

# Open vsx features · bundled.
open-vsx-features-bundled-additional-mpv-formats = Additional mpv formats

# Open vsx features · bundled.
open-vsx-features-bundled-virtual-panel = Virtual panel

# Open vsx features · features.
open-vsx-features-features-virtual-panels = Virtual Panels

# Open vsx features · features.
open-vsx-features-features-shell-prompts = Shell Prompts

# Open vsx features · features.
open-vsx-features-features-themes = Themes

# Open vsx features · features.
open-vsx-features-features-color-themes = Color Themes

# Open vsx features · features.
open-vsx-features-features-file-icon-themes = File Icon Themes

# Open vsx features · features.
open-vsx-features-features-product-icon-themes = Product Icon Themes

# Open vsx features · features.
open-vsx-features-features-extension-host = Extension Host

# Open vsx features · features.
open-vsx-features-features-source-control = Source control

# Open vsx features · features.
open-vsx-features-features-read-only-archive = Read-only archive

# Open vsx features · features.
open-vsx-features-features-compatibility = Compatibility

# Moves · status.
moves-status-cancelled-import-updates-incomplete = cancelled, import updates incomplete

# Moves · status.
moves-status-move-and-import-updates-incomplete = move and import updates incomplete

# Moves · status.
moves-status-move-incomplete = move incomplete

# Policy · report.
policy-report-no-approved-archives = no approved archives

# Policy · report.
policy-report-not-configured = not configured

# Policy · report.
policy-report-organization-registry = organization registry

# Policy · report.
policy-report-user-preference = user preference

# Policy · approval summary.
policy-approval-summary-no-extension-approval-list-is-configured = No extension approval list is configured. Workspace Trust still applies.

# Policy · approval summary.
policy-approval-summary-managed-by-your-organization-machine-rules = Managed by your organization. Machine rules override User settings.

# Policy · approval summary.
policy-approval-summary-no-machine-approval-list-using-extensions-allowed = No machine approval list. Using extensions.allowed in User settings.

# Policy · approval summary.
policy-approval-summary-allowed-extensions = Allowed Extensions

# Policy · approval summary.
policy-approval-summary-all-versions = all versions

# Policy · approval summary.
policy-approval-summary-stable-releases = stable releases

# Policy · approval summary.
policy-approval-summary-unmatched-extensions-are-blocked = Unmatched extensions are blocked.

# Quick actions · prepaint.
quick-actions-prepaint-code-actions = Code Actions

# System open · launch.
system-open-launch-invalid-folder-path = Invalid folder path

# System open · launch.
system-open-launch-finder-could-not-display-this-folder = Finder could not display this folder

# System open · menu actions.
system-open-menu-actions-open-in-new-tab = Open in New Tab

# System open · menu actions.
system-open-menu-actions-open-in-new-tab-in-opposite = Open in New Tab in Opposite Panel

# System open · menu actions.
system-open-menu-actions-launch-application = Launch Application

# System open · menu actions.
system-open-menu-actions-file-manager = File Manager

# System open · menu actions.
system-open-menu-actions-open-with-default-application = Open with Default Application

# System open · menu actions.
system-open-menu-actions-run-in-terminal = Run in Terminal

# System open · menu actions.
system-open-menu-actions-source-in-current-shell = Source in Current Shell

# Presets · schema.
presets-schema-shell-default = Shell default

# Presets · schema.
presets-schema-custom-template = Custom template

# Presets · schema.
presets-schema-inherit-the-shared-preset-or-use = Inherit the shared preset, or use existing custom templates and shell defaults.

# Presets · schema.
presets-schema-use-the-integration-s-own-prompt-even = Use the integration's own prompt, even when a shared preset is selected.

# Presets · schema.
presets-schema-use-the-matching-shell-prompt-templates = Use the matching Shell Prompt Templates entry, falling back to the shell default.

# Presets · schema.
presets-schema-shell-prompt-presets = Shell Prompt Presets

# Presets · schema.
presets-schema-choose-a-prompt-for-all-shells = Choose a prompt for all shells (*) or override individual shells. Automatic inherits the shared choice. For your own design, select Custom template and edit Shell Prompt Templates.

# Presets · schema.
presets-schema-all-shells = All shells

# Progress · label.
progress-label-running = Running

# Ui · close with marker.
ui-close-with-marker-close-tab = Close tab

# Ui · file suggestion.
ui-file-suggestion-add-highlighting = Add highlighting

# Ui · file suggestion.
ui-file-suggestion-add-pdf-support = Add PDF support

# Ui · file suggestion.
ui-file-suggestion-add-sqlite-support = Add SQLite support

# Ui · file suggestion.
ui-file-suggestion-hide-for-this-window = Hide for this window

# Workspace · load.
workspace-load-archives = Archives

# Workspace · load.
workspace-load-workspace-trust = Workspace Trust

# Workspace · reload settings file.
workspace-reload-settings-file-workspace-trust = Workspace Trust

# Node ui · node detail.
node-ui-node-detail-system = System

# Node ui · runtime row.
node-ui-runtime-row-system = System

# Node ui · runtime row.
node-ui-runtime-row-preferred = { " " }  ·   Preferred

# Node ui · runtime row.
node-ui-runtime-row-incompatible = { " " }  ·   Incompatible

# Reviews · review panel.
reviews-review-panel-resolved = Resolved

# Reviews · review panel.
reviews-review-panel-unresolved = Unresolved

# Timeline · title.
timeline-title-workspace = Workspace

# Timeline · title.
timeline-title-file = File

# Webview tabs · restore message.
webview-tabs-restore-message-the-extension = the extension

# Marketplace · market install controls.
marketplace-market-install-controls-manage = Manage

# Marketplace · market install controls.
marketplace-market-install-controls-find = Find

# Panel menu · confirm unmount.
panel-menu-confirm-unmount-windows-may-eject-the-entire-device = { " " }Windows may eject the entire device.

# System open · menu actions.
system-open-menu-actions-current-folder = Current Folder

# System open · menu actions.
system-open-menu-actions-folder = Folder

# Dialogs · render modal.
dialogs-render-modal-unknown-process = Unknown process

# Settings · icon theme controls.
settings-icon-theme-controls-built-in = Built-in

# Appearance · label. $name is the display name.
appearance-label-monospace = Monospace ({ $name })

# Appearance · preview highlighted theme. $error is the underlying error.
appearance-preview-highlighted-theme-cannot-preview-theme = Cannot preview theme: { $error }

# Custom editors · sync custom. $path is the affected path.
custom-editors-sync-custom-the-extension-stopped-with-unsaved-changes = The extension stopped with unsaved changes in { $path }. Reopen the file to recover any provider backup.

# Desktop update ui · poll desktop update. $log is the log file location.
desktop-update-ui-poll-desktop-update-dotdir-did-not-restart-into-the = DotDir did not restart into the expected version. See { $log } or download the installer from dotdir.dev.

# Desktop update ui · poll desktop update. $version is the version number.
desktop-update-ui-poll-desktop-update-dotdir-is-ready-restart-to-install = DotDir { $version } is ready. Restart to install the update.

# Desktop update ui · poll desktop update. $version is the version number.
desktop-update-ui-poll-desktop-update-dotdir-is-available = DotDir { $version } is available.

# Desktop update ui · poll desktop update. $version is the version number.
desktop-update-manual-install = DotDir { $version } is available. Local builds require manual installation.

# Dialogs · prompt file transfer. $verb is the action label. $count is the number of entries.
dialogs-prompt-file-transfer-items = { $verb } { $count } items

# Extension documents · poll callback. $id is the extension identifier.
extension-documents-poll-callback-open-an-external-link-in = Open an external link in { $id }?

# Extension documents · comparison bar. $title is the displayed title. $count is the number of entries.
extension-documents-comparison-bar-changes = { $title } · { $count } changes

# Extension host · apply inventory. $error is the underlying error.
extension-host-apply-inventory-cannot-load-archive-providers = Cannot load archive providers: { $error }

# Extension host · apply inventory. $error is the underlying error.
extension-host-apply-inventory-cannot-load-syntax-parsers = Cannot load syntax parsers: { $error }

# Extension host · install inventory. $path is the affected path.
extension-host-install-inventory-invalid-extension-manifest-in = Invalid extension manifest in { $path }

# Extension host · handle vscode. $error is the underlying error.
extension-host-handle-vscode-workspace-edit-rejected = Workspace edit rejected: { $error }

# Extension terminals · restore shells. $e is the underlying error.
extension-terminals-restore-shells-could-not-reopen-terminal = Could not reopen terminal: { $e }

# Extension terminals · pick shell. $path is the affected path.
extension-terminals-pick-shell-current-default = { $path } · current default

# File rules · group form. $number is the sequence number. $label is the display label.
file-rules-group-form-group = Group { $number } · { $label }

# Filesystem service · provider read. $limit is the maximum number of bytes.
filesystem-service-provider-read-file-exceeds-the-byte-read-limit = File exceeds the { $limit }-byte read limit

# Filesystem service · read local. $limit is the maximum number of bytes.
filesystem-service-read-local-file-exceeds-the-byte-read-limit = File exceeds the { $limit }-byte read limit

# Filesystem service · write file. $MAX_TEXT_LIMIT is the write limit in bytes.
filesystem-service-write-file-file-write-exceeds-bytes = File write exceeds { $MAX_TEXT_LIMIT } bytes

# Git diff · title. $name is the display name.
git-diff-title-changes = { $name } · Changes

# Git diff · title. $name is the display name.
git-diff-title-staged = { $name } · Staged

# Git diff · title. $short is the abbreviated commit hash.
git-diff-title-history = History · { $short }

# Language setup · enable language server. $name is the display name.
language-setup-enable-language-server-unavailable-in-restricted-mode = { $name } unavailable in Restricted Mode

# Language setup · enable language server. $name is the display name.
language-setup-enable-language-server-requires-workspace-trust = { $name } requires workspace trust

# Missing paths · watch prompt. $path is the affected path.
missing-paths-watch-prompt-source-changed-or-no-longer-exists = Source changed or no longer exists: { $path }

# Named folders · save alias. $name is the display name. $value is the displayed value.
named-folders-save-alias-saved = Saved @{ $name }  { $value }

# Node ui · run node job. $path is the affected path.
node-ui-run-node-job-node-js-is-available-at = Node.js is available at { $path }

# Node ui · remove node. $version is the version number.
node-ui-remove-node-removed-node-js = Removed Node.js { $version }

# Node ui · runtime row. $assigned is the number of assigned extensions. $status is the current status text.
node-ui-runtime-row-assigned = { $assigned } assigned  ·  { $status }

# Node ui · render node dialog. $name is the display name. $version is the version number.
node-ui-render-node-dialog-requires-node-js = { $name } requires Node.js { $version }

# Node ui · render node dialog. $version is the version number.
node-ui-render-node-dialog-selected-node-js = Selected Node.js { $version }

# Node ui · render node dialog. $version is the version number.
node-ui-render-node-dialog-version = Version   { $version }   ▾

# Notebooks · book modal. $n is the displayed number. $language is the cell language.
notebooks-book-modal-edit = { $n } · { $language } · Edit

# Notebooks · book modal. $n is the displayed number.
notebooks-book-modal-cancel-cell = Cancel cell { $n }

# Notebooks · book modal. $n is the displayed number.
notebooks-book-modal-run-cell = Run cell { $n }

# Notebooks · book modal. $n is the displayed number.
notebooks-book-modal-open-rendered-output-for-cell = Open rendered output for cell { $n }

# Opening · request system open. $shown is the displayed filename.
opening-request-system-open-open-with-the-system = Open “{ $shown }” with the system?

# Opening · launch system. $e is the underlying error.
opening-launch-system-could-not-open-item = Could not open item: { $e }

# Opening · open file into. $name is the display name.
opening-open-file-into-opening = Opening { $name }…

# Project settings · native language command. $name is the display name.
project-settings-native-language-command-restart-requested = { $name } restart requested

# Project settings · native language command. $name is the display name. $pid is the process identifier. $status is the current status text. $count is the number of entries. $detail is additional status text.
project-settings-native-language-command-open = { $name } #{ $pid } · { $status } · { $count } open · { $detail }

# Recovery · restore drafts. $count is the number of entries.
recovery-restore-drafts-unsaved-drafts-restored = Unsaved drafts restored: { $count }

# Reference panels · store collection. $e is the underlying error.
collection-save-failed = Could not save collection. References remain in the temporary panel. { $e }

# Reference panels · forget collection. $name is the display name.
reference-panels-forget-collection-enter-to-remove-the = Enter “{ $name }” to remove the saved list. Open panels keep their references. Original files are unchanged.

# References · title. $query is the search term.
references-title-search = Search · { $query }

# References · title. $name is the display name.
references-title-references-detail = References · { $name }

# References · show references. $column is the cursor column.
references-show-references-column = Column { $column }

# Repository menu · render repository menu. $branch is the local branch. $remote is the Git remote. $target is the target of this operation.
repository-menu-render-repository-menu-push-to = Push { $branch } to { $remote }/{ $target }?

# Repository menu · render repository menu. $index is the stash index. $label is the display label.
repository-menu-render-repository-menu-permanently-drop-stash = Permanently drop stash #{ $index } ({ $label })?

# Run · run. $count is the number of entries. $path is the affected path.
run-run-item-s-selected-in = { $count } item(s) selected in { $path }

# Run · run. $count is the number of entries.
run-run-paths-copied = { $count } paths copied

# File ops · run file operation. $count is the number of entries. $path is the affected path.
file-ops-run-file-operation-item-s-from = { $count } item(s) from { $path }

# File ops · run file operation. $description is the selected items.
file-ops-run-file-operation-selected-entries-will-be-permanently-removed = { $description }
    Selected entries will be permanently removed from the archive.

# File ops · run file operation. $description is the selected items.
file-ops-run-file-operation-selected-entries-and-their-contents-will = { $description }
    Selected entries and their contents will be deleted from the server.

# File ops · run file operation. $target is the target of this operation.
file-ops-run-file-operation-permanently-delete-this-bypasses-the = Permanently delete { $target }? This bypasses the Trash. Selected folders and their contents will be removed.

# Search engine · publish. $state is the current search state. $checked is the number of items examined. $skipped is the number of skipped entries.
search-engine-publish-checked-skipped = { $state } · { $checked } checked · { $skipped } skipped

# Search engine · item. $path is the affected path.
search-engine-item-nested-archive-limit = { $path } · nested archive limit

# Settings page · render settings page. $source is the origin shown to the user.
settings-page-render-settings-page-default-from = Default from { $source }

# Settings page · render settings page. $mode is the current mode.
settings-page-render-settings-page-locked-by-organization-policy-detail = Locked by organization policy ({ $mode })

# Settings page · render settings page. $remaining is the number still hidden.
settings-page-render-settings-page-show-more-remaining = Show more ({ $remaining } remaining)

# Source control · render source control. $path is the affected path.
source-control-render-source-control-move-to-trash-detail = Move { $path } to Trash?

# Source control · render source control. $path is the affected path.
source-control-render-source-control-discard-unstaged-changes-to-this = Discard unstaged changes to { $path }? This restores the index version and cannot be undone.

# Source control · render source history. $error is the underlying error.
source-control-render-source-history-could-not-load-history = Could not load history. { $error }

# Source control · source row. $tooltip is the original tooltip.
source-control-source-row-git-actions-use-the-saved-file = { $tooltip }
    Git actions use the saved file.

# Source control provider · run external source control. $error is the underlying error.
vcs-provider-refresh-failed = Could not refresh changes. { $error }

# Source control provider · run external source control. $revision is the revision number.
source-control-provider-run-external-source-control-revision-r = Revision r{ $revision }

# Source control provider · render external source control. $name is the display name.
source-control-provider-render-external-source-control-source-control = Source Control · { $name }

# Source control provider · render external source control. $path is the affected path.
vcs-provider-revert-confirm = Revert changes to { $path }? Local edits to this path can be lost.

# Source control provider · render external source control. $shortcut is the keyboard shortcut.
vcs-provider-commit-all = Commit all versioned changes · { $shortcut }

# Symbol commands · commit. $path is the affected path.
symbol-commands-commit-could-not-edit = Could not edit { $path }

# Symbol commands · request symbol. $count is the number of entries.
symbol-commands-request-symbol-renamed-symbol-in-file-s = Renamed symbol in { $count } file(s)

# Symbol commands · open symbol target. $path is the affected path.
symbol-commands-open-symbol-target-cannot-open = Cannot open { $path }

# Vscode theme · discover. $path is the affected path.
vscode-theme-discover-cannot-open = Cannot open { $path }

# Vscode theme · theme path. $path is the affected path.
vscode-theme-theme-path-cannot-open = Cannot open { $path }

# Symbol commands · show symbol locations. $kind is the item type.
symbol-commands-show-symbol-locations-no-found = No { $kind } found

# Symbol commands · show symbol locations. $kind is the item type.
symbol-commands-show-symbol-locations-filter = Filter { $kind }

# Plan · label. $first is the first item in the range. $last is the last edit number.
plan-label-edits = edits { $first }–{ $last }

# Plan · label. $first is the first item in the range. $label is the display label.
plan-label-edit = edit { $first } ({ $label })

# Plan · text. $path is the affected path.
plan-text-does-not-exist = { $path } does not exist

# Plan · prepare. $number is the sequence number.
plan-prepare-non-local-target-at-step = Non-local target at step { $number }

# Plan · prepare. $number is the sequence number.
plan-prepare-step-failed-preflight-no-changes-applied = Step { $number } failed preflight. No changes applied

# Plan · text. $label is the display label. $buffers is the affected editor count.
plan-text-in-editor-s = { $label } in { $buffers } editor(s)

# Plan · failure. $message is the original message. $e is the underlying error.
plan-failure-rollback-skipped = { $message } (rollback skipped: { $e })

# Text search · begin search. $query is the search term.
text-search-begin-search-replace = Replace · { $query }

# Text search · replacement preview. $path is the affected path. $lineNumber is the line in the document.
text-search-replacement-preview-line = { $path } · line { $lineNumber }

# Text search · replacement preview. $n is the displayed number.
text-search-replacement-preview-apply-replacements-closed-files-will-be = Apply { $n } replacements? Closed files will be saved.

# Text search · apply replacements. $e is the underlying error.
text-search-apply-replacements-replacement-failed-refresh-the-results = Replacement failed. { $e }. Refresh the results before retrying.

# Tick · process messages. $name is the display name. $version is the version number.
tick-process-messages-file-icons = File icons: { $name } { $version }

# Tick · process messages. $error is the underlying error.
tick-process-messages-icon-theme = Icon theme: { $error }

# Workspace · load appearance. $error is the underlying error.
workspace-load-appearance-icon-theme = Icon theme: { $error }

# Tick · process messages. $name is the display name.
tick-process-messages-color-theme = Color theme: { $name }

# Tick · process messages. $error is the underlying error.
tick-process-messages-color-theme-error = Color theme: { $error }

# Workspace · load appearance. $error is the underlying error.
workspace-load-appearance-color-theme = Color theme: { $error }

# Tick · tick. $message is the original message.
tick-tick-retrying-window-recovery-checkpoint = Retrying window recovery checkpoint: { $message }

# Tick · tick. $error is the underlying error.
tick-tick-window-recovery-unavailable = Window recovery unavailable: { $error }

# Tick · tick. $name is the display name.
tick-tick-failed = { $name } Failed

# Saved · handle saved message. $path is the affected path.
saved-handle-saved-message-saved = Saved { $path }

# Saved · handle hex saved message. $path is the affected path.
saved-handle-hex-saved-message-saved = Saved { $path }

# Timeline · title. $scope is the affected scope. $name is the display name.
timeline-title-history = { $scope } History · { $name }

# Timeline · render. $name is the display name.
timeline-render-loading = Loading { $name }…

# Timeline · render. $label is the display label.
timeline-render-load-more = Load more · { $label }

# Update ui · poll updates. $count is the number of entries.
update-ui-poll-updates-updates-available = { $count } updates available

# Update ui · poll updates. $count is the number of entries. $error is the underlying error.
update-ui-poll-updates-checks-failed = { " " }· { $count } checks failed. { $error }

# Update ui · poll updates. $id is the extension identifier. $e is the underlying error.
update-ui-poll-updates-kept = Kept { $id }. { $e }

# Update ui · poll updates. $id is the extension identifier.
update-ui-poll-updates-kept-automatic-updates-are-off = Kept { $id }. Automatic updates are off.

# Update ui · poll updates. $id is the extension identifier.
update-ui-poll-updates-kept-a-different-node-js-version = Kept { $id }. A different Node.js version is required.

# Update ui · poll updates. $id is the extension identifier.
update-ui-poll-updates-requires-node-js-approval = { $id } requires Node.js approval

# Update ui · poll updates. $id is the extension identifier. $version is the version number.
update-ui-poll-updates-preparing = Preparing { $id } { $version }…

# Update ui · poll updates. $id is the extension identifier. $version is the version number.
update-ui-poll-updates-installed = Installed { $id } { $version }

# Update ui · poll updates. $id is the extension identifier. $e is the underlying error.
update-ui-poll-updates-could-not-update = Could not update { $id }. { $e }

# Update ui · answer runtime update. $id is the extension identifier. $version is the version number.
update-ui-answer-runtime-update-kept = Kept { $id } { $version }

# Update ui · update prompt. $range is the requested version range.
update-ui-update-prompt-matching = { " " }matching { $range }

# Update ui · update prompt. $name is the display name. $old is the previous version or provider. $new is the requested version. $requirement is the required runtime constraint.
update-ui-update-prompt-updating-from-to-requires-node-js-22-15 = Updating { $name } from { $old } to { $new } requires Node.js 22.15 or newer{ $requirement }. Download a compatible runtime into DotDir?

# Update ui · update settings controls. $hours is the current interval in hours.
update-ui-update-settings-controls-check-interval-in-hours = Check interval in hours ({ $hours })

# Webview tabs · restore message. $name is the display name. $provider is the required extension.
webview-tabs-restore-message-could-not-restore-check-that = Could not restore { $name }. Check that { $provider } is enabled and available in this workspace.

# Webview tabs · restore message. $name is the display name.
webview-tabs-restore-message-restoring = Restoring { $name }…

# Window lifecycle · request close tab. $name is the display name.
window-lifecycle-request-close-tab-discard-changes-to = Discard changes to { $name }?

# Window lifecycle · open new window. $error is the underlying error.
window-lifecycle-open-new-window-could-not-open-a-window = Could not open a window: { $error }

# Workspace trust · render workspace trust. $source is the origin shown to the user.
workspace-trust-render-workspace-trust-trust-is-inherited-from = Trust is inherited from { $source }

# Workspace trust · render workspace trust. $scope is the affected scope.
workspace-trust-render-workspace-trust-applies-to-and-its-subfolders-a = Applies to { $scope } and its subfolders. A definition can point to another project. Its extensions and project tools may run without another prompt. New grants leave this option off.

# Workspace trust · render workspace trust. $key is the relevant configuration key.
workspace-trust-render-workspace-trust-workspace-values-ignored-for = Workspace values ignored for { $key }

# Workspace trust · render workspace trust. $name is the display name.
workspace-trust-render-workspace-trust-added-from-removing-this-grant = Added from { $name }. Removing this grant also turns off automatic trust there.

# Desktop update · check at. $first is the first item in the range.
desktop-update-check-at-mirror-failed-github-fallback = Mirror failed ({ $first }), GitHub fallback failed

# Display name · launch risk. $extension is the actual file extension.
display-name-launch-risk-its-real-file-type-is = Its real file type is .{ $extension }, which the system runs as a program, script, installer or link.

# Host · optional packages. $id is the extension identifier.
host-optional-packages-is-unavailable-in-this-workspace = { $id } is unavailable in this workspace

# Host · start. $ranges is the requested version ranges.
host-start-no-installed-node-js-matches-22-15-and = No installed Node.js matches >=22.15 and { $ranges }. Open Manage Node.js Runtimes.

# Host · select extension. $id is the extension identifier.
host-select-extension-extension-is-unavailable-in-this-workspace = Extension { $id } is unavailable in this workspace

# Host · run. $name is the display name.
host-run-running = Running { $name }

# Host · start. $runtime is the selected runtime.
host-start-starting-the-vs-code-host-with = Starting the VS Code host with { $runtime }

# Manifest · discover inventory. $error is the underlying error.
manifest-discover-inventory-invalid-command-declarations = Invalid command declarations: { $error }

# Manifest · discover inventory. $old is the previous version or provider. $ext is the filename extension. $id is the extension identifier.
manifest-discover-inventory-viewer-for-overridden-by = { $old }: viewer for { $ext } overridden by { $id }

# Manifest · read extension. $label is the display label.
manifest-read-extension-chat-with = Chat with { $label }…

# Manifest · read extension. $label is the display label.
manifest-read-extension-inspect-definitions = Inspect { $label } Definitions…

# Manifest · read extension. $kind is the item type.
manifest-read-extension-run-task = Run { $kind } Task…

# Manifest · restricted description. $id is the extension identifier.
manifest-restricted-description-requires-which-is-disabled-in = Requires { $id }, which is disabled in Restricted Mode.

# Extension install · install dependencies. $id is the extension identifier. $dependency is the required extension.
extension-install-install-dependencies-requires = { $id } requires { $dependency }

# Extension install · ensure dependency. $name is the display name.
extension-install-ensure-dependency-no-compatible-release-for = No compatible release for { $name }

# Extension inventory · approved with stage. $id is the extension identifier.
extension-inventory-approved-with-stage-is-blocked-by-extension-policy = { $id } is blocked by extension policy

# Extension inventory · approved with stage. $id is the extension identifier. $reason is the explanation from the dependency check.
extension-inventory-approved-with-stage-requires = { $id } requires { $reason }

# File drag · start file drag. $count is the number of entries.
file-drag-start-file-drag-items = { $count } items

# File drag · collection drag. $count is the number of entries.
file-drag-collection-drag-items = { $count } items

# Folder sizes · update. $path is the affected path.
folder-sizes-update-scan = Scan { $path }

# Folder sizes · scan local. $path is the affected path.
folder-sizes-scan-local-read = Read { $path }

# Git client · call. $context is the operation that timed out. $seconds is the duration in seconds.
git-client-call-s-limit = { $context } ({ $seconds }s limit)

# Hex file · save. $rollback is the rollback error.
hex-file-save-save-failed-and-could-not-restore = Save failed and could not restore the affected bytes: { $rollback }

# Hex view · render byte inspector. $hex is the hexadecimal representation. $value is the displayed value.
hex-view-render-byte-inspector-byte-0x-dec = Byte 0x{ $hex } · { $value } dec

# Hex view · render byte inspector. $hex is the hexadecimal representation. $value is the displayed value.
hex-view-render-byte-inspector-0x-dec = 0x{ $hex } · { $value } dec

# Hex view · render. $count is the number of entries.
hex-view-render-modified-bytes-f2-to-save = { $count } modified bytes · F2 to save

# Icon theme · confined file. $path is the affected path.
icon-theme-confined-file-missing-theme-asset = Missing theme asset: { $path }

# Keystrokes · render presentation keystroke. $label is the display label.
keystrokes-render-presentation-keystroke-keystroke = Keystroke { $label }

# Lsp · status. $name is the display name.
lsp-status-starting = Starting { $name }…

# Lsp · status. $name is the display name.
lsp-status-1-diagnostic = { $name } · 1 diagnostic

# Lsp · status. $name is the display name. $count is the number of entries.
lsp-status-diagnostics = { $name } · { $count } diagnostics

# External projection · project with metadata. $e is the underlying error.
external-projection-project-with-metadata-native-projection-failed = Native projection failed: { $e }

# Projection · map diagnostics. $error is the underlying error.
projection-map-diagnostics-virtual-document = Virtual document: { $error }

# Responses · handle message. $method is the unsupported request name.
responses-handle-message-dotdir-does-not-support = DotDir does not support { $method }

# Responses · handle message. $error is the underlying error.
responses-handle-message-could-not-prepare-import-updates = Could not prepare import updates: { $error }

# Marketplace · extension marketplace. $requester is the requesting extension. $version is the version number. $id is the extension identifier.
marketplace-extension-marketplace-requested-version-of-installing-it = { $requester } requested version { $version } of { $id }. Installing it can also install dependencies and allow extension code to run with your permissions.

# Marketplace · extension marketplace. $id is the extension identifier.
marketplace-extension-marketplace-install-detail = Install { $id }?

# Marketplace · confirm extension uninstall. $id is the extension identifier. $list is the affected extensions.
marketplace-uninstall-dependents = These installed extensions require { $id } and may stop working:

    { $list }

# Marketplace · confirm extension uninstall. $count is the number of entries.
marketplace-confirm-extension-uninstall-and-more = { "" }
    …and { $count } more

# Marketplace · confirm extension uninstall. $id is the extension identifier.
marketplace-confirm-extension-uninstall-uninstall-detail = Uninstall { $id }?

# Marketplace · runtime install hint. $source is the origin shown to the user.
marketplace-runtime-download-hint = Install with runtime reuses installed tools. If needed, it downloads the signed VS Code adapter from the marketplace and Node.js from { $source }.

# Marketplace · handle marketplace. $id is the extension identifier.
marketplace-handle-marketplace-uninstalled = Uninstalled { $id }

# Marketplace · handle marketplace. $id is the extension identifier. $version is the version number.
marketplace-handle-marketplace-installed = Installed { $id } { $version }

# Marketplace · handle marketplace. $message is the original message.
marketplace-handle-marketplace-extension-install = Extension install: { $message }

# Marketplace · handle marketplace. $message is the original message.
marketplace-handle-marketplace-extension-package-install = Extension package install: { $message }

# Marketplace · render marketplace. $count is the number of entries.
marketplace-render-marketplace-results = { $count } results

# Extensions filter showing available updates. $count is the number of installed extensions with an update.
marketplace-render-marketplace-updates-available = Updates ({ $count })

# Marketplace · render market detail. $target is the target of this operation.
marketplace-render-market-detail-platform = Platform  { $target }

# Marketplace · render market detail. $version is the version number.
marketplace-render-market-detail-installed-version = Installed version  { $version }

# Marketplace · market install controls. $reason is the explanation from the dependency check.
marketplace-market-install-controls-installed-extension-blocked = Installed extension blocked. { $reason }

# Marketplace · market install controls. $version is the version number.
marketplace-market-install-controls-update-to = Update to { $version }

# Marketplace · market install controls. $version is the version number.
marketplace-market-install-controls-installed = Installed { $version }

# Media · load gallery. $e is the underlying error.
media-load-gallery-cannot-read-gallery = Cannot read gallery: { $e }

# Media · set native. $e is the underlying error.
media-set-native-cannot-play-this-video = Cannot play this video: { $e }

# Mounts · run. $name is the display name.
mounts-run-starting = Starting { $name }

# Native language · run. $name is the display name.
native-language-run-cannot-run = Cannot run { $name }

# Native package · verify with id. $target is the target of this operation.
native-package-verify-with-id-no-provider-binary-for = No provider binary for { $target }

# Native package · from packages. $id is the extension identifier. $name is the display name. $other is the existing provider.
native-package-from-packages-already-registered-by = { $id }: { $name } already registered by { $other }

# Node runtime · matches. $s is the supplied version range.
node-runtime-matches-invalid-engines-node-range = Invalid engines.node range { $s }

# Node runtime · choose. $s is the supplied version range.
node-runtime-choose-invalid-engines-node-range = Invalid engines.node range { $s }

# Node runtime · choose. $ranges is the requested version ranges.
node-runtime-choose-conflicting-node-js-requirements-dotdir-needs-22-15 = Conflicting Node.js requirements. DotDir needs >=22.15 and the extension group requires { $ranges }

# Node runtime · resolve. $ranges is the requested version ranges.
node-runtime-resolve-no-installed-node-js-matches-22-15-and = No installed Node.js matches >=22.15 and { $ranges }. Open Manage Node.js Runtimes.

# Open vsx features · features. $target is the target of this operation.
open-vsx-features-features-dotdir-advertises-within-the-requested = DotDir advertises { $target }, within the requested range. Individual APIs may vary.

# Open vsx features · features. $target is the target of this operation.
open-vsx-features-features-version-mismatch-dotdir-advertises-this = Version mismatch. DotDir advertises { $target }. This extension may use unavailable APIs.

# Open vsx features · features. $target is the target of this operation.
open-vsx-features-features-could-not-interpret-this-requirement-dotdir = Could not interpret this requirement. DotDir advertises { $target }.

# Operations · remove quarantine. $path is the affected path.
operations-remove-quarantine-removing-quarantine-from = Removing quarantine from { $path }

# Operations · create entry. $path is the affected path.
operations-create-entry-creating = Creating { $path }

# Operations · transfer. $path is the affected path.
operations-transfer-creating = Creating { $path }

# Operations · update progress. $done is the completed file count. $total is the total number of files.
operations-update-progress-files = { $done } / { $total } files

# Moves · status. $path is the affected path. $reason is the explanation from the dependency check.
moves-status-moved = Moved { $path } • { $reason }

# Moves · prepare. $path is the affected path.
moves-prepare-move-source-changed = Move source changed: { $path }

# Panel menu · confirm unmount. $name is the display name. $warning is the optional platform warning.
panel-menu-confirm-unmount-unmount-close-files-on-this = Unmount { $name }? Close files on this drive first. No files will be deleted.{ $warning }

# Panel menu · confirm unmount. $name is the display name. $e is the underlying error.
panel-menu-confirm-unmount-could-not-unmount = Could not unmount { $name }: { $e }

# Panels · panel item. $kind is the item type. $bytes is the file size in bytes. $modified is the last modification time. $mode is the current mode.
panels-panel-item-bytes-mode = { $kind }; { $bytes } bytes; { $modified }; mode { $mode }

# Policy · report. $count is the number of entries.
policy-report-approved-archives = { $count } approved archives

# Policy · report. $summary is the approval list summary. $local is the local installation policy. $catalogs is the marketplace access policy. $pins is the archive verification policy. $updates is the extension update policy. $node is the runtime download policy. $desktop is the application update policy. $source is the origin shown to the user. $status is the current status text. $age is seconds since the last check.
policy-report-local-vsix-installation-marketplaces-package-integrity = { $summary }

    Local VSIX installation: { $local }
    Marketplaces: { $catalogs }
    Package integrity: { $pins }
    Extension updates: { $updates }
    Node.js downloads: { $node }
    Application updates: { $desktop }
    Machine source: { $source }
    Last machine check { $status }, { $age }s ago. Rechecked every 15 seconds. Reopen to refresh.

# Policy · approval summary. $source is the origin shown to the user.
policy-approval-summary-extensions-are-blocked-because-the-approval = { $source }

    Extensions are blocked because the approval list could not be read. Check permissions and JSON syntax at the source.

# Policy · verify digest. $key is the relevant configuration key.
policy-verify-digest-no-administrator-approved-sha-256-for = No administrator-approved SHA-256 for { $key }

# Remote connections · secret label. $field is the form field label.
remote-connections-secret-label-new-optional = New { $field } (optional)

# Remote connections · render remote connections. $name is the display name.
remote-connections-render-remote-connections-provider-unavailable = { $name } · Provider unavailable

# State db · connection. $path is the affected path.
state-db-connection-opening = Opening { $path }

# System open · menu actions. $folder is the selected folder. $manager is the system file manager.
system-open-menu-actions-open-in = Open { $folder } in { $manager }

# Progress · label. $n is the displayed number.
progress-label-running-n = Running · { $n }%

# Progress · label. $n is the displayed number.
progress-label-error = Error · { $n }%

# Progress · label. $n is the displayed number.
progress-label-warning = Warning · { $n }%

# Textmate · from packages. $err is the underlying error.
textmate-from-packages-cannot-load-fallback-grammars = Cannot load fallback grammars: { $err }

# Ui · file suggestion. $first is the first item in the range. $rest is the remainder of the name.
ui-file-suggestion-add-support = Add { $first }{ $rest } support

# Ui · file suggestion. $id is the extension identifier.
ui-file-suggestion-review-in-extensions-right-click-for-alternatives = Review { $id } in Extensions. Right-click for alternatives and dismissal.

# Ui · file suggestion. $package is the package identifier.
ui-file-suggestion-view = View { $package }

# Ui · file suggestion. $id is the extension identifier.
ui-file-suggestion-don-t-suggest-again = Don’t suggest { $id } again

# Dialogs · render modal. $name is the display name.
dialogs-render-modal-group = { $name } Group

# Dialogs · render modal. $name is the display name. $pid is the process identifier. $path is the affected path.
dialogs-render-modal-pid-unsaved-work-in-this-process = { $name }
    PID { $pid }

    Unsaved work in this process may be lost. DotDir will retry the operation on { $path } after the process exits.

# Dialogs · render modal. $suffixes is the supported filename extensions.
dialogs-render-modal-archive-extension = Archive extension · { $suffixes }

# Dialogs · render modal. $name is the display name. $patterns is the number of file patterns.
dialogs-render-modal-file-patterns = { $name } · { $patterns } file patterns

# Settings · native settings. $source is the origin shown to the user.
settings-native-settings-distribution-source = Distribution source  { $source }

# Settings · icon theme controls. $name is the display name.
settings-icon-theme-controls-file-icons = File icons: { $name }

# Terminal panel · render terminal. $title is the displayed title. $code is the process exit code.
terminal-panel-render-terminal-exited-with-code = { $title } — Exited with code { $code }

# Updates · runtime ranges. $d is the missing dependency.
updates-runtime-ranges-missing-dependency = Missing dependency { $d }

# Viewer presentation · render. $title is the displayed title.
viewer-presentation-render-viewer-presentation = Viewer presentation, { $title }

# Virtual panel · render listing. $count is the number of entries. $detail is additional status text.
virtual-panel-render-listing-items = { $count } items  ·  { $detail }

# Virtual panel · render listing. $count is the number of entries. $marked is the number of marked entries.
virtual-panel-render-listing-items-marked = { $count } items · { $marked } marked

# Virtual panel · render listing. $marked is the number of marked entries. $detail is additional status text.
virtual-panel-render-listing-marked = { $marked } marked · { $detail }

# Vscode theme · read json. $path is the affected path.
vscode-theme-read-json-cannot-read = Cannot read { $path }

# Vscode theme · read json. $path is the affected path.
vscode-theme-read-json-invalid-json-theme-data-in = Invalid JSON theme data in { $path }

# Settings help for REPLACEMENT HELP. Preserve literal examples and placeholders.
replace-help = { "Leave empty to delete matches. Regex supports $1, ${name}, $$ and \\n. Archives, BOM and non-UTF-8 disk matches are read-only." }

# Settings help for builtin. Preserve literal examples and placeholders.
prompt-help = { "Customize the command line and terminal transcript. Leave blank for the shell extension default. `*` applies to all shells unless overridden. Try `{time:%H:%M}`, `{date}`, `{vcs}`, `{if:error}exit {exit}{end}` or `{duration}`. Use `{user}`, `{host}`, `{shell}`, `{path}`, `{shortPath}` (home as ~), or `{folder}`. Set colors with `{fg:cyan}`, `{bg:#234567}` and `{reset}`. A space follows automatically. Example: `{fg:green}{user}@{host}{reset} {fg:cyan}{folder}>`" }

# Settings help for builtin. Preserve literal examples and placeholders.
file-groups-help = { "Ordered file groups and selection presets. First matching top or bottom group wins. Use preset for selection only. Example: [{\"name\":\"Sources\",\"masks\":\"*.rs;*.ts\",\"position\":\"top\"}]" }

# Confirm closing a window. $count is the number of terminals with work.
terminal-close-work = { $count ->
        [one] 1 terminal has
       *[other] { $count } terminals have
    } running or pending work. Closing may interrupt it. Commands will not resume after restart. Continue?

# Name search summary. $count selects the plural and $shown includes grouping separators.
search-items-total = { $shown } { $count ->
        [one] item
       *[other] items
    }

# Content search summary. $count and $files select plurals. $shown and $fileTotal are their grouped values.
search-results-total = { $shown } { $count ->
        [one] result
       *[other] results
    } in { $fileTotal } { $files ->
        [one] file
       *[other] files
    }

# Button to remove a diff hunk from the index.
git-hunk-unstage = Unstage hunk

# Button to stage a diff hunk.
git-hunk-stage = Stage hunk

# Workspace edit rollback. $label identifies the failed step, $error describes it, $restored counts restored files, $remaining lists earlier effects.
edit-plan-failed = Failed at { $label }: { $error }. Restored { $restored } file(s). Prior effects remaining: { $remaining }

# No earlier edits remain after rollback.
edit-plan-no-effects = none

# Marketplace name for dotdirfm.astro before installation.
listing-astro-name = Astro for .dir

# Marketplace description for dotdirfm.astro before installation.
listing-astro-description = Astro syntax highlighting and native TypeScript navigation, completion and diagnostics. No Node.js required.

# Marketplace name for dotdirfm.dmg before installation.
listing-dmg-name = DMG Images

# Marketplace description for dotdirfm.dmg before installation.
listing-dmg-description = Browse Apple disk images as read-only folders using 7-Zip.

# Marketplace name for dotdirfm.font before installation.
listing-font-name = Font Viewer

# Marketplace description for dotdirfm.font before installation.
listing-font-description = Open ttf, otf, ttc, otc, woff, woff2 files in the Font Viewer with F3.

# Marketplace description for dotdirfm.git before installation.
listing-git-description = Show repository status, inspect changes and manage commits.

# Marketplace name for dotdirfm.iso before installation.
listing-iso-name = ISO Images

# Marketplace description for dotdirfm.iso before installation.
listing-iso-description = Browse ISO 9660 images as read-only folders.

# Marketplace name for dotdirfm.json-language before installation.
listing-json-language-name = JSON Language Service

# Marketplace description for dotdirfm.json-language before installation.
listing-json-language-description = Validate JSON, JSONC and JSON Lines against schemas and provide completions and hover information.

# Marketplace name for dotdirfm.json before installation.
listing-json-name = JSON and JSON5

# Marketplace description for dotdirfm.json before installation.
listing-json-description = JSON5 completion, hover, diagnostics, outline and semantic tokens, plus JSON and JSONC schema support from JSON Language Service.

# Marketplace name for dotdirfm.material-icons before installation.
listing-material-icons-name = Material Icons for DotDir

# Marketplace description for dotdirfm.material-icons before installation.
listing-material-icons-description = Unofficial Material Icon Theme port with framework packs, custom colors and file associations.

# Marketplace name for dotdirfm.npm before installation.
listing-npm-name = npm Dependency Manager

# Marketplace description for dotdirfm.npm before installation.
listing-npm-description = Complete package.json and pnpm catalog versions, compare installed and locked dependencies, and review security fixes for npm and pnpm.

# Marketplace name for dotdirfm.pdf before installation.
listing-pdf-name = PDF Viewer

# Marketplace description for dotdirfm.pdf before installation.
listing-pdf-description = Open pdf files in the PDF Viewer with F3.

# Marketplace name for dotdirfm.processes before installation.
listing-processes-name = Processes

# Marketplace description for dotdirfm.processes before installation.
listing-processes-description = Inspect running processes, CPU and memory usage, and terminate selected processes.

# Marketplace name for dotdirfm.remote before installation.
listing-remote-name = Remote Connections

# Marketplace description for dotdirfm.remote before installation.
listing-remote-description = Browse, edit and transfer files over FTP, FTPS, WebDAV, SMB and S3.

# Marketplace name for dotdirfm.rust before installation.
listing-rust-name = Rust for .dir

# Marketplace description for dotdirfm.rust before installation.
listing-rust-description = Rust navigation, diagnostics, completion and semantic highlighting with the installed rust-analyzer. Native syntax highlighting comes from Tree-sitter Languages.

# Marketplace name for dotdirfm.sevenz before installation.
listing-sevenz-name = 7-Zip Archives

# Marketplace description for dotdirfm.sevenz before installation.
listing-sevenz-description = Browse, create and edit 7-Zip archives as folders.

# Marketplace name for dotdirfm.sqlite before installation.
listing-sqlite-name = SQLite Browser

# Marketplace description for dotdirfm.sqlite before installation.
listing-sqlite-description = Open db, db3, sqlite, sqlite3 files in the SQLite Browser with F3.

# Marketplace name for dotdirfm.svelte before installation.
listing-svelte-name = Svelte for .dir

# Marketplace description for dotdirfm.svelte before installation.
listing-svelte-description = Navigate Svelte scripts, runes, components and template expressions with native TypeScript. No Node.js required.

# Marketplace name for dotdirfm.svn before installation.
listing-svn-name = Subversion for DotDir

# Marketplace description for dotdirfm.svn before installation.
listing-svn-description = Subversion working copy status, diffs, history, update and commit in DotDir. Requires the svn command-line client.

# Marketplace name for dotdirfm.tar before installation.
listing-tar-name = TAR Archives

# Marketplace description for dotdirfm.tar before installation.
listing-tar-description = Browse TAR archives, including compressed archives.

# Marketplace name for dotdirfm.textmate before installation.
listing-textmate-name = TextMate Languages

# Marketplace description for dotdirfm.textmate before installation.
listing-textmate-description = Syntax highlighting for over 250 languages, including XML, C#, SQL, Ruby and JSX.

# Marketplace description for dotdirfm.toml before installation.
listing-toml-description = TOML validation, schema completion, hover, formatting and navigation with a bundled native language server.

# Marketplace name for dotdirfm.tree-sitter before installation.
listing-tree-sitter-name = Tree-sitter Languages

# Marketplace description for dotdirfm.tree-sitter before installation.
listing-tree-sitter-description = Native syntax highlighting and structural parsing.

# Marketplace name for dotdirfm.typescript before installation.
listing-typescript-name = TypeScript and JavaScript for .dir

# Marketplace description for dotdirfm.typescript before installation.
listing-typescript-description = Native language intelligence for TypeScript, JavaScript, JSX and projected documents. No Node.js required.

# Marketplace name for dotdirfm.vscode-adapter before installation.
listing-vscode-adapter-name = VS Code Compatibility

# Marketplace description for dotdirfm.vscode-adapter before installation.
listing-vscode-adapter-description = Runs VS Code extensions in supervised Node.js sessions.

# Marketplace name for dotdirfm.vue before installation.
listing-vue-name = Vue for .dir

# Marketplace description for dotdirfm.vue before installation.
listing-vue-description = Navigate Vue scripts, props, components and template expressions with native TypeScript. No Node.js required.

# Marketplace description for dotdirfm.yaml before installation.
listing-yaml-description = YAML validation, schema completion, hover, formatting and navigation with a bundled native language server.

# Marketplace name for dotdirfm.zip before installation.
listing-zip-name = ZIP Archives

# Marketplace description for dotdirfm.zip before installation.
listing-zip-description = Browse and create ZIP archives.

# Shell prompt picker label for the built-in Minimal preset.
prompt-minimal-label = Minimal

# Shell prompt picker description for the built-in Minimal preset.
prompt-minimal-description = Just the folder and an arrow. The arrow turns red after a failed command.

# Shell prompt picker label for the built-in Classic preset.
prompt-classic-label = Classic

# Shell prompt picker description for the built-in Classic preset.
prompt-classic-description = User, host and home-relative path.

# Shell prompt picker description for the built-in Robby preset.
prompt-robby-description = An Oh My Zsh-inspired arrow, folder, branch and dirty marker.

# Shell prompt picker label for the built-in Worktree preset.
prompt-worktree-label = Worktree

# Shell prompt picker description for the built-in Worktree preset.
prompt-worktree-description = Path, branch, staged, unstaged, untracked and conflicting files, plus incoming and outgoing commits.

# Shell prompt picker label for the built-in Clock preset.
prompt-clock-label = Clock

# Shell prompt picker description for the built-in Clock preset.
prompt-clock-description = Local time, folder and the previous command duration.

# Shell prompt picker label for the built-in Blocks preset.
prompt-blocks-label = Blocks

# Shell prompt picker description for the built-in Blocks preset.
prompt-blocks-description = Colored segments for the shell, folder and branch. No special font required.

# Value in the organization policy report.
policy-status-allowed = allowed

# Value in the organization policy report.
policy-status-blocked = blocked

# Value in the organization policy report.
policy-status-successful = successful

# Value in the organization policy report.
policy-status-failed = failed

# Value in the organization policy report.
policy-status-offline = offline

# Value in the organization policy report.
policy-status-restricted = restricted

# Value in the organization policy report.
policy-status-default = default

# Palette command comparing the files under the two panel cursors.
compare-panels = Compare with Opposite Panel

# Palette command comparing two marked files in panel order.
compare-marked = Compare Two Marked Files

# Palette command comparing the editor buffer with its disk file.
compare-saved = Compare with Saved

# Palette command comparing the current file or editor with clipboard text.
compare-clipboard = Compare with Clipboard

# Error shown in a diff tab when a source exceeds the size or line limit.
compare-size = Compare text up to 4 MiB and 100,000 lines per side.

# Diff tab error when a source cannot be interpreted as text.
compare-binary = Cannot compare binary or undecodable content.

# Error when comparison lacks valid local files.
compare-files-only = Choose local text files, one in each panel or two marked in one panel.

# Error when comparing against a clipboard without text.
compare-empty-clipboard = The clipboard contains no text.

# Label for the clipboard side in the diff viewer.
compare-clipboard-label = Clipboard

# Diff heading identifying the current editor buffer.
compare-buffer = Editor

# Title of the comparison tab and action to open it from a save conflict.
compare-title = Compare

# Palette command and dialog title for browsing snapshots across the profile, including deleted files.
history-browse = Local History: Browse All Files

# Palette command and confirmation to start keeping saved text locally.
history-enable = Local History: Enable Recording

# Palette command to stop recording and keep existing snapshots.
history-disable = Local History: Stop Recording

# Palette command and confirmation to permanently clear snapshots across this profile.
history-clear = Local History: Clear All Versions

# File timeline heading for snapshots kept on this device.
history-local = Local History

# Open the selected version in a read-only text viewer.
history-preview = Preview (F3)

# Open the selected version as a separate editable draft without overwriting a file.
history-restore = Restore as New Draft

# Progress while reading saved version metadata.
history-loading = Loading local history…

# Privacy warning before enabling local history. Preserve the setting identifier.
history-enable-detail = Save unencrypted copies of local text files up to 1 MiB in this profile. Sensitive content may be included. Configure local_history_exclude in settings before enabling.

# Confirmation explaining the scope of clearing history.
history-clear-detail = Permanently delete all local snapshots in this profile? Your files and open drafts will stay unchanged.

# Warning after disk save succeeds but the history database fails.
history-write-warning = File saved, but local history could not store this version.

# Command palette action to add a saved SFTP host.
ssh-connect = SSH: New Connection

# Command palette and confirmation action to start a shell at the current remote folder.
ssh-terminal = SSH: Open Terminal

# Error when trying to open a remote terminal from a local panel.
ssh-select = Open an SSH / SFTP folder first.

# Confirm remote shell startup. $host is the OpenSSH host name or alias.
ssh-terminal-confirm = Open an SSH shell on { $host }?

# SSH is unavailable. $minimum is the first supported Remote Connections version.
ssh-install-remote = Install or enable Remote Connections { $minimum } or later in F11 to use SSH.

# SSH sign-in warning. $installed is the active provider version and $minimum is the required version.
ssh-update-remote = Remote Connections { $installed } can time out while you enter a password. Update to { $minimum } or later in F11, then reconnect.

# Opens the extension listing so the user can review the update before installing it.
ssh-manage-remote = Open Remote Connections in F11

# F1 command explaining warnings in the selected filename or current editor line.
unicode-inspect = Inspect Unicode Warnings

# Report when the selected name or editor line has no flagged characters.
unicode-empty = No Unicode warnings here.

# Dismiss the Unicode inspection report.
unicode-dismiss = Close

# Reason next to a flagged code point in a file name or editor line.
unicode-bidi = Changes text direction

# Reason next to a flagged code point in a file name or editor line.
unicode-hidden = Invisible character

# Reason next to a flagged code point in a file name or editor line.
unicode-mixed = Looks like a Latin letter in a mixed-script word

# File panel action to preview and reverse a verified local file operation.
undo-files = Undo Last File Operation

# Stop undo if a moved item or its original location changed.
undo-path-conflict = A path changed or is already in use. Check both locations.

# Explain why a file panel has no safe inverse operation.
undo-no-files = No safe local operation to undo. Overwrites and permanent deletions cannot be reversed.

# Workspace edit preview, shown before a refactoring changes any files. Edit review cancelled.
review-cancelled = Edit review cancelled.

# Workspace edit preview, shown before a refactoring changes any files. Review Each Edit
review-details = Review Each Edit

# Workspace edit preview, shown before a refactoring changes any files. Include
review-include = Include

# Workspace edit preview, shown before a refactoring changes any files. Skip
review-skip = Skip

# Workspace edit preview, shown before a refactoring changes any files. Next
review-next = Next

# Workspace edit preview, shown before a refactoring changes any files. These changes must be applied together.
review-linked = These changes must be applied together.

# Workspace edit preview, shown before a refactoring changes any files. Apply Reviewed Changes
review-apply = Apply Reviewed Changes

# Workspace edit preview, shown before a refactoring changes any files. An editor changed during review. Request the changes again.
review-stale = An editor changed during review. Request the changes again.

# Workspace edit review title. $count is the number of text edits in the file or final selection.
review-count = Text edits · { $count }

# Edit rejected because provider annotations cannot be preserved through this protocol.
review-annotations = This provider requires an annotated review. No changes were applied.

# Extension bisect command or trial dialog. Extensions: Start or Continue Bisect
bisect = Extensions: Start or Continue Bisect

# Extension bisect command or trial dialog. Extensions: Reset Bisect
bisect-reset = Extensions: Reset Bisect

# Extension bisect command or trial dialog. Bisect paused. Return to the original folder to resume.
bisect-paused = Bisect paused. Return to the original folder to resume.

# Extension bisect command or trial dialog. Try to reproduce the problem, then run Extensions: Start or Continue Bisect again.
bisect-test = Try to reproduce the problem, then run Extensions: Start or Continue Bisect again.

# Extension bisect command or trial dialog. Extensions or folder changed. Reset bisect before starting again.
bisect-changed = Extensions or folder changed. Reset bisect before starting again.

# Extension bisect command or trial dialog. Bisect stopped. Original extension settings restored.
bisect-restored = Bisect stopped. Original extension settings restored.

# Extension bisect command or trial dialog. Open a local folder with enabled third-party VS Code extensions.
bisect-empty = Open a local folder with enabled third-party VS Code extensions.

# Extension bisect command or trial dialog. Problem persists
bisect-persists = Problem persists

# Extension bisect command or trial dialog. Problem gone
bisect-gone = Problem gone

# Extension bisect command or trial dialog. Resume
bisect-resume = Resume

# Extension bisect command or trial dialog. Start
bisect-start = Start

# Extension bisect command or trial dialog.  $count is the number of dependency groups.
bisect-question = Does the problem still occur? Remaining groups · { $count }

# Extension bisect command or trial dialog.  $count is the number of dependency groups.
bisect-explain = Temporarily turn off third-party VS Code extensions in this window. Reproduce the problem, then run this command again. Groups · { $count }

# Extension bisect command or trial dialog. No single cause confirmed. The problem may be intermittent or involve several extensions.
bisect-uncertain = No single cause confirmed. The problem may be intermittent or involve several extensions.

# Extension bisect command or trial dialog. Keep enabled
bisect-keep = Keep enabled

# Extension bisect command or trial dialog. Disable in profile
bisect-disable = Disable in profile

# Extension bisect command or trial dialog. Possible cause found
bisect-result = Possible cause found

# Extension bisect command or trial dialog.  $names lists suspected extension IDs.
bisect-suspect = Original settings restored. Check { $names }. Dependencies and intermittent problems can affect the result.

# Extension bisect cannot accept a verdict during reload.
bisect-wait = Wait for extensions to reload.

# Title of a masked OpenSSH password, passphrase or challenge prompt.
ssh-authenticate = SSH authentication

# Title for the first connection to an unknown SSH host.
ssh-verify = Verify SSH host

# Shown above the fingerprint supplied by OpenSSH.
ssh-verify-help = Check the fingerprint with the server administrator before trusting this host.

# Accessible label of the masked field for a secret or verification code.
ssh-answer = SSH authentication response

# Opt-in to store an SSH account password after successful authentication.
ssh-remember = Remember password in the system credential store

# Accept the displayed SSH host fingerprint.
ssh-trust = Trust and connect

# Send the masked response to OpenSSH and continue authentication.
ssh-continue = Continue

# OpenSSH requested the account password again after an unsuccessful attempt.
ssh-retry = Password rejected. Try again.

# Search error when the chosen provider cannot be traversed or no mount was selected.
search-unsupported-root = Choose a local folder, an archive or a folder on one SSH connection.
# Search progress. $status is the localized search summary, $bytes counts downloaded file content and $elapsed is total elapsed time in milliseconds.
search-remote-progress = { $status } · SFTP { $bytes } B · { $elapsed } ms
# Partial results notice when a remote file, depth, entry count or total download exceeds the search limit.
search-remote-limit = SSH search limit reached (50,000 entries, 64 levels, 4 MiB per file, 64 MiB total).
# Search error when an SSH file changes length after listing.
search-remote-changed = The remote file changed during the search.
# Replace dialog validation for read-only SSH search results.
search-remote-no-replace = Search and replace is unavailable over SSH. Open individual matches to edit them.

# The user stopped a folder listing.
sftp-cancelled = Folder listing cancelled.
# Panel action during a remote directory request.
sftp-connecting = SFTP connecting · Cancel
# Panel action while SSH requests authentication.
sftp-authenticating = SFTP authenticating · Cancel
# Panel action to open a new SFTP connection.
sftp-connected = SFTP connected · Reconnect
# Panel action when the shared SFTP worker is unavailable.
sftp-disconnected = SFTP disconnected · Reconnect
# Retry only the last directory listing, never a file transfer.
sftp-failed = SFTP unavailable · Retry listing

# Heading for per-extension timings and counts. Host IDs identify shared processes.
extension-inspector = VS Code command hosts · shared processes · times in ms
# Copy numerical diagnostics without raw extension logs.
extension-report-copy = Copy metrics
# Start interactive extension troubleshooting.
diagnostics-bisect = Bisect
# Return to the marketplace from extension logs.
diagnostics-back = Extensions
# Copy the raw extension log, separate from the metrics.
diagnostics-copy-logs = Copy logs

# Open the clicked breadcrumb folder in another tab of this pane.
crumb-open-tab = Open in New Tab
# Open the clicked breadcrumb folder in the other file pane.
crumb-open-opposite = Open in Opposite Panel
# Open the parent folder of the final file breadcrumb in a new tab.
crumb-parent-tab = Open Containing Folder in New Tab
# Open the parent folder of the final file breadcrumb in the other file pane.
crumb-parent-opposite = Open Containing Folder in Opposite Panel
# Copy the complete path up to the clicked breadcrumb, including its name.
crumb-copy-path = Copy Path
# Copy only the name of the clicked breadcrumb.
crumb-copy-name = Copy Name

# Command palette action to create or manage the window's SSH tunnel.
ssh-forward = SSH: Local Port Forwarding
# Forwarding dialog title. $name is the saved connection and $host its SSH host or alias.
ssh-forward-owner = Port forwarding · { $name } ({ $host })
# Explanation before starting an SSH listener. Both local and remote addresses are loopback.
ssh-forward-info = Forward 127.0.0.1 to the remote 127.0.0.1 using SSH keys. Each client connects on demand. Run this command again to stop or retry. Closing the window stops forwarding.
# Input label for two port numbers separated by a literal colon.
ssh-forward-ports = Local port:remote port
# Validation error for the two colon-separated TCP port numbers.
ssh-forward-invalid = Enter two ports from 1 to 65535, for example 8080:3000.
# Warning if a client failed to connect through the active forward.
ssh-forward-failed = A connection failed. Check SSH key access, host verification and the remote service.
# Button that closes the listener and its SSH connections.
ssh-forward-stop = Stop forwarding
# Button to recreate the listener and close existing client connections.
ssh-forward-retry = Restart forwarding

# macOS top-level menu — File.
mac-menu-file = File
# macOS top-level menu — Edit.
mac-menu-edit = Edit
# macOS top-level menu — View.
mac-menu-view = View
# macOS top-level menu — Go.
mac-menu-go = Go
# macOS top-level menu — Tools.
mac-menu-tools = Tools
# macOS top-level menu — Window.
mac-menu-window = Window
# macOS top-level menu — Help.
mac-menu-help = Help
# macOS file panel sorting submenu — Sort By.
mac-menu-sort = Sort By
# macOS application menu item — About DotDir.
mac-menu-about = About DotDir
# macOS application menu item — Check for Updates….
mac-menu-updates = Check for Updates…
# macOS application menu item — Settings….
mac-menu-settings = Settings…
# macOS application menu item — Services.
mac-menu-services = Services
# macOS application menu item — Hide DotDir.
mac-menu-hide = Hide DotDir
# macOS application menu item — Hide Others.
mac-menu-hide-others = Hide Others
# macOS application menu item — Show All.
mac-menu-show-all = Show All
# macOS command for the focused text field — Cut.
mac-menu-cut = Cut
# macOS command for the focused text field — Copy.
mac-menu-copy = Copy
# macOS command for the focused text field — Paste.
mac-menu-paste = Paste
# macOS command for the focused text field — Select All.
mac-menu-select-all = Select All
# macOS window sizing command — Minimize.
mac-menu-minimize = Minimize
# macOS window sizing command — Zoom.
mac-menu-zoom = Zoom
# macOS File menu. Opens confirmation for trash, remote deletion or reference removal.
mac-menu-remove = Remove…
# macOS application menu item — DotDir User Guide.
mac-menu-guide = DotDir User Guide

# Checkbox in DotDir settings. F3 and F4 expand the viewer and editor across both file panels.
settings-full-width-editor = Open files at full width with F3 and F4
# Tab title and heading in a panel after its last tab is closed.
pane-welcome-title = Welcome
# Welcome screen button that opens the user's home directory in this panel.
pane-welcome-home = Open home folder
# Welcome screen button that opens the folder shown below the button.
pane-welcome-reopen = Reopen previous folder
# Welcome screen button that lets the user choose a local file for editing.
pane-welcome-open = Open file…
# Title of an error when the system file chooser on the Welcome screen fails.
pane-welcome-picker-error = Could not select a file

# F11 catalog description. $owner is the extension ID that selected the listed packages.
marketplace-collection-by = Extensions selected by { $owner }

# F11 catalog subtitle explaining the source of the Zed tab.
marketplace-zed-catalog = Reviewed Zed extensions from GitHub
# F11 Catppuccin summary describes the available color choices.
marketplace-zed-colors = Choose a light or dark color theme, with or without italics.
# F11 icon package summary describes the supported mappings.
marketplace-zed-icons = File and folder icons in color and monochrome.
# F11 Rust Snippets summary explains how to insert a snippet.
marketplace-zed-snippets = Open a Rust file and search F1 for a snippet name or prefix.
# F11 source details explain the review boundary and updates.
marketplace-zed-notice = DotDir imports supported data directly from the linked revision. Updates become available after review. No Zed extension code runs.
# F1 inserts a language-specific snippet in the current selection. $name is the snippet name and $prefix is its short trigger.
editor-insert-snippet = Insert snippet “{ $name }” ({ $prefix })
# F11 Make package summary explains the installed grammar and its limits.
marketplace-zed-make = Highlight Makefiles, indent recipes and jump to targets using Go to Symbol. Uses a reviewed WebAssembly parser. No language server.

# F11 installed extension action that approves the signed language server for this release.
component-server-install = Set up server
# F11 server consent before setup. $tool is the signed package name and version or server command, $range is the required Node.js version range.
component-server-consent = Allow { $tool } to run in trusted workspaces. Requires Node.js { $range }. Setup may download Node.js if needed.
# F11 action that revokes permission for the bundled language server.
component-server-disable = Disable bundled server
# F11 status while verifying a language server and preparing its Node.js runtime.
component-server-preparing = Setting up server…
# Title of the error dialog when changing a language server approval fails.
component-server-error = Could not configure language server
# Editor startup error when a user-specified language server is missing or cannot run.
component-server-invalid-override = Set the language server path to an absolute, executable file.
# Editor status on failed server discovery. $binary is the command name and $setting is the user setting for its path.
component-server-missing = Could not find { $binary }. Check server setup in Extensions (F11) or set { $setting } to its absolute path.

# Input label in the extension command picker where users supply arguments.
command-arguments-label = Arguments
# Command picker action to execute with the current argument text.
command-arguments-run = Run command
# Shown when the user has to enter arguments before running the command.
command-arguments-required = Enter an argument or choose a suggestion.
# Shown while waiting for the extension to return output.
command-arguments-running = Running command…
# Shown when trust, registration or workspace changes invalidate the picker.
command-arguments-unavailable = Command unavailable. Check workspace trust and enabled extensions.
# Shown in the picker for invalid or oversized command arguments.
command-arguments-invalid = Check the arguments and close any open quotes.
# Command picker error heading when execution or completion fails.
command-arguments-failed = Extension command failed
# First output picker action copies the complete command response.
command-output-copy = Copy all output
# Output picker instructions for copying a single section of a command result.
command-output-explanation = Choose a section to copy its contents.

# Opens the source importer below the Zed tab in Extensions.
zed-import-title = Import Zed Extension…
# Instructions in the source prompt before creating a preview.
zed-import-source = Enter an absolute folder path or a GitHub repository URL. DotDir will preview the extension before installing anything.
# Label for the location field of the Zed import dialog.
zed-import-location = Folder or GitHub URL
# Builds the local snapshot and opens the Zed import preview.
zed-import-preview = Preview
# Heading in the confirmation dialog for a passive Zed package.
zed-import-review = Review Zed Extension
# Import summary. $name and $version identify the upstream manifest, $source is an absolute folder or pinned repository URL, $items lists contribution keys with counts, $skipped lists omitted features.
zed-import-summary =
    { $name } v{ $version }
    { $source }

    Importing: { $items }
    Skipped: { $skipped }

    No runtime permissions. DotDir will not run code or build scripts.
# Shown when no features need to be skipped during Zed import.
zed-import-none = None
# The source contains no usable declarative contributions.
zed-import-empty = No supported assets
# Validation message for invalid Zed source input or manifest identity.
zed-import-invalid = Choose a Zed extension folder or a https://github.com/owner/repository URL with a valid extension.toml.
# Confirm importing the previewed Zed assets as a local package.
zed-import-install = Install
# Error heading when a Zed source could not be read or converted.
zed-import-error = Could not preview Zed extension
# Row in the Zed import preview. $count is the number of snippet shortcuts.
zed-import-snippets = Snippets ({ $count })
# Row in the Zed import preview. $count is the number of language associations.
zed-import-languages = Languages ({ $count })
# Row in the Zed import preview. $count is the number of color themes.
zed-import-themes = Color themes ({ $count })
# Row in the Zed import preview. $count is the number of icon themes.
zed-import-icons = Icon themes ({ $count })

# Zed catalog description for Justfile highlighting, indentation and recipe navigation.
marketplace-zed-just = Highlight Justfiles, indent recipe bodies and jump to recipes with Go to Symbol.
# Zed catalog description for Nginx highlighting and block navigation, limited to nginx.conf.
marketplace-zed-nginx = Highlight nginx.conf, indent blocks and jump to directives with Go to Symbol.

# Debug command error when no launch object is configured. $setting is the extension's configuration key.
debug-config-required = Set { $setting } to a debug configuration before starting the debugger.
# Debug confirmation title. $extension is the requesting extension identifier.
debug-confirm-title = Allow { $extension } to start a debugger?
# Search placeholder in the debug approval picker describing the consequences of allowing the operation.
debug-confirm-warning = A debugger can run programs and inspect process memory.
# Default choice in the debug approval picker. Dismiss without launching anything.
debug-decline = Cancel
# One-time approval in the debug picker. Launch only the displayed adapter and configuration.
debug-allow-once = Allow once
# Debug command error. $binary is the adapter executable name searched on the system PATH.
debug-adapter-missing = Could not find { $binary } on PATH outside this workspace.
# Debug approval choice. $program is the path of the program the debugger would launch.
debug-confirm-launch = Launch { $program }
# Debug approval choice. $pid is the system process identifier the debugger would attach to.
debug-confirm-attach = Attach to process { $pid }

# Extensions panel heading above the combined results when the search field is empty.
marketplace-all-subtitle = All marketplaces
# Badge on an installed extension added from a local package file.
marketplace-local-source = Local
# Accessible name of a search result. $name is the extension title and $source is its marketplace or installation source.
marketplace-result-label = { $name } ({ $source })
# Extensions search failure. $source names the marketplace that failed and $error is the original diagnostic.
marketplace-source-error = { $source } — { $error }
# Extensions panel notice when the organization's allowlist excludes every marketplace.
marketplace-sources-blocked = Your organization has disabled all extension marketplaces.
# Tooltip and accessible label for the funnel button inside the Extensions search box.
marketplace-filter-menu = Filter extensions
# Tooltip and accessible label for clearing the extension search and its filter.
marketplace-clear-search = Clear search and filter
# Placeholder for Extensions search. The literal @ character starts a filter.
marketplace-filter-placeholder = Search or filter with @
# Filter menu item showing enabled extensions in the installed list.
marketplace-filter-enabled = Enabled
# Filter menu item showing disabled extensions in the installed list.
marketplace-filter-disabled = Disabled
# Hint below the Extensions search field for a partial, unknown or restricted filter.
marketplace-filter-unavailable = Choose a filter from the menu.
