# Docker Compose

Complete Compose keys alongside your YAML server. In a service definition type `im` and select `image:`. Supports `compose.yaml`, `docker-compose.yml`, either YAML suffix and variants such as `compose.dev.yaml`. Other YAML documents keep their usual providers.

Install **Docker Compose (Zed)** and enable a YAML language service. In a trusted project use **Set up server** to approve the included server with Node.js 22.15 or later. DotDir installs the shared WebAssembly Runtime. You can also use `docker-compose-langserver` on PATH or set `docker-compose.server.path` to an absolute executable in user settings.

**Disable bundled server** revokes approval. The server runs as a local process. Only trust projects whose contents you know. Docker is not required for completion.

## Sources and notices

DotDir's Apache-2.0 guest uses Zed SDK 0.7.0. The package includes [Microsoft Compose Language Service 1.0.0](https://github.com/microsoft/vscode-containers/tree/main/packages/compose-language-service) under MIT. Dependency and Rust notices accompany the package.
