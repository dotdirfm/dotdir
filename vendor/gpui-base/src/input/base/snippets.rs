use super::*;
use std::collections::BTreeMap;

#[derive(Default, Debug)]
pub(super) struct Stops {
    groups: BTreeMap<u32, Vec<Range<usize>>>,
    choices: BTreeMap<u32, Vec<String>>,
    active: u32,
}
const END: u32 = u32::MAX;
impl Stops {
    pub(super) fn track(&mut self, r: &Range<usize>, len: usize) -> bool {
        let delta = len as isize - r.len() as isize;
        if !self.groups[&self.active]
            .iter()
            .any(|s| s.start <= r.start && r.end <= s.end)
        {
            return false;
        }
        for (&id, spans) in &mut self.groups {
            spans.retain_mut(|s| {
                if (id == self.active || s.start != s.end && s != r)
                    && s.start <= r.start
                    && r.end <= s.end
                {
                    s.end = s.end.saturating_add_signed(delta)
                } else if s.start >= r.end {
                    s.start = s.start.saturating_add_signed(delta);
                    s.end = s.end.saturating_add_signed(delta)
                } else if s.end > r.start {
                    return false;
                }
                true
            });
        }
        self.groups.retain(|_, v| !v.is_empty());
        true
    }
}

#[derive(Default)]
struct Expansion {
    text: String,
    stops: Stops,
    values: BTreeMap<u32, String>,
}
impl Expansion {
    fn parse(
        &mut self,
        input: &mut std::iter::Peekable<std::str::Chars>,
        vars: &BTreeMap<String, String>,
        depth: usize,
    ) {
        while let Some(c) = input.next() {
            match c {
                '}' if depth > 0 => return,
                '\\' if matches!(input.peek(), Some('$' | '\\' | '}')) => {
                    self.text.push(input.next().unwrap())
                }
                '$' if depth < 64 => {
                    let original = input.clone();
                    let braced = input.next_if_eq(&'{').is_some();
                    let numeric = input.peek().is_some_and(char::is_ascii_digit);
                    let mut key = String::new();
                    while let Some(c) = input.next_if(|c| {
                        c.is_ascii_digit() || !numeric && (c.is_ascii_alphabetic() || *c == '_')
                    }) {
                        key.push(c)
                    }
                    if key.is_empty() || braced && !matches!(input.peek(), Some('}' | ':' | '|')) {
                        *input = original;
                        self.text.push('$');
                        continue;
                    }
                    let start = self.text.len();
                    let id = key
                        .parse::<u32>()
                        .ok()
                        .map(|i| if i == 0 { END } else { i });
                    let known = id
                        .and_then(|i| self.values.get(&i))
                        .or_else(|| vars.get(&key))
                        .cloned();
                    if braced && input.next_if_eq(&':').is_some() {
                        if known.is_some() {
                            Self::default().parse(input, vars, depth + 1)
                        } else {
                            self.parse(input, vars, depth + 1)
                        }
                    } else if braced && input.next_if_eq(&'|').is_some() {
                        let mut options = vec![String::new()];
                        while let Some(c) = input.next() {
                            match c {
                                '|' if input.next_if_eq(&'}').is_some() => break,
                                ',' => options.push(String::new()),
                                '\\' => options.last_mut().unwrap().push(input.next().unwrap_or(c)),
                                _ => options.last_mut().unwrap().push(c),
                            }
                        }
                        if known.is_none() {
                            self.text.push_str(&options[0])
                        }
                        if let Some(i) = id {
                            self.stops.choices.insert(i, options);
                        }
                    } else {
                        if braced {
                            input.next();
                        }
                        if id.is_none() && known.is_none() {
                            self.text.push_str(&key)
                        }
                    }
                    if let Some(value) = known {
                        self.text.push_str(&value)
                    }
                    if let Some(i) = id {
                        self.values
                            .entry(i)
                            .or_insert_with(|| self.text[start..].to_owned());
                        self.stops
                            .groups
                            .entry(i)
                            .or_default()
                            .push(start..self.text.len());
                    }
                }
                _ => self.text.push(c),
            }
        }
    }
    fn expand(source: &str, vars: &BTreeMap<String, String>) -> Self {
        let mut e = Self::default();
        e.parse(&mut source.chars().peekable(), vars, 0);
        let end = e.text.len();
        e.stops.groups.entry(END).or_insert_with(|| vec![end..end]);
        e
    }
}

impl<M: InputModeKind> InputBaseState<M> {
    pub fn set_snippet_path(&mut self, path: &std::path::Path) {
        self.snippet_path = path.to_owned()
    }
    pub fn snippet_text(source: &str, vars: &BTreeMap<String, String>) -> String {
        Expansion::expand(source, vars).text
    }
    pub fn insert_snippets(
        &mut self,
        mut entries: Vec<(Range<usize>, String, BTreeMap<String, String>)>,
        additional: Vec<(Range<usize>, String)>,
        before: bool,
        after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_editable() || entries.is_empty() {
            return false;
        }
        let mut edits = Vec::new();
        let mut stops = Stops::default();
        let mut delta = 0isize;
        entries.sort_by_key(|e| e.0.start);
        for (r, source, mut vars) in entries {
            if r.start > r.end || r.end > self.text.len() {
                return false;
            }
            let path = &self.snippet_path;
            for (key, value) in [
                ("TM_FILENAME", path.file_name()),
                ("TM_FILENAME_BASE", path.file_stem()),
                ("TM_FILEPATH", Some(path.as_os_str())),
                ("TM_DIRECTORY", path.parent().map(|p| p.as_os_str())),
            ] {
                if let Some(v) = value {
                    vars.entry(key.into())
                        .or_insert_with(|| v.to_string_lossy().into_owned());
                }
            }
            let line = self.text.offset_to_position(r.start).line;
            vars.entry("TM_LINE_INDEX".into())
                .or_insert_with(|| line.to_string());
            vars.entry("TM_LINE_NUMBER".into())
                .or_insert_with(|| (line + 1).to_string());
            let selected = self.text.slice(r.clone()).to_string();
            vars.insert("TM_SELECTED_TEXT".into(), selected);
            let e = Expansion::expand(&source, &vars);
            let shift = additional
                .iter()
                .filter(|(a, _)| a.end <= r.start)
                .map(|(a, t)| t.len() as isize - a.len() as isize)
                .sum::<isize>();
            let base = r.start.saturating_add_signed(delta + shift);
            for (id, ranges) in e.stops.groups {
                stops
                    .groups
                    .entry(id)
                    .or_default()
                    .extend(ranges.into_iter().map(|s| base + s.start..base + s.end))
            }
            stops.choices.extend(e.stops.choices);
            delta += e.text.len() as isize - r.len() as isize;
            edits.push((r, e.text));
        }
        edits.extend(additional);
        edits.sort_by_key(|(r, _)| (r.start, r.end));
        if edits
            .windows(2)
            .any(|w| w[0].0.end > w[1].0.start || w[0].0 == w[1].0)
        {
            return false;
        }
        edits.reverse();
        self.snippet = None;
        self.undo_manager.break_transaction_coalescing();
        self.undo_manager.join_next |= !before;
        self.replace_text_in_ranges(&edits, window, cx);
        self.snippet = Some(stops);
        self.step_snippet(false, cx);
        self.undo_manager.join_next = !after;
        true
    }
    pub fn step_snippet(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let Some(s) = self.snippet.as_mut() else {
            return false;
        };
        let next = if back {
            s.groups.range(..s.active).next_back()
        } else {
            s.groups.range((s.active + 1)..).next()
        };
        let Some((&id, ranges)) = next else {
            return true;
        };
        s.active = id;
        let ranges = ranges.clone();
        if id == END {
            self.snippet = None
        }
        self.set_selected_range(ranges[0].clone(), cx);
        for r in ranges.into_iter().skip(1) {
            self.add_selection(r, cx)
        }
        true
    }
    pub fn snippet_choices(&self) -> Option<&[String]> {
        let s = self.snippet.as_ref()?;
        s.choices.get(&s.active).map(Vec::as_slice)
    }
    pub fn choose_snippet(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &self.snippet {
            let edits = s.groups[&s.active]
                .iter()
                .map(|r| (r.clone(), value.clone()))
                .collect::<Vec<_>>();
            self.replace_text_in_ranges(&edits, window, cx);
            self.step_snippet(false, cx);
        }
    }
    pub fn cancel_snippet(&mut self) -> bool {
        self.snippet.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_choices_and_mirrors() {
        let mut e = Expansion::expand(
            r"\$${1:name} = $1 ${2|a\,b,c|} $TM_FILENAME$0",
            &BTreeMap::from([("TM_FILENAME".into(), "demo".into())]),
        );
        assert_eq!(e.text, "$name = name a,b demo");
        assert_eq!(e.stops.choices[&2], ["a,b", "c"]);
        e.stops.active = 1;
        assert!(e.stops.track(&(8..12), 6));
        assert!(e.stops.track(&(1..5), 6));
        assert_eq!(e.stops.groups[&2], [17..20]);
        assert_eq!(e.stops.groups[&END], [25..25]);
    }
}
