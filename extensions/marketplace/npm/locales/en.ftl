# Features · hint. $v is the package version.
features-hint-latest = latest { $v }

# Features · hint.
features-hint-not-installed = not installed

# Features · hint. $v is the package version.
features-hint-locked = locked { $v }

# Features · hint.
features-hint-outside-range = outside range

# Features · hint. $v is the package version.
features-hint-vulnerable = vulnerable → { $v }

# Features · diagnostics.
features-diagnostics-installed-and-locked = installed and locked

# Features · diagnostics.
features-diagnostics-no-newer-stable-fix-found = No newer stable fix found.

# Features · diagnostics. $v is the package version.
features-diagnostics-suggested-fix = Suggested fix: { $v }.

# Features · diagnostics. $range is the requested version range.
features-diagnostics-does-not-satisfy = does not satisfy { $range }.

# Features · diagnostics. $msg is the registry explanation.
features-diagnostics-is-deprecated = is deprecated: { $msg }

# Features · hover. $requested is the requested dependency version. $installed is the installed version or count. $locked is the pinned version.
features-hover-requested-installed-locked = Requested { $requested } · Installed { $installed } · Locked { $locked }

# Features · hover. $version is the version number.
features-hover-catalog-version = Catalog version { $version }

# Features · hover.
features-hover-edit-the-shared-version-in-pnpm-workspace-yaml = Edit the shared version in pnpm-workspace.yaml.

# Features · hover.
features-hover-local-or-non-registry-specification-registry-checks = Local or non-registry specification. Registry checks skipped.

# Features · hover. $url is the registry URL.
features-hover-registry = Registry { $url }

# Features · hover. $package is the package identifier.
features-hover-view-on-npm-https-www-npmjs-com-package = { "[" }View on npm](https://www.npmjs.com/package/{ $package })

# Features · hover.
features-hover-version-metadata-unavailable = Version metadata unavailable.

# Features · hover.
features-hover-registry-configuration-unavailable-check-npmrc = Registry configuration unavailable. Check .npmrc.

# Features · hover. $compatible is the newest matching version. $latest is the latest release.
features-hover-compatible-latest = Compatible { $compatible } · Latest { $latest }

# Features · hover.
features-hover-advisories-unavailable-versions-have-not-been = Advisories unavailable. Versions have not been verified.

# Features · hover.
features-hover-checking-advisories = Checking advisories…

# Features · hover. $v is the package version.
features-hover-suggested-fix-reinstall-dependencies = Suggested fix **{ $v }**. Reinstall dependencies after saving.

# Features · hover.
features-hover-no-advisories-reported-for-the-resolved = No advisories reported for the resolved versions.

# Features · hover.
features-hover-advisory-check-skipped = Advisory check skipped.

# Features · complete.
features-complete-known-vulnerability = known vulnerability

# Features · actions.
features-actions-fix-reported-vulnerabilities-in = Fix reported vulnerabilities in

# Features · actions.
features-actions-update-within-range = Update within range

# Features · actions.
features-actions-update-to-latest = Update to latest

# Features · actions.
features-actions-pin = Pin

# Features · actions.
features-actions-update-all-compatible-dependencies = Update all compatible dependencies

# State of one npm dependency in the version hint or diagnostic.
dependency-status-vulnerable = vulnerable

# State of one npm dependency in the version hint or diagnostic.
dependency-status-installed = installed

# State of one npm dependency in the version hint or diagnostic.
dependency-status-locked = locked
