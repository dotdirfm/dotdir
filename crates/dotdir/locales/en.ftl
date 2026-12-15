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

# Marketplace · open marketplace.
marketplace-open-marketplace-filter-installed-extensions = Filter installed extensions

# Marketplace · open marketplace.
marketplace-open-marketplace-search-extensions = Search extensions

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

# Marketplace · set market filter.
marketplace-set-market-filter-filter-installed-extensions = Filter installed extensions

# Marketplace · set market filter.
marketplace-set-market-filter-search-extensions = Search extensions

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
