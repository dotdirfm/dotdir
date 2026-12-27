//! F1 command arguments are data. Never forward picker input to a shell.
use super::*;
use dotdir_provider_api::{
    Cancellation,
    component::{ArgumentSpec, Reply, Suggestion},
};
use extension_adapter::{QuickPick, QuickPickItem};

struct Words {
    args: Vec<String>,
    last: usize,
    finished: bool,
}

fn parse(input: &str) -> Words {
    let mut args = Vec::new();
    let mut word = String::new();
    let mut start = None;
    let mut quote = None;
    let mut escaped = false;
    for (i, c) in input.char_indices() {
        if escaped {
            word.push(c);
            escaped = false;
            continue;
        }
        if quote.is_none() && c.is_whitespace() {
            if start.take().is_some() {
                args.push(std::mem::take(&mut word));
            }
            continue;
        }
        start.get_or_insert(i);
        if c == '\\' && quote != Some('\'') {
            escaped = true
        } else if quote == Some(c) {
            quote = None
        } else if quote.is_none() && matches!(c, '"' | '\'') {
            quote = Some(c)
        } else {
            word.push(c)
        }
    }
    if start.is_some() {
        args.push(word);
    }
    Words {
        args,
        last: start.unwrap_or(input.len()),
        finished: quote.is_none() && !escaped,
    }
}

fn insert(input: &str, value: &str) -> String {
    let prefix = &input[..parse(input).last];
    if value.is_empty() || value.contains(['"', '\'', '\\']) || value.contains(char::is_whitespace)
    {
        let quoted = value.replace('\\', "\\\\").replace('"', "\\\"");
        format!("{prefix}\"{quoted}\" ")
    } else {
        format!("{prefix}{value} ")
    }
}

#[derive(Default)]
struct Request(Cancellation);
impl Drop for Request {
    fn drop(&mut self) {
        self.0.cancel()
    }
}

pub(crate) struct Picker {
    extension: String,
    id: String,
    spec: ArgumentSpec,
    generation: u64,
    workspace: Option<PathBuf>,
    query: String,
    items: Vec<Suggestion>,
    runnable: bool,
    pending: Request,
    hint: &'static str,
}

impl Picker {
    pub(crate) fn hint(&self) -> &'static str {
        self.hint
    }
    pub(super) fn retire(&mut self) {
        self.pending.0.cancel();
        self.items.clear();
        self.runnable = false;
        self.hint = tr_static!("command-arguments-unavailable");
    }
}
fn row(label: String, detail: Option<String>) -> QuickPickItem {
    QuickPickItem {
        label,
        description: None,
        detail,
        separator: false,
    }
}

impl DotDir {
    pub(super) fn open_arguments(
        &mut self,
        extension: String,
        id: String,
        title: String,
        spec: ArgumentSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = QuickPick {
            title: Some(title),
            place_holder: Some(spec.description.clone()),
            items: vec![],
            match_on_description: false,
            match_on_detail: false,
        };
        let picker = Picker {
            extension,
            id,
            spec,
            generation: self.extension_generation,
            workspace: self.vscode_host.workspace().map(Path::to_owned),
            query: String::new(),
            items: vec![],
            runnable: false,
            pending: Request::default(),
            hint: "",
        };
        self.show_modal(
            Modal::QuickPick {
                request,
                action: QuickPickAction::Arguments(Box::new(picker)),
            },
            window,
            cx,
        );
        self.update_arguments(false, window, cx)
    }

    pub(super) fn update_arguments(
        &mut self,
        run: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.modal,
            Some(Modal::QuickPick {
                action: QuickPickAction::Arguments(_),
                ..
            })
        ) {
            return;
        }
        let trusted = self.guest_workspace_trusted();
        let Some(Modal::QuickPick {
            request,
            action: QuickPickAction::Arguments(p),
        }) = &mut self.modal
        else {
            return;
        };
        self.palette_cursor = 0;
        request.items.clear();
        p.retire();
        let Some(worker) = self.native_commands.get(&p.extension).cloned() else {
            return;
        };
        if !trusted
            || p.generation != self.extension_generation
            || p.workspace.as_deref() != self.vscode_host.workspace()
        {
            return;
        }
        let query = self.dialog_input.read(cx).value().to_string();
        p.query = query.clone();
        let Words {
            mut args,
            finished,
            last,
        } = parse(&query);
        if !run
            && !args.is_empty()
            && query.ends_with(char::is_whitespace)
            && finished
            && last == query.len()
        {
            args.push(String::new())
        }
        if !p.spec.accepts(&args, !run) || (run && !finished) {
            p.hint = tr_static!("command-arguments-invalid");
            return;
        }
        p.runnable = !run && finished && p.spec.accepts(&args, false);
        if p.runnable {
            request.items.push(row(
                tr_static!("command-arguments-run").into(),
                (!p.spec.tooltip.is_empty()).then(|| p.spec.tooltip.clone()),
            ));
        }
        p.hint = if run {
            tr_static!("command-arguments-running")
        } else {
            tr_static!("command-arguments-required")
        };
        p.pending = Request::default();
        let token = p.pending.0.clone();
        let id = p.id.clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            if !run {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
            }
            if token.cancelled() {
                return;
            }
            let stop = token.clone();
            let reply = cx
                .background_executor()
                .spawn(async move { worker.arguments(id, args, !run, trusted, &stop) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if token.cancelled() || this.dialog_input.read(cx).value().as_ref() != query {
                    return;
                }
                let trusted = this.guest_workspace_trusted();
                let Some(Modal::QuickPick {
                    request,
                    action: QuickPickAction::Arguments(p),
                }) = &mut this.modal
                else {
                    return;
                };
                if !trusted
                    || p.generation != this.extension_generation
                    || p.workspace.as_deref() != this.vscode_host.workspace()
                {
                    p.retire();
                    request.items.clear();
                    cx.notify();
                    return;
                }
                match reply {
                    Ok(Reply::Suggestions { items }) => {
                        request.items.extend(
                            items
                                .iter()
                                .map(|s| row(s.label.clone(), Some(s.text.clone()))),
                        );
                        p.items = items;
                    }
                    Ok(Reply::Output { text, sections }) => {
                        let preview = |s: &str| {
                            Some(s.lines().next().unwrap_or("").chars().take(128).collect())
                        };
                        let mut items = vec![row(
                            tr_static!("command-output-copy").into(),
                            preview(&text),
                        )];
                        items.extend(
                            sections
                                .iter()
                                .map(|s| row(s.label.clone(), preview(&text[s.range.clone()]))),
                        );
                        let request = QuickPick {
                            title: request.title.clone(),
                            place_holder: Some(tr_static!("command-output-explanation").into()),
                            items,
                            match_on_description: false,
                            match_on_detail: true,
                        };
                        this.show_modal(
                            Modal::QuickPick {
                                request,
                                action: QuickPickAction::CopyOutput(text, sections),
                            },
                            window,
                            cx,
                        );
                    }
                    Err(err) => {
                        p.hint = tr_static!("command-arguments-failed");
                        if run {
                            this.report_error(tr_static!("command-arguments-failed"), &err, cx);
                        } else {
                            request
                                .items
                                .push(row(p.hint.into(), Some(err.to_string())));
                        }
                    }
                    _ => unreachable!("validated component reply"),
                }
                cx.notify()
            });
        })
        .detach();
    }

    pub(super) fn accept_arguments(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::QuickPick {
            action: QuickPickAction::Arguments(p),
            ..
        }) = &self.modal
        else {
            return;
        };
        if self.dialog_input.read(cx).value().as_ref() != p.query {
            return;
        }
        if p.runnable && index == 0 {
            self.update_arguments(true, window, cx);
            return;
        }
        let Some(item) = p.items.get(index - usize::from(p.runnable)) else {
            return;
        };
        let value = insert(&p.query, &item.text);
        let run = item.run;
        self.dialog_input.update(cx, |s, cx| {
            let end = value.encode_utf16().count() as u32;
            s.set_value(value, window, cx);
            s.set_cursor_position(lsp_types::Position::new(0, end), window, cx);
            s.focus(window, cx);
        });
        self.update_arguments(run, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn arguments_are_data() {
        let w = parse(r#"one 'San José' 東京\ 市 "" "$USER;*" "#);
        assert!(w.finished);
        assert_eq!(w.args, ["one", "San José", "東京 市", "", "$USER;*"]);
        assert!(!parse("open 'quote").finished);
        assert!(!parse("escape\\").finished);
        for input in ["α old", "α 'incomplete", "α "] {
            let value = r#"two "words" \ 梅"#;
            let s = insert(input, value);
            assert_eq!(parse(&s).args, ["α", value]);
        }
    }
    #[core::prelude::v1::test]
    fn replacing_input_and_closing_revoke_work() {
        let mut job = Request::default();
        let stale = job.0.clone();
        job = Request::default();
        assert!(stale.cancelled());
        let next = job.0.clone();
        assert!(!next.cancelled());
        drop(job);
        assert!(next.cancelled());
    }
}
