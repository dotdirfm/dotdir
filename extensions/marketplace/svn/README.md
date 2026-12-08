# Subversion

Review local changes and conflicts in an SVN working copy. Select a changed file to
inspect its diff, or open history and choose a revision to see what changed.

Install the Subversion command-line client and make sure DotDir can find `svn` on
PATH. Open a trusted working copy and choose **F1 → Source Control: Open**. If the
server requires authentication, configure it with the SVN client first. DotDir runs
SVN non-interactively.

**Commit covers the whole working copy**, including property changes and scheduled
directories. Review the list before committing. Add schedules new paths, and you can
schedule missing paths for deletion. Revert discards local changes after confirmation.
