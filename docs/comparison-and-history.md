# Compare text and recover local versions

Use the command palette to open a read-only comparison. You can search for the English command names in every language.

| Command | First side | Second side |
| --- | --- | --- |
| Compare with Opposite Panel | File under the active cursor | File under the opposite cursor |
| Compare Two Marked Files | First marked file in panel order | Second marked file in the same panel |
| Compare with Saved | Current disk contents | Editor including unsaved edits |
| Compare with Clipboard | Editor or file under the cursor | Clipboard text |

Select exactly two files for the marked-file command. Panel commands read from disk. Use the editor commands to include unsaved edits. Local comparisons accept text up to 4 MiB and 100,000 lines per side. The comparison is a snapshot. Run the command again to see later changes.

If another program changes a local file before you save, choose **Compare** in the warning. Review the diff, return to your editor and save again when ready. Opening the comparison leaves both versions alone.

## Local history

Recording starts disabled. Before enabling it, consider which files contain private information. History stores unencrypted text in `local-history.sqlite3` beside your profile settings. Add exclusions to the top level of your profile settings if needed.

```json
{
  "local_history_exclude": ["*.private", "**/confidential/**"]
}
```

Patterns match file names or full paths. An invalid glob prevents recording. DotDir skips common sensitive names such as `.env*`, `*.pem`, `*.key`, files under `.ssh` and profile settings. These rules cannot detect every secret.

1. Run **Local History: Enable Recording** and review the privacy prompt.
2. Save a local text file in DotDir. Eligible saves preserve the previous disk text and the saved text. External changes alone do not create snapshots.
3. Run **Timeline: Show File History** for the current file, or **Local History: Browse All Files** to find an earlier path after a rename or deletion.
4. Use the arrow keys to select a version. Press **F3** to preview, **C** to compare or **R** to restore as a new draft. Save the draft to the destination you choose. For a deleted file, use preview or restore.

History covers local editor saves of text up to 1 MiB. It skips symlinks, archives and remote providers. Consecutive saves within ten seconds can merge. Retention is bounded by 30 versions per path, 5,000 versions per profile and a 64 MiB content budget including estimated metadata. SQLite files may occupy additional space.

**Local History: Stop Recording** preserves existing versions. **Local History: Clear All Versions** deletes the profile's saved snapshots after confirmation. Stop recording first if you want history to remain empty.
