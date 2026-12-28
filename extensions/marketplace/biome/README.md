# Biome for DotDir

See Biome diagnostics alongside TypeScript or your web language server. Use **Format Code With…** to choose Biome, or select `dotdirfm.biome` as your default formatter.

Install the Biome 2 CLI on PATH or set **biome.server.path** in user settings to its absolute path. Enable the WebAssembly runtime, Biome and a primary language extension. Trust the project before running tools. This package never installs npm dependencies or runs a workspace copy automatically.

A nearby `biome.json`, `biome.jsonc` or a dependency on `@biomejs/biome` in the closest package.json activates the service. In a monorepo the closest matching directory wins. Biome applies your configuration, including file overrides. Disable the extension to keep only your primary service.

This is an independent Zed SDK 0.7.0 component. We reviewed [biome-zed 0.3.2](https://github.com/biomejs/biome-zed/tree/23fe34e40fc8e3442b4bfbb1bc666b2da756ab06) (MIT). Its npm installation and project binary execution require broader permissions. No upstream guest code or Biome executable ships here. See the included Apache-2.0 license and Rust dependency notices.
