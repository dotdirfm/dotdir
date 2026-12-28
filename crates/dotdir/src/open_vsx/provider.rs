//! F11 catalogs select entries. Only the host chooses package origins and
//! install transports, including for extension-contributed collections.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Provider {
    #[default]
    OpenVsx,
    DotDir,
    Zed,
    Collection {
        owner: String,
        ids: Vec<String>,
    },
}

impl Provider {
    pub fn for_id(id: &str) -> Self {
        match id
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "zed-catalog" | "zed-import" => Self::Zed,
            "dotdirfm" => Self::DotDir,
            _ => Self::OpenVsx,
        }
    }

    pub fn collection(owner: &str, values: &serde_json::Value) -> Option<Self> {
        let items = values.as_array().filter(|a| (1..=8).contains(&a.len()))?;
        let mut ids = Vec::new();
        for item in items {
            let id = item.as_str()?.to_ascii_lowercase();
            let (publisher, name) = id.split_once('.')?;
            if !valid_name(publisher) || !valid_name(name) || ids.contains(&id) {
                return None;
            }
            ids.push(id);
        }
        Some(Self::Collection {
            owner: owner.to_owned(),
            ids,
        })
    }

    pub fn label(&self) -> String {
        match self {
            Self::OpenVsx
                if crate::policy::current()
                    .policy
                    .distribution
                    .marketplace
                    .is_some() =>
            {
                tr_static!("marketplace-render-marketplace-organization").into()
            }
            Self::OpenVsx => "Open VSX".into(),
            Self::Zed => "Zed".into(),
            Self::DotDir => ".dir".into(),
            Self::Collection { owner, .. } => owner.clone(),
        }
    }

    pub fn subtitle(&self) -> String {
        match self {
            Self::OpenVsx
                if crate::policy::current()
                    .policy
                    .distribution
                    .marketplace
                    .is_some() =>
            {
                tr_static!("marketplace-render-marketplace-organization-extensions").into()
            }
            Self::OpenVsx => {
                tr_static!("marketplace-render-marketplace-popular-on-open-vsx").into()
            }
            Self::Zed => crate::tr!("marketplace-zed-catalog"),
            Self::DotDir => tr_static!("marketplace-render-marketplace-dotdir-extensions").into(),
            Self::Collection { owner, .. } => {
                crate::tr!("marketplace-collection-by", owner = owner.clone())
            }
        }
    }

    pub fn search(&self, query: &str, offset: usize) -> Result<SearchPage> {
        match self {
            Self::Zed => zed::search(query, offset),
            Self::OpenVsx | Self::DotDir => registry_search(query, offset, self),
            Self::Collection { ids, .. } => {
                let mut entries = vec![];
                for id in ids {
                    let (publisher, name) = id.split_once('.').context("Invalid catalog ID")?;
                    if let Some(entry) = release(publisher, name)? {
                        entries.push(entry);
                    }
                }
                Ok(filter_page(entries, query, offset))
            }
        }
    }
}

pub(super) fn filter_page(mut entries: Vec<Entry>, query: &str, offset: usize) -> SearchPage {
    let needle = query.trim().to_lowercase();
    entries.retain(|entry| {
        entry.id().contains(&needle)
            || entry.title().to_lowercase().contains(&needle)
            || entry
                .summary()
                .is_some_and(|s| s.to_lowercase().contains(&needle))
    });
    SearchPage {
        total_size: entries.len(),
        extensions: entries.into_iter().skip(offset).take(PAGE_SIZE).collect(),
        offset,
        query: Some(query.into()),
    }
}

impl Market {
    pub fn providers(&self, enabled: impl Fn(&str) -> bool) -> Vec<Provider> {
        let policy = crate::policy::current();
        let mut list = vec![Provider::OpenVsx];
        if policy.policy.distribution.marketplace.is_some() {
            return list;
        }
        list.push(Provider::DotDir);
        if zed::allowed().is_ok() {
            list.push(Provider::Zed);
        }
        list.extend(self.installed.iter().filter_map(|(id, package)| {
            let catalog = package.catalog.as_ref()?;
            (enabled(id)
                && !package.verification_failed
                && !package.incompatible
                && policy.check(&package.entry).is_ok())
            .then(|| catalog.clone())
        }));
        list
    }

    pub fn select_provider(&mut self, provider: Provider) {
        if self.provider != provider {
            self.provider = provider;
            self.page = Default::default();
            self.selected = None;
            self.detail = None;
            self.features = None;
            self.search_request = None;
            self.feature_request = None;
            self.detail_request = None;
            self.detail_error = None;
            self.search_error = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn catalogs_cannot_specify_urls_or_replace_package_ownership() {
        for value in [
            json!([]),
            json!(["https://example.org/a"]),
            json!(["foo.a", "FOO.A"]),
            json!(["../other.name"]),
            json!(vec!["a.b"; 9]),
        ] {
            assert!(Provider::collection("a.b", &value).is_none());
        }
        let mut market = Market::default();
        market.search_request = Some(3);
        market.detail_request = Some(4);
        market.feature_request = Some(5);
        market.select_provider(
            Provider::collection("demo.list", &json!(["DotDirFM.git", "a.b"])).unwrap(),
        );
        assert_eq!(market.provider.label(), "demo.list");
        assert_eq!(Provider::for_id("DotDirFM.git"), Provider::DotDir);
        assert_eq!(Provider::for_id("dotdirfm-other.git"), Provider::OpenVsx);
        assert!(
            market.search_request.is_none()
                && market.detail_request.is_none()
                && market.feature_request.is_none()
        );
    }

    #[test]
    fn only_approved_and_enabled_extensions_contribute_catalogs() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("extension");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("extension.yaml"),
            "format: 1
api_version: 1
id: demo.favorites
name: Favorites
runtime: declarative
version: '1.0.0'
contributes:
  marketplaceCollection: [dotdirfm.git]
",
        )
        .unwrap();
        let package = read_installed(&dir).unwrap();
        assert!(package.requires_enablement);
        let mut market = Market::default();
        let catalog = package.catalog.clone().unwrap();
        market.installed.insert(package.entry.id(), package);
        assert!(market.providers(|_| true).contains(&catalog));
        assert!(!market.providers(|_| false).contains(&catalog));
        market
            .installed
            .get_mut("demo.favorites")
            .unwrap()
            .verification_failed = true;
        assert!(!market.providers(|_| true).contains(&catalog));
    }

    #[test]
    fn catalog_search_filters_before_pagination() {
        let entries = (0..30).map(|i| serde_json::from_value(json!({"namespace":"test","name":format!("entry{i}"),"version":"1.0.0","displayName":"Example"})).unwrap()).collect();
        let page = filter_page(entries, "EXAMPLE", 24);
        assert_eq!(page.total_size, 30);
        assert_eq!(page.extensions.len(), 6);
        assert_eq!(page.extensions[0].id(), "test.entry24");
    }
}
