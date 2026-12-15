# DotDir contributor instructions

## User-facing text

- Localize new UI text, including tooltips, accessibility labels, prompts, validation errors and command titles. Migrate existing strings as you change their behavior.
- Use the owning package's `locales/en.ftl` and `crate::tr!` for Rust UI. Add an attached English `#` translator comment immediately above each message. Describe where it appears, what the action does, and the meaning of every variable.
- Choose stable keys by intent. Two buttons labeled “OK” can have different keys when one applies a choice and the other only dismisses a notice. Keep keyboard behavior and action IDs independent of the translated label.
- Translate complete messages. Pass named arguments, keep numeric counts numeric for Fluent plural rules, and use locale-aware date and number formatting. Keep identifiers, protocol values, user input and raw diagnostics intact.
- Allow longer text, different writing systems and RTL layouts. Keep original English command names searchable.
- Extensions own their catalogs. English alone is enough to ship. Preserve per-message fallback. See [the localization guide](docs/localization.md) for native workers, manifest labels and VS Code.
- Run `cargo test --locked -p dotdir-i18n -- --nocapture` and `python3 scripts/check-i18n.py` when changing UI. Review warnings and test the affected feature. Missing translations can be added separately.
