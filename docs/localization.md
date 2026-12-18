# Localizing DotDir

Open **F1 → Configure Display Language** or use **Display Language** under **Appearance** in DotDir user settings. Both write `vscode.locale` in the profile's `settings.json`. **System Default** removes the override. Restart after changing it. The equivalent JSON for Russian is shown below.

```json
{"vscode": {"locale": "ru"}}
```

English is the source language. Russian and Simplified Chinese are available for the first migrated Git workflows. Existing screens continue to use English until migrated. The app and each Rust extension compile their own Fluent resources. A missing message falls back through parent locales to English. The desktop passes its locale to native provider workers in `DOTDIR_LOCALE`.

## Write once in English

Add a complete message to `crates/dotdir/locales/en.ftl` and call it with `crate::tr!("key", name = value)`. Use short, stable keys. Place a single-hash translator comment immediately above each entry. Explain what the user sees and what a button does. Describe variables, limits and text that should stay literal. For example, these English labels can translate differently.

```ftl
# Button on the file search completion notice. Dismisses the notice.
search-complete-dismiss = OK

# Button in the encoding dialog. Applies the selected encoding and reopens the file.
encoding-apply = OK

# Search result summary. $count is the number of matching files.
search-results = { $count ->
    [one] One matching file
   *[other] { $count } matching files
    }
```

A Russian translator might use “Закрыть” for the first button and “Применить” for the second. Pass an integer to `crate::tr!("search-results", count = count)` so translators can select their own plural categories. Keep icons and shortcuts outside translated prose. Use a semantic Cancel button even if its label changes.

## Extension authors

For Rust, add a dependency on `dotdir-i18n` or use `dotdir_extension_api::i18n`. Declare the catalog at the library or executable crate root and put `locales/en.ftl` beside `Cargo.toml`.

```rust
use dotdir_extension_api::i18n::{catalog, tr};
catalog!();
```

Use `crate::tr!` in submodules. Add `locales/ru.ftl` and `locales/zh-CN.ftl` when available and change the declaration to `catalog!("ru", "zh-CN");`. The Git extension demonstrates this pattern. Rebuild the worker after editing its catalog. Never parse translated prose to decide which action to take.

For command titles, setting descriptions and other manifest labels, use `%key%` references. Supply `package.nls.json` with English entries like the one below. Put translation strings in `package.nls.ru.json` and `package.nls.zh-cn.json`. List the JSON files in the native manifest's `native.assets` so they are packaged. Leave command IDs, enum values and configuration keys unchanged.

```json
{"fetch.title":{"message":"Auto Fetch","comment":["Title of the automatic Git fetch setting."]}}
```

VS Code extensions continue to use their own `package.nls.*.json` and `bundle.l10n.*.json` resources.

## Review a change

Run `cargo test --locked -p dotdir-i18n -- --nocapture` to parse catalogs, check English context, compare placeholders and check Rust calls. Run `python3 scripts/check-i18n.py HEAD` from the repository root for manifest checks and a review of tracked changes. CI compares with the pull request base. Missing translations and possibly stale translations are warnings. The UI literal scan catches common cases only. Review the UI manually for clipping, fallback text, keyboard behavior and accessibility.

For a translation pass, compare each English entry and comment with the target language. Preserve variables, use the appropriate plural categories, and ask a fluent speaker to review wording in context. Keep uncertain entries in English through fallback. A translated subset does not imply coverage of the whole application.

### Unicode warnings

**F1 → Inspect Unicode Warnings** reports up to 16 suspicious characters in the
selected filename or current editor line (first 256 Ki characters). Editor
markers are display-only and limited to 256 per viewport and its scroll margin.
Checks look for direction controls, hidden characters and common lookalikes
in a word mixing Latin with Cyrillic or Greek. A different script from the UI
language is fine. These checks are heuristics and do not catch every spoof.

In the user configuration map, set `"dotdir.unicodeWarnings": {"editor": "а", "files": false}`
to allow Cyrillic small a in editor text and disable extra filename checks.
Either scope accepts a string of allowed characters or false. Built-in filename
escaping and launch safety checks remain active. Project files cannot grant
themselves exceptions.
