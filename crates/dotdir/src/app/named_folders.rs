use super::*;
use crate::path_input::{PathSuggestion, resolve_relative};
use std::collections::BTreeMap;

pub(super) type Aliases = BTreeMap<String, String>;
pub(super) fn parts(value: &str) -> (&str, &str) {
    value.split_at(value.find(['/', '\\']).unwrap_or(value.len()))
}
pub(super) fn matching<'a>(
    aliases: &'a Aliases,
    name: &str,
) -> impl Iterator<Item = (&'a String, &'a String)> {
    let prefix = name.to_lowercase();
    aliases
        .iter()
        .filter(move |(k, _)| k.to_lowercase().starts_with(&prefix))
}
fn lookup<'a>(
    aliases: &'a Aliases,
    name: &str,
    abbreviate: bool,
) -> anyhow::Result<Option<&'a str>> {
    if let Some(v) = aliases.get(name) {
        return Ok(Some(v));
    }
    let mut matches =
        matching(aliases, name).filter(|(k, _)| abbreviate || k.eq_ignore_ascii_case(name));
    let first = matches.next();
    anyhow::ensure!(
        matches.next().is_none(),
        "Several folders match. Choose one from the list."
    );
    Ok(first.map(|(_, v)| v.as_str()))
}

impl DotDir {
    pub(crate) fn aliases(&self) -> Aliases {
        let mut aliases = self.declared_aliases.clone();
        for ext in &self.extensions {
            aliases.extend(ext.command_line.location_aliases.clone());
        }
        aliases.extend(self.settings.path_aliases.clone());
        aliases
    }
    pub(super) fn save_alias(
        &mut self,
        name: &str,
        path: Location,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || "-_.".contains(c)),
            "Use letters, numbers, dots, hyphens or underscores for the folder name"
        );
        let value = path.input_path();
        if let Some(old) = lookup(&self.aliases(), name, false)? {
            anyhow::ensure!(
                old == value,
                "{name} already points to {old}. Choose another name or edit pathAliases in Settings."
            );
            return Ok(());
        }
        self.update_shared_settings(
            |s| {
                s.path_aliases.insert(name.into(), value.clone());
            },
            cx,
        )?;
        self.line_state.invalidate();
        self.status = crate::tr!(
            "named-folders-save-alias-saved",
            name = name.to_string(),
            value = value.to_string()
        );
        Ok(())
    }
    pub(crate) fn bookmark_location(&self, value: &str) -> anyhow::Result<Location> {
        if !value.contains("!/") && !value.starts_with('@') {
            return self.resolve_directory(value, true);
        }
        let mut pieces = value.split("!/");
        let first = pieces.next().unwrap();
        let mut location = if let Some(path) = ProviderPath::parse(first)? {
            self.filesystems.check(&path)?;
            Location::Provider(path)
        } else {
            self.resolve_path(first).into()
        };
        for member in pieces {
            let format = ARCHIVE_FORMATS
                .for_path(location.name_path())
                .context("Unsupported bookmark archive")?;
            location = resolve_relative(&Archive::mount_location(location, format)?, member)?;
        }
        Ok(location)
    }
    pub(super) fn alias_target(
        &self,
        value: &str,
        abbreviate: bool,
    ) -> anyhow::Result<Option<Location>> {
        let Some(value) = value.strip_prefix('@') else {
            return Ok(None);
        };
        let (name, tail) = parts(value);
        let aliases = self.aliases();
        let Some(base) = lookup(&aliases, name, abbreviate)? else {
            return Ok(None);
        };
        let base = self.bookmark_location(base)?;
        Ok(Some(resolve_relative(
            &base,
            tail.trim_start_matches(['/', '\\']),
        )?))
    }
    pub(super) fn named_path_options(
        &self,
        fragment: &str,
    ) -> anyhow::Result<Option<Vec<PathSuggestion>>> {
        let Some(query) = fragment.strip_prefix('@') else {
            return Ok(None);
        };
        if !parts(query).1.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            matching(&self.aliases(), query)
                .map(|(name, path)| PathSuggestion {
                    label: format!("@{name}    {path}"),
                    value: format!("@{name}/"),
                    folder: true,
                })
                .collect(),
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::{Aliases, lookup, parts};
    #[test]
    fn exact_alias_wins_and_ambiguous_abbreviations_never_navigate() {
        let a = Aliases::from([
            ("work".into(), "one".into()),
            ("workshop".into(), "two".into()),
        ]);
        assert_eq!(lookup(&a, "work", true).unwrap(), Some("one"));
        assert!(lookup(&a, "wo", true).is_err());
        assert_eq!(lookup(&a, "works", true).unwrap(), Some("two"));
        assert_eq!(lookup(&a, "works", false).unwrap(), None);
        assert_eq!(parts("work/src"), ("work", "/src"));
    }
}
