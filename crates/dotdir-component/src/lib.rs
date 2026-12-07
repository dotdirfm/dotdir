// Parse generated TSX so comments, HTML text and ordinary strings never
// trigger package discovery. A partial tree also works while typing.
pub fn module_specifiers(code: &str) -> Vec<std::ops::Range<usize>> {
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TSX.into())
        .is_err()
    {
        return vec![];
    }
    let Some(tree) = parser.parse(code, None) else {
        return vec![];
    };
    let mut cursor = tree.walk();
    let mut ranges = vec![];
    loop {
        let node = cursor.node();
        let literal = match node.kind() {
            "import_statement" | "export_statement" => node.child_by_field_name("source"),
            "call_expression"
                if node
                    .child_by_field_name("function")
                    .is_some_and(|n| n.kind() == "import") =>
            {
                node.child_by_field_name("arguments")
                    .and_then(|n| n.named_child(0))
            }
            _ => None,
        };
        if let Some(n) = literal
            && n.kind() == "string"
            && !n.has_error()
            && n.end_byte() > n.start_byte() + 2
        {
            ranges.push(n.start_byte() + 1..n.end_byte() - 1);
            if ranges.len() == 128 {
                break;
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return ranges;
            }
        }
    }
    ranges
}

use std::io::{Read, Write};
pub fn serve(provider: impl Provider) -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() != Some("--dotdir-project-v1") {
        return Err("Expected --dotdir-project-v1".into());
    }
    let mut input = Vec::new();
    std::io::stdin()
        .take(52 * 1024 * 1024 + 1)
        .read_to_end(&mut input)?;
    if input.len() > 52 * 1024 * 1024 {
        return Err("Request too large".into());
    }
    let (name, text): (String, String) = serde_json::from_slice(&input)?;
    let result = provider.project_with_metadata(std::path::Path::new(&name), &text)?;
    let bytes = serde_json::to_vec(&result)?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("Projection too large".into());
    }
    std::io::stdout().write_all(&bytes)?;
    Ok(())
}

use dotdir_core::projection::{Metadata, Output, Provider, Span};
use std::ops::Range;
use tree_sitter::{Node, Parser, Tree};

pub fn parse(language: tree_sitter::Language, text: &str) -> Result<Tree, String> {
    if text.len() > 8 * 1024 * 1024 {
        return Err("Component exceeds 8 MiB".into());
    }
    let mut parser = Parser::new();
    parser.set_language(&language).map_err(|e| e.to_string())?;
    parser
        .parse(text, None)
        .ok_or_else(|| "Could not parse component".into())
}
pub fn children(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..n.named_child_count()).filter_map(move |i| n.named_child(i as u32))
}
pub fn child<'a>(n: Node<'a>, kind: &str) -> Option<Node<'a>> {
    children(n).find(|c| c.kind() == kind)
}
pub fn text<'a>(n: Node<'_>, s: &'a str) -> &'a str {
    &s[n.byte_range()]
}

pub struct Source<'a> {
    pub original: &'a str,
    pub code: String,
    spans: Vec<Span>,
}
impl<'a> Source<'a> {
    pub fn new(original: &'a str) -> Self {
        Self {
            original,
            code: String::new(),
            spans: vec![],
        }
    }
    pub fn push(&mut self, s: &str) {
        self.code.push_str(s)
    }
    pub fn copy(&mut self, r: Range<usize>) {
        if r.is_empty() {
            return;
        }
        let start = self.code.len();
        self.push(&self.original[r.clone()]);
        self.spans.push(Span {
            source: r,
            generated: start..self.code.len(),
        });
    }
    pub fn node(&mut self, n: Node<'_>) {
        self.copy(n.byte_range())
    }
    pub fn expression(&mut self, r: Range<usize>) {
        self.push("\n;void (");
        self.copy(r);
        self.push(");\n")
    }
    pub fn finish(mut self, props: &str) -> (Vec<Output>, Metadata) {
        self.push("\nexport default function ");
        let start = self.code.len();
        self.push("__DotDirComponent");
        let component = Some(start..self.code.len());
        self.push("(props: ");
        self.push(props);
        self.push("): any { return null; }\n");
        let imports = module_specifiers(&self.code);
        (
            vec![Output {
                id: "component".into(),
                language: "typescriptreact".into(),
                text: self.code,
                spans: self.spans,
            }],
            Metadata {
                imports,
                component,
                ..Default::default()
            },
        )
    }
}
