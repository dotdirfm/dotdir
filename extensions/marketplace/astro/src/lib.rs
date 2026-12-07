//! Node-free Astro projection using the upstream Rust converter.
use dotdir_component::module_specifiers;
use dotdir_core::projection::{Metadata, Output, Provider, Span};
use std::path::Path;
pub struct Astro;
impl Provider for Astro {
    fn project(&self, path: &Path, text: &str) -> Result<Vec<Output>, String> {
        self.project_with_metadata(path, text).map(|p| p.0)
    }
    fn project_with_metadata(
        &self,
        path: &Path,
        text: &str,
    ) -> Result<(Vec<Output>, Metadata), String> {
        if text.len() > 8 * 1024 * 1024 {
            return Err("Astro document exceeds 8 MiB".into());
        }
        let result = astro2tsx::convert_to_tsx(
            text,
            astro2tsx::ConvertOptions {
                filename: path.file_name().and_then(|s| s.to_str()).map(str::to_owned),
                ambient_types: true,
            },
        );
        let mut spans = Vec::new();
        for (i, m) in result.mappings.iter().enumerate() {
            let Some(start) = m.original.map(|v| v as usize) else {
                continue;
            };
            let at = m.generated as usize;
            let end = result
                .mappings
                .get(i + 1)
                .map_or(result.code.len(), |next| next.generated as usize);
            let len = end.saturating_sub(at).min(text.len().saturating_sub(start));
            if len > 0 {
                spans.push(Span {
                    source: start..start + len,
                    generated: at..at + len,
                });
            }
        }
        let metadata = Metadata {
            imports: module_specifiers(&result.code),
            diagnostics: result
                .diagnostics
                .into_iter()
                .map(|d| (d.source.start as usize..d.source.end as usize, d.message))
                .collect(),
            component: Some(
                result.component_name_range.start as usize
                    ..result.component_name_range.end as usize,
            ),
        };
        Ok((
            vec![Output {
                id: "component".into(),
                language: "typescriptreact".into(),
                text: result.code,
                spans,
            }],
            metadata,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use dotdir_core::projection::Snapshot;

    #[test]
    fn imports_ignore_comments_and_ordinary_strings() {
        let code = r#"
            // import Fake from "./Fake.astro"
            const example = "from './Example.astro'";
            export {default} from "@ui/Card.astro";
            const lazy = import("./Lazy.astro");
        "#;
        let names: Vec<_> = module_specifiers(code)
            .into_iter()
            .map(|r| &code[r])
            .collect();
        assert_eq!(names, ["@ui/Card.astro", "./Lazy.astro"]);
    }

    #[test]
    fn incomplete_astro_keeps_frontmatter_mappings() {
        let source = "---\nconst greeting = '😀';\n---\n<h1>{greeting}</h1>\n<div";
        let snapshot = Snapshot::new("Page.astro".into(), source.into());
        let (docs, metadata) = snapshot.project_with_metadata(&Astro).unwrap();
        assert!(!metadata.diagnostics.is_empty());
        let pos = source.find("greeting").unwrap();
        assert!(!docs[0].to_generated(&snapshot, pos..pos + 8).is_empty());
    }
}
