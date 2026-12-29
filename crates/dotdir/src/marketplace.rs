use crate::{
    app::{DotDir, Message, Modal},
    archive::VirtualFile,
    markdown_view::markdown_view,
    media_native::NativeMedia,
    open_vsx::{
        self, Detail, Entry, Event, Filter, InstallRequest, InstallSource, Installed, Provider,
    },
    open_vsx_features::Support,
    open_vsx_media::{IconSource, MarketIcon, Readme, ReadmeVideo, VIDEO_BLOCK},
    ui::text,
};
use gpui_kit::{
    component::{
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
        text::{MarkdownNode, TextView},
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use url::Url;

pub(crate) struct MarketVideo {
    block: usize,
    request: u64,
    state: VideoState,
    _task: Task<()>,
}

enum VideoState {
    Loading,
    Playing(NativeMedia),
    Error(String),
}

fn downloads(count: u64) -> String {
    for (unit, suffix) in [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")] {
        if count >= unit - unit / 20_000 {
            let rounded = (count as f64 / unit as f64 * 10.).round() / 10.;
            return format!("{rounded}{suffix}");
        }
    }
    count.to_string()
}

impl DotDir {
    pub(crate) fn extensions_directory(&self) -> PathBuf {
        self.settings_path.with_file_name("extensions")
    }

    pub(crate) fn refresh_market_installed(&mut self) {
        self.market.installed = open_vsx::installed(&self.extensions_directory());
        let locale = crate::vscode_nls::Locale::detect(self.settings.vscode.locale.as_deref());
        let providers = self.market.providers(|id| self.settings.vscode.enabled(id));
        if let Filter::Source(source) = &self.market.filter
            && !providers.contains(source)
        {
            self.market
                .select_filter(Filter::Unavailable(self.market.filter.token()));
        }
        for package in self.market.installed.values_mut() {
            package.localize_labels(&locale);
        }
    }

    pub(crate) fn open_marketplace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_market_installed();
        self.scan_runtimes(cx);
        if self.modal.is_some() {
            self.close_modal(window, cx);
        }
        if self.show_existing_market(window, cx) {
            return;
        }
        let id = self.id();
        self.show_floating(crate::app::TabContent::Marketplace(id), window, cx);
        let query = self.market.query.clone();
        self.set_market_filter(&query, window, cx);
    }

    pub(crate) fn extension_marketplace(
        &mut self,
        reply: crate::extension_window::Reply,
        action: crate::extension_window::MarketAction,
        query: String,
        owner: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::extension_window::MarketAction::*;
        self.refresh_market_installed();
        if action == Search {
            let query = query.trim();
            let query = query.strip_prefix("@id:").unwrap_or(query).trim();
            self.open_market_query(query, None, window, cx);
            return reply.send(serde_json::Value::Null);
        }
        let id = query.to_ascii_lowercase();
        let Some((publisher, name)) =
            open_vsx::extension_id(&id).filter(|(p, n)| format!("{p}.{n}") == id)
        else {
            return reply.error(tr_static!(
                "marketplace-extension-marketplace-expected-a-publisher-name-extension-id"
            ));
        };
        if let Some(package) = self.market.installed.get(&id) {
            let entry = package.entry.clone();
            self.open_market_query(&id, Some(entry), window, cx);
            return reply.send(serde_json::Value::Null);
        }
        let lookup = cx
            .background_executor()
            .spawn(async move { open_vsx::release(&publisher, &name) });
        cx.spawn_in(window, async move |this, cx| {
            let result = lookup.await.and_then(|entry| {
                let entry = entry.ok_or_else(|| anyhow::anyhow!("Extension {id} was not found"))?;
                if action == Install {
                    anyhow::ensure!(entry.installable(), "No compatible release for {id}");
                    crate::policy::current().check(&entry)?;
                }
                Ok(entry)
            });
            if reply.peer.upgrade().is_none() {
                return;
            }
            let entry = match result {
                Ok(entry) => entry,
                Err(error) => {
                    reply.error(format!("{error:#}"));
                    let _ = this.update(cx, |this, cx| {
                        this.report_error(tr_static!("marketplace-extension-marketplace-extension-marketplace"), &error, cx)
                    });
                    return;
                }
            };
            if action == Open {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.open_market_query(&id, Some(entry), window, cx)
                });
                return reply.send(serde_json::Value::Null);
            }
            let requester = if open_vsx::extension_id(&owner).is_some() {
                owner.as_str()
            } else {
                tr_static!("marketplace-extension-marketplace-an-extension")
            };
            let detail = crate::tr!("marketplace-extension-marketplace-requested-version-of-installing-it", requester = requester.to_string(), version = entry.version.to_string(), id = id.to_string());
            let Ok(answer) = this.update_in(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    &crate::tr!("marketplace-extension-marketplace-install-detail", id = id.to_string()),
                    Some(&detail),
                    &[gpui_kit::PromptButton::cancel(tr_static!("marketplace-extension-marketplace-cancel")), gpui_kit::PromptButton::new(tr_static!("marketplace-extension-marketplace-install"))],
                    cx,
                )
            }) else {
                return;
            };
            if !matches!(answer.await, Ok(1)) {
                return reply.error(tr_static!("marketplace-extension-marketplace-extension-installation-cancelled"));
            }
            let _ = this.update_in(cx, |this, _, cx| {
                if this.market.operations.busy() {
                    return reply.error(tr_static!("marketplace-extension-marketplace-another-extension-operation-is-in-progress"));
                }
                this.refresh_market_installed();
                if this.market.installed.contains_key(&id) {
                    return reply.send(serde_json::Value::Null);
                }
                this.install_with_options(false, InstallRequest::Marketplace(entry), Some(reply), cx);
            });
        }).detach();
    }

    pub(crate) fn open_market_query(
        &mut self,
        query: &str,
        entry: Option<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.market_search_task = None;
        self.market.search_request = None;
        self.market.search_error = None;
        let filter = if entry
            .as_ref()
            .is_some_and(|e| self.market.installed.contains_key(&e.id()))
        {
            Filter::Installed
        } else {
            Filter::Source(Provider::for_id(query))
        };
        self.market.select_filter(filter);
        self.market.query = query.to_owned();
        self.market.page = Default::default();
        self.clear_market_media(cx);
        self.market.selected = None;
        self.market.detail = None;
        self.market.detail_request = None;
        self.market.detail_error = None;
        if !self.market.filter.local()
            && let Some(entry) = entry.clone()
        {
            self.market.page = open_vsx::SearchPage {
                extensions: vec![entry],
                total_size: 1,
                query: Some(query.into()),
                ..Default::default()
            };
        }
        if !self.show_existing_market(window, cx) {
            let id = self.id();
            self.show_floating(crate::app::TabContent::Marketplace(id), window, cx);
            self.scan_runtimes(cx);
        }
        self.set_market_filter(query, window, cx);
        if let Some(entry) = entry {
            self.select_market_entry(entry, cx);
        }
    }

    fn read_market_filter(&self, cx: &App) -> (Filter, String) {
        let input = self.market_input.read(cx).value();
        let providers = self.market.providers(|id| self.settings.vscode.enabled(id));
        let (filter, query) = Filter::parse(&input, &providers);
        (filter, query.to_owned())
    }

    pub(crate) fn schedule_market_search(&mut self, cx: &mut Context<Self>) {
        self.apply_market_input(false, cx);
    }

    pub(crate) fn submit_market_search(&mut self, cx: &mut Context<Self>) {
        self.apply_market_input(true, cx);
    }

    fn apply_market_input(&mut self, immediate: bool, cx: &mut Context<Self>) {
        self.market_search_task = None;
        let (filter, query) = self.read_market_filter(cx);
        if filter != self.market.filter {
            self.clear_market_media(cx);
            self.market.select_filter(filter);
            self.market.results_scroll.set_offset(point(px(0.), px(0.)));
        }
        if self.market.filter.local() || matches!(self.market.filter, Filter::Unavailable(_)) {
            self.market.query = query;
            self.sync_market_selection(cx);
            return;
        }
        if immediate {
            return self.search_marketplace(&query, 0, cx);
        }
        if query == self.market.query
            && (self.market.search_request.is_some()
                || self.market.page.query.as_deref() == Some(query.as_str()))
        {
            return;
        }
        self.market.search_request = None;
        self.market_search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.market_open() {
                    this.submit_market_search(cx);
                }
            });
        }));
    }

    pub(crate) fn search_marketplace(
        &mut self,
        query: &str,
        offset: usize,
        cx: &mut Context<Self>,
    ) {
        self.market_search_task = None;
        let request = self.id();
        let query = query.trim().to_owned();
        let sources = self.market.begin_search(request, query.clone(), offset);
        if sources.is_empty() {
            self.sync_market_selection(cx);
        }
        for source in sources {
            let tx = self.tx.clone();
            let query = query.clone();
            std::thread::spawn(move || {
                let page = source.search(&query, offset);
                let _ = tx.send(Message::Market(Event::Searched(request, source, page)));
            });
        }
        cx.notify();
    }

    pub(crate) fn show_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_market_filter(Filter::Updates, "", window, cx);
    }

    fn choose_market_filter(
        &mut self,
        filter: Filter,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if filter.local() {
            self.refresh_market_installed();
        }
        if filter != self.market.filter {
            self.clear_market_media(cx);
            self.market.select_filter(filter);
        }
        self.set_market_filter(query, window, cx);
    }

    fn set_market_filter(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.market_search_task = None;
        self.market.results_scroll.set_offset(point(px(0.), px(0.)));
        let value = self.market.filter.input(query);
        self.market_input.update(cx, |input, cx| {
            let end = value.encode_utf16().count() as u32;
            input.set_placeholder(tr_static!("marketplace-filter-placeholder"), window, cx);
            input.set_value(value, window, cx);
            input.set_cursor_position(lsp_types::Position::new(0, end), window, cx);
            input.focus(window, cx);
        });
        if self.market.page.query.as_deref() != Some(query) {
            self.submit_market_search(cx);
        } else {
            self.sync_market_selection(cx);
        }
        cx.notify();
    }

    fn market_entries(&self, _cx: &App) -> Vec<Entry> {
        let filter = &self.market.filter;
        if !filter.local() {
            return self.market.page.extensions.clone();
        }
        let query = self.market.query.to_lowercase();
        let updates = self.workspace.updates();
        let updates = updates.borrow();
        self.market
            .installed
            .values()
            .filter(|package| {
                let id = package.entry.id();
                let enabled = !package.verification_failed
                    && !package.incompatible
                    && !self.config_catalog.policy_blocks.contains_key(&id)
                    && (!package.requires_enablement
                        || package.projected
                        || self.settings.vscode.enabled(&id));
                filter.matches_local(false, enabled, updates.cache.available.contains_key(&id))
            })
            .map(|package| package.entry.clone())
            .chain(
                crate::bundled::all()
                    .filter(|m| m.available && filter.matches_local(true, true, false))
                    .map(Entry::bundled),
            )
            .filter(|entry| {
                entry.id().contains(&query) || entry.title().to_lowercase().contains(&query)
            })
            .collect()
    }

    fn icon_source(&self, entry: &Entry) -> Option<IconSource> {
        entry.icon().or_else(|| {
            let installed = self.market.installed.get(&entry.id())?;
            Some(IconSource::Installed(
                installed.root.clone(),
                installed.icon.clone()?,
            ))
        })
    }

    pub(crate) fn close_market_media(&mut self, cx: &mut Context<Self>) {
        self.clear_market_media(cx);
        for icon in self.market.icons.drain() {
            cx.remove_asset::<MarketIcon>(&icon);
        }
    }

    fn load_market_features(&mut self, cx: &mut Context<Self>) {
        if self.market.feature_request.is_some() || self.market.features.is_some() {
            return;
        }
        let Some(selected) = self.market.selected.as_ref() else {
            return;
        };
        let root = self
            .market
            .filter
            .local()
            .then(|| {
                self.market
                    .installed
                    .get(&selected.id())
                    .map(|i| i.root.clone())
            })
            .flatten();
        let entry = if root.is_some() {
            selected
        } else if let Some(detail) = &self.market.detail {
            &detail.release
        } else {
            return;
        };
        let entry = entry.clone();
        let locale = self.settings.vscode.locale.clone();
        let id = self.id();
        self.market.feature_request = Some(id);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Message::Market(Event::Features(
                id,
                entry.features(root.as_deref(), locale.as_deref()),
            )));
        });
        cx.notify();
    }

    pub(crate) fn sync_market_selection(&mut self, cx: &mut Context<Self>) {
        let entries = self.market_entries(cx);
        let icons = entries
            .iter()
            .filter_map(|entry| self.icon_source(entry))
            .collect();
        for icon in self.market.icons.difference(&icons) {
            cx.remove_asset::<MarketIcon>(icon);
        }
        for icon in icons.difference(&self.market.icons) {
            cx.fetch_asset::<MarketIcon>(icon);
        }
        self.market.icons = icons;
        if let Some(current) = &self.market.selected
            && entries.iter().any(|entry| entry.id() == current.id())
        {
            return;
        }
        // The first reply can be from any source. Only auto-select once
        // the ranking is final, preserving clicks and keyboard selection.
        if self.market.search_request.is_none()
            && let Some(first) = entries.into_iter().next()
        {
            self.select_market_entry(first, cx);
        } else {
            self.clear_market_media(cx);
            self.market.selected = None;
            self.market.detail = None;
            self.market.detail_request = None;
            self.market.detail_error = None;
        }
    }

    fn select_market_entry(&mut self, entry: Entry, cx: &mut Context<Self>) {
        if self
            .market
            .selected
            .as_ref()
            .is_some_and(|current| current.id() == entry.id())
            && (self.market.detail.is_some() || self.market.detail_request.is_some())
        {
            return;
        }
        self.clear_market_media(cx);
        self.market.selected = Some(entry.clone());
        self.market.features = None;
        self.market.feature_request = None;
        self.market.feature_group = 0;
        self.market.detail = None;
        self.market.detail_error = None;
        self.market.details_scroll.set_offset(point(px(0.), px(0.)));
        if self.market.filter.local()
            && let Some(m) = crate::bundled::find(&entry.id())
        {
            self.market.detail_request = None;
            self.market.features = Some(Ok(open_vsx::ManifestDetails {
                services: Vec::new(),
                groups: crate::open_vsx_features::bundled(m),
                node: None,
            }));
            self.market.detail = Some(Detail {
                release: entry,
                readme: None,
            });
            cx.notify();
            return;
        }
        if self.market.filter.local()
            && self
                .market
                .installed
                .get(&entry.id())
                .is_some_and(|package| package.local_vsix)
        {
            self.market.detail_request = None;
            self.market.detail = Some(Detail {
                release: entry,
                readme: None,
            });
            self.load_market_features(cx);
            cx.notify();
            return;
        }
        self.load_market_features(cx);
        let request = self.id();
        self.market.detail_request = Some(request);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Message::Market(Event::Selected(
                request,
                open_vsx::details(&entry).map(Box::new),
            )));
        });
        cx.notify();
    }

    pub(crate) fn clear_market_media(&mut self, cx: &mut Context<Self>) {
        self.market.video = None;
        if let Some(readme) = self
            .market
            .detail
            .as_ref()
            .and_then(|detail| detail.readme.as_ref())
        {
            readme.clear_images(cx);
        }
    }

    fn play_market_video(
        &mut self,
        block: usize,
        video: ReadmeVideo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = self.id();
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = video.load().await;
            let started = this
                .update_in(cx, |this, window, cx| {
                    let Some(video) = this
                        .market
                        .video
                        .as_mut()
                        .filter(|video| video.request == request)
                    else {
                        return false;
                    };
                    let result = result.and_then(|(bytes, extension)| {
                        NativeMedia::from_video(VirtualFile::memory(bytes), extension, window, cx)
                    });
                    video.state = match result {
                        Ok(native) => VideoState::Playing(native),
                        Err(error) => VideoState::Error(format!("{error:#}")),
                    };
                    cx.notify();
                    matches!(video.state, VideoState::Playing(_))
                })
                .unwrap_or(false);
            if !started {
                return;
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let pending = this
                    .update_in(cx, |this, _, cx| {
                        let Some(video) = this
                            .market
                            .video
                            .as_mut()
                            .filter(|video| video.request == request)
                        else {
                            return false;
                        };
                        let VideoState::Playing(native) = &video.state else {
                            return false;
                        };
                        let error = match native.playback_status() {
                            Some(Ok(())) => return false,
                            Some(Err(error)) => error,
                            None if Instant::now() < deadline => return true,
                            None => tr_static!(
                                "marketplace-play-market-video-the-video-codec-could-not-be"
                            )
                            .into(),
                        };
                        video.state = VideoState::Error(error);
                        cx.notify();
                        false
                    })
                    .unwrap_or(false);
                if !pending {
                    break;
                }
            }
        });
        self.market.video = Some(MarketVideo {
            block,
            request,
            state: VideoState::Loading,
            _task: task,
        });
        cx.notify();
    }

    pub(crate) fn move_market_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        let entries = self.market_entries(cx);
        let current = self
            .market
            .selected
            .as_ref()
            .and_then(|current| entries.iter().position(|entry| entry.id() == current.id()));
        let index = current.map_or(0, |index| {
            if down {
                (index + 1).min(entries.len().saturating_sub(1))
            } else {
                index.saturating_sub(1)
            }
        });
        if let Some(entry) = entries.into_iter().nth(index) {
            self.select_market_entry(entry, cx);
            self.market.results_scroll.scroll_to_item(index);
        }
    }

    fn confirm_extension_uninstall(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.market.operations.busy() {
            return;
        }
        if id == crate::extension_adapter::adapter::ID {
            let message = tr_static!(
                "marketplace-confirm-extension-uninstall-your-vs-code-extensions-will-stay"
            );
            let answer = window.prompt(
                PromptLevel::Warning,
                tr_static!(
                    "marketplace-confirm-extension-uninstall-remove-vs-code-compatibility-update"
                ),
                Some(message),
                &[
                    gpui_kit::PromptButton::cancel(tr_static!(
                        "marketplace-confirm-extension-uninstall-cancel"
                    )),
                    gpui_kit::PromptButton::new(tr_static!(
                        "marketplace-confirm-extension-uninstall-remove-update"
                    )),
                ],
                cx,
            );
            cx.spawn(async move |this, cx| {
                if matches!(answer.await, Ok(1)) {
                    let _ = this.update(cx, |a, cx| a.uninstall_extension(id, cx));
                }
            })
            .detach();
            return;
        }
        let dependents = open_vsx::dependents(&self.extensions_directory(), &id);
        if dependents.is_empty() {
            self.uninstall_extension(id, cx);
            return;
        }
        let mut details = crate::tr!(
            "marketplace-uninstall-dependents",
            id = id.to_string(),
            list = (dependents
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"))
            .to_string()
        );
        if dependents.len() > 12 {
            details.push_str(&crate::tr!(
                "marketplace-confirm-extension-uninstall-and-more",
                count = dependents.len() - 12
            ));
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &crate::tr!(
                "marketplace-confirm-extension-uninstall-uninstall-detail",
                id = id.to_string()
            ),
            Some(&details),
            &[
                gpui_kit::PromptButton::cancel(tr_static!(
                    "marketplace-confirm-extension-uninstall-cancel"
                )),
                gpui_kit::PromptButton::new(tr_static!(
                    "marketplace-confirm-extension-uninstall-uninstall"
                )),
            ],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = this.update(cx, |this, cx| this.uninstall_extension(id, cx));
            }
        })
        .detach();
    }

    fn uninstall_extension(&mut self, id: String, cx: &mut Context<Self>) {
        if self.market.operations.busy() {
            return;
        }
        let enabled = self.settings.vscode.enabled(&id);
        if enabled {
            self.toggle_vscode_extension(&id, cx);
            if self.settings.vscode.enabled(&id) {
                return;
            }
        }
        let Some(ticket) = self.market.operations.remove(id.clone(), enabled) else {
            return;
        };
        let directory = self.extensions_directory();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = open_vsx::uninstall(&directory, &id);
            let _ = tx.send(Message::Market(Event::Uninstalled(ticket, result)));
        });
        cx.notify();
    }

    pub(crate) fn runtime_install_hint(&self) -> String {
        let source = self
            .settings
            .vscode
            .node_mirror
            .as_deref()
            .unwrap_or(crate::node_runtime::OFFICIAL);
        crate::tr!(
            "marketplace-runtime-download-hint",
            source = source.to_string()
        )
    }

    fn install_market_entry(&mut self, runtime: bool, cx: &mut Context<Self>) {
        if self.market.operations.busy() {
            return;
        }
        let Some(entry) = self
            .market
            .detail
            .as_ref()
            .map(|detail| detail.release.clone())
            .filter(Entry::installable)
        else {
            return;
        };
        if self.market.installed.contains_key(&entry.id()) {
            self.request_update(entry, cx);
            return;
        }
        self.market.install_error = None;
        self.install_with_options(runtime, InstallRequest::Marketplace(entry), None, cx);
    }

    pub(super) fn poll_extension_package(
        &mut self,
        window_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.is_window_active() {
            crate::callback::note_active(window_id);
        }
        if self.market.operations.busy() || self.has_dialog() {
            return;
        }
        if let Some(path) = crate::callback::take_package(window_id) {
            self.confirm_extension_package(path, window, cx);
        }
    }

    pub(super) fn confirm_extension_package(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.market.operations.busy()
            || matches!(self.modal, Some(Modal::InstallExtensionPackage(_)))
        {
            return;
        }
        if let Err(error) = crate::policy::current().check_local() {
            self.report_error(
                tr_static!("marketplace-confirm-extension-package-installation-blocked"),
                &error,
                cx,
            );
            return;
        }
        cx.activate(true);
        window.activate_window();
        self.show_modal(Modal::InstallExtensionPackage(path), window, cx);
    }

    pub(crate) fn install_opened_package(
        &mut self,
        runtime: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.market.operations.busy() || !self.error_messages.is_empty() {
            return;
        }
        let Some(Modal::InstallExtensionPackage(path)) = &self.modal else {
            return;
        };
        let request = InstallRequest::Vsix(path.clone());
        self.open_marketplace(window, cx);
        self.market.vsix_result = None;
        self.install_with_options(runtime, request, None, cx);
    }

    pub(crate) fn preview_zed(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ticket) = self.market.operations.pick() else {
            return;
        };
        self.market.vsix_result = None;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { open_vsx::zed::import::preview(&source) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.market.operations.finish_picker(ticket) {
                    return;
                }
                cx.notify();
                if !this.market_open()
                    || this.modal.is_some()
                    || this.market.filter != Filter::Source(Provider::Zed)
                {
                    return;
                }
                match result {
                    Ok(p) => {
                        let description = p.description.clone();
                        this.prompt(
                            crate::app::PromptKind::ZedPreview(std::sync::Arc::new(p)),
                            tr_static!("zed-import-review"),
                            description,
                            String::new(),
                            window,
                            cx,
                        )
                    }
                    Err(e) => this.report_error(tr_static!("zed-import-error"), &e, cx),
                }
            });
        })
        .detach();
    }

    pub(crate) fn import_zed(
        &mut self,
        preview: std::sync::Arc<open_vsx::zed::import::Preview>,
        cx: &mut Context<Self>,
    ) {
        self.install_with_options(false, InstallRequest::Import(preview), None, cx);
    }

    pub(crate) fn choose_vsix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.market.operations.busy() {
            return;
        }
        if let Err(error) = crate::policy::current().check_local() {
            self.report_error(
                tr_static!("marketplace-choose-vsix-installation-blocked"),
                &error,
                cx,
            );
            return;
        }
        let Some(ticket) = self.market.operations.pick() else {
            return;
        };
        self.market.vsix_result = None;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                tr_static!("marketplace-choose-vsix-select-a-dotdirext-or-vsix-package").into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let selection = selection.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.market.operations.finish_picker(ticket) {
                    return;
                }
                match selection {
                    Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                        this.confirm_extension_package(paths.remove(0), window, cx);
                    }
                    Ok(Err(error)) => {
                        this.market.vsix_result = Some(Err(format!("{error:#}")));
                        this.report_error(
                            tr_static!(
                                "marketplace-choose-vsix-could-not-select-extension-package"
                            ),
                            &error,
                            cx,
                        );
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn install_with_options(
        &mut self,
        runtime: bool,
        request: InstallRequest,
        reply: Option<crate::extension_window::Reply>,
        cx: &mut Context<Self>,
    ) {
        let Some(ticket) = self.market.operations.install(&request, reply) else {
            return;
        };
        let settings = runtime.then(|| self.settings.vscode.clone());
        let tx = self.tx.clone();
        let directory = self.extensions_directory();
        std::thread::spawn(move || {
            let (result, enable) =
                open_vsx::install_with_runtime(&directory, request, settings.as_ref());
            let _ = tx.send(Message::Market(Event::Installed(
                ticket,
                result.map(Box::new),
                enable,
            )));
        });
        cx.notify();
    }

    pub(crate) fn handle_marketplace(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Searched(id, source, result) => {
                if self.market.receive_page(id, source, result)
                    && !self.market.filter.local()
                    && self.market_open()
                {
                    if self.market.selected.is_none() {
                        self.market.results_scroll.set_offset(point(px(0.), px(0.)));
                    }
                    self.sync_market_selection(cx);
                }
            }
            Event::Selected(id, result) if self.market.detail_request == Some(id) => {
                self.market.detail_request = None;
                match result {
                    Ok(detail) => {
                        self.market.detail = Some(*detail);
                        self.load_market_features(cx);
                    }
                    Err(error) => self.market.detail_error = Some(format!("{error:#}")),
                }
            }
            Event::Features(id, result) if self.market.feature_request == Some(id) => {
                self.market.feature_request = None;
                self.market.features = Some(result.map_err(|e| format!("{e:#}")));
            }
            Event::Uninstalled(ticket, result) => {
                let Some((id, was_enabled)) = self.market.operations.finish_removal(ticket) else {
                    return;
                };
                match result {
                    Ok(roots) => {
                        if self.settings.vscode.component_servers.contains_key(&id) {
                            self.set_server_approval(&id, None, cx);
                        }
                        let removed = |path: &Path| roots.iter().any(|root| path.starts_with(root));
                        if self.settings.icon_theme.as_deref().is_some_and(removed) {
                            self.clear_icon_theme(cx);
                        }
                        if self
                            .settings
                            .color_theme
                            .as_ref()
                            .is_some_and(|theme| removed(&theme.path))
                        {
                            self.use_builtin_theme(crate::theme::builtin(&self.settings.theme), cx);
                        }
                        {
                            let shared = self.workspace.updates();
                            let mut s = shared.borrow_mut();
                            s.forget_uninstalled(&id);
                            if let Err(e) = self.workspace.save_updates(&s.cache) {
                                s.status = e.to_string();
                            }
                        }
                        self.status = crate::tr!(
                            "marketplace-handle-marketplace-uninstalled",
                            id = id.to_string()
                        );
                    }
                    Err(error) => {
                        if was_enabled
                            && open_vsx::installed(&self.extensions_directory()).contains_key(&id)
                            && !self.settings.vscode.enabled(&id)
                        {
                            self.toggle_vscode_extension(&id, cx);
                        }
                        self.report_error(
                            tr_static!(
                                "marketplace-handle-marketplace-could-not-uninstall-extension"
                            ),
                            &error,
                            cx,
                        );
                    }
                }
                self.reload_shared_extensions(cx);
                if self.market_open() {
                    self.sync_market_selection(cx);
                    self.load_market_features(cx);
                }
            }
            Event::Installed(ticket, result, mut enable) => {
                let Some((source, reply)) = self.market.operations.finish_install(ticket) else {
                    return;
                };
                let mut enable_error = None;
                if !enable.is_empty() {
                    let dir = self.extensions_directory();
                    let installed = crate::open_vsx::installed(&dir);
                    enable.retain(|id| {
                        if !installed.get(id).is_some_and(|p| p.projected) {
                            return true;
                        }
                        if let Err(e) = crate::native_package::set_disabled(&dir, id, false) {
                            enable_error = Some(e);
                        }
                        false
                    });
                }
                if !enable.is_empty()
                    && let Err(error) = self.workspace.update_settings(|settings| {
                        for id in enable {
                            if !settings.vscode.enabled(&id) {
                                settings.vscode.enabled.push(id);
                            }
                        }
                    })
                {
                    enable_error = Some(error);
                }
                // Reply before a registry reload retires the requesting host.
                if let Some(reply) = reply {
                    match (&result, &enable_error) {
                        (Err(e), _) | (_, Some(e)) => reply.error(format!("{e:#}")),
                        _ => reply.send(serde_json::Value::Null),
                    }
                }
                self.reload_shared_extensions(cx);
                if let Some(error) = enable_error {
                    self.report_error(
                        tr_static!(
                            "marketplace-handle-marketplace-could-not-enable-installed-extensions"
                        ),
                        &error,
                        cx,
                    );
                }
                match result {
                    Ok(mut package) => {
                        package.localize_labels(&crate::vscode_nls::Locale::detect(
                            self.settings.vscode.locale.as_deref(),
                        ));
                        self.status = crate::tr!(
                            "marketplace-handle-marketplace-installed",
                            id = package.entry.title().to_string(),
                            version = package.entry.version.to_string()
                        );
                        let id = package.entry.id();
                        if self.settings.vscode.enabled(&id) {
                            self.node_ui.pending = Some(id);
                        }
                        if source == InstallSource::Vsix {
                            self.market.vsix_result = Some(Ok(self.status.clone()));
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        match source {
                            InstallSource::OpenVsx(id) => {
                                self.market.install_error = Some((id, message.clone()));
                                self.error(
                                    crate::tr!(
                                        "marketplace-handle-marketplace-extension-install",
                                        message = message.to_string()
                                    ),
                                    cx,
                                );
                            }
                            InstallSource::Vsix => {
                                self.market.vsix_result = Some(Err(message.clone()));
                                self.error(
                                    crate::tr!(
                                        "marketplace-handle-marketplace-extension-package-install",
                                        message = message.to_string()
                                    ),
                                    cx,
                                );
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl DotDir {
    fn market_readme(
        &self,
        id: &str,
        release: &Entry,
        readme: Arc<Readme>,
        cx: &Context<Self>,
    ) -> TextView {
        let registry = Url::parse(&release.page_url()).ok();
        let view = cx.weak_entity();
        let palette = self.palette;
        markdown_view(
            SharedString::from(format!("open-vsx-readme-{id}-{}", release.version)),
            readme.body.clone(),
        )
        .image_source({
            let readme = readme.clone();
            move |source| readme.image(source.as_ref())
        })
        .markdown_block_parser({
            let readme = readme.clone();
            move |node, _| {
                readme.video(node).map(|video| {
                    MarkdownNode::new(VIDEO_BLOCK, video)
                        .accessibility_label(tr_static!("marketplace-market-readme-video"))
                })
            }
        })
        .markdown_block_renderer(VIDEO_BLOCK, move |node, _, cx| {
            let Some(video) = node.data::<ReadmeVideo>() else {
                return div();
            };
            let url = video.url().to_owned();
            let key = node.source_range().map_or(0, |range| range.start);
            let state = view
                .read_with(cx, |this, _| {
                    let playing = this
                        .market
                        .video
                        .as_ref()
                        .filter(|entry| entry.block == key)?;
                    Some(match &playing.state {
                        VideoState::Loading => (
                            None,
                            Some(tr_static!("marketplace-market-readme-loading-video").into()),
                            true,
                        ),
                        VideoState::Playing(native) => (Some(native.view()), None, true),
                        VideoState::Error(error) => (None, Some(error.clone()), false),
                    })
                })
                .ok()
                .flatten();
            let (native, status, started) = state.unwrap_or_default();
            let control = if started {
                tr_static!("marketplace-market-readme-close-video")
            } else if cfg!(target_os = "macos") {
                tr_static!("marketplace-market-readme-play-video")
            } else {
                tr_static!("marketplace-market-readme-open-video")
            };
            let button = |id, label: &'static str| {
                div()
                    .id((id, key))
                    .role(Role::Button)
                    .aria_label(label)
                    .tab_index(0)
                    .cursor_pointer()
                    .text_color(palette.accent)
                    .hover(move |s| s.bg(palette.selected))
                    .rounded(px(3.))
                    .px(px(8.))
                    .py(px(4.))
                    .child(label)
            };
            let poster = native.is_none().then(|| video.poster.as_deref()).flatten();
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .min_w_0()
                .w_full()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(button("readme-video-control", control).on_click({
                            let view = view.clone();
                            let video = video.clone();
                            move |_, window, cx| {
                                if !cfg!(target_os = "macos") {
                                    cx.open_url(video.url());
                                    return;
                                }
                                let _ = view.update(cx, |this, cx| {
                                    if started {
                                        this.market.video = None;
                                        cx.notify();
                                    } else {
                                        this.play_market_video(key, video.clone(), window, cx);
                                    }
                                });
                            }
                        }))
                        .when(cfg!(target_os = "macos"), |s| {
                            s.child(
                                button(
                                    "readme-video-external",
                                    tr_static!("marketplace-market-readme-open-in-browser"),
                                )
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                            )
                        }),
                )
                .when_some(native, |s, native| {
                    s.child(
                        div()
                            .relative()
                            .overflow_hidden()
                            .w_full()
                            .h(px(270.))
                            .child(native),
                    )
                })
                .when_some(poster, |s, poster| {
                    s.child(
                        img(readme.image(poster))
                            .max_w_full()
                            .max_h(px(270.))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .when_some(status, |s, status| {
                    s.child(text(status).text_color(palette.muted))
                })
        })
        .on_link_click(move |href, _, _, cx| {
            if let Some(url) = Url::parse(href.as_ref())
                .ok()
                .or_else(|| registry.as_ref()?.join(href.as_ref()).ok())
                && url.scheme() == "https"
            {
                cx.open_url(url.as_str());
            }
        })
    }
}

impl DotDir {
    fn market_filter_controls(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let owner = cx.weak_entity();
        let current = self.market.filter.clone();
        let updates = self.workspace.updates().borrow().cache.available.len();
        let providers = self.market.providers(|id| self.settings.vscode.enabled(id));
        let tooltip = tr_static!("marketplace-filter-menu");
        let glyph = if current == Filter::All {
            "filter"
        } else {
            "filter-filled"
        };
        let trigger = Button::new("market-filter")
            .ghost()
            .compact()
            .size(px(23.))
            .accessibility_label(tooltip)
            .tooltip(tooltip)
            .children(crate::app::prompt_ui::glyph(glyph).map(|d| {
                d.text_size(px(16.)).text_color(if current == Filter::All {
                    p.muted
                } else {
                    p.accent
                })
            }))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                menu = menu.min_w(px(246.));
                let options = std::iter::once(Filter::All)
                    .chain(providers.iter().cloned().map(Filter::Source))
                    .chain(Filter::LOCAL);
                for option in options {
                    if option == Filter::Installed {
                        menu = menu.separator();
                    }
                    let owner = owner.clone();
                    let label = option.label(updates);
                    let token = option.token();
                    let selected = current == option;
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_3()
                                .child(text(label.clone()).min_w_0().flex_1())
                                .child(text(token.clone()).text_color(p.muted).text_size(px(11.)))
                        })
                        .checked(selected)
                        .on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                let (_, query) = this.read_market_filter(cx);
                                this.choose_market_filter(option.clone(), &query, w, cx);
                            });
                        }),
                    );
                }
                menu
            });
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .mr(px(-6.))
            .when(!self.market_input.read(cx).value().is_empty(), |d| {
                d.child(
                    self.compact_action(
                        "market-clear",
                        "clear-all",
                        tr_static!("marketplace-clear-search"),
                        |this, w, cx| this.choose_market_filter(Filter::All, "", w, cx),
                        cx,
                    )
                    .text_color(p.muted)
                    .size(px(23.)),
                )
            })
            .child(trigger)
    }

    pub(crate) fn render_marketplace(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        for label in [
            tr_static!("marketplace-render-marketplace-retry"),
            tr_static!("marketplace-render-marketplace-previous"),
            tr_static!("marketplace-render-marketplace-next"),
            tr_static!("marketplace-render-marketplace-registry-page"),
            tr_static!("marketplace-render-marketplace-use-color-theme"),
            tr_static!("marketplace-render-marketplace-use-file-icons"),
            tr_static!("marketplace-render-marketplace-retry-details"),
            tr_static!("marketplace-render-marketplace-update"),
            tr_static!("marketplace-render-marketplace-install"),
            tr_static!("marketplace-render-marketplace-enable"),
            tr_static!("marketplace-render-marketplace-disable"),
        ] {
            self.mnemonics.reserve(label);
        }
        let entries = self.market_entries(cx);
        let is_empty = entries.is_empty();
        let result_count = if self.market.filter.local() {
            entries.len()
        } else {
            self.market.page.total_size
        };
        let selected = self.market.selected.as_ref().map(Entry::id);
        let mut list = div()
            .id("open-vsx-results")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.market.results_scroll)
            .role(Role::ListBox)
            .aria_label(tr_static!("marketplace-render-marketplace-extensions"));
        for entry in entries {
            let id = entry.id();
            let is_selected = selected.as_ref() == Some(&id);
            let source = self.market.source_label(&entry);
            let row_status = if self.market.operations.installing(&id) {
                Some(tr_static!("marketplace-render-marketplace-installing"))
            } else if self
                .workspace
                .updates()
                .borrow()
                .cache
                .available
                .contains_key(&id)
            {
                Some(tr_static!(
                    "marketplace-render-marketplace-update-available"
                ))
            } else if self.market.installed.contains_key(&id) {
                Some(tr_static!("marketplace-render-marketplace-installed"))
            } else {
                None
            };
            list = list.child(
                div()
                    .id(SharedString::from(id))
                    .role(Role::ListBoxOption)
                    .aria_label(crate::tr!(
                        "marketplace-result-label",
                        name = entry.title().to_owned(),
                        source = source.clone()
                    ))
                    .aria_selected(is_selected)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(63.))
                    .flex_shrink_0()
                    .pl(px(10.))
                    .pr(px(12.))
                    .border_l_2()
                    .border_color(if is_selected { p.accent } else { p.input })
                    .when(is_selected, |s| {
                        s.bg(p.selected).text_color(p.selected_fg.unwrap_or(p.fg))
                    })
                    .hover(move |s| s.bg(p.selected).text_color(p.selected_fg.unwrap_or(p.fg)))
                    .cursor_pointer()
                    .child(self.market_icon(&entry, 32.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        text(entry.title().to_owned())
                                            .min_w_0()
                                            .flex_1()
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        text(source)
                                            .flex_shrink_0()
                                            .max_w(relative(0.46))
                                            .text_size(px(10.))
                                            .line_height(px(14.))
                                            .px(px(5.))
                                            .rounded(px(4.))
                                            .border_1()
                                            .border_color(p.inactive_outline())
                                            .bg(p.dropdown_bg)
                                            .text_color(p.dropdown_fg),
                                    ),
                            )
                            .child(
                                text(entry.summary().map(str::to_owned).unwrap_or_default())
                                    .text_size(px(12.))
                                    .text_color(p.muted),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap(px(4.))
                                    .text_size(px(11.))
                                    .child(text(entry.namespace.clone()).min_w_0())
                                    .when_some(entry.download_count, |s, count| {
                                        s.child(
                                            text(format!("↓ {}", downloads(count)))
                                                .text_color(p.muted),
                                        )
                                    })
                                    .when_some(row_status, |s, status| {
                                        s.child(text(status).flex_shrink_0().text_color(p.accent))
                                    }),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_market_entry(entry.clone(), cx)
                    })),
            );
        }
        let subtitle = if let Filter::Unavailable(_) = self.market.filter {
            crate::tr!("marketplace-filter-unavailable")
        } else if self.market.search_request.is_some() {
            tr_static!("marketplace-render-marketplace-searching").into()
        } else if self.market.query.is_empty() && !self.market.filter.local() {
            match &self.market.filter {
                Filter::Source(provider) => provider.subtitle(),
                _ => crate::tr!("marketplace-all-subtitle"),
            }
        } else {
            crate::tr!(
                "marketplace-render-marketplace-results",
                count = result_count
            )
        };
        let mut sidebar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(relative(0.34))
            .max_w(px(330.))
            .min_h_0()
            .bg(p.input)
            .border_r_1()
            .border_color(p.inactive_outline())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(10.))
                    .flex_shrink_0()
                    .child(self.input_label(
                        tr_static!("marketplace-render-marketplace-search-extensions"),
                        &self.market_input,
                        cx,
                    ))
                    .child(
                        Input::new(&self.market_input)
                            .aria_label(tr_static!(
                                "marketplace-render-marketplace-search-extensions"
                            ))
                            .suffix(self.market_filter_controls(cx)),
                    )
                    .when(
                        self.market.filter == Filter::Source(Provider::Zed)
                            && !self.market.operations.busy()
                            && crate::policy::current().check_local().is_ok(),
                        |d| {
                            d.child(self.button(
                                "import-zed",
                                tr_static!("zed-import-title"),
                                |a, w, cx| {
                                    a.prompt(
                                        crate::app::PromptKind::ZedSource,
                                        tr_static!("zed-import-title"),
                                        crate::tr!("zed-import-source"),
                                        String::new(),
                                        w,
                                        cx,
                                    )
                                },
                                cx,
                            ))
                        },
                    )
                    .when(self.market.filter == Filter::Updates, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .child(self.button(
                                    "check-now",
                                    tr_static!("marketplace-render-marketplace-check-now"),
                                    |a, _, cx| a.check_updates(false, cx),
                                    cx,
                                ))
                                .child(self.button(
                                    "update-all",
                                    tr_static!("marketplace-render-marketplace-update-all"),
                                    |a, _, cx| a.check_updates(true, cx),
                                    cx,
                                )),
                        )
                    })
                    .when(self.market.filter == Filter::Updates, |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .child(self.workspace.updates().borrow().status.clone()),
                        )
                    })
                    .when(self.workspace.updates().borrow().ready.is_some(), |d| {
                        d.child(self.button(
                            "apply-updates",
                            tr_static!(
                                "marketplace-render-marketplace-apply-and-restart-extensions"
                            ),
                            |a, _, cx| {
                                a.workspace.updates().borrow_mut().apply_batch();
                                cx.notify()
                            },
                            cx,
                        ))
                    })
                    .child(text(subtitle).text_size(px(11.)).text_color(p.muted)),
            );
        if let Some(error) = &self.market.search_error
            && !self.market.filter.local()
        {
            sidebar = sidebar.child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(6.))
                    .p(px(10.))
                    .text_size(px(12.))
                    .child(div().text_color(p.error).child(error.clone()))
                    .child(self.button(
                        "open-vsx-retry",
                        tr_static!("marketplace-render-marketplace-retry"),
                        |this, _, cx| {
                            let query = this.market.query.clone();
                            this.search_marketplace(&query, this.market.page.offset, cx);
                        },
                        cx,
                    )),
            );
        } else if is_empty
            && self.market.search_request.is_none()
            && !matches!(self.market.filter, Filter::Unavailable(_))
        {
            sidebar = sidebar.child(div().p(px(10.)).text_color(p.muted).child(tr_static!(
                "marketplace-render-marketplace-no-extensions-found"
            )));
        }
        sidebar = sidebar.child(list);
        if !self.market.filter.local() && self.market.search_request.is_none() {
            let previous = self.market.page.previous_offset();
            let next = self.market.page.next_offset();
            if previous.is_some() || next.is_some() {
                sidebar = sidebar.child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(px(6.))
                        .p(px(8.))
                        .border_t_1()
                        .border_color(p.inactive_outline())
                        .text_size(px(12.))
                        .children(
                            [
                                (
                                    tr_static!("marketplace-render-marketplace-previous"),
                                    previous,
                                ),
                                (tr_static!("marketplace-render-marketplace-next"), next),
                            ]
                            .into_iter()
                            .filter_map(|(label, offset)| {
                                offset.map(|offset| {
                                    self.button(
                                        label,
                                        label,
                                        move |this, _, cx| {
                                            let query = this.market.query.clone();
                                            this.search_marketplace(&query, offset, cx);
                                        },
                                        cx,
                                    )
                                })
                            }),
                        ),
                );
            }
        }
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .rounded(px(5.))
            .border_1()
            .border_color(p.inactive_outline())
            .overflow_hidden()
            .child(sidebar)
            .child(self.render_market_detail(cx))
    }

    fn market_icon(&self, entry: &Entry, size: f32) -> AnyElement {
        let p = self.palette;
        let initial = entry
            .title()
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default();
        let fallback = move || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .size(px(size))
                .rounded(px(5.))
                .bg(p.bg)
                .border_1()
                .border_color(p.inactive_outline())
                .text_color(p.accent)
                .text_size(px(size * 0.49))
                .font_weight(FontWeight::SEMIBOLD)
                .child(initial.clone())
                .into_any_element()
        };
        let Some(source) = self.icon_source(entry) else {
            return fallback();
        };
        img(ImageSource::from(
            move |window: &mut Window, cx: &mut App| window.use_asset::<MarketIcon>(&source, cx),
        ))
        .size(px(size))
        .flex_shrink_0()
        .rounded(px(5.))
        .object_fit(ObjectFit::Contain)
        .with_loading(fallback.clone())
        .with_fallback(fallback)
        .into_any_element()
    }

    fn render_market_detail(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut panel = div().flex().flex_col().flex_1().min_w_0().min_h_0();
        let Some(selected) = &self.market.selected else {
            return panel
                .p(px(18.))
                .text_color(p.muted)
                .child(tr_static!(
                    "marketplace-render-market-detail-select-an-extension-to-see-its"
                ))
                .into_any_element();
        };
        let id = selected.id();
        let detail = self.market.detail.as_ref();
        let release = detail.map_or(selected, |detail| &detail.release);
        let installed = self.market.installed.get(&id);
        let mut metadata = release.namespace.clone();
        if !release.version.is_empty() {
            metadata.push_str(&format!("  ·  v{}", release.version));
        }
        if release.pre_release {
            metadata.push_str(tr_static!("marketplace-render-market-detail-pre-release"));
        }
        if let Some(count) = release.download_count.or(selected.download_count) {
            let unit = if count == 1 { "download" } else { "downloads" };
            metadata.push_str(&format!("  ·  {} {unit}", downloads(count)));
        }
        if let Some(rating) = release.average_rating {
            metadata.push_str(&format!("  ·  ★ {rating:.1}"));
        }
        let page = release.page_url();
        let external = page.clone();
        let local_vsix =
            self.market.filter.local() && installed.is_some_and(|package| package.local_vsix);
        let mut actions = self.market_install_controls(release, installed, cx).when(
            !local_vsix && crate::bundled::find(&id).is_none(),
            |actions| {
                actions.child(self.button(
                    "open-vsx-page",
                    tr_static!("marketplace-render-market-detail-registry-page"),
                    move |_, _, cx| cx.open_url(&external),
                    cx,
                ))
            },
        );
        if let Some(package) = installed {
            if package.color_theme {
                let root = package.root.clone();
                actions = actions.child(self.button(
                    "open-vsx-color-theme",
                    tr_static!("marketplace-render-market-detail-use-color-theme"),
                    move |this, window, cx| {
                        if let Err(error) = this.choose_color_theme(root.clone(), window, cx) {
                            this.error(format!("{error:#}"), cx);
                        }
                    },
                    cx,
                ));
            }
            if package.icon_theme {
                let root = package.root.clone();
                actions = actions.child(self.button(
                    "open-vsx-icon-theme",
                    tr_static!("marketplace-render-market-detail-use-file-icons"),
                    move |this, window, cx| {
                        if let Err(error) = this.choose_icon_theme(root.clone(), window, cx) {
                            this.report_error(tr_static!("marketplace-render-market-detail-could-not-load-file-icon-theme"), &error, cx);
                        }
                    },
                    cx,
                ));
            }
        }
        panel = panel.child(
            div()
                .flex()
                .items_start()
                .gap(px(15.))
                .p(px(16.))
                .flex_shrink_0()
                .border_b_1()
                .border_color(p.inactive_outline())
                .child(self.market_icon(
                    if self.icon_source(selected).is_some() {
                        selected
                    } else {
                        release
                    },
                    62.,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(24.))
                                .line_height(px(28.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(release.title().to_owned()),
                        )
                        .child(div().text_size(px(12.)).text_color(p.muted).child(metadata))
                        .when_some(release.summary().map(str::to_owned), |s, description| {
                            s.child(div().child(description))
                        })
                        .children(self.node_detail(&id, release.title(), cx))
                        .child(actions)
                        .when_some(
                            self.market
                                .install_error
                                .as_ref()
                                .filter(|(failed, _)| failed == &id),
                            |s, (_, error)| {
                                s.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.error)
                                        .child(error.clone()),
                                )
                            },
                        ),
                ),
        );
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .px(px(16.))
                .border_b_1()
                .border_color(p.inactive_outline())
                .children(
                    [
                        (
                            tr_static!("marketplace-render-market-detail-details"),
                            false,
                        ),
                        (
                            tr_static!("marketplace-render-market-detail-features"),
                            true,
                        ),
                    ]
                    .map(|(label, features)| {
                        let active = self.market.show_features == features;
                        div()
                            .id(label)
                            .role(Role::Tab)
                            .aria_selected(active)
                            .aria_label(label)
                            .cursor_pointer()
                            .py(px(7.))
                            .border_b_2()
                            .border_color(if active {
                                p.accent
                            } else {
                                p.border.opacity(0.)
                            })
                            .text_color(if active { p.fg } else { p.muted })
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.market.show_features = features;
                                if features {
                                    this.market.video = None;
                                    this.load_market_features(cx);
                                }
                                cx.notify();
                            }))
                    }),
                ),
        );
        if self.market.show_features {
            return panel
                .child(self.render_market_features(cx))
                .into_any_element();
        }
        panel
            .child(
                div()
                    .id("open-vsx-details")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(12.))
                    .overflow_y_scroll()
                    .track_scroll(&self.market.details_scroll)
                    .p(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                text(tr_static!("marketplace-render-market-detail-details"))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                text(id.clone())
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(p.muted),
                            ),
                    )
                    .when_some(
                        release
                            .target_platform
                            .clone()
                            .filter(|target| target != "universal"),
                        |s, target| {
                            s.child(
                                text(crate::tr!(
                                    "marketplace-render-market-detail-platform",
                                    target = target.to_string()
                                ))
                                .text_size(px(12.))
                                .text_color(p.muted),
                            )
                        },
                    )
                    .when_some(
                        installed.filter(|package| package.entry.version != release.version),
                        |s, package| {
                            s.child(
                                text(crate::tr!(
                                    "marketplace-render-market-detail-installed-version",
                                    version = package.entry.version.to_string()
                                ))
                                .text_size(px(12.))
                                .text_color(p.muted),
                            )
                        },
                    )
                    .when(self.market.detail_request.is_some(), |s| {
                        s.child(
                            text(tr_static!(
                                "marketplace-render-market-detail-loading-details"
                            ))
                            .text_color(p.muted),
                        )
                    })
                    .when_some(self.market.detail_error.as_ref(), |s, error| {
                        s.child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(error.clone()),
                        )
                        .child(div().flex().child(self.button(
                            "open-vsx-retry-details",
                            tr_static!("marketplace-render-market-detail-retry-details"),
                            |this, _, cx| {
                                if let Some(entry) = this.market.selected.clone() {
                                    this.select_market_entry(entry, cx);
                                }
                            },
                            cx,
                        )))
                    })
                    .when_some(
                        detail.and_then(|detail| detail.readme.clone()),
                        |s, readme| s.child(self.market_readme(&id, release, readme, cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_market_features(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let pane = div().flex().flex_1().min_h_0().min_w_0();
        let details = match self.market.features.as_ref() {
            Some(Ok(details)) if !details.groups.is_empty() || !details.services.is_empty() => {
                details
            }
            Some(Ok(_)) => {
                return pane
                    .p(px(16.))
                    .child(tr_static!(
                        "marketplace-render-market-features-this-extension-declares-no-features"
                    ))
                    .into_any_element();
            }
            other => {
                let error = other
                    .and_then(|r| r.as_ref().err())
                    .or(self.market.detail_error.as_ref());
                return pane
                    .p(px(16.))
                    .flex_col()
                    .items_start()
                    .gap(px(8.))
                    .text_color(p.muted)
                    .child(error.cloned().unwrap_or_else(|| {
                        tr_static!("marketplace-render-market-features-loading-features").into()
                    }))
                    .when(error.is_some(), |s| {
                        s.child(self.button(
                            "features-retry",
                            tr_static!("marketplace-render-market-features-retry"),
                            |this, _, cx| {
                                this.market.features = None;
                                if this.market.detail.is_none() {
                                    if let Some(entry) = this.market.selected.clone() {
                                        this.select_market_entry(entry, cx);
                                    }
                                }
                                this.load_market_features(cx);
                            },
                            cx,
                        ))
                    })
                    .into_any_element();
            }
        };
        let availability = self.service_availability(&details.services);
        let service_title = String::from(tr_static!(
            "marketplace-render-market-features-service-availability"
        ));
        let groups = (!availability.is_empty())
            .then_some((&service_title, &availability))
            .into_iter()
            .chain(details.groups.iter())
            .collect::<Vec<_>>();
        let index = self.market.feature_group.min(groups.len() - 1);
        let (name, rows) = groups[index];
        let mut nav = div()
            .id("feature-groups")
            .overflow_y_scroll()
            .min_h_0()
            .w(relative(0.32))
            .max_w(px(195.))
            .flex_shrink_0()
            .border_r_1()
            .border_color(p.inactive_outline())
            .p(px(6.));
        for (i, (name, rows)) in groups.into_iter().enumerate() {
            let unsupported = rows.iter().all(|r| r.support == Support::Unsupported);
            nav = nav.child(
                div()
                    .id(("feature-group", i))
                    .role(Role::Tab)
                    .aria_selected(i == index)
                    .aria_label(name.clone())
                    .cursor_pointer()
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(4.))
                    .text_size(px(12.))
                    .when(i == index, |s| s.bg(p.selected))
                    .when(unsupported, |s| s.text_color(p.error))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.market.feature_group = i;
                        cx.notify();
                    })),
            );
        }
        let mut body = div()
            .id(SharedString::from(format!("feature-body-{name}")))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(14.))
            .child(
                div()
                    .text_size(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(px(8.))
                    .child(name.clone()),
            );
        let mut previous = "";
        for row in rows {
            let key = row
                .setting_id
                .as_ref()
                .or_else(|| (name == "Configuration Defaults").then_some(&row.label));
            let id = key.unwrap_or(&row.label);
            if previous != row.section {
                previous = &row.section;
                body = body.child(
                    div()
                        .mt(px(8.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(row.section.clone()),
                );
            }
            body = body.child(
                div()
                    .id(SharedString::from(format!(
                        "feature-{name}-{}-{}",
                        row.section, id
                    )))
                    .when_some(
                        key.filter(|k| self.config_catalog.properties.contains_key(*k)),
                        |s, key| {
                            let key = key.clone();
                            s.cursor_pointer()
                                .hover(|s| s.bg(p.selected))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_settings(Some(key.clone()), window, cx)
                                }))
                        },
                    )
                    .py(px(5.))
                    .border_b_1()
                    .border_color(p.inactive_outline())
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(row.label.clone())
                            .when(row.support != Support::Supported, |s| {
                                let (label, color) = match row.support {
                                    Support::Unsupported => (
                                        tr_static!(
                                            "marketplace-render-market-features-unsupported"
                                        ),
                                        p.error,
                                    ),
                                    Support::Blocked => (
                                        tr_static!("marketplace-render-market-features-blocked"),
                                        p.error,
                                    ),
                                    Support::Available => (
                                        tr_static!("marketplace-render-market-features-available"),
                                        p.accent,
                                    ),
                                    Support::Declared => (
                                        tr_static!("marketplace-render-market-features-declared"),
                                        p.muted,
                                    ),
                                    _ => (
                                        tr_static!(
                                            "marketplace-render-market-features-partial-support"
                                        ),
                                        p.accent,
                                    ),
                                };
                                s.child(
                                    div()
                                        .px(px(4.))
                                        .rounded(px(3.))
                                        .bg(color.opacity(0.1))
                                        .text_color(color)
                                        .text_size(px(11.))
                                        .child(label),
                                )
                            }),
                    )
                    .when(!row.detail.is_empty(), |s| {
                        if row.markdown {
                            s.child(crate::markdown_view::extension_markdown(
                                SharedString::from(format!("feature-setting-description-{id}")),
                                row.detail.clone(),
                            ))
                        } else {
                            s.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.muted)
                                    .child(row.detail.clone()),
                            )
                        }
                    }),
            );
        }
        pane.child(nav).child(body).into_any_element()
    }

    fn set_server_approval(
        &mut self,
        id: &str,
        value: Option<crate::native_package::component::tools::Approval>,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.update_shared_settings(
            |settings| {
                let grants = &mut settings.vscode.component_servers;
                if let Some(value) = value {
                    grants.insert(id.to_owned(), value);
                } else {
                    grants.remove(id);
                }
            },
            cx,
        ) {
            self.report_error(crate::tr!("component-server-error"), &e, cx);
        }
    }

    fn configure_component_server(&mut self, id: &str, disable: bool, cx: &mut Context<Self>) {
        if disable {
            self.set_server_approval(id, None, cx);
            return;
        }
        let Some(service) = self.config_catalog.native_languages.get(id).cloned() else {
            return;
        };
        let Some(ticket) = self.market.operations.server_setup(id.to_owned()) else {
            return;
        };
        let settings = self.settings.vscode.clone();
        let id = id.to_owned();
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            crate::native_package::component::tools::install(&service, &settings)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |a, cx| {
                if !a.market.operations.finish_server(ticket) {
                    return;
                }
                match result {
                    Ok(approval)
                        if a.settings.vscode.enabled(&id)
                            && a.config_catalog
                                .native_languages
                                .get(&id)
                                .is_some_and(|s| approval.matches(s)) =>
                    {
                        a.set_server_approval(&id, Some(approval), cx)
                    }
                    Ok(_) => {}
                    Err(e) => a.report_error(crate::tr!("component-server-error"), &e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn market_install_controls(
        &self,
        release: &Entry,
        installed: Option<&Installed>,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.palette;
        let id = release.id();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.));
        if crate::bundled::find(&id).is_some() {
            return actions.child(
                text(tr_static!(
                    "marketplace-market-install-controls-bundled-with-dotdir-updated-with"
                ))
                .text_color(p.muted),
            );
        }
        let approvals = crate::policy::current();
        if self.vscode_extensions.iter().any(|e| e.id == id) {
            let adapter = crate::extension_adapter::adapter::ID;
            let label = if self.config_catalog.vscode_adapter.is_some() {
                tr_static!("marketplace-market-install-controls-vs-code-compatibility-installed")
            } else {
                tr_static!(
                    "marketplace-market-install-controls-vs-code-compatibility-setup-required"
                )
            };
            actions = actions.child(self.button(
                "manage-vscode-adapter",
                label,
                move |app, window, cx| {
                    let entry = app.market.installed.get(adapter).map(|p| p.entry.clone());
                    app.open_market_query(adapter, entry, window, cx);
                },
                cx,
            ));
        }
        if let Some(deps) = self.config_catalog.native_requirements.get(&id) {
            for (name, range) in deps {
                let key = name.clone();
                let installed = self.market.installed.contains_key(name)
                    || crate::bundled::find(name).is_some_and(|m| m.available);
                actions = actions.child(self.button(
                    SharedString::from(format!("dependency-{name}")),
                    format!(
                        "{} {name} {range}",
                        if installed {
                            tr_static!("marketplace-market-install-controls-manage")
                        } else {
                            tr_static!("marketplace-market-install-controls-find")
                        }
                    ),
                    move |a, w, cx| {
                        let filter = if installed {
                            Filter::Installed
                        } else {
                            Filter::Source(Provider::for_id(&key))
                        };
                        a.choose_market_filter(filter, &key, w, cx);
                        if let Some(m) = crate::bundled::find(&key).filter(|m| m.available) {
                            a.select_market_entry(Entry::bundled(m), cx);
                        } else if let Some(pkg) = a.market.installed.get(&key) {
                            a.select_market_entry(pkg.entry.clone(), cx);
                        }
                    },
                    cx,
                ));
            }
        }
        if let Some(current) = installed
            && let Err(reason) = approvals.check(&current.entry)
        {
            actions = actions.child(div().w_full().text_color(p.error).child(crate::tr!(
                "marketplace-market-install-controls-installed-extension-blocked",
                reason = reason.to_string()
            )));
        }
        if installed.is_some_and(|p| approvals.check(&p.entry).is_ok())
            && let Some(reason) = self
                .config_catalog
                .policy_blocks
                .get(&id.to_ascii_lowercase())
        {
            actions = actions.child(div().w_full().text_color(p.error).child(reason.clone()));
        }
        if let Some(package) = installed
            && approvals.check(&package.entry).is_ok()
            && !self.config_catalog.policy_blocks.contains_key(&id)
        {
            if let Some(service) = self.config_catalog.native_languages.get(&id)
                && let Some((tool, range)) = &service.server_tool
                && service.id == id
                && !package.verification_failed
                && self.settings.vscode.enabled(&id)
            {
                let key = id.clone();
                let approved = self
                    .settings
                    .vscode
                    .component_servers
                    .get(&id)
                    .is_some_and(|g| g.matches(service));
                let label = if approved {
                    crate::tr!("component-server-disable")
                } else {
                    crate::tr!("component-server-install")
                };
                if self.market.operations.preparing_server(&id) {
                    actions = actions.child(crate::tr!("component-server-preparing"));
                } else if !self.market.operations.busy() {
                    actions = actions.child(self.button(
                        "component-server",
                        label,
                        move |a, _, cx| {
                            a.configure_component_server(&key, approved, cx);
                        },
                        cx,
                    ));
                    if !approved {
                        actions =
                            actions.child(div().w_full().text_color(p.muted).child(crate::tr!(
                                "component-server-consent",
                                tool = tool.clone(),
                                range = range.clone()
                            )));
                    }
                }
            }
            let message = if package.verification_failed {
                Some(tr_static!(
                    "marketplace-market-install-controls-package-verification-failed-check-the-approved"
                ))
            } else if package.incompatible {
                Some(tr_static!(
                    "marketplace-market-install-controls-this-version-uses-an-incompatible-provider"
                ))
            } else if let Some(extension) = self.vscode_extensions.iter().find(|e| e.id == id) {
                if !self.settings.vscode.enabled(&id) {
                    Some(tr_static!(
                        "marketplace-market-install-controls-disabled-in-this-profile-choose-enable"
                    ))
                } else if !extension.available(self.extension_workspace_trusted()) {
                    Some(tr_static!(
                        "marketplace-market-install-controls-disabled-by-workspace-trust-review-this"
                    ))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(message) = message {
                actions = actions.child(div().w_full().text_color(p.muted).child(message));
            }
        }
        if self.market.operations.installing(&id) {
            return actions.child(
                text(tr_static!("marketplace-market-install-controls-installing"))
                    .text_color(p.accent),
            );
        }
        if let Some(current) = installed {
            let shared = self.workspace.updates();
            let state = shared.borrow();
            let prefs = &self.settings.vscode.updates;
            let policy = prefs.policy(&id);
            let auto_id = id.clone();
            actions = actions.child(self.dialog_checkbox(
                "extension-auto-update",
                tr_static!("marketplace-market-install-controls-auto-update"),
                policy.automatic.unwrap_or(!current.local_vsix),
                move |a, v, _, cx| {
                    a.change_updates(
                        |p| p.extensions.entry(auto_id.clone()).or_default().automatic = Some(v),
                        cx,
                    );
                },
                cx,
            ));
            if let Some(e) = state.cache.available.get(&id).or_else(|| {
                (release.installable()
                    && release.pre_release == current.entry.pre_release
                    && crate::extension_adapter::version_key(&release.version)
                        > crate::extension_adapter::version_key(&current.entry.version))
                .then_some(release)
            }) {
                let e = e.clone();
                actions = actions.child(self.primary_button(
                    "update-one",
                    crate::tr!(
                        "marketplace-market-install-controls-update-to",
                        version = e.version.to_string()
                    ),
                    move |a, _, cx| a.request_update(e.clone(), cx),
                    cx,
                ));
            }
            if state.cache.needs_node.contains_key(&id)
                && !state.ready.iter().any(|p| p.job.entry.id() == id)
            {
                actions = actions.child(
                    text(tr_static!(
                        "marketplace-market-install-controls-requires-node-js-update"
                    ))
                    .text_color(p.accent),
                );
            }
            if policy.runtime != crate::updates::Decision::Ask {
                let key = id.clone();
                actions = actions.child(self.button(
                    "reset-node-choice",
                    if policy.runtime == crate::updates::Decision::Allow {
                        tr_static!(
                            "marketplace-market-install-controls-automatic-node-downloads-reset"
                        )
                    } else {
                        tr_static!("marketplace-market-install-controls-keep-on-node-change-reset")
                    },
                    move |a, _, cx| {
                        a.change_updates(
                            |p| {
                                p.extensions.entry(key.clone()).or_default().runtime =
                                    crate::updates::Decision::Ask
                            },
                            cx,
                        )
                    },
                    cx,
                ));
            }
            let key = id.clone();
            actions = actions.child(self.button(
                "other-version",
                tr_static!("marketplace-market-install-controls-install-another-version"),
                move |a, _, cx| {
                    let shared = a.workspace.updates();
                    let mut s = shared.borrow_mut();
                    if s.versions.as_ref().is_some_and(|(id, _)| id == &key) {
                        s.versions = None;
                    } else {
                        let tx = s.tx.clone();
                        let id = key.clone();
                        s.status =
                            tr_static!("marketplace-market-install-controls-loading-versions")
                                .into();
                        std::thread::spawn(move || {
                            let result = crate::updates::versions(&id, None);
                            let _ = tx.send(crate::updates::Event::Versions(id, result));
                        });
                    }
                    cx.notify();
                },
                cx,
            ));
            if let Some((_, versions)) = state.versions.as_ref().filter(|(key, _)| key == &id) {
                actions = actions.child(
                    div()
                        .id("available-versions")
                        .w_full()
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .children(
                            versions
                                .iter()
                                .filter(|e| e.version != current.entry.version)
                                .map(|e| {
                                    let e = e.clone();
                                    self.button(
                                        SharedString::from(format!("version-{}", e.version)),
                                        format!(
                                            "{}{}",
                                            e.version,
                                            if e.pre_release { " (pre-release)" } else { "" }
                                        ),
                                        move |a, _, cx| a.request_update(e.clone(), cx),
                                        cx,
                                    )
                                }),
                        ),
                );
            }
        } else if self.market.detail.is_some()
            && let Err(reason) = approvals.check(release)
        {
            actions = actions.child(div().text_color(p.error).child(reason.to_string()));
        } else if self.market.detail.is_some()
            && release.installable()
            && !self.market.operations.busy()
        {
            actions = actions.child(self.primary_button(
                "open-vsx-install",
                tr_static!("marketplace-market-install-controls-install"),
                |a, _, cx| a.install_market_entry(false, cx),
                cx,
            ));
            if Provider::for_id(&id) == Provider::OpenVsx {
                actions = actions
                    .child(self.button(
                        "install-runtime",
                        tr_static!("marketplace-market-install-controls-install-with-runtime"),
                        |a, _, cx| a.install_market_entry(true, cx),
                        cx,
                    ))
                    .child(text(self.runtime_install_hint()).text_color(p.muted));
            } else if id == crate::extension_adapter::adapter::ID {
                actions = actions.child(
                    text(tr_static!(
                        "marketplace-market-install-controls-this-signed-update-runs-vs-code"
                    ))
                    .text_color(p.muted),
                );
            }
        } else if self.market.detail.is_some() && !release.installable() {
            actions = actions.child(
                text(tr_static!(
                    "marketplace-market-install-controls-unavailable-for-this-platform"
                ))
                .text_color(p.muted),
            );
        }
        if self.market.operations.removing(&id) {
            return actions.child(
                text(tr_static!(
                    "marketplace-market-install-controls-uninstalling"
                ))
                .text_color(p.muted),
            );
        }
        if let Some(current) = installed {
            if !self.market.operations.busy() {
                let package_id = id.clone();
                actions = actions.child(self.button(
                    "open-vsx-uninstall",
                    tr_static!("marketplace-market-install-controls-uninstall"),
                    move |this, window, cx| {
                        this.confirm_extension_uninstall(package_id.clone(), window, cx)
                    },
                    cx,
                ));
            }
            if current.projected {
                let service = id.clone();
                let disabled =
                    crate::native_package::disabled(&self.extensions_directory(), &service);
                actions = actions.child(self.button(
                    "toggle-native",
                    if disabled {
                        tr_static!("marketplace-market-install-controls-enable")
                    } else {
                        tr_static!("marketplace-market-install-controls-disable")
                    },
                    move |a, _, cx| match crate::native_package::set_disabled(
                        &a.extensions_directory(),
                        &service,
                        !disabled,
                    ) {
                        Ok(()) => a.reload_shared_extensions(cx),
                        Err(e) => a.error(e.to_string(), cx),
                    },
                    cx,
                ));
            }
            actions = actions.child(
                text(crate::tr!(
                    "marketplace-market-install-controls-installed",
                    version = current.entry.version.to_string()
                ))
                .text_color(p.accent),
            );
            if id == crate::extension_adapter::adapter::ID {
                actions = actions.child(text(tr_static!(
                    "marketplace-market-install-controls-keep-this-adapter-enabled-to-run"
                )));
            }
            if current.requires_enablement {
                let label = if self.settings.vscode.enabled(&id) {
                    tr_static!("marketplace-market-install-controls-disable")
                } else {
                    tr_static!("marketplace-market-install-controls-enable")
                };
                actions = actions.child(self.button(
                    "open-vsx-enable",
                    label,
                    move |this, _, cx| {
                        this.toggle_vscode_extension(&id, cx);
                    },
                    cx,
                ));
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::downloads;
    #[test]
    fn rounds_downloads_and_promotes_units() {
        for (count, expected) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1K"),
            (1_550, "1.6K"),
            (999_950, "1M"),
            (65_019_735, "65M"),
            (4_255_908, "4.3M"),
        ] {
            assert_eq!(downloads(count), expected);
        }
    }
}
