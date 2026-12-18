use crate::{
    advisory::{Advisory, Reports},
    network::{Metadata, Release},
    project::Dependency,
};
use lsp_types::{Position, Range};
use node_semver::{Range as Requirement, Version};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub inlay_hints: String,
    pub registry: bool,
    pub audit: bool,
    pub osv_fallback: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            inlay_hints: "all".into(),
            registry: true,
            audit: true,
            osv_fallback: false,
        }
    }
}

#[derive(Default)]
pub enum Audit {
    #[default]
    Off,
    Pending,
    Unavailable,
    Checked(Arc<Reports>),
}

pub struct Item {
    pub dep: Dependency,
    pub meta: Option<Arc<Metadata>>,
    pub audit: Audit,
    pub failed: bool,
}

fn prefix(s: &str) -> &str {
    if s.starts_with(['^', '~']) {
        &s[..1]
    } else {
        ""
    }
}

fn display(v: Option<&Version>) -> String {
    v.map_or_else(|| "—".into(), ToString::to_string)
}

fn markdown(s: &str) -> String {
    s.chars()
        .take(240)
        .filter(|c| !c.is_control())
        .fold(String::new(), |mut acc, ch| {
            if ch.is_ascii_punctuation() {
                acc.push('\\')
            }
            acc.push(ch);
            acc
        })
}

impl Item {
    fn reports(&self) -> &[Advisory] {
        match &self.audit {
            Audit::Checked(items) => items.get(&self.dep.name).map_or(&[], Vec::as_slice),
            _ => &[],
        }
    }
    fn affected(&self, v: &Version) -> bool {
        self.reports().iter().any(|a| a.affects(v))
    }

    fn stable(&self) -> impl DoubleEndedIterator<Item = &Version> {
        self.meta
            .iter()
            .flat_map(|m| &m.releases)
            .filter(|r| {
                r.deprecated.is_none()
                    && r.version.pre_release.is_empty()
                    && !self.affected(&r.version)
            })
            .map(|r| &r.version)
    }
    fn latest(&self) -> Option<&Version> {
        let meta = self.meta.as_ref()?;
        meta.tags.get("latest").or_else(|| self.stable().next())
    }
    fn compatible(&self) -> Option<&Version> {
        let range = Requirement::parse(self.dep.requirement()).ok()?;
        self.stable().find(|v| range.satisfies(v))
    }
    fn update(&self) -> Option<&Version> {
        let v = self.compatible()?;
        let spec = &self.dep.spec;
        let floor = Version::parse(spec.strip_prefix(prefix(spec))?).ok()?;
        (v > &floor && self.dep.versions().all(|installed| v >= installed)).then_some(v)
    }
    fn fix(&self) -> Option<&Version> {
        let floor = self.dep.versions().max()?;
        if !self.dep.versions().any(|v| self.affected(v)) {
            return None;
        }
        let requested = Requirement::parse(self.dep.requirement())
            .ok()
            .and_then(|r| r.min_version());
        self.stable()
            .rev()
            .find(|v| *v >= floor && requested.as_ref().is_none_or(|min| *v >= min))
    }
    fn release(&self, v: &Version) -> Option<&Release> {
        self.meta
            .as_ref()?
            .releases
            .iter()
            .find(|r| &r.version == v)
    }
    fn mismatch(&self, v: &Version) -> bool {
        Requirement::parse(self.dep.requirement()).is_ok_and(|r| !r.satisfies(v))
    }

    pub fn hint(&self, mode: &str, range: Range) -> Option<Value> {
        let d = &self.dep;
        if mode == "off" || d.span.end < range.start || d.span.end > range.end {
            return None;
        }
        if d.catalog_entry {
            let compatible = self.update();
            let latest = self.latest();
            let mut labels = vec![];
            if let Some(v) = compatible {
                labels.push(format!("→ {v}"))
            }
            if let Some(v) = latest
                && Some(v) != compatible
                && self.mismatch(v)
            {
                labels.push(crate::tr!("features-hint-latest", v = v.to_string()))
            }
            return (!labels.is_empty()).then(
                || json!({"position":d.span.end,"label":labels.join(" · "),"paddingLeft":true}),
            );
        }
        let current = d.installed.as_ref().or(d.locked.as_ref());
        let mut parts = vec![];
        if let Some(v) = &d.installed {
            parts.push(v.to_string())
        } else {
            parts.push(tr_static!("features-hint-not-installed").into())
        }
        let mut changed = d.installed.is_none();
        if let Some(v) = &d.locked
            && Some(v) != d.installed.as_ref()
        {
            parts.push(crate::tr!("features-hint-locked", v = v.to_string()));
            changed = true;
        }
        if d.versions().any(|v| self.mismatch(v)) {
            changed = true;
            parts.push(tr_static!("features-hint-outside-range").into());
        }
        if d.versions().any(|v| self.affected(v)) {
            changed = true;
            parts.push(self.fix().map_or_else(
                || tr_static!("dependency-status-vulnerable").into(),
                |v| crate::tr!("features-hint-vulnerable", v = v.to_string()),
            ));
        } else {
            let compatible = self.compatible();
            if let Some(v) = compatible
                && current.is_some_and(|c| v > c)
            {
                changed = true;
                parts.push(format!("→ {v}"));
            }
            if let Some(v) = self.latest()
                && current.is_some_and(|c| v > c)
                && Some(v) != compatible
            {
                changed = true;
                parts.push(crate::tr!("features-hint-latest", v = v.to_string()));
            }
        }
        if d.versions()
            .any(|v| self.release(v).is_some_and(|r| r.deprecated.is_some()))
        {
            changed = true;
            parts.push("deprecated".into())
        }
        if !changed && mode == "updates" {
            return None;
        }
        Some(json!({"position":d.span.end,"label":parts.join(" · "),"paddingLeft":true}))
    }

    pub fn diagnostics(&self) -> Vec<Value> {
        let mut items = vec![];
        let d = &self.dep;
        for v in d.versions() {
            let source = if Some(v) == d.installed.as_ref() {
                if Some(v) == d.locked.as_ref() {
                    tr_static!("features-diagnostics-installed-and-locked")
                } else {
                    tr_static!("dependency-status-installed")
                }
            } else {
                tr_static!("dependency-status-locked")
            };
            let diagnostic = |message: String, severity, code: &str| {
                json!({
                    "range":d.value,"source":"npm","severity":severity,"code":code,
                    "message":format!("{} {v} ({source}) {message}",d.name)
                })
            };
            for a in self.reports().iter().filter(|a| a.affects(v)) {
                let fix = self.fix().map_or_else(
                    || {
                        if self.meta.is_none() {
                            "".into()
                        } else {
                            tr_static!("features-diagnostics-no-newer-stable-fix-found").into()
                        }
                    },
                    |v| crate::tr!("features-diagnostics-suggested-fix", v = v.to_string()),
                );
                let mut issue = diagnostic(
                    format!("— {}: {}. {fix}", a.severity, a.title),
                    if matches!(a.severity.as_str(), "critical" | "high") {
                        1
                    } else {
                        2
                    },
                    "vulnerability",
                );
                if let Some(url) = &a.url {
                    issue["codeDescription"] = json!({"href":url.as_str()});
                }
                items.push(issue);
            }
            if self.mismatch(v) {
                items.push(diagnostic(
                    crate::tr!(
                        "features-diagnostics-does-not-satisfy",
                        range = d.requirement().to_string()
                    ),
                    2,
                    "range",
                ))
            }
            if let Some(msg) = self.release(v).and_then(|r| r.deprecated.as_deref()) {
                items.push(diagnostic(
                    crate::tr!("features-diagnostics-is-deprecated", msg = msg.to_string()),
                    2,
                    "deprecated",
                ));
            }
        }
        items
    }

    pub fn hover(&self) -> Value {
        let d = &self.dep;
        let mut lines = vec![
            format!("**{}**", markdown(&d.name)),
            crate::tr!(
                "features-hover-requested-installed-locked",
                requested = (markdown(d.requirement())).to_string(),
                installed = display(d.installed.as_ref()),
                locked = (display(d.locked.as_ref())).to_string()
            ),
        ];
        if d.catalog_entry {
            lines.truncate(1);
            lines.push(crate::tr!(
                "features-hover-catalog-version",
                version = (markdown(&d.spec)).to_string()
            ));
        } else if d.catalog.is_some() {
            lines.push(
                tr_static!("features-hover-edit-the-shared-version-in-pnpm-workspace-yaml").into(),
            );
        }
        if d.local {
            lines.push(
                tr_static!("features-hover-local-or-non-registry-specification-registry-checks")
                    .into(),
            )
        } else if let Some(reg) = &d.registry {
            lines.push(crate::tr!(
                "features-hover-registry",
                url = (markdown(reg.base.as_str())).to_string()
            ));
            if reg.public() {
                lines.push(crate::tr!(
                    "features-hover-view-on-npm-https-www-npmjs-com-package",
                    package = d.name.to_string()
                ))
            }
            if self.failed {
                lines.push(tr_static!("features-hover-version-metadata-unavailable").into())
            }
        } else {
            lines.push(
                tr_static!("features-hover-registry-configuration-unavailable-check-npmrc").into(),
            )
        }
        if self.meta.is_some() {
            lines.push(crate::tr!(
                "features-hover-compatible-latest",
                compatible = (display(self.compatible())).to_string(),
                latest = (display(self.latest())).to_string()
            ));
        }
        match &self.audit {
            Audit::Unavailable => lines.push(
                tr_static!("features-hover-advisories-unavailable-versions-have-not-been").into(),
            ),
            Audit::Pending => lines.push(tr_static!("features-hover-checking-advisories").into()),
            Audit::Checked(_) => {
                for a in self
                    .reports()
                    .iter()
                    .filter(|a| d.versions().any(|v| a.affects(v)))
                {
                    let mut line = format!("**{}** {}", markdown(&a.severity), markdown(&a.title));
                    if let Some(url) = &a.url {
                        line.push_str(&format!(" [Advisory](<{}>)", url.as_str()))
                    }
                    lines.push(line);
                }
                if let Some(v) = self.fix() {
                    lines.push(crate::tr!(
                        "features-hover-suggested-fix-reinstall-dependencies",
                        v = v.to_string()
                    ))
                } else if !d.versions().any(|v| self.affected(v)) {
                    lines.push(
                        tr_static!("features-hover-no-advisories-reported-for-the-resolved").into(),
                    )
                }
            }
            Audit::Off => lines.push(tr_static!("features-hover-advisory-check-skipped").into()),
        }
        json!({"range":d.span,"contents":{"kind":"markdown","value":lines.join("\n\n")}})
    }

    pub fn complete(&self, pos: Position) -> Vec<Value> {
        let d = &self.dep;
        if pos < d.value.start || pos > d.value.end || d.catalog.is_some() {
            return vec![];
        }
        let Some(m) = &self.meta else { return vec![] };
        let prefix = prefix(&d.spec);
        let mut results = vec![];
        let mut push = |label: String, detail: String, deprecated: bool, priority: u8| {
            let index = results.len();
            results.push(
                json!({"label":label,"kind":12,"sortText":format!("{priority}{index:06}"),"detail":detail,
                "deprecated":deprecated,"textEdit":{"range":d.value,"newText":label}}),
            )
        };
        for (tag, v) in &m.tags {
            push(
                tag.clone(),
                format!("dist-tag → {v}"),
                self.affected(v) || self.release(v).is_some_and(|r| r.deprecated.is_some()),
                if tag == "latest" { 1 } else { 3 },
            )
        }
        let latest = self.latest();
        for r in &m.releases {
            let mut details = vec![];
            if let Some(date) = &r.date {
                details.push(date.to_owned())
            }
            if !r.version.pre_release.is_empty() {
                details.push("prerelease".into())
            }
            if let Some(reason) = &r.deprecated {
                details.push(format!("deprecated: {reason}"))
            }
            let affected = self.affected(&r.version);
            if affected {
                details.push(tr_static!("features-complete-known-vulnerability").into())
            }
            if Some(&r.version) == latest {
                details.push("latest".into())
            }
            push(
                format!("{prefix}{}", r.version),
                details.join(" · "),
                affected || r.deprecated.is_some(),
                if affected || r.deprecated.is_some() {
                    5
                } else if Some(&r.version) == latest {
                    0
                } else if r.version.pre_release.is_empty() {
                    2
                } else {
                    4
                },
            )
        }
        results
    }
}

pub fn actions(uri: &str, version: i64, items: &[Item], target: Range) -> Vec<Value> {
    let mut list = vec![];
    let mut edits = vec![];
    let mut matched = false;
    for item in items {
        let d = &item.dep;
        if d.local || d.catalog.is_some() || matches!(item.audit, Audit::Pending) {
            continue;
        }
        let replace = |v: &Version| format!("{}{v}", prefix(&d.spec));
        let edit = |value: String| json!({"range":d.value,"newText":value});
        if let Some(v) = item.update() {
            edits.push(edit(replace(v)))
        }
        if d.span.end < target.start || d.span.start > target.end {
            continue;
        }
        matched = true;
        let mut offered = std::collections::HashSet::new();
        let mut add = |title: &str, value: String, preferred: bool| {
            if value != d.spec && offered.insert(value.clone()) {
                list.push(action(
                    uri,
                    version,
                    format!("{title} {} → {value}", d.name),
                    vec![edit(value)],
                    preferred,
                ));
            }
        };
        if let Some(v) = item.fix() {
            add(
                tr_static!("features-actions-fix-reported-vulnerabilities-in"),
                replace(v),
                true,
            )
        }
        if let Some(v) = item.update() {
            add(
                tr_static!("features-actions-update-within-range"),
                replace(v),
                false,
            )
        }
        if let Some(v) = item.latest()
            && !item.affected(v)
            && item
                .release(v)
                .is_some_and(|r| r.deprecated.is_none() && r.version.pre_release.is_empty())
            && d.versions().all(|curr| v >= curr)
        {
            add(
                tr_static!("features-actions-update-to-latest"),
                replace(v),
                false,
            );
        }
        if let Some(v) = d.installed.as_ref().or(d.locked.as_ref())
            && !item.affected(v)
        {
            add(tr_static!("features-actions-pin"), v.to_string(), false)
        }
    }
    if matched && !edits.is_empty() {
        list.push(action(
            uri,
            version,
            tr_static!("features-actions-update-all-compatible-dependencies").into(),
            edits,
            false,
        ))
    }
    list
}

fn action(uri: &str, version: i64, title: String, edits: Vec<Value>, preferred: bool) -> Value {
    json!({"title":title,"kind":"quickfix","isPreferred":preferred,
        "edit":{"documentChanges":[{"textDocument":{"uri":uri,"version":version},"edits":edits}]}})
}
