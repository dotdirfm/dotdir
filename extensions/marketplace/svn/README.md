# Subversion for DotDir

Install the signed Subversion extension from the DotDir Marketplace or open its signed `.dotdirext` package. The Subversion command-line client (`svn`) must be available on PATH when DotDir starts. Enable the extension, open a folder inside an SVN working copy, and run **Source Control: Open** from DotDir's command palette. Trust the working copy before starting the provider.

The panel shows working-copy changes and conflicts. Open a file diff, schedule an unversioned file or directory with Add, schedule a missing path for deletion, revert a versioned file after confirmation, update the working copy, or commit its versioned changes. History loads on request. Click a revision to see its diff.

Commit applies to the whole working copy, including versioned property and scheduled directory changes. Add schedules a path with SVN. Git staging, stash, and remote controls are specific to Git. SVN operations are non-interactive and can use existing SVN credentials and configuration. Configure credentials with SVN outside DotDir if the server requires them.
