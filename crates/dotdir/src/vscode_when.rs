//! Parse manifest conditions once. Unknown keys are undefined and malformed
//! clauses never enable a command.
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

#[derive(Debug, Default)]
pub(crate) enum Rule {
    #[default]
    Always,
    Never,
    Key(String),
    Not(Box<Rule>),
    All(Vec<Rule>),
    Any(Vec<Rule>),
    Compare(String, String, String),
    Matches(String, Regex),
}

impl Rule {
    pub fn parse(source: Option<&str>) -> Self {
        let Some(source) = source.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::Always;
        };
        let mut parser = Parser(source, 0);
        parser
            .or()
            .filter(|_| parser.0.trim().is_empty())
            .unwrap_or(Self::Never)
    }

    pub fn configuration_keys(&self, keys: &mut std::collections::BTreeSet<String>) {
        let mut collect = |key: &str| {
            if let Some(setting) = key.strip_prefix("config.") {
                keys.insert(setting.to_owned());
            }
        };
        match self {
            Self::Not(inner) => inner.configuration_keys(keys),
            Self::Any(rules) | Self::All(rules) => {
                for rule in rules {
                    rule.configuration_keys(keys);
                }
            }
            Self::Key(key) | Self::Matches(key, _) => collect(key),
            Self::Compare(key, op, rhs) => {
                collect(key);
                if op == "in" || op == "not in" {
                    collect(rhs);
                }
            }
            Self::Always | Self::Never => {}
        }
    }

    pub fn test(&self, values: &Map<String, Value>) -> bool {
        let get = |key: &str| values.get(key).unwrap_or(&Value::Null);
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Key(key) => match get(key) {
                Value::Null => false,
                Value::Bool(b) => *b,
                Value::String(s) => !s.is_empty(),
                Value::Number(n) => n.as_f64() != Some(0.),
                _ => true,
            },
            Self::Not(rule) => !rule.test(values),
            Self::All(rules) => rules.iter().all(|rule| rule.test(values)),
            Self::Any(rules) => rules.iter().any(|rule| rule.test(values)),
            Self::Matches(key, regex) => get(key).as_str().is_some_and(|s| regex.is_match(s)),
            Self::Compare(key, op, rhs) => {
                let value = get(key);
                match op.as_str() {
                    "==" | "===" | "!=" | "!==" => {
                        let equal = match value {
                            Value::String(s) => s == rhs,
                            Value::Bool(_) | Value::Number(_) => value.to_string() == *rhs,
                            _ => false,
                        };
                        equal != op.starts_with('!')
                    }
                    "in" | "not in" => {
                        let found = match get(rhs) {
                            Value::Array(items) => items.contains(value),
                            Value::Object(map) => {
                                value.as_str().is_some_and(|s| map.contains_key(s))
                            }
                            _ => false,
                        };
                        found != (op == "not in")
                    }
                    _ => {
                        let Some((a, b)) = value
                            .as_f64()
                            .or_else(|| value.as_str()?.parse().ok())
                            .zip(rhs.parse::<f64>().ok())
                        else {
                            return false;
                        };
                        match op.as_str() {
                            ">" => a > b,
                            ">=" => a >= b,
                            "<" => a < b,
                            "<=" => a <= b,
                            _ => false,
                        }
                    }
                }
            }
        }
    }
}

struct Parser<'a>(&'a str, usize);
impl<'a> Parser<'a> {
    fn take(&mut self, prefix: &str) -> bool {
        if let Some(rest) = self.0.trim_start().strip_prefix(prefix) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn word(&mut self) -> Option<&'a str> {
        let s = self.0.trim_start();
        let n = s
            .find(|c: char| c.is_whitespace() || "()!&|=<>".contains(c))
            .unwrap_or(s.len());
        if n == 0 {
            return None;
        }
        self.0 = &s[n..];
        Some(&s[..n])
    }
    fn or(&mut self) -> Option<Rule> {
        let first = self.and()?;
        if !self.take("||") {
            return Some(first);
        }
        let mut rules = vec![first];
        loop {
            rules.push(self.and()?);
            if !self.take("||") {
                break;
            }
        }
        Some(Rule::Any(rules))
    }
    fn and(&mut self) -> Option<Rule> {
        let first = self.atom()?;
        if !self.take("&&") {
            return Some(first);
        }
        let mut rules = vec![first];
        loop {
            rules.push(self.atom()?);
            if !self.take("&&") {
                break;
            }
        }
        Some(Rule::All(rules))
    }
    fn atom(&mut self) -> Option<Rule> {
        if self.1 == 64 {
            return None;
        }
        self.1 += 1;
        let result = self.parse_atom();
        self.1 -= 1;
        result
    }
    fn parse_atom(&mut self) -> Option<Rule> {
        if self.take("!") {
            return Some(Rule::Not(Box::new(self.atom()?)));
        }
        if self.take("(") {
            let expr = self.or()?;
            return self.take(")").then_some(expr);
        }
        let key = self.word()?;
        if self.take("=~") {
            if !self.take("/") {
                return None;
            }
            let mut escaped = false;
            let mut class = false;
            let end = self.0.char_indices().find_map(|(i, c)| {
                if escaped {
                    escaped = false
                } else {
                    match c {
                        '\\' => escaped = true,
                        '[' => class = true,
                        ']' => class = false,
                        '/' if !class => return Some(i),
                        _ => {}
                    }
                }
                None
            })?;
            let pattern = self.0[..end].replace("\\/", "/");
            self.0 = &self.0[end + 1..];
            let count = self.0.bytes().take_while(|b| b"isumgy".contains(b)).count();
            let flags = &self.0[..count];
            self.0 = &self.0[count..];
            let re = RegexBuilder::new(&pattern)
                .case_insensitive(flags.contains('i'))
                .multi_line(flags.contains('m'))
                .dot_matches_new_line(flags.contains('s'))
                .build()
                .ok()?;
            return Some(Rule::Matches(key.into(), re));
        }
        let op = [
            "!==", "===", "!=", "==", ">=", "<=", ">", "<", "not in ", "in ",
        ]
        .into_iter()
        .find(|op| self.take(op));
        if let Some(op) = op {
            let rhs = if self.take("'") {
                let (s, rest) = self.0.split_once('\'')?;
                self.0 = rest;
                s
            } else {
                self.word()?
            };
            return Some(Rule::Compare(key.into(), op.trim().into(), rhs.into()));
        }
        Some(match key {
            "true" => Rule::Always,
            "false" => Rule::Never,
            _ => Rule::Key(key.into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_only_command_enablement() {
        let rule = Rule::parse(Some("!isWeb"));
        let mut context = Map::new();
        context.insert("isWeb".into(), Value::Bool(false));
        assert!(rule.test(&context));
        context.insert("isWeb".into(), Value::Bool(true));
        assert!(!rule.test(&context));
    }

    #[test]
    fn manifest_conditions() {
        let values = serde_json::json!({"lang":"typescriptreact","running":true,"count":3,"available":["typescriptreact"]});
        let values = values.as_object().unwrap();
        for (expr, expected) in [
            ("!missing && (running || false)", true),
            (
                "lang =~ /^(typescript|javascript)(react)?$/ && count >= 3",
                true,
            ),
            ("lang == 'typescriptreact' && lang in available", true),
            ("count < 3 || lang not in available", false),
            ("false", false),
            ("!missing &&", false),
            ("running && (lang == rust", false),
            ("missing =~ /./", false),
        ] {
            assert_eq!(Rule::parse(Some(expr)).test(values), expected, "{expr}");
        }
    }
}
