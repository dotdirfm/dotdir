//! Language-specific bracket pairing and indentation rules.

use gpui::SharedString;
use regex::Regex;
use std::sync::Arc;

use super::SyntaxContext;

#[derive(Clone)]
struct IndentQuery(Arc<dyn Fn(&str) -> bool + Send + Sync>);
impl std::fmt::Debug for IndentQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("IndentQuery")
    }
}

/// A structural pair, used for indentation and splitting Enter between delimiters.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BracketPair {
    pub open: SharedString,
    pub close: SharedString,
}

impl BracketPair {
    pub fn new(open: impl Into<SharedString>, close: impl Into<SharedString>) -> Self {
        Self {
            open: open.into(),
            close: close.into(),
        }
    }
}

/// An automatic closing pair and the syntax contexts in which insertion is disabled.
/// Empty delimiters are ignored. Strings support delimiters such as `/*` and `*/`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AutoClosingPair {
    pub open: SharedString,
    pub close: SharedString,
    pub not_in: Vec<SyntaxContext>,
}

impl AutoClosingPair {
    pub fn new(open: impl Into<SharedString>, close: impl Into<SharedString>) -> Self {
        Self {
            open: open.into(),
            close: close.into(),
            not_in: Vec::new(),
        }
    }

    pub fn not_in(mut self, contexts: impl IntoIterator<Item = SyntaxContext>) -> Self {
        self.not_in = contexts.into_iter().collect();
        self
    }
}

/// Language indentation patterns, using Rust's `regex` syntax.
/// Patterns are compiled by the caller, so invalid expressions are reported at setup.
/// Applied on Enter: increase matches text before the caret; decrease matches text
/// after it. This does not reformat existing lines or indentation on paste.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct IndentationRules {
    pub increase_indent_pattern: Option<Arc<Regex>>,
    pub decrease_indent_pattern: Option<Arc<Regex>>,
}

impl IndentationRules {
    pub fn new(increase: Regex, decrease: Regex) -> Self {
        Self {
            increase_indent_pattern: Some(Arc::new(increase)),
            decrease_indent_pattern: Some(Arc::new(decrease)),
        }
    }
}

/// Declarative language editing rules, independent of editor preferences and parsers.
///
/// Mirrors the supported subset of Monaco's language configuration. `None` for
/// `auto_closing_pairs` uses `brackets`; `Some(vec![])` disables all automatic pairs.
/// Use the builders to configure a default value; additional language capabilities
/// can be added without breaking callers. Tree-sitter queries are configured in
/// the parser implementation, not in these rules.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LanguageConfig {
    pub word_pattern: Option<Arc<Regex>>,
    pub enter_rules: Vec<EnterRule>,
    pub line_comment: Option<String>,
    pub block_comment: Option<(String, String)>,
    pub brackets: Vec<BracketPair>,
    pub auto_closing_pairs: Option<Vec<AutoClosingPair>>,
    /// Automatic insertion is allowed before these characters, whitespace, or EOF.
    pub auto_close_before: SharedString,
    pub indentation_rules: Option<IndentationRules>,
    indent_query: Option<IndentQuery>,
}

impl Default for LanguageConfig {
    fn default() -> Self {
        let brackets = vec![
            BracketPair::new("(", ")"),
            BracketPair::new("[", "]"),
            BracketPair::new("{", "}"),
        ];
        let mut pairs: Vec<_> = brackets
            .iter()
            .map(|p| {
                AutoClosingPair::new(p.open.clone(), p.close.clone())
                    .not_in([SyntaxContext::String, SyntaxContext::Comment])
            })
            .collect();
        pairs.extend(
            [
                AutoClosingPair::new("\"", "\""),
                AutoClosingPair::new("'", "'"),
            ]
            .into_iter()
            .map(|p| p.not_in([SyntaxContext::String, SyntaxContext::Comment])),
        );
        Self {
            brackets,
            auto_closing_pairs: Some(pairs),
            auto_close_before: ";:.,=}])>".into(),
            indentation_rules: None,
            indent_query: None,
            word_pattern: None,
            enter_rules: vec![],
            line_comment: None,
            block_comment: None,
        }
    }
}

impl LanguageConfig {
    pub fn brackets(mut self, pairs: impl IntoIterator<Item = BracketPair>) -> Self {
        self.brackets = pairs.into_iter().collect();
        self
    }
    pub fn auto_closing_pairs(mut self, pairs: impl IntoIterator<Item = AutoClosingPair>) -> Self {
        self.auto_closing_pairs = Some(pairs.into_iter().collect());
        self
    }
    pub fn auto_close_before(mut self, characters: impl Into<SharedString>) -> Self {
        self.auto_close_before = characters.into();
        self
    }
    pub fn indentation_rules(mut self, rules: IndentationRules) -> Self {
        self.indentation_rules = Some(rules);
        self
    }

    pub(crate) fn closing_pairs(&self) -> impl Iterator<Item = (&str, &str, &[SyntaxContext])> {
        let configured = self
            .auto_closing_pairs
            .as_ref()
            .into_iter()
            .flatten()
            .map(|p| (p.open.as_ref(), p.close.as_ref(), p.not_in.as_slice()));
        let fallback = self
            .brackets
            .iter()
            .filter(|_| self.auto_closing_pairs.is_none())
            .map(|p| (p.open.as_ref(), p.close.as_ref(), &[][..]));
        configured
            .chain(fallback)
            .filter(|(open, close, _)| !open.is_empty() && !close.is_empty())
    }

    pub fn set_indent_query(&mut self, f: impl Fn(&str) -> bool + Send + Sync + 'static) {
        self.indent_query = Some(IndentQuery(Arc::new(f)));
    }

    pub(crate) fn opens_indent(&self, text: &str) -> bool {
        if let Some(q) = &self.indent_query {
            return (q.0)(text);
        }
        self.indentation_rules
            .as_ref()
            .and_then(|r| r.increase_indent_pattern.as_ref())
            .map_or_else(
                || {
                    self.brackets
                        .iter()
                        .any(|p| !p.open.is_empty() && text.trim_end().ends_with(p.open.as_ref()))
                },
                |r| r.is_match(text),
            )
    }

    pub(crate) fn closes_indent(&self, text: &str) -> bool {
        self.indentation_rules
            .as_ref()
            .and_then(|r| r.decrease_indent_pattern.as_ref())
            .is_some_and(|r| r.is_match(text))
    }
}

#[derive(Debug, Clone)]
pub struct EnterRule {
    pub before: Arc<Regex>,
    pub after: Option<Arc<Regex>>,
    pub previous: Option<Arc<Regex>>,
    pub indent: u64,
    pub append: String,
    pub remove: usize,
}
impl LanguageConfig {
    pub fn enter(
        &self,
        before: &str,
        after: &str,
        previous: &str,
        unit: &str,
    ) -> Option<(String, usize)> {
        let rule = self.enter_rules.iter().find(|r| {
            r.before.is_match(before)
                && r.after.as_ref().is_none_or(|p| p.is_match(after))
                && r.previous.as_ref().is_none_or(|p| p.is_match(previous))
        })?;
        let mut base: String = before
            .chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .collect();
        base.truncate(base.len().saturating_sub(rule.remove));
        let mut inner = base.clone();
        match rule.indent {
            1 | 2 => inner.push_str(unit),
            3 => {
                if inner.ends_with('\t') {
                    inner.pop();
                } else {
                    inner.truncate(inner.len().saturating_sub(unit.len()))
                }
            }
            _ => {}
        }
        let mut text = format!("\n{inner}{}", rule.append);
        let caret = text.len();
        if rule.indent == 2 {
            text.push('\n');
            text.push_str(&base)
        }
        Some((text, caret))
    }

    // Bounded lexical fallback for buffers without a synchronous grammar.
    // A slash after an expression is division. Inside a regex, escaped slashes
    // and character classes do not end the literal.
    pub fn lexical_context(&self, mut text: &str) -> SyntaxContext {
        let line = self.line_comment.as_deref().unwrap_or("//");
        let (open, close) = self
            .block_comment
            .as_ref()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .unwrap_or(("/*", "*/"));
        let mut can_regex = true;
        while let Some(c) = text.chars().next() {
            if !line.is_empty() && text.starts_with(line) {
                let Some((_, tail)) = text.split_once('\n') else {
                    return SyntaxContext::Comment;
                };
                text = tail;
                can_regex = true;
                continue;
            }
            if !open.is_empty() && !close.is_empty() && text.starts_with(open) {
                let Some((_, tail)) = text[open.len()..].split_once(close) else {
                    return SyntaxContext::Comment;
                };
                text = tail;
                continue;
            }
            text = &text[c.len_utf8()..];
            let regex = c == '/' && can_regex;
            if regex || matches!(c, '\'' | '"' | '`') {
                let mut class = false;
                loop {
                    let Some(next) = text.chars().next() else {
                        return if regex {
                            SyntaxContext::Regex
                        } else {
                            SyntaxContext::String
                        };
                    };
                    text = &text[next.len_utf8()..];
                    if next == '\\' {
                        if let Some(escaped) = text.chars().next() {
                            text = &text[escaped.len_utf8()..]
                        }
                        continue;
                    }
                    if next == '\n' && c != '`' {
                        break;
                    }
                    if regex {
                        if next == '[' {
                            class = true
                        } else if next == ']' {
                            class = false
                        }
                    }
                    if next == c && !class {
                        break;
                    }
                }
                can_regex = false;
            } else if c.is_alphanumeric() || matches!(c, '_' | '$') {
                let n = text
                    .find(|x: char| !x.is_alphanumeric() && !matches!(x, '_' | '$'))
                    .unwrap_or(text.len());
                can_regex = matches!(
                    (c, &text[..n]),
                    ('r', "eturn") | ('t', "hrow") | ('c', "ase")
                );
                text = &text[n..];
            } else if !c.is_whitespace() {
                can_regex = "=(:,!&|?;[{".contains(c)
            }
        }
        SyntaxContext::Code
    }
}

#[test]
fn configured_context_and_enter() {
    let mut c = LanguageConfig::default();
    for (prefix, expected) in [
        ("let x = /[a/b]", SyntaxContext::Regex),
        ("return /a\\/", SyntaxContext::Regex),
        ("x / y", SyntaxContext::Code),
        ("/* x\ny", SyntaxContext::Comment),
        ("x = '//", SyntaxContext::String),
        ("/abc/;", SyntaxContext::Code),
    ] {
        assert_eq!(c.lexical_context(prefix), expected, "{prefix}")
    }
    c.enter_rules.push(EnterRule {
        before: Arc::new(Regex::new("BEGIN$").unwrap()),
        after: Some(Arc::new(Regex::new("^END").unwrap())),
        previous: None,
        indent: 2,
        append: "// ".into(),
        remove: 0,
    });
    assert_eq!(
        c.enter("  BEGIN", "END", "", "  "),
        Some(("\n    // \n  ".into(), 8))
    );
    assert_eq!(c.enter("  BEGIN", "other", "", "  "), None);
}
