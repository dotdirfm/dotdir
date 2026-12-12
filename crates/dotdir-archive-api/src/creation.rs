//! Owned manifest data. Intern once per registered format, alongside FormatInfo.
use super::*;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct CreationSpec {
    name: String,
    suffix: String,
    fields: Vec<Field>,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Field {
    id: String,
    label: String,
    default: String,
    kind: Kind,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Choice(Vec<Item>),
    Text,
    Secret,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Item {
    value: String,
    label: String,
    suffix: Option<String>,
}
impl CreationSpec {
    pub fn from_manifest(raw: &str) -> Result<Self> {
        let m: serde_json::Value = serde_saphyr::from_str(raw)?;
        let spec: Self =
            serde_json::from_value(m["contributes"]["archiveFormat"]["creation"].clone())?;
        spec.validate()?;
        Ok(spec)
    }
    pub fn validate(&self) -> Result<()> {
        let valid = |s: &str| {
            !s.is_empty()
                && s.len() <= 128
                && !s.starts_with('.')
                && !s.contains(['/', '\\', ':', '\0'])
        };
        ensure!(
            !self.name.trim().is_empty() && valid(&self.suffix) && self.fields.len() <= 32,
            "Invalid creation descriptor"
        );
        let mut ids = std::collections::BTreeSet::new();
        for f in &self.fields {
            ensure!(
                !f.id.is_empty() && ids.insert(&f.id) && !f.label.is_empty(),
                "Invalid creation field"
            );
            match &f.kind {
                Kind::Choice(items) => ensure!(
                    items.iter().any(|i| i.value == f.default)
                        && items.iter().all(|i| i.suffix.as_deref().is_none_or(valid)),
                    "Invalid archive choices"
                ),
                Kind::Secret => ensure!(f.default.is_empty(), "Secret fields cannot have defaults"),
                Kind::Text => (),
            }
        }
        Ok(())
    }
    pub fn intern(self) -> &'static Creation {
        Box::leak(Box::new(Creation {
            name: self.name.leak(),
            suffix: self.suffix.leak(),
            fields: self
                .fields
                .into_iter()
                .map(|f| OptionField {
                    id: f.id.leak(),
                    label: f.label.leak(),
                    default: f.default.leak(),
                    kind: match f.kind {
                        Kind::Secret => OptionKind::Secret,
                        Kind::Text => OptionKind::Text,
                        Kind::Choice(items) => OptionKind::Choice(
                            items
                                .into_iter()
                                .map(|i| Choice {
                                    value: i.value.leak(),
                                    label: i.label.leak(),
                                    suffix: i.suffix.map(|s| &*s.leak()),
                                })
                                .collect::<Vec<_>>()
                                .leak(),
                        ),
                    },
                })
                .collect::<Vec<_>>()
                .leak(),
        }))
    }
}
