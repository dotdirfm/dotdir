//! Built-in action names remain searchable English aliases and stable inputs
//! to toolbar layout logic. Translate only when presenting them.
pub(crate) fn title(original: &str) -> &str {
    match original {
        "Text" => tr_static!("action-text"),
        "Regular expression" => tr_static!("action-regular-expression"),
        "Hex bytes" => tr_static!("action-hex-bytes"),
        "Icons only" => tr_static!("action-icons-only"),
        "Labels beside icons" => tr_static!("action-labels-beside-icons"),
        "Labels below icons" => tr_static!("action-labels-below-icons"),
        "Text only" => tr_static!("action-text-only"),
        "Hide toolbar" => tr_static!("action-hide-toolbar"),
        "Remove references" => tr_static!("action-remove-references"),
        "Add to Temporary Panel" => tr_static!("action-add-to-temporary-panel"),
        "Calculate Current Folder Size" => tr_static!("action-calculate-current-folder-size"),
        "Calculate Folder Size" => tr_static!("action-calculate-folder-size"),
        "Extract Archive" => tr_static!("action-extract-archive"),
        "Copy Remote Entries" => tr_static!("action-copy-remote-entries"),
        "Delete Remote Entries" => tr_static!("action-delete-remote-entries"),
        "Delete Archive Entries" => tr_static!("action-delete-archive-entries"),
        "Disable Line Wrap" => tr_static!("action-disable-line-wrap"),
        "Enable Line Wrap" => tr_static!("action-enable-line-wrap"),
        "Hide Keystrokes" => tr_static!("action-hide-keystrokes"),
        "Customize Toolbar…" => tr_static!("action-customize-toolbar"),
        "Keep Preview Tab" => tr_static!("action-keep-preview-tab"),
        "Show All Commands" => tr_static!("action-show-all-commands"),
        "Show Keystrokes" => tr_static!("action-show-keystrokes"),
        "Duplicate Tab" => tr_static!("action-duplicate-tab"),
        "Jump To…" => tr_static!("action-jump-to"),
        "Open Left Panel Menu" => tr_static!("action-open-left-panel-menu"),
        "Open Right Panel Menu" => tr_static!("action-open-right-panel-menu"),
        "Rename / Save File" => tr_static!("action-rename-save-file"),
        "View File" => tr_static!("action-view-file"),
        "Edit File" => tr_static!("action-edit-file"),
        "View as Hex" => tr_static!("action-view-as-hex"),
        "View as Dump" => tr_static!("action-view-as-dump"),
        "Edit as Hex" => tr_static!("action-edit-as-hex"),
        "Copy to Opposite Panel" => tr_static!("action-copy-to-opposite-panel"),
        "Remove Quarantine" => tr_static!("action-remove-quarantine"),
        "Insert File Name into Command Line" => {
            tr_static!("action-insert-file-name-into-command-line")
        }
        "Insert Full Path into Command Line" => {
            tr_static!("action-insert-full-path-into-command-line")
        }
        "Copy Path" => tr_static!("action-copy-path"),
        "Inspect Unicode Warnings" => tr_static!("unicode-inspect"),
        "Undo Last File Operation" => tr_static!("undo-files"),
        "Extensions: Start or Continue Bisect" => tr_static!("bisect"),
        "Extensions: Reset Bisect" => tr_static!("bisect-reset"),
        "SSH: New Connection" => tr_static!("ssh-connect"),
        "SSH: Local Port Forwarding" => tr_static!("ssh-forward"),
        "SSH: Open Terminal" => tr_static!("ssh-terminal"),
        "Remote Connections" => tr_static!("action-remote-connections"),
        "Copy Item Under Cursor" => tr_static!("action-copy-item-under-cursor"),
        "Rename/Move" => tr_static!("action-rename-move"),
        "Move to Opposite Panel" => tr_static!("action-move-to-opposite-panel"),
        "New Folder" => tr_static!("action-new-folder"),
        "Move to Trash" => tr_static!("action-move-to-trash"),
        "Delete Permanently" => tr_static!("action-delete-permanently"),
        "Preferences: Color Theme…" => tr_static!("action-preferences-color-theme"),
        "Preferences: Keyboard Shortcut Profile…" => {
            tr_static!("action-preferences-keyboard-shortcut-profile")
        }
        "Preferences: Toggle Vim Mode" => tr_static!("action-preferences-toggle-vim-mode"),
        "Preferences: Customize File Icons…" => {
            tr_static!("action-preferences-customize-file-icons")
        }
        "Preferences: File Icon Theme…" => tr_static!("action-preferences-file-icon-theme"),
        "Git: Configure Auto Fetch" => tr_static!("action-git-configure-auto-fetch"),
        "Source Control: Open" => tr_static!("action-source-control-open"),
        "Workspaces: Manage Workspace Trust" => {
            tr_static!("action-workspaces-manage-workspace-trust")
        }
        "DotDir: Show Organization Policies" => {
            tr_static!("action-dotdir-show-organization-policies")
        }
        "DotDir: About" => tr_static!("action-dotdir-about"),
        "DotDir: Check for Updates" => tr_static!("action-dotdir-check-for-updates"),
        "DotDir: Download Update" => tr_static!("action-dotdir-download-update"),
        "DotDir: Restart to Update" => tr_static!("action-dotdir-restart-to-update"),
        "DotDir: Show Release Notes" => tr_static!("action-dotdir-show-release-notes"),
        "Extensions: Check for Updates" => tr_static!("action-extensions-check-for-updates"),
        "Extensions: Update All Extensions" => {
            tr_static!("action-extensions-update-all-extensions")
        }
        "Developer: Manage Node.js Runtimes" => {
            tr_static!("action-developer-manage-node-js-runtimes")
        }
        "Settings" => tr_static!("action-settings"),
        "New Window" => tr_static!("action-new-window"),
        "Quit DotDir" => tr_static!("action-quit-dotdir"),
        "Close Window" => tr_static!("action-close-window"),
        "Extensions" => tr_static!("action-extensions"),
        "Open Saved Collection" => tr_static!("action-open-saved-collection"),
        "Save Temporary Collection As" => tr_static!("action-save-temporary-collection-as"),
        "New Temporary Panel" => tr_static!("action-new-temporary-panel"),
        "Send to Temporary Panel" => tr_static!("action-send-to-temporary-panel"),
        "Reveal Original in Opposite Panel" => {
            tr_static!("action-reveal-original-in-opposite-panel")
        }
        "Selection: Show Summary" => tr_static!("action-selection-show-summary"),
        "Switch Focus Between Panel and Terminal" => {
            tr_static!("action-switch-focus-between-panel-and-terminal")
        }
        "Toggle Terminal Visibility" => tr_static!("action-toggle-terminal-visibility"),
        "Switch Panel" => tr_static!("action-switch-panel"),
        "Cursor Up" => tr_static!("action-cursor-up"),
        "Cursor Down" => tr_static!("action-cursor-down"),
        "Previous Column" => tr_static!("action-previous-column"),
        "Next Column" => tr_static!("action-next-column"),
        "First Entry" => tr_static!("action-first-entry"),
        "Last Entry" => tr_static!("action-last-entry"),
        "Previous Page" => tr_static!("action-previous-page"),
        "Next Page" => tr_static!("action-next-page"),
        "Open Folder in New Tab" => tr_static!("action-open-folder-in-new-tab"),
        "Open Folder in New Tab in Opposite Panel" => {
            tr_static!("action-open-folder-in-new-tab-in")
        }
        "Notebooks: Show Cells and Outputs" => {
            tr_static!("action-notebooks-show-cells-and-outputs")
        }
        "Debug: Show Sessions and Call Stack" => {
            tr_static!("action-debug-show-sessions-and-call-stack")
        }
        "Testing: Show Test Explorer" => tr_static!("action-testing-show-test-explorer"),
        "Terminal: New Terminal…" => tr_static!("action-terminal-new-terminal"),
        "Terminal: Select Default Shell…" => tr_static!("action-terminal-select-default-shell"),
        "Run in Terminal" => tr_static!("action-run-in-terminal"),
        "Source in Current Shell" => tr_static!("action-source-in-current-shell"),
        "Open with System Default" => tr_static!("action-open-with-system-default"),
        "Open Entry" => tr_static!("action-open-entry"),
        "Go to Parent Folder" => tr_static!("action-go-to-parent-folder"),
        "Go to Home Folder" => tr_static!("action-go-to-home-folder"),
        "Refresh Folder" => tr_static!("action-refresh-folder"),
        "Toggle Hidden Files" => tr_static!("action-toggle-hidden-files"),
        "New Folder Tab" => tr_static!("action-new-folder-tab"),
        "Close Tab" => tr_static!("action-close-tab"),
        "Next Tab" => tr_static!("action-next-tab"),
        "Mark / Unmark Entry" => tr_static!("action-mark-unmark-entry"),
        "Mark Entry and Move Down" => tr_static!("action-mark-entry-and-move-down"),
        "Select Group…" => tr_static!("action-select-group"),
        "Unselect Group…" => tr_static!("action-unselect-group"),
        "Mark All Entries" => tr_static!("action-mark-all-entries"),
        "Select Down" => tr_static!("action-select-down"),
        "Select Up" => tr_static!("action-select-up"),
        "Select to Previous Column" => tr_static!("action-select-to-previous-column"),
        "Select to Next Column" => tr_static!("action-select-to-next-column"),
        "Select to First Entry" => tr_static!("action-select-to-first-entry"),
        "Select to Last Entry" => tr_static!("action-select-to-last-entry"),
        "Select to Previous Page" => tr_static!("action-select-to-previous-page"),
        "Select to Next Page" => tr_static!("action-select-to-next-page"),
        "Go to Folder" => tr_static!("action-go-to-folder"),
        "Replace in Files" => tr_static!("action-replace-in-files"),
        "Find in Files" => tr_static!("action-find-in-files"),
        "Find Files" => tr_static!("action-find-files"),
        "Open / Create File" => tr_static!("action-open-create-file"),
        "Create Archive…" => tr_static!("action-create-archive"),
        "Save File" => tr_static!("action-save-file"),
        "Navigate Back" => tr_static!("action-navigate-back"),
        "Navigate Forward" => tr_static!("action-navigate-forward"),
        "Toggle Line Wrap" => tr_static!("action-toggle-line-wrap"),
        "Toggle Line Numbers" => tr_static!("action-toggle-line-numbers"),
        "Native Language Server: Show Project Status" => {
            tr_static!("action-native-language-server-show-project-status")
        }
        "Native Language Server: Restart" => tr_static!("action-native-language-server-restart"),
        "Organize Imports" => tr_static!("action-organize-imports"),
        "Sort Imports" => tr_static!("action-sort-imports"),
        "Remove Unused Imports" => tr_static!("action-remove-unused-imports"),
        "Expand Selection" => tr_static!("action-expand-selection"),
        "Shrink Selection" => tr_static!("action-shrink-selection"),
        "Compare with Opposite Panel" => tr_static!("compare-panels"),
        "Compare Two Marked Files" => tr_static!("compare-marked"),
        "Compare with Saved" => tr_static!("compare-saved"),
        "Compare with Clipboard" => tr_static!("compare-clipboard"),
        "Local History: Browse All Files" => tr_static!("history-browse"),
        "Local History: Enable Recording" => tr_static!("history-enable"),
        "Local History: Stop Recording" => tr_static!("history-disable"),
        "Local History: Clear All Versions" => tr_static!("history-clear"),
        "Timeline: Show File History" => tr_static!("action-timeline-show-file-history"),
        "Timeline: Show Workspace History" => tr_static!("action-timeline-show-workspace-history"),
        "Toggle Line Comment" => tr_static!("action-toggle-line-comment"),
        "Toggle Block Comment" => tr_static!("action-toggle-block-comment"),
        "Language: Format Document" => tr_static!("action-language-format-document"),
        "Language: Format Selection" => tr_static!("action-language-format-selection"),
        "Language: Toggle Inlay Hints" => tr_static!("action-language-toggle-inlay-hints"),
        "Language: Signature Help" => tr_static!("action-language-signature-help"),
        "Language: Go to Symbol in File" => tr_static!("action-language-go-to-symbol-in-file"),
        "Language: Go to Symbol in Workspace" => {
            tr_static!("action-language-go-to-symbol-in-workspace")
        }
        "Language: Go to Implementation" => tr_static!("action-language-go-to-implementation"),
        "Language: Go to Declaration" => tr_static!("action-language-go-to-declaration"),
        "Language: Go to Type Definition" => tr_static!("action-language-go-to-type-definition"),
        "Language: Change Color Format" => tr_static!("action-language-change-color-format"),
        "Language: Show Incoming Calls" => tr_static!("action-language-show-incoming-calls"),
        "Language: Show Outgoing Calls" => tr_static!("action-language-show-outgoing-calls"),
        "Language: Show Supertypes" => tr_static!("action-language-show-supertypes"),
        "Language: Show Subtypes" => tr_static!("action-language-show-subtypes"),
        "Language: Find All References" => tr_static!("action-language-find-all-references"),
        "Language: Rename Symbol" => tr_static!("action-language-rename-symbol"),
        "Language: Go to Definition" => tr_static!("action-language-go-to-definition"),
        "Language: Trigger Inline Suggestion" => {
            tr_static!("action-language-trigger-inline-suggestion")
        }
        "Language: Next Inline Suggestion" => tr_static!("action-language-next-inline-suggestion"),
        "Language: Previous Inline Suggestion" => {
            tr_static!("action-language-previous-inline-suggestion")
        }
        "Language: Show Completions" => tr_static!("action-language-show-completions"),
        "Cancel / Close" => tr_static!("action-cancel-close"),
        "Image Viewer: Previous" => tr_static!("action-image-viewer-previous"),
        "Image Viewer: Next" => tr_static!("action-image-viewer-next"),
        "Media: Play / Pause" => tr_static!("action-media-play-pause"),
        "Media: Reload" => tr_static!("action-media-reload"),
        "Open Current Folder in Opposite Panel" => {
            tr_static!("action-open-current-folder-in-opposite-panel")
        }
        "Toggle Brief / Details View" => tr_static!("action-toggle-brief-details-view"),
        "Large Icons View" => tr_static!("action-large-icons-view"),
        "Details View" => tr_static!("action-details-view"),
        "Finder Columns View" => tr_static!("action-finder-columns-view"),
        "Brief View" => tr_static!("action-brief-view"),
        "Sort by Name" => tr_static!("action-sort-by-name"),
        "Sort by Size" => tr_static!("action-sort-by-size"),
        "Sort by Modified Date" => tr_static!("action-sort-by-modified-date"),
        "Sort by Extension" => tr_static!("action-sort-by-extension"),
        "Preview in Opposite Panel" => tr_static!("action-preview-in-opposite-panel"),
        "Edit in Opposite Panel" => tr_static!("action-edit-in-opposite-panel"),
        "Toggle File Panels" => tr_static!("action-toggle-file-panels"),
        "Focus Command Line" => tr_static!("action-focus-command-line"),
        "Name" => tr_static!("action-name"),
        "Extension" => tr_static!("action-extension"),
        "Size" => tr_static!("action-size"),
        "Modified" => tr_static!("action-modified"),
        "Find in Document" => tr_static!("action-find-in-document"),
        "Actual Size" => tr_static!("action-actual-size"),
        "Code Actions" => tr_static!("action-code-actions"),
        "Clear Screen" => tr_static!("action-clear-screen"),
        "Undo" => tr_static!("action-undo"),
        "Redo" => tr_static!("action-redo"),
        "New Terminal" => tr_static!("action-new-terminal"),
        "Presentation" => tr_static!("action-presentation"),
        "Media" => tr_static!("action-media"),
        "Hex" => tr_static!("action-hex"),
        "Dump" => tr_static!("action-dump"),
        "Automatic" => tr_static!("action-automatic"),
        "Zoom In" => tr_static!("action-zoom-in"),
        "Zoom Out" => tr_static!("action-zoom-out"),
        "Fit" => tr_static!("action-fit"),
        "Stage All Saved Changes" => tr_static!("action-stage-all-saved-changes"),
        "Refresh" => tr_static!("action-refresh"),
        "Repository…" => tr_static!("action-repository"),
        "History" => tr_static!("action-history"),
        "Commit Staged" => tr_static!("action-commit-staged"),
        "Separator" => tr_static!("action-separator"),
        "Flexible Space" => tr_static!("action-flexible-space"),
        "Panel Actions" => tr_static!("action-panel-actions"),
        _ => original,
    }
}
