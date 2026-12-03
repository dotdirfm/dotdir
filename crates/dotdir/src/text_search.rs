use super::*;
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkMatch};
use std::cell::RefCell;

const LIMIT: usize = 10_000;

pub(super) struct Status {
    cancel: CancelToken,
    pub(super) summary: RefCell<String>,
}
impl Drop for Status {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

struct Matches<'a> {
    matcher: &'a RegexMatcher,
    cancel: &'a CancelToken,
    remaining: usize,
    hits: Vec<Hit>,
}
impl Sink for Matches<'_> {
    type Error = std::io::Error;
    fn matched(&mut self, _: &Searcher, m: &SinkMatch<'_>) -> std::io::Result<bool> {
        let Ok(line) = std::str::from_utf8(m.bytes()) else {
            return Ok(true);
        };
        let line = line.trim_end_matches(['\r', '\n']);
        let row = m.line_number().unwrap_or(1) as u32 - 1;
        let mut previous = 0;
        let mut column = 0;
        self.matcher
            .find_iter(line.as_bytes(), |span| {
                column += line[previous..span.start()].encode_utf16().count() as u32;
                previous = span.start();
                let mut left = span.start().saturating_sub(64);
                while !line.is_char_boundary(left) {
                    left += 1;
                }
                let mut right = (span.start() + 256).min(line.len());
                while !line.is_char_boundary(right) {
                    right -= 1;
                }
                let prefix = line[left..span.start()].trim_start();
                let mut label = prefix.to_owned();
                label.push_str(&line[span.start()..right]);
                if right < line.len() {
                    label.push('…');
                }
                self.hits.push(Hit {
                    position: lsp_types::Position::new(row, column),
                    line: label,
                    highlight: prefix.len()..prefix.len() + span.end().min(right) - span.start(),
                });
                self.remaining -= 1;
                self.remaining > 0 && !self.cancel.is_cancelled()
            })
            .map_err(std::io::Error::other)?;
        Ok(self.remaining > 0 && !self.cancel.is_cancelled())
    }
}

fn collect(
    request: FileSearchRequest,
    open: HashMap<PathBuf, Rope>,
    cancel: CancelToken,
) -> anyhow::Result<(Vec<Group>, String)> {
    let matcher = RegexMatcherBuilder::new()
        .case_insensitive(!request.case_sensitive_content)
        .line_terminator(Some(b'\n'))
        .build(&regex::escape(&request.content_pattern))?;
    let pattern = globset::GlobBuilder::new(if request.file_pattern.is_empty() {
        "*"
    } else {
        &request.file_pattern
    })
    .case_insensitive(!request.case_sensitive_file_name)
    .build()?
    .compile_matcher();
    let mut searcher = SearcherBuilder::new()
        .line_number(true)
        .binary_detection(BinaryDetection::quit(0))
        .build();
    let mut groups = Vec::new();
    let mut remaining = LIMIT;
    let mut skipped = 0;
    let ignored = request.ignore_dirs;
    let walk = ignore::WalkBuilder::new(&request.start_path)
        .hidden(request.skip_hidden)
        .require_git(false)
        .filter_entry(move |e| {
            e.depth() == 0
                || !e.file_type().is_some_and(|t| t.is_dir())
                || !ignored.iter().any(|d| e.file_name() == d.as_str())
        })
        .build();
    for entry in walk {
        if remaining == 0 || cancel.is_cancelled() {
            break;
        }
        let Ok(entry) = entry else {
            skipped += 1;
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) || !pattern.is_match(entry.file_name()) {
            continue;
        }
        let path = entry.into_path();
        let mut sink = Matches {
            matcher: &matcher,
            cancel: &cancel,
            remaining,
            hits: vec![],
        };
        let result = if let Some(text) = open.get(&path) {
            searcher.search_slice(&matcher, text.to_string().as_bytes(), &mut sink)
        } else {
            searcher.search_path(&matcher, &path, &mut sink)
        };
        if result.is_err() {
            skipped += 1;
            continue;
        }
        remaining = sink.remaining;
        if !sink.hits.is_empty() {
            groups.push(Group {
                path: Location::Local(path),
                hits: sink.hits,
            });
        }
    }
    groups.sort_by_cached_key(|g| g.path.display());
    let mut summary = request.start_path;
    if remaining == 0 {
        summary.push_str(" · First 10,000 matches");
    }
    if skipped > 0 {
        summary.push_str(&format!(" · {skipped} unreadable entries"));
    }
    Ok((groups, summary))
}

impl DotDir {
    pub(in crate::app) fn show_text_results(
        &mut self,
        request: FileSearchRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self
            .documents
            .values()
            .filter_map(|d| Some((d.path.local()?.to_owned(), d.input.read(cx).text().clone())))
            .collect();
        let id = self.id();
        let groups = Rc::new(OnceCell::new());
        let cancel = CancelToken::new();
        let status = Rc::new(Status {
            cancel: cancel.clone(),
            summary: Default::default(),
        });
        let weak = Rc::downgrade(&status);
        let page = Page {
            id,
            symbol: request.content_pattern.clone(),
            text_search: Some(status),
            search: Page::filter(id, String::new(), window, cx),
            groups: groups.clone(),
            collapsed: HashSet::new(),
            selected: None,
        };
        self.dismiss(window, cx);
        self.install_results(page, cx);
        let work = cx
            .background_executor()
            .spawn(async move { collect(request, open, cancel) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let Some(status) = weak.upgrade() else { return };
            let (rows, summary) =
                result.unwrap_or_else(|e| (vec![], format!("Search failed · {e}")));
            *status.summary.borrow_mut() = summary;
            let _ = groups.set(rows);
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{CancelToken, FileSearchRequest, HashMap, Rope, collect};

    #[test]
    fn groups_live_and_closed_matches_with_utf16_positions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write(".gitignore", "ignored.rs\n");
        write("ignored.rs", "needle");
        write("other.txt", "needle");
        write("binary.rs", "\0needle");
        write("closed.rs", "one\r\n  needle\r\n");
        write("open.rs", "stale");
        let request = FileSearchRequest {
            start_path: root.display().to_string(),
            ignore_dirs_enabled: true,
            ignore_dirs: vec![],
            file_pattern: "*.rs".into(),
            content_pattern: "needle".into(),
            recursive: true,
            follow_symlinks: false,
            shell_patterns: true,
            case_sensitive_file_name: false,
            whole_words: false,
            regex: false,
            case_sensitive_content: false,
            all_charsets: false,
            first_hit: false,
            skip_hidden: false,
        };
        let open = HashMap::from([(root.join("open.rs"), Rope::from("😀 Needle needle"))]);
        let (groups, _) = collect(request, open, CancelToken::new()).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].hits[0].position, lsp_types::Position::new(1, 2));
        let hits = &groups[1].hits;
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].position.character, 3);
        assert_eq!(hits[1].position.character, 10);
        assert_eq!(&hits[0].line[hits[0].highlight.clone()], "Needle");
    }
}
