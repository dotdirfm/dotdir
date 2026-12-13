# Reviewing the Material Icons import

From the repository root with Node, npm, Python and PyYAML installed, run

```sh
npm ci --prefix extensions/marketplace/material-icons --ignore-scripts --no-audit --no-fund
python3 scripts/check-material-icons.py
python3 scripts/test-material-icons.py
python3 scripts/package-material-icons.py --out dist/icons
stage=$(mktemp -d)
python3 scripts/package-material-icons.py --stage "$stage/material-icons"
DOTDIR_TEST_MATERIAL="$stage/material-icons" cargo test --locked -p dotdir --lib material_port_loads -- --ignored
```

Only the npm install and update check need registry access. The generator is
pinned in the npm lockfile. The package contains only the generated manifests,
SVGs, a separate DotDir listing icon, provenance, documentation and license.
Building an archive does not trigger a registry release.

On a clean branch, review the upstream release diff before running
`python3 scripts/check-material-icons.py --prepare`. Check the changes to
`review.json` for asset hashes, pack mappings, settings and commands. Compare
the manifest output with the previous version for changed associations.
Check new third-party artwork and attribution separately before publication.
The importer stops on license changes. Submit the pin, lockfile and report
together for review. The DotDir package version is managed independently.
