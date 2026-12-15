# Review and commit Git changes

See the current branch and changed files as you browse a repository. Open a diff in the opposite panel and stage just the lines that belong in your next commit.

## Read the working tree

Install and enable **Git** from the .dir marketplace in F11. The extension reads status with libgit2. It works in Restricted Mode without Node.js or a Git executable. A colored strip on the left of a file row shows its Git status. Hover over the strip for details. Folder strips summarize changes below them.

If Git blocks a repository owned by another user, click **Git: Trust Repository…** at the right of the panel status bar or run **Source Control: Open**. Check the path and choose **Trust Repository** only if you trust everyone who can change that repository. DotDir uses system Git to add that exact path to your global `safe.directory` list and refreshes status. This applies to other Git clients too. DotDir workspace trust stays unchanged.

Each panel shows its own branch and change count at the right of its status bar. Click the branch indicator in either panel or run **Source Control: Open** from **F1**. Select a changed file to compare its saved contents against the index. Select a staged file to see what the next commit will include.

[![Source Control with guide.md staged, README.md unstaged and four untracked files](images/git.png)](images/git.png)

## Split a change into two commits

1. Save the file. Staging reads the copy on disk.
2. Choose **Hunks…** beside the file and stage the change you want to ship first.
3. Open the staged diff and check that the unrelated edit stayed out.
4. Enter a commit message and commit. The remaining edit stays in your working tree.

Commits use system Git in a trusted workspace, so your signing configuration and hooks still apply.

## Understand the arrows beside the branch

Ahead and behind counts compare your branch with the last fetched upstream. Both can read zero while newer commits exist on the remote.

Fetch from **Repository…** or run **Git: Configure Auto Fetch**. Automatic fetching is off by default. When enabled, the default interval is three minutes for visible, trusted repositories while DotDir is focused and Git is idle.

See the [manual](../guide.md#git-source-control) for branch switching, history and stashes.
