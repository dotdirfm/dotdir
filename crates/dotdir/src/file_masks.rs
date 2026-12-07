use anyhow::{Result, ensure};
use globset::{GlobBuilder, GlobMatcher};
use std::path::Path;
pub(crate) struct Masks(Vec<(bool, GlobMatcher)>);
impl Masks {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn new(input: &str, case: bool, literal: bool) -> Result<Self> {
        let mut quoted = false;
        let mut part = String::new();
        let mut patterns = vec![];
        for c in input.chars().chain(Some(';')) {
            match c {
                '"' => quoted = !quoted,
                ';' | ',' if !quoted => {
                    let pattern = part.trim().replace('\\', "/");
                    if !pattern.is_empty() {
                        let glob = if literal {
                            globset::escape(&pattern)
                        } else {
                            pattern.clone()
                        };
                        patterns.push((
                            pattern.contains('/'),
                            GlobBuilder::new(&glob)
                                .literal_separator(true)
                                .case_insensitive(!case)
                                .build()?
                                .compile_matcher(),
                        ));
                    }
                    part.clear();
                }
                _ => part.push(c),
            }
        }
        ensure!(!quoted, "Unclosed double quote");
        Ok(Self(patterns))
    }
    pub(crate) fn matches(&self, path: &Path) -> bool {
        self.0.iter().any(|(full, g)| {
            g.is_match(if *full {
                path
            } else {
                Path::new(path.file_name().unwrap_or_default())
            })
        })
    }
}
