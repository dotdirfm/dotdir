//! DotDir command dispatch is independent of shell availability. Passive providers
//! receive only matching drafts and cannot execute a command through their replies.
use super::*;
use crate::path_input::list_paths;
use dotdir_extension_host::{
    CommandCompletion, CommandHighlight, CommandLineContributions as Hooks,
};
use std::sync::LazyLock;

static NAMED: LazyLock<Hooks> = LazyLock::new(|| {
    let raw = dotdir_extension_api::manifest_str(include_str!(
        "../../../../extensions/embedded/named-folders/extension.yaml"
    ))
    .unwrap();
    let manifest = dotdir_extension_host::discovery::importer("extension.yaml")
        .unwrap()
        .import(raw)
        .unwrap();
    serde_json::from_value(serde_json::Value::Object(manifest.contributions)).unwrap()
});

#[derive(PartialEq)]
struct Draft {
    text: String,
    cursor: usize,
    focused: bool,
    cwd: Location,
    terminal: Option<u64>,
    shell_menu: bool,
    browsing_history: bool,
    accent: Hsla,
}

#[derive(Default)]
pub(crate) struct State {
    pub(super) items: Vec<CommandCompletion>,
    pub(super) index: Option<usize>,
    pub(super) hint: String,
    signature: Option<Draft>,
    revision: u64,
    task: Option<Task<()>>,
    highlights: Vec<CommandHighlight>,
}
const MAX_PROMPT_ROWS: usize = 4;

impl State {
    pub(crate) fn rows(&self) -> usize {
        self.signature
            .as_ref()
            .map_or(1, |d| d.text.split('\n').take(MAX_PROMPT_ROWS).count())
    }

    pub(super) fn invalidate(&mut self) {
        self.dismiss();
        self.signature = None;
    }
    pub(super) fn dismiss(&mut self) {
        self.task = None;
        self.revision = self.revision.wrapping_add(1);
        self.items.clear();
        self.index = None;
    }
}
fn route<'a>(
    line: &str,
    hooks: impl Iterator<Item = (Option<&'a str>, &'a Hooks)>,
) -> anyhow::Result<Option<(Option<&'a str>, &'a str, &'a str)>> {
    let mut candidates = hooks
        .flat_map(|(owner, h)| {
            h.command_line_commands
                .iter()
                .filter(move |t| t.matches(line))
                .map(move |t| (owner, t.prefix.as_str(), t.command.as_str()))
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(_, prefix, _)| prefix.len());
    let result = candidates.pop();
    if let (Some((a, p, _)), Some((b, q, _))) = (result, candidates.pop()) {
        anyhow::ensure!(
            p != q,
            "Duplicate command prefix {p} in {} and {}",
            a.unwrap_or("Named Folders"),
            b.unwrap_or("Named Folders")
        );
    }
    Ok(result)
}

// Limit passive requests to simple, explicitly scoped drafts.
fn allow_passive(line: &str) -> bool {
    !line.starts_with(char::is_whitespace)
        && !line.contains([';', '|', '&', '\n', '\r', '`'])
        && !line.contains("$(")
}

fn valid_range(line: &str, start: usize, end: usize) -> bool {
    line.get(start..end).is_some()
}
fn apply(line: &str, c: &CommandCompletion) -> Option<(String, usize)> {
    if !valid_range(line, c.start, c.end) || c.insert_text.chars().any(char::is_control) {
        return None;
    }
    let mut next = line.to_owned();
    next.replace_range(c.start..c.end, &c.insert_text);
    Some((next, c.start + c.insert_text.len()))
}

fn tokens(line: &str, custom: Option<&str>) -> Vec<CommandHighlight> {
    let mut out = vec![];
    let mut mark = |start, end, kind: &str| {
        out.push(CommandHighlight {
            start,
            end,
            kind: kind.into(),
        })
    };
    if let Some(prefix) = custom {
        mark(0, prefix.len(), "function");
        if prefix == "cd:" || prefix == "cd::" {
            let name = named_folders::parts(&line[prefix.len()..]).0;
            mark(prefix.len(), prefix.len() + name.len(), "namespace");
        }
        return out;
    }
    // A tolerant lexer keeps incomplete input useful. Never evaluate shell text.
    static TOKEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r###"'(?:[^']|'')*'?|"(?:\\.|[^"\\])*"?|#[^\n]*|[|;&<>]+|[^\s'"|;&<>]+"###,
        )
        .unwrap()
    });
    static VAR: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\$(?:\{[^}]*\}|[\w:]+)").unwrap());
    let mut command = true;
    let mut previous = 0;
    for m in TOKEN.find_iter(line) {
        if line[previous..m.start()].contains('\n') {
            command = true;
        }
        previous = m.end();
        let s = m.as_str();
        let kind = if s.starts_with('#') {
            "comment"
        } else if s.starts_with(['|', ';', '&', '<', '>']) {
            "operator"
        } else if s.starts_with(['\'', '"']) {
            "string"
        } else if command {
            "function"
        } else if s.starts_with('-') {
            "parameter"
        } else if s.starts_with('@') {
            "namespace"
        } else if s.parse::<f64>().is_ok() {
            "number"
        } else {
            ""
        };
        if !kind.is_empty() {
            mark(m.start(), m.end(), kind)
        }
        if kind != "comment" && !s.starts_with('\'') {
            for v in VAR.find_iter(s) {
                mark(m.start() + v.start(), m.start() + v.end(), "variable")
            }
        }
        command = s.starts_with(['|', ';', '&']);
    }
    out
}

impl DotDir {
    fn line_route(&self, line: &str) -> anyhow::Result<Option<(Option<&str>, &str, &str)>> {
        route(
            line,
            std::iter::once((None, &*NAMED)).chain(
                self.extensions
                    .iter()
                    .map(|e| (Some(e.manifest.id.as_str()), &e.command_line)),
            ),
        )
    }
    pub(super) fn dispatch_line(
        &mut self,
        line: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<bool> {
        self.sync_line(w, cx);
        let Some((owner, prefix, command)) = self.line_route(line)? else {
            return Ok(false);
        };
        let arg = line[prefix.len()..].trim();
        match owner {
            None if command == "save" => {
                self.save_alias(arg, self.pane_location(self.active), cx)?
            }
            None => {
                if !self.line_state.items.is_empty()
                    && (arg.is_empty() || self.alias_target(&format!("@{arg}"), true).is_err())
                {
                    self.line_state.index = Some(0);
                    cx.notify();
                    return Ok(true);
                }
                anyhow::ensure!(!arg.is_empty(), "Save a named folder with cd::name first");
                let target = self
                    .alias_target(&format!("@{arg}"), true)?
                    .context("Unknown named folder")?;
                if let Some(path) = target.local() {
                    anyhow::ensure!(path.is_dir(), "Folder does not exist: {}", target.display())
                }
                self.open_panel_location(self.active, target, false, w, cx);
            }
            Some(owner) => {
                let event = json!({"type":"commandLine","line":line,"argument":arg,"prefix":prefix,"cwd":self.pane_location(self.active).input_path()});
                self.queue_extension(
                    owner.into(),
                    command.into(),
                    prefix.into(),
                    event,
                    None,
                    true,
                );
            }
        }
        if let Some(t) = self.terminals.get_mut(self.terminal_active) {
            t.prompt.remember(line)
        }
        self.line_state.dismiss();
        self.command_line.update(cx, |s, cx| s.set_value("", w, cx));
        cx.notify();
        Ok(true)
    }
    pub(super) fn paint_line(&mut self, cx: &mut Context<Self>) {
        let line = self.command_line.read(cx).value();
        let prefix = self.line_route(&line).ok().flatten().map(|(_, p, _)| p);
        let resolver = crate::semantic_theme::Resolver {
            contributions: self.grammars.semantics.clone(),
            rules: cx
                .try_global::<crate::semantic_theme::ThemeRules>()
                .cloned()
                .unwrap_or_default(),
            textmate: cx
                .try_global::<crate::textmate::ActiveTheme>()
                .and_then(|t| t.0.clone()),
            editor: gpui_kit::component::Theme::global(cx)
                .highlight_theme
                .clone(),
        };
        let language = self
            .terminals
            .get(self.terminal_active)
            .map_or("shellscript", |t| {
                if t.dialect == "powershell" {
                    "powershell"
                } else {
                    "shellscript"
                }
            });
        let base = if line.len() <= 16384 {
            tokens(&line, prefix)
        } else {
            Vec::new()
        };
        let spans = base
            .iter()
            .chain(&self.line_state.highlights)
            .filter_map(|h| {
                if h.start == h.end || !valid_range(&line, h.start, h.end) {
                    return None;
                }
                let mut style = resolver.resolve(&h.kind, &[], language).unwrap_or_default();
                if h.kind == "namespace" || prefix.is_some() && h.start == 0 {
                    style.color = Some(self.palette.accent)
                }
                Some((h.start..h.end, style))
            })
            .collect();
        let hint = self.line_state.hint.clone();
        self.command_line
            .update(cx, |s, cx| s.set_input_presentation(spans, hint, cx));
    }
    pub(super) fn accept_line_item(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_line(w, cx);
        let Some(item) = self.line_state.items.get(index) else {
            return;
        };
        let Some((value, end)) = apply(&self.command_line.read(cx).value(), item) else {
            return;
        };
        self.line_state.dismiss();
        self.set_command_draft(value, Some(end), w, cx);
        cx.notify();
    }
    pub(crate) fn sync_line(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let input = self.command_line.read(cx);
        let t = self.terminals.get(self.terminal_active);
        let signature = Draft {
            text: input.value().to_string(),
            cursor: input.cursor(),
            focused: input.focus_handle(cx).is_focused(w),
            cwd: self.pane_location(self.active),
            terminal: t.map(|t| t.id),
            shell_menu: t.is_some_and(|t| t.prompt.menu.is_some()),
            browsing_history: t.is_some_and(|t| t.prompt.browsing_history()),
            accent: self.palette.accent,
        };
        if self.line_state.signature.as_ref() == Some(&signature) {
            return;
        }
        // A paste can grow the prompt and move the caret in the same frame.
        // Reveal it against the new height before the text area lays out.
        if signature.focused && signature.text.split('\n').nth(MAX_PROMPT_ROWS).is_some() {
            let row = input.cursor_position().line as usize;
            let height = f64::from(TERMINAL_ROW_HEIGHT);
            let top = row as f64 * height;
            let bottom = top + height - MAX_PROMPT_ROWS as f64 * height;
            let current = input.scroll_y_f64();
            let target = current.clamp(-top, -bottom);
            if target != current {
                self.command_line
                    .update(cx, |s, cx| s.set_scroll_y_f64(target, cx));
            }
        }
        self.refresh_line(&signature, w, cx);
        self.line_state.signature = Some(signature);
    }
    fn refresh_line(&mut self, draft: &Draft, w: &mut Window, cx: &mut Context<Self>) {
        self.line_state.dismiss();
        self.line_state.highlights.clear();
        let active = draft.focused
            && !draft.shell_menu
            && !draft.text.is_empty()
            && draft.text.len() <= 16384
            && draft.text.is_char_boundary(draft.cursor);
        // Recalled commands still get syntax highlighting. Keep the arrows
        // available for history until the user edits or requests completion.
        let suggest = active && !draft.browsing_history && !draft.text.contains('\n');
        self.line_state.hint = if suggest {
            self.terminals
                .get(self.terminal_active)
                .map(|t| t.prompt.suggestion(&draft.text))
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.paint_line(cx);
        if !active {
            return;
        }
        let line = draft.text.clone();
        let cursor = draft.cursor;
        let cwd = draft.cwd.input_path();
        let revision = self.line_state.revision;
        let before = &line[..cursor];
        let start = before
            .rfind(char::is_whitespace)
            .map_or(0, |i| i + before[i..].chars().next().unwrap().len_utf8());
        let named = self
            .line_route(&line)
            .ok()
            .flatten()
            .is_some_and(|(owner, p, _)| owner.is_none() && p == "cd:" && cursor >= p.len());
        let mut listing = None;
        if suggest
            && (named
                || (before[start..].starts_with('@')
                    && !before[..start].contains(['\'', '"', '`'])))
        {
            let start = if named { 3 } else { start + 1 };
            let fragment = &before[start..];
            let (name, tail) = named_folders::parts(fragment);
            let dialect = self
                .terminals
                .get(self.terminal_active)
                .map_or(if cfg!(windows) { "powershell" } else { "bash" }, |t| {
                    t.dialect.as_str()
                })
                .to_owned();
            if tail.is_empty() {
                for (alias, path) in named_folders::matching(&self.aliases(), name).take(100) {
                    if !named
                        && (path.contains("://")
                            || path.contains("!/")
                            || path.chars().any(char::is_control))
                    {
                        continue;
                    }
                    let insert_text = if named {
                        alias.clone()
                    } else {
                        crate::terminal::completion::quote(
                            &crate::archive::display_local_path(&self.resolve_path(path)),
                            &dialect,
                        )
                    };
                    self.line_state.items.push(CommandCompletion {
                        start: if named { start } else { start - 1 },
                        end: cursor,
                        insert_text,
                        label: alias.clone(),
                        description: path.clone(),
                        icon: Some("folder".into()),
                    });
                }
            } else {
                let split = fragment.rfind(['/', '\\']).unwrap() + 1;
                if let Ok(Some(parent)) =
                    self.alias_target(&format!("@{}", &fragment[..split]), true)
                    && (named || parent.local().is_some())
                {
                    listing = Some((
                        parent,
                        fragment[..split].to_string(),
                        fragment[split..].to_lowercase(),
                        if named { start } else { start - 1 },
                        dialect,
                    ));
                }
            }
        }
        let mut providers = vec![];
        let passive = allow_passive(&line);
        for ext in self.extensions.iter().filter(|_| passive) {
            for (kind, triggers) in [
                ("complete", &ext.command_line.command_line_completions),
                ("highlight", &ext.command_line.command_line_highlights),
            ] {
                if kind == "complete" && !suggest {
                    continue;
                }
                for trigger in triggers.iter().filter(|t| t.matches(&line)) {
                    providers.push((ext.manifest.id.clone(), trigger.command.clone(), kind));
                }
            }
        }
        cx.notify();
        if listing.is_none() && providers.is_empty() {
            return;
        }
        let fs = self.filesystems.without_password_prompts();
        let hidden = self.settings.show_hidden;
        self.line_state.task = Some(cx.spawn_in(w, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(75))
                .await;
            let event = json!({"line":line,"cursor":cursor,"cwd":cwd});
            let Ok(requests) = this.update(cx, |this, _| {
                let mut requests = vec![];
                if this.line_state.revision == revision
                    && let Some(host) = &this.extension_host
                {
                    for (id, command, kind) in providers {
                        requests.push((
                            kind,
                            host.invoke(
                                id.clone(),
                                command,
                                this.guest_context(&id, event.clone()),
                                json!({"type":kind}),
                            ),
                        ));
                    }
                }
                requests
            }) else {
                return;
            };
            let (items, highlights) = cx
                .background_executor()
                .spawn(async move {
                    let mut items = vec![];
                    let mut highlights = vec![];
                    if let Some((parent, base, filter, start, dialect)) = listing
                        && let Ok(paths) = list_paths(
                            &parent,
                            if named {
                                PathMode::Directory
                            } else {
                                PathMode::File
                            },
                            &fs,
                            hidden || filter.starts_with('.'),
                        )
                    {
                        for entry in paths
                            .into_iter()
                            .filter(|e| e.label.to_lowercase().starts_with(&filter))
                            .take(100)
                        {
                            let insert_text = if named {
                                format!("{base}{}", entry.label)
                            } else {
                                crate::terminal::completion::quote(&entry.value, &dialect)
                            };
                            items.push(CommandCompletion {
                                start,
                                end: cursor,
                                insert_text,
                                label: entry.label,
                                description: entry.value,
                                icon: Some(if entry.folder { "folder" } else { "file" }.into()),
                            });
                        }
                    }
                    for (kind, reply) in requests {
                        if let Ok(Ok(reply)) = reply.recv_timeout(Duration::from_secs(2)) {
                            if kind == "complete" {
                                items.extend(
                                    reply.completions.unwrap_or_default().into_iter().take(100),
                                )
                            } else {
                                highlights.extend(
                                    reply.highlights.unwrap_or_default().into_iter().take(512),
                                )
                            }
                        }
                    }
                    (items, highlights)
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| {
                let input = this.command_line.read(cx);
                if this.line_state.revision != revision
                    || input.value().as_ref() != line
                    || input.cursor() != cursor
                    || !input.focus_handle(cx).is_focused(w)
                    || this.pane_location(this.active).input_path() != cwd
                {
                    return;
                }
                this.line_state
                    .items
                    .extend(items.into_iter().filter(|c| apply(&line, c).is_some()));
                this.line_state.highlights = highlights;
                this.paint_line(cx);
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{CommandCompletion, NAMED, apply, route, tokens};
    #[test]
    fn sensitive_or_compound_drafts_stay_local() {
        for s in [
            " git push",
            "git status && echo secret",
            "git $(secret)",
            "git x\nsecret",
            "git `secret`",
        ] {
            assert!(!super::allow_passive(s))
        }
        assert!(super::allow_passive("git checkout ma"));
    }
    #[test]
    fn named_dispatch_is_specific_and_conflicts_fail_closed() {
        let hooks = || std::iter::once((None, &*NAMED));
        assert_eq!(route("cd::work", hooks()).unwrap().unwrap().2, "save");
        assert_eq!(route("cd:work", hooks()).unwrap().unwrap().2, "open");
        assert!(route("cd work", hooks()).unwrap().is_none());
        assert!(route("cd:work", hooks().chain([(Some("other"), &*NAMED)])).is_err());
    }
    #[test]
    fn completion_preserves_suffix_and_rejects_invalid_ranges() {
        let mut item = CommandCompletion {
            start: 2,
            end: 4,
            insert_text: "東京".into(),
            label: String::new(),
            description: String::new(),
            icon: None,
        };
        assert_eq!(apply("x é tail", &item), Some(("x 東京 tail".into(), 8)));
        item.end = 3;
        assert!(apply("x é tail", &item).is_none());
        item.end = 4;
        item.insert_text = "a\rb".into();
        assert!(apply("x é tail", &item).is_none());
    }
    #[test]
    fn unfinished_shell_strings_and_pipelines_are_colored() {
        assert_eq!(
            tokens("echo a\necho b", None)
                .iter()
                .filter(|h| h.kind == "function")
                .count(),
            2
        );
        let s = "Get-Item -Path '$literal' | echo \"$env:HOME";
        let marks = tokens(s, None);
        let got = marks
            .iter()
            .map(|m| (&s[m.start..m.end], m.kind.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            got,
            [
                ("Get-Item", "function"),
                ("-Path", "parameter"),
                ("'$literal'", "string"),
                ("|", "operator"),
                ("echo", "function"),
                ("\"$env:HOME", "string"),
                ("$env:HOME", "variable")
            ]
        );
    }
}
