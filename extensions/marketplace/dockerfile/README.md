# Dockerfile for DotDir

Complete Dockerfile instructions, format builds and check for syntax errors.

Open `Dockerfile`, `Containerfile` or a `.dockerfile` file and type `FR` to insert a FROM instruction. This integration is for editing Dockerfiles. Docker Compose, debugging, running builds and installing Docker are outside its scope.

## Setup

Install and enable this extension in **F11 → .dir** with the shared WebAssembly Runtime 1.1 or later. Open a trusted project in DotDir 2.37 or newer.

DotDir looks for `docker-langserver` on your PATH. To override discovery, set `docker.server.path` in user settings to the absolute path of an executable. Otherwise use **Set up server** in F11 to approve the included server for this version. Setup uses Node.js 22.15 or newer and may offer a verified Node.js download. You can revoke permission with **Disable bundled server**.

The language server runs as a local process and may load workspace code. Only trust projects whose contents you know.

## Source and notices

The [upstream Dockerfile 0.3.0 source](https://github.com/zed-extensions/dockerfile/tree/b7654306705893d3617565443e1156ff956aacbe) is unchanged (Apache-2.0). DotDir pins the SDK in a standalone manifest. The optional server uses [dockerfile-language-server-nodejs 0.15.0](https://www.npmjs.com/package/dockerfile-language-server-nodejs/v/0.15.0) (MIT). The package includes dependency and Rust notices. Installation uses the DotDir marketplace.
