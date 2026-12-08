# SQLite Browser

Inspect a database alongside your project. Press **F3** on the database and choose the
SQLite presentation at the bottom right if necessary. Pick a table or view, page
through 50 rows at a time and use **Refresh** to see external changes.

## Edit a value

In a trusted local database, select a supported scalar cell in a rowid table and
choose **Save cell**. **This commits immediately.** Database constraints and triggers
apply. Work on a copy if you need to undo changes.

Views, blobs, long values and multiline values are read-only.
