use crate::network::Http;
use node_semver::{Range, Version};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use url::Url;

pub type Versions = BTreeMap<String, Vec<String>>;
pub type Reports = BTreeMap<String, Vec<Advisory>>;

pub struct Advisory {
    pub title: String,
    pub severity: String,
    pub url: Option<Url>,
    affected: Range,
}

impl Advisory {
    pub fn affects(&self, v: &Version) -> bool {
        self.affected.satisfies(v)
    }
}

#[derive(Deserialize)]
struct Report {
    title: String,
    severity: String,
    url: Option<String>,
    vulnerable_versions: String,
}

pub fn parse(data: &[u8]) -> Option<Reports> {
    let reports: BTreeMap<String, Vec<Report>> = serde_json::from_slice(data).ok()?;
    reports
        .into_iter()
        .map(|(name, items)| {
            let list = items
                .into_iter()
                .map(|a| {
                    Some(Advisory {
                        title: a.title,
                        severity: a.severity,
                        url: a
                            .url
                            .and_then(|s| Url::parse(&s).ok())
                            .filter(|u| u.scheme() == "https"),
                        affected: Range::parse(a.vulnerable_versions).ok()?,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some((name, list))
        })
        .collect()
}

// OSV describes disjoint half-open intervals. Keep all of them so a fix for
// one release line cannot accidentally land in a second affected range.
fn osv_range(vuln: &Value, name: &str) -> Option<Range> {
    let mut parts = vec![];
    for item in vuln["affected"].as_array()? {
        if item["package"]["name"] != name || item["package"]["ecosystem"] != "npm" {
            continue;
        }
        for range in item["ranges"].as_array().into_iter().flatten() {
            if range["type"] != "SEMVER" && range["type"] != "ECOSYSTEM" {
                continue;
            }
            let mut start = None;
            for event in range["events"].as_array()? {
                if let Some(v) = event["introduced"].as_str() {
                    start = Some(if v == "0" {
                        String::new()
                    } else {
                        format!(">={v} ")
                    });
                } else {
                    let end = if let Some(v) = event["fixed"].as_str() {
                        format!("<{v}")
                    } else {
                        format!("<={}", event["last_affected"].as_str()?)
                    };
                    parts.push(format!("{}{end}", start.take()?));
                }
            }
            if let Some(s) = start {
                parts.push(if s.is_empty() { "*".into() } else { s })
            }
        }
        for version in item["versions"].as_array().into_iter().flatten() {
            parts.push(Version::parse(version.as_str()?).ok()?.to_string());
        }
    }
    if parts.is_empty() {
        return None;
    }
    Range::parse(parts.join(" || ")).ok()
}

pub async fn osv(http: &Http, name: &str, versions: &[String]) -> Option<Vec<Advisory>> {
    let mut list = vec![];
    let mut ids = std::collections::HashSet::new();
    for version in versions {
        let request = http.client.post("https://api.osv.dev/v1/query");
        let body = json!({"package":{"ecosystem":"npm","name":name},"version":version});
        let data: Value = serde_json::from_slice(&http.post(request, &body).await?).ok()?;
        if !data.is_object() || data.get("next_page_token").is_some() {
            return None;
        }
        for item in data["vulns"].as_array().into_iter().flatten() {
            if item.get("withdrawn").is_some() {
                continue;
            }
            let id = item["id"].as_str()?;
            if !ids.insert(id.to_string()) {
                continue;
            }
            let affected = osv_range(item, name)?;
            if !affected.satisfies(&Version::parse(version).ok()?) {
                return None;
            }
            let mut url = Url::parse("https://osv.dev/vulnerability").ok()?;
            url.path_segments_mut().ok()?.push(id);
            list.push(Advisory {
                title: item["summary"].as_str().unwrap_or(id).to_string(),
                severity: item["database_specific"]["severity"]
                    .as_str()
                    .unwrap_or("unknown")
                    .to_lowercase(),
                url: Some(url),
                affected,
            });
        }
    }
    Some(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn osv_disjoint_ranges_exclude_patched_versions() {
        let record = json!({"affected":[{"package":{"name":"demo","ecosystem":"npm"},"ranges":[{"type":"SEMVER","events":[{"introduced":"0"},{"fixed":"1.2.4"},{"introduced":"2.0.0"},{"fixed":"2.1.0"}]}]}]});
        let range = osv_range(&record, "demo").unwrap();
        for (v, want) in [
            ("1.2.3", true),
            ("1.2.4", false),
            ("2.0.2", true),
            ("2.1.0", false),
        ] {
            assert_eq!(range.satisfies(&Version::parse(v).unwrap()), want)
        }
        assert!(osv_range(&record, "other").is_none());
    }
}
