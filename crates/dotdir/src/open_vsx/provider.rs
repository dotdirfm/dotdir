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
        ..Default::default()
    }
}

// Collections are shortcuts to packages already in these catalogs. Resolving
// them again for All would duplicate results and issue one request per ID.
fn catalogs(distribution: &crate::policy::Distribution) -> Vec<Provider> {
    if let Some(base) = &distribution.marketplace {
        return Url::parse(base)
            .ok()
            .filter(|url| permitted_origin(url, distribution))
            .map(|_| Provider::OpenVsx)
            .into_iter()
            .collect();
    }
    let mut list = Vec::new();
    for (url, source) in [(DOTDIR, Provider::DotDir), (REGISTRY, Provider::OpenVsx)] {
        if permitted_origin(&Url::parse(url).unwrap(), distribution) {
            list.push(source);
        }
    }
    if distribution.allowed_marketplaces.is_none() && distribution.extensions().is_ok() {
        list.push(Provider::Zed);
    }
    list
}

pub(crate) struct SearchRequest {
    id: u64,
    offset: usize,
    sources: Vec<(Provider, Option<Result<SearchPage, String>>)>,
}

impl Market {
    pub fn source_label(&self, entry: &Entry) -> String {
        if self.filter.local() {
            let id = entry.id();
            if crate::bundled::find(&id).is_some() {
                return crate::tr!("marketplace-render-marketplace-bundled");
            }
            if self.installed.get(&id).is_some_and(|p| p.local_vsix) {
                return crate::tr!("marketplace-local-source");
            }
        }
        if crate::policy::current()
            .policy
            .distribution
            .marketplace
            .is_some()
        {
            return Provider::OpenVsx.label();
        }
        Provider::for_id(&entry.namespace).label()
    }

    pub fn begin_search(&mut self, id: u64, query: String, offset: usize) -> Vec<Provider> {
        let sources = match &self.filter {
            Filter::All => catalogs(&crate::policy::current().policy.distribution),
            Filter::Source(provider) => vec![provider.clone()],
            _ => return vec![],
        };
        self.query = query;
        self.search_error = None;
        self.search_request = Some(SearchRequest {
            id,
            offset,
            sources: sources.iter().cloned().map(|p| (p, None)).collect(),
        });
        if sources.is_empty() {
            self.search_request = None;
            self.page = SearchPage::default();
            self.search_error = Some(crate::tr!("marketplace-sources-blocked"));
        }
        sources
    }

    /// Keep a stable order even if a slow registry replies last. A failed
    /// source leaves the other catalogs searchable and pageable.
    pub fn receive_page(&mut self, id: u64, source: Provider, result: Result<SearchPage>) -> bool {
        let Some(request) = self.search_request.as_mut().filter(|r| r.id == id) else {
            return false;
        };
        let Some((_, slot)) = request
            .sources
            .iter_mut()
            .find(|(p, slot)| p == &source && slot.is_none())
        else {
            return false;
        };
        *slot = Some(result.map_err(|e| format!("{e:#}")));
        let mut page = SearchPage {
            offset: request.offset,
            ..Default::default()
        };
        let mut ranked = vec![];
        let mut errors = vec![];
        let mut complete = true;
        let mut largest = 0;
        for (provider, response) in &request.sources {
            match response {
                Some(Ok(part)) => {
                    largest = largest.max(part.total_size);
                    page.total_size = page.total_size.saturating_add(part.total_size);
                    for (index, entry) in part.extensions.iter().enumerate() {
                        let exact = !self.query.is_empty()
                            && (entry.name.eq_ignore_ascii_case(&self.query)
                                || entry.id().eq_ignore_ascii_case(&self.query)
                                || entry.title().eq_ignore_ascii_case(&self.query));
                        ranked.push((!exact, index, entry));
                    }
                }
                Some(Err(message)) => errors.push(crate::tr!(
                    "marketplace-source-error",
                    source = provider.label(),
                    error = message.clone()
                )),
                None => complete = false,
            }
        }
        if request.sources.len() > 1 {
            page.largest_catalog = Some(largest);
            ranked.sort_by_key(|&(other, index, _)| (other, index));
        }
        let mut seen = HashSet::new();
        for (_, _, entry) in ranked {
            if seen.insert(entry.id()) {
                page.extensions.push(entry.clone());
            } else {
                page.total_size = page.total_size.saturating_sub(1);
            }
        }
        if complete {
            self.search_request = None;
            if errors.is_empty() {
                page.query = Some(self.query.clone());
            } else {
                self.search_error = Some(errors.join("\n"));
            }
        }
        self.page = page;
        true
    }

    pub fn providers(&self, enabled: impl Fn(&str) -> bool) -> Vec<Provider> {
        let policy = crate::policy::current();
        let mut list = catalogs(&policy.policy.distribution);
        if policy.policy.distribution.marketplace.is_some() {
            return list;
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

    pub fn select_filter(&mut self, filter: Filter) {
        if self.filter != filter {
            self.filter = filter;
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
        market.begin_search(3, String::new(), 0);
        market.detail_request = Some(4);
        market.feature_request = Some(5);
        market.select_filter(Filter::Source(
            Provider::collection("demo.list", &json!(["DotDirFM.git", "a.b"])).unwrap(),
        ));
        assert_eq!(market.filter.label(0), "demo.list");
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

    fn page(ids: &[&str], total_size: usize) -> SearchPage {
        let extensions = ids
            .iter()
            .map(|id| {
                let (namespace, name) = id.split_once('.').unwrap();
                serde_json::from_value(json!({"namespace":namespace,"name":name,"version":"1.0.0"}))
                    .unwrap()
            })
            .collect();
        SearchPage {
            extensions,
            total_size,
            ..Default::default()
        }
    }

    #[test]
    fn all_interleaves_in_catalog_order_and_prioritizes_exact_matches() {
        let mut market = Market::default();
        let mut sources = market.begin_search(10, "BIOME".into(), 0);
        assert_eq!(
            sources,
            [Provider::DotDir, Provider::OpenVsx, Provider::Zed]
        );
        sources.reverse();
        for source in sources {
            let response = match source {
                Provider::Zed => page(&["zed-catalog.make"], 1),
                Provider::OpenVsx => page(&["example.format", "example.biome"], 2),
                Provider::DotDir => page(&["dotdirfm.biome", "dotdirfm.format"], 2),
                _ => unreachable!(),
            };
            assert!(market.receive_page(10, source, Ok(response)));
            assert!(!market.page.extensions.is_empty());
        }
        let entries = &market.page.extensions;
        assert_eq!(
            entries.iter().map(Entry::id).collect::<Vec<_>>(),
            [
                "dotdirfm.biome",
                "example.biome",
                "example.format",
                "zed-catalog.make",
                "dotdirfm.format"
            ]
        );
        assert_eq!(market.source_label(&entries[0]), ".dir");
        assert_eq!(market.source_label(&entries[1]), "Open VSX");
        assert_eq!(market.source_label(&entries[3]), "Zed");
        assert_eq!(market.page.query.as_deref(), Some("BIOME"));
        assert!(market.search_request.is_none());
    }

    #[test]
    fn pagination_advances_sources_together_and_keeps_partial_results() {
        let mut market = Market::default();
        for (request, offset) in [(1, 0), (2, PAGE_SIZE)] {
            market.begin_search(request, String::new(), offset);
            market.receive_page(request, Provider::DotDir, Err(anyhow::anyhow!("offline")));
            market.receive_page(request, Provider::Zed, Ok(page(&[], 6)));
            market.receive_page(
                request,
                Provider::OpenVsx,
                Ok(page(&["ext.one"], PAGE_SIZE * 2)),
            );
            assert_eq!(market.page.total_size, 6 + PAGE_SIZE * 2);
            assert_eq!(market.page.extensions[0].id(), "ext.one");
            assert!(market.search_error.as_ref().unwrap().contains("offline"));
            assert!(
                market.page.query.is_none(),
                "partial pages should be retried"
            );
            assert_eq!(
                market.page.next_offset(),
                (offset == 0).then_some(PAGE_SIZE)
            );
            assert_eq!(market.page.previous_offset(), (offset > 0).then_some(0));
        }
    }

    #[test]
    fn ignores_replaced_queries_duplicate_replies_and_inactive_tabs() {
        let mut market = Market::default();
        market.begin_search(1, "old".into(), 0);
        market.begin_search(2, "new".into(), 0);
        assert!(!market.receive_page(1, Provider::OpenVsx, Ok(page(&["a.old"], 1))));
        assert!(market.receive_page(2, Provider::OpenVsx, Ok(page(&["a.new", "a.NEW"], 2))));
        assert_eq!(market.page.extensions.len(), 1);
        assert_eq!(market.page.total_size, 1);
        assert!(!market.receive_page(2, Provider::OpenVsx, Ok(page(&[], 0))));
        market.select_filter(Filter::Source(Provider::Zed));
        assert!(!market.receive_page(2, Provider::DotDir, Ok(page(&["dotdirfm.git"], 1))));
        assert_eq!(market.begin_search(3, "make".into(), 0), [Provider::Zed]);
        assert!(market.receive_page(3, Provider::Zed, zed::search("make", 0)));
        assert!(
            market
                .page
                .extensions
                .iter()
                .any(|entry| entry.id() == "zed-catalog.make")
        );
    }

    #[test]
    fn all_respects_private_registry_and_allowlists() {
        let mut d = crate::policy::Distribution::default();
        d.allowed_marketplaces = Some(vec![DOTDIR.into()]);
        assert_eq!(catalogs(&d), [Provider::DotDir]);
        d.allowed_marketplaces = Some(Vec::new());
        assert!(catalogs(&d).is_empty());
        d.allowed_marketplaces = None;
        d.marketplace = Some("https://registry.example".into());
        assert_eq!(catalogs(&d), [Provider::OpenVsx]);
        d.allowed_marketplaces = Some(vec![REGISTRY.into()]);
        assert!(catalogs(&d).is_empty());
    }
}
