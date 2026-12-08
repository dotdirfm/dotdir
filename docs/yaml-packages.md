# Single-manifest DotDir packages

New archives carry one declaration at `extension/extension.yaml`. The outer XML
envelope identifies the target platform. Native packages and adapter updates
carry `extension.sig`, an Ed25519 signature over the provider or adapter domain,
the bytes `yaml\0`, and the exact YAML bytes. The declaration binds executable
digests. Reformatting it invalidates the signature.

The registry generates its JSON discovery response at import time. DotDir
projects the same metadata into memory for existing services. VSIX extensions
still use package.json. Older signed DotDir packages retain their original
verification path. Deploy the YAML-aware registry importer and release a
compatible desktop before publishing new packages.
