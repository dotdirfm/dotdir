# Enterprise extension policies

Plan which extensions your organization will allow and distribute the same rules to Windows, macOS, and Linux machines.

Use DotDir 2.1 or later on managed machines. Verify the installed version with **F1 → DotDir: About**. Older binaries can ignore these controls.

## Pilot a private deployment

Start on one machine with a test profile. Keep a copy of the last working machine policy. The [private registry example](https://github.com/dotdirfm/dotdir/blob/main/packaging/enterprise/private.json) approves stable Go releases and routes both catalogs to one HTTPS origin.

1. Mirror the reviewed Go VSIX and its required dependencies in your Open VSX compatible registry. Replace `extensions.example.org` in both fields. Confirm that search, version metadata and asset URLs resolve on the internal network.
2. Review the manifest, including executable entry points and dependencies. Add a separate approval for each required dependency. For a locked deployment, populate the hash map below before rollout.
3. On Linux, install the complete JSON document. On Windows and macOS, serialize each top-level value separately as a JSON string under its matching machine key. The platform instructions below describe where to put them.
4. Open the organization report and check the registry and approvals. Install Go, then try an unlisted extension. Confirm rejection and check proxy logs for unexpected public requests.
5. Open a second window. Remove the Go approval while it is running. After refresh, check both windows and try its command again. Restore approval and verify that the command works.
6. For an upgrade, approve both reviewed versions and their hashes during rollout. Allow updates, install the new version and verify it before removing the old approval. For rollback, restore the previous policy and reinstall the earlier reviewed package. Keep the old archive until rollout succeeds.

For disconnected machines, set `AllowedMarketplaces` to `[]`, omit `Marketplace`, allow local VSIX installation and pin every archive. Preinstall required runtimes. Test a modified archive and a modified installed file as well as the original.

### Security boundary

Machine policy governs this DotDir installation. An approved extension runs with the user's permissions and can launch tools, read files and make network requests. Workspace Trust still applies. Protect the policy, executable and installed package directories with OS permissions. Verification detects changes at load time. It cannot prevent a concurrent writer from replacing files afterward, undo earlier execution or constrain another executable. Use application control and network rules where those guarantees matter.

## Write an approval list

Suppose your team approves stable releases of the Go extension and one specific version of an internal tool. Use extension IDs from the package manifest, such as `golang.go`. Display names can change.

```json
{
  "*": false,
  "golang.go": "stable",
  "example.internal-tools": ["1.4.2", "1.5.0@win32-x64"]
}
```

The matching order is extension ID, publisher ID, then `*`. Unmatched extensions are denied when a list is present. A publisher rule approves future extensions from that publisher too.

| Value | Intended effect |
| --- | --- |
| `true` | Allow all versions, including previews |
| `false` | Block the matching extensions |
| `"stable"` | Exclude prereleases |
| `["1.4.2"]` | Allow an exact version of one extension |
| `["1.5.0@win32-x64"]` | Allow that version for the specified package platform |

The format follows [VS Code extension policies](https://code.visualstudio.com/docs/enterprise/extensions). Deploy policies under DotDir's own application identity. An ID alone cannot establish who signed a package. Keep Workspace Trust enabled when working with unfamiliar projects.

## Try the rules in one profile

Search F9 for **Allowed Extensions** and edit the JSON
object in User settings. The key is `extensions.allowed`. A machine policy
replaces this value entirely. Workspace settings cannot grant exceptions.

DotDir selects the newest permitted installed version. Blocked packages stay
on disk so you can uninstall them. Built-in features remain available. Legacy
`extension.yaml` packages lack a VSIX publisher identity and are skipped when
an approval list is set. Use publisher IDs directly. Marketplace organization
aliases are not resolved.

When an approval list is active, imported color and file icon themes need a
package identity. Standalone theme files without a package manifest cannot load.
Revoking a theme switches all windows to the built-in fallback. DotDir retains
the saved choice and reloads it if approval returns. These checks use manifest
metadata and do not authenticate the package contents.

If an installed dependency is denied, DotDir excludes dependent extensions
and their contributed settings and grammars. The F1 report lists the dependency
chain. Extension packs group optional installs. Approving a pack does not approve
its members. The VS Code adapter can supply compatibility APIs for `vscode.git`
and `vscode.git-base`. Repository access through that bridge requires an approved,
enabled provider such as the **Git** marketplace extension.

## Block local VSIX installation

Set **Distribution** to a JSON string in Windows Group Policy or macOS forced
preferences. On Linux, put the same object under `Distribution` in policy.json.
Keep this value separate from `AllowedExtensions`.

```json
{
  "AllowLocalVSIX": false,
  "ExtensionPackageHashes": {
    "example.tools@1.0.0@universal": "REPLACE_WITH_64_HEX_DIGITS"
  }
}
```

With local installs disabled, approve the exact marketplace archive too.
Compute its SHA-256 from a reviewed copy using `shasum -a 256` or
`Get-FileHash -Algorithm SHA256`. Use the lowercase extension ID, exact version
and VSIX target platform. Omitted platforms use `universal`.

DotDir checks the local install path before opening the file and again before
publication. Marketplace installs retain the archive beside the extracted
extension. At discovery the machine hash authenticates that archive and DotDir
compares the installed files with a fresh extraction. This costs disk space
and startup time. Older installs without an archive must be uninstalled and
installed again. An empty hash list blocks all external packages in this mode.

A copied package can pass only if it reproduces the approved bytes and metadata.
This proves content equivalence, not the download route. Prevent local users
from changing running code with OS permissions. DotDir cannot sandbox approved
extensions, prevent same-user races or enforce policy in a different executable.

## Pin packages for offline installation

You can set `ExtensionPackageHashes` independently and leave `AllowLocalVSIX`
enabled. An explicit hash map is exhaustive. An empty map denies every external
package. Omit the map to return to ordinary approval rules when local installs
are enabled. Include every required dependency and each platform variant.

DotDir checks archive bytes before extraction, checks the exact identity before
publication, and verifies installed content at discovery and host startup.
Remove a hash to revoke that version. To recover a modified installation,
uninstall it and reinstall the reviewed archive. Keep writable extension data
outside package directories. The archive beside the package is untrusted and
must match the machine hash every time it is verified.

## Use a private marketplace

Set these fields in the machine **Distribution** object. Both catalog buttons
then use your registry, including search, details, downloads and update queries.
Serve the DotDir catalog API at the root of an HTTPS origin.

```json
{
  "Marketplace": "https://extensions.example.org",
  "AllowedMarketplaces": ["https://extensions.example.org"]
}
```

With no replacement, the built-in catalogs remain routed by publisher.
`AllowedMarketplaces` narrows those routes. An empty array disables catalog
network access. A replacement never falls back to a public catalog. Host
package files, checksums, icons and README images on the same origin. Managed
requests reject cross-origin redirects. Changing sources clears the visible
catalog and queued update state. Already started requests can finish.

Install the corporate CA in the operating system trust store. Use an HTTPS
reverse proxy with network access controls. Embedded URL credentials are
rejected. DotDir does not supply registry passwords or bearer tokens. Restrict
third-party extension traffic separately at the OS or network boundary.

## Windows Group Policy

1. Copy [DotDir.admx](https://github.com/dotdirfm/dotdir/blob/main/packaging/enterprise/DotDir.admx) into your PolicyDefinitions directory and [DotDir.adml](https://github.com/dotdirfm/dotdir/blob/main/packaging/enterprise/en-US/DotDir.adml) into its `en-US` subdirectory.
2. Under **Computer Configuration → Administrative Templates → DotDir**, enable **Allowed extensions**.
3. Paste the rules as a single JSON object. Apply Group Policy and inspect the resulting machine value.

```powershell
reg query HKLM\Software\Policies\DotDir /v AllowedExtensions /reg:64
```

The reader expects a `REG_SZ`. To withdraw the policy, select **Not Configured** and verify the value is gone.

## macOS device management

Adapt the [sample configuration profile](https://github.com/dotdirfm/dotdir/blob/main/packaging/enterprise/DotDir.mobileconfig) and distribute it through MDM. Set `AllowedExtensions` to a JSON string in the forced preferences for `dev.dotdir.native`. Ordinary user preferences are ignored. Remove the managed profile to withdraw the policy.

## Linux

Wrap the rules in an `AllowedExtensions` property as in [policy.json](https://github.com/dotdirfm/dotdir/blob/main/packaging/enterprise/policy.json). Install the file as root.

```sh
sudo install -d -o root -g root -m 0755 /etc/dotdir
sudo install -o root -g root -m 0644 policy.json /etc/dotdir/policy.json
```

Both the directory and file must be root-owned, with no group or public write access. Symbolic links are rejected. Remove the file to withdraw the policy.

## Inspect effective approvals

Run **F1 → DotDir: Show Organization Policies**. The report identifies the
machine policy source and shows whether machine rules, User settings or
neither control extension approvals. Reopen it after a refresh. If the source
cannot be read, check its permissions and JSON syntax. The dialog omits raw
parser errors because they can include sensitive input.

![Managed settings](https://raw.githubusercontent.com/dotdirfm/dotdir/a79d5edd86cba1c83f103e8ece59a5b4ae2ced2b/209/light-settings209.png)

![A blocked extension dependency in the policy report](https://raw.githubusercontent.com/dotdirfm/dotdir/b34db16a5967757697e76c08003f310f2def7620/207/chain207.png)

## Refresh and recovery

DotDir checks every 15 seconds and shares one policy across all windows. Changing profiles, portable storage, or workspace settings cannot change the machine policy source.

An absent policy leaves the machine unmanaged. An unreadable or invalid policy produces an empty approval list and a diagnostic on standard error. Correct the source and allow another refresh. On Linux, replace the file atomically to avoid a temporary gap.

Before deployment, test an approved extension, a blocked extension, and an already installed extension whose approval you revoke. Check the running version with **F1 → DotDir: About**.

## Control downloads and updates

Set these independent keys inside `Distribution`. Omitted keys leave the user's
preferences in effect. F1 → Organization Policies shows the effective controls.

- `AllowExtensionUpdates: false` blocks automatic and manual version changes.
  Queued work and pending approvals are discarded. Fresh installs are still
  possible. Pin exact versions or hashes to prevent uninstall and reinstall.
- `AllowNodeDownloads: false` blocks runtime downloads including mirrors.
  Compatible installed runtimes and verified offline archives remain usable.
- `UpdateMode` accepts `default` (periodic), `start` (startup), `manual`
  (explicit checks only), or `none` (also blocks installing staged updates).
  Cached packages can remain on disk and must pass signature and digest checks
  before use. F9 shows the managed value.

A policy refresh cannot recall requests already sent or an installer already
launched. Use an OS firewall to control third-party extension traffic.
