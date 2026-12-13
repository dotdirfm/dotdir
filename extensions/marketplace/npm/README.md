# npm Dependency Manager

Check a dependency where you declare it. Open `package.json` in a trusted local project and place the cursor inside a version string. The completion list shows published versions and tags, release dates when available, prereleases and deprecations. Choosing a version keeps an existing `^` or `~` prefix.

This native DotDir extension runs alongside **JSON Language Service**. Enable **YAML** with the native provider for completion in `pnpm-workspace.yaml`. The extension runs without Node.js.

## Read the hints

For example, a dependency declared as `"^1.0.0"` might show **1.1.0 · locked 1.2.0 · → 1.3.0 · latest 2.0.0**. That means the installed package is behind the lockfile, the range allows 1.3.0 and the latest release is outside the range.

Hover over a dependency to compare the requested, installed, locked, compatible and latest versions. Dependency Manager checks direct entries in `dependencies`, `devDependencies`, `optionalDependencies` and `peerDependencies`. It looks for the nearest installed package under `node_modules` and resolves npm lockfiles and pnpm workspace importers independently.

An advisory identifies which installed or locked version is affected. When possible, the extension suggests a stable, non-deprecated release outside the reported affected ranges. If a registry lacks an advisory service, the hover reports that checks are unavailable. A missing installation and lock entry leave no resolved version to check. Use your package manager's full audit for transitive dependencies.

## Update a version

Use **Code Actions** on a dependency to pin its resolved version, raise the minimum within a simple range, choose the latest release or apply a suggested security fix. Review major version changes before accepting. **Update all compatible dependencies** applies the eligible range updates in one edit.

The extension only proposes edits to the open document. Save it and run your usual install command to update the lockfile and installed packages.

## Edit pnpm catalogs

Complete versions directly in either kind of catalog in `pnpm-workspace.yaml`.

```yaml
catalog:
  lodash: ^4.17.21
catalogs:
  frontend:
    '@org/ui': '~2.0.0'
```

Completion preserves quotes and comments. In `package.json`, references such as `catalog:` and `catalog:frontend` resolve through the saved workspace file. Quick fixes leave the references intact so the project can keep sharing the same version.

## Registry and privacy

The default is the public npm registry. Project and user `.npmrc` files can set `registry` and `@scope:registry`. The extension also reads pnpm workspace registry mappings and the npm registry and user-config environment overrides. Use HTTPS for remote registries. HTTP is allowed on loopback for local mirrors.

For example, place this in your **user** `.npmrc` and supply the token through your environment.

```ini
@org:registry=https://packages.example.org/npm/
//packages.example.org/npm/:_authToken=${NPM_TOKEN}
```

Credentials use the closest matching host and path. Environment variables expand only in user configuration. Registry requests do not follow redirects. Package metadata requests contain package names. Advisory requests group direct package names and resolved versions by their configured registry. A private registry failure does not trigger a retry on npmjs. Local, workspace, Git and other non-registry specifications skip network checks.

In **F9**, search for `npmDependencies` to configure the extension.

| Setting | Default | Effect |
| --- | --- | --- |
| `npmDependencies.inlayHints` | `all` | Choose `all`, `updates` or `off`. DotDir's editor inlay hints must also be enabled. |
| `npmDependencies.registry` | `true` | Disable for local inspection without network requests. |
| `npmDependencies.audit` | `true` | Check installed and locked direct dependencies with the registry's bulk advisory endpoint. |
| `npmDependencies.osvFallback` | `false` | If the public npm advisory request fails, query OSV only for unscoped versions confirmed by anonymous public npm metadata. |
