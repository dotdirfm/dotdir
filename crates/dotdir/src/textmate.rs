#[path = "grammar_suggestions.rs"]
mod suggestions;
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    Context, HighlightStyle, SharedString, Window,
    base::input::{
        EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope, RopeExt,
    },
};
use irosashi::{Registry, RegistryBuilder, Session, StateStack, Token, TokenizeOptions};
use serde_json::Value;
use std::{cell::RefCell, collections::HashMap, fs, ops::Range, path::Path, rc::Rc, sync::Arc};

pub(crate) struct ActiveTheme(pub Option<Arc<irosashi::Theme>>);
impl gpui_kit::Global for ActiveTheme {}

#[derive(Default)]
pub(crate) struct Grammars {
    pub semantics: Arc<crate::semantic_theme::Contributions>,
    pub(crate) installed: std::collections::HashSet<String>,
    registry: Option<Arc<Registry>>,
    languages: HashMap<String, String>,
    filenames: HashMap<String, String>,
    extensions: HashMap<String, String>,
}

impl Grammars {
    #[cfg(test)]
    pub fn discover(directory: &Path, report: impl FnMut(String)) -> Self {
        let policy = crate::policy::current();
        let (packages, _) = crate::extension_inventory::approved_packages(directory, None, &policy);
        Self::from_packages(directory, &packages, report)
    }
    pub fn from_packages(
        directory: &Path,
        packages: &crate::extension_inventory::Packages,
        mut report: impl FnMut(String),
    ) -> Self {
        let mut result = Self::default();
        let mut sources = crate::contributions::loose(directory, &crate::policy::current());
        for (id, (_, root, manifest)) in packages {
            let source = crate::contributions::Source::package(id, root, manifest);
            sources.insert(id.clone(), source);
        }
        result.installed.extend(sources.keys().cloned());
        // Fallback grammars use the same declarations and path checks as
        // individual grammars. Batch them so parsing stays lazy and installing
        // hundreds of languages doesn't copy the registry hundreds of times.
        let mut defaults = std::collections::BTreeMap::new();
        for source in sources.values() {
            for rule in source.groups["grammars"].as_array().into_iter().flatten() {
                if rule["fallback"] != true {
                    continue;
                }
                let (Some(language), Some(path)) =
                    (rule["language"].as_str(), rule["path"].as_str())
                else {
                    continue;
                };
                match grammar_bytes(&source.root, Path::new(path), rule) {
                    Ok(bytes) => {
                        defaults.insert(language, bytes);
                    }
                    Err(err) => report(format!("{}: {err:#}", source.root.join(path).display())),
                }
            }
        }
        let mut builder = RegistryBuilder::without_bundled_assets();
        for (language, bytes) in defaults {
            builder = builder
                .grammar(language, bytes)
                .expect("unique language keys");
        }
        let mut registry = builder.build().unwrap_or_else(|err| {
            report(crate::tr!(
                "textmate-from-packages-cannot-load-fallback-grammars",
                err = err.to_string()
            ));
            RegistryBuilder::without_bundled_assets()
                .build()
                .expect("empty registry")
        });
        for source in sources.into_values() {
            let root = source.root;
            let contributes = &source.groups;
            Arc::get_mut(&mut result.semantics)
                .unwrap()
                .register(contributes);
            for language in contributes["languages"].as_array().into_iter().flatten() {
                let Some(id) = language["id"].as_str() else {
                    continue;
                };
                for (key, table) in [
                    ("filenames", &mut result.filenames),
                    ("extensions", &mut result.extensions),
                ] {
                    for name in language[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        table.insert(name.to_lowercase(), id.to_owned());
                    }
                }
            }
            for grammar in contributes["grammars"].as_array().into_iter().flatten() {
                if grammar["fallback"] == true {
                    continue;
                }
                let (Some(scope), Some(path)) =
                    (grammar["scopeName"].as_str(), grammar["path"].as_str())
                else {
                    continue;
                };
                let loaded = grammar_bytes(&root, Path::new(path), grammar)
                    .and_then(|bytes| Ok(registry.with_grammar(scope, bytes)?));
                match loaded {
                    Ok(next) => {
                        registry = next;
                        if let Some(language) = grammar["language"].as_str() {
                            result
                                .languages
                                .insert(language.to_owned(), scope.to_owned());
                        }
                    }
                    Err(err) => report(format!("{}: {err:#}", root.join(path).display())),
                }
            }
        }
        result.registry = Some(Arc::new(registry));
        result
    }

    // Resolve scope metadata only. The registry parses a grammar lazily when
    // a document actually uses it, including any installed scope overrides.
    fn scope(&self, id: &str) -> Option<&str> {
        if let Some(scope) = self.languages.get(id) {
            return Some(scope);
        }
        let registry = self.registry.as_ref()?;
        let name = match id {
            "javascriptreact" => "jsx",
            "typescriptreact" => "tsx",
            "makefile" => "make",
            _ => id,
        };
        let canonical = registry.resolve_language(name)?;
        self.languages
            .get(canonical)
            .map(String::as_str)
            .or_else(|| Some(registry.grammar_meta(canonical)?.scope_name.as_str()))
    }

    pub(crate) fn selectable_languages(&self) -> impl Iterator<Item = &str> {
        self.registry
            .iter()
            .flat_map(|r| r.languages())
            .filter(|id| !id.contains('.'))
            .map(|id| match id {
                "docker" => "dockerfile",
                "make" => "makefile",
                "jsx" => "javascriptreact",
                "tsx" => "typescriptreact",
                _ => id,
            })
            .chain(self.languages.keys().map(String::as_str))
            .chain(self.extensions.values().map(String::as_str))
    }

    pub(crate) fn has_language(&self, id: &str) -> bool {
        self.scope(id).is_some()
    }

    pub(crate) fn fallback_language(&self, path: &Path) -> Option<&str> {
        let registry = self.registry.as_ref()?;
        let file = path.file_name()?.to_str()?;
        let id = registry.detect_by_filename(file).or_else(|| {
            registry.resolve_language(&path.extension()?.to_str()?.to_ascii_lowercase())
        })?;
        Some(match id {
            "docker" => "dockerfile",
            "make" => "makefile",
            _ => id,
        })
    }

    fn lookup(&self, path: &Path) -> Option<(&str, &str)> {
        let name = path.file_name()?.to_str()?.to_lowercase();
        for language in self.filenames.get(&name).into_iter().chain(
            name.match_indices('.')
                .filter_map(|(pos, _)| self.extensions.get(&name[pos..])),
        ) {
            if let Some(scope) = self.scope(language) {
                return Some((language, scope));
            }
        }
        if let Some((language, scope)) = crate::syntax::textmate_hint(path) {
            return Some((
                language,
                self.languages.get(language).map_or(scope, String::as_str),
            ));
        }
        let language = self.fallback_language(path)?;
        Some((language, self.scope(language)?))
    }

    pub fn configure(&self, path: &Path, editor: &mut EditorState, cx: &mut Context<EditorState>) {
        self.configure_as(path, None, editor, cx)
    }
    pub(crate) fn parser_name<'a>(&'a self, path: &Path, requested: Option<&'a str>) -> &'a str {
        let native_parser = |id: &str| {
            gpui_kit::component::highlighter::LanguageRegistry::singleton()
                .language(id)
                .is_some_and(|c| c.has_grammar())
        };
        match requested {
            Some(id) if native_parser(id) => id,
            None => {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_lowercase();
                self.filenames
                    .get(&name)
                    .into_iter()
                    .chain(
                        name.match_indices('.')
                            .filter_map(|(i, _)| self.extensions.get(&name[i..])),
                    )
                    .find(|id| native_parser(id))
                    .map(String::as_str)
                    .unwrap_or_else(|| crate::syntax::language_for(path))
            }
            Some("javascriptreact") => "javascript",
            Some("typescriptreact") => "typescript",
            Some("jsonc") => "json",
            Some("shellscript") => "bash",
            Some(
                id @ ("rust" | "javascript" | "typescript" | "json" | "toml" | "yaml" | "css"
                | "markdown" | "bash" | "c" | "go" | "python" | "perl"),
            ) => id,
            _ => "text",
        }
    }
    pub fn configure_as(
        &self,
        path: &Path,
        requested: Option<&str>,
        editor: &mut EditorState,
        cx: &mut Context<EditorState>,
    ) {
        let builtin = self.parser_name(path, requested);
        let grammar = self.registry.as_ref().and_then(|registry| {
            match requested {
                Some(id) => self.scope(id).map(|scope| (id, scope)),
                None => self.lookup(path),
            }
            .map(|(language, scope)| (registry, language, scope))
        });
        let theme = cx.try_global::<ActiveTheme>().and_then(|t| t.0.clone());
        let has_parser = gpui_kit::component::highlighter::LanguageRegistry::singleton()
            .language(builtin)
            .is_some_and(|config| config.has_grammar());
        if !has_parser && let Some((registry, language, scope)) = grammar {
            editor.set_color_highlighter(None, cx);
            let scope = scope.to_owned();
            let registry = registry.clone();
            editor.set_highlighter(language.to_owned(), cx);
            editor.set_highlighter_factory(
                Rc::new(move |language| {
                    Some(Box::new(TextMate::new(
                        language,
                        &scope,
                        registry.clone(),
                        theme.clone(),
                    )?))
                }),
                cx,
            );
            return;
        }
        editor.clear_highlighter_factory(cx);
        // The same language ID can now refer to a different parser revision.
        editor.set_highlighter(builtin.to_owned(), cx);
        // TextMate supplies colors while the native parser keeps its structural features.
        let colors = grammar
            .filter(|(_, language, _)| {
                self.languages.contains_key(*language)
                    || matches!(requested, Some("javascriptreact" | "typescriptreact"))
                    || crate::syntax::textmate_hint(path).is_some()
                    || crate::syntax::configuration_language(path).is_some()
            })
            .and_then(|(registry, language, scope)| {
                TextMate::new(language, scope, registry.clone(), theme)
            })
            .map(|mut grammar| {
                grammar.replace(editor.text(), 0);
                Box::new(grammar) as Box<dyn InputHighlighter>
            });
        editor.set_color_highlighter(colors, cx);
    }
}

fn grammar_bytes(root: &Path, relative: &Path, contribution: &Value) -> Result<Vec<u8>> {
    let file = root.join(relative).canonicalize()?;
    ensure!(file.starts_with(root), "Grammar is outside extension");
    let bytes = fs::read(file)?;
    // Ordinary JSON grammars can retain their original bytes. Only parse
    // metadata here. The registry compiles patterns on first use.
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Metadata {
        scope_name: String,
        inject_to: Option<Value>,
    }
    if let Ok(meta) = serde_json::from_slice::<Metadata>(&bytes) {
        ensure!(
            contribution["scopeName"] == meta.scope_name,
            "Grammar scope differs from manifest"
        );
        if contribution.get("injectTo").is_none()
            || contribution.get("injectTo") == meta.inject_to.as_ref()
        {
            return Ok(bytes);
        }
    }
    let mut value: Value = if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<')
        || bytes.starts_with(b"bplist")
    {
        plist::from_bytes(&bytes)?
    } else {
        jsonc_parser::parse_to_serde_value(
            std::str::from_utf8(&bytes)?.trim_start_matches('\u{feff}'),
            &Default::default(),
        )?
    };
    let object = value.as_object_mut().context("Expected grammar object")?;
    ensure!(
        object.get("scopeName") == contribution.get("scopeName"),
        "Grammar scope differs from manifest"
    );
    if let Some(targets) = contribution.get("injectTo") {
        object.insert("injectTo".into(), targets.clone());
    }
    Ok(serde_json::to_vec(&value)?)
}

struct TextMate {
    language: SharedString,
    text: Rope,
    cache: RefCell<Cache>,
}

struct Cache {
    session: Session,
    rows: Vec<(StateStack, Vec<Token>)>,
    theme: Option<Arc<irosashi::Theme>>,
    paints: HashMap<irosashi::ScopeListId, Paint>,
}

enum Paint {
    Capture(Option<&'static str>),
    Style(HighlightStyle),
}

impl TextMate {
    fn new(
        language: &str,
        scope: &str,
        registry: Arc<Registry>,
        theme: Option<Arc<irosashi::Theme>>,
    ) -> Option<Self> {
        let grammar = registry.grammar_by_scope(scope).ok()?;
        Some(Self {
            language: language.to_owned().into(),
            text: Rope::new(),
            cache: RefCell::new(Cache {
                session: Session::new(grammar, registry),
                rows: Vec::new(),
                theme,
                paints: HashMap::new(),
            }),
        })
    }

    fn replace(&mut self, text: &Rope, row: usize) {
        self.cache.get_mut().rows.truncate(row);
        self.text = text.clone();
    }
}

impl Cache {
    fn ensure_rows(&mut self, text: &Rope, last: usize) {
        const LINE_LIMIT: usize = 20_000;
        while self.rows.len() <= last {
            let row = self.rows.len();
            let state = self
                .rows
                .last()
                .map(|(state, _)| state.clone())
                .unwrap_or_else(|| self.session.initial_state());
            let line = text.slice_line(row);
            if line.len() > LINE_LIMIT {
                self.rows.push((state, Vec::new()));
                continue;
            }
            let line = line.to_string();
            let output = self.session.tokenize_line(
                line.strip_suffix('\r').unwrap_or(&line),
                &state,
                row == 0,
                TokenizeOptions::default(),
            );
            for token in &output.tokens {
                self.paints.entry(token.scopes).or_insert_with(|| {
                    let scopes = self.session.scope_names(token.scopes);
                    if let Some(theme) = &self.theme
                        && theme.token_color_count() > 0
                    {
                        return Paint::Style(theme_style(theme, &scopes));
                    }
                    Paint::Capture(scopes.into_iter().rev().find_map(capture))
                });
            }
            self.rows.push((output.state, output.tokens));
        }
    }
}

pub(crate) fn theme_style(theme: &irosashi::Theme, scopes: &[&str]) -> HighlightStyle {
    let rule = theme.resolve(scopes);
    let font = rule.font_style.unwrap_or_default();
    let color = |id| crate::vscode_theme::parse_color(theme.color(id));
    HighlightStyle {
        color: rule.foreground.and_then(color),
        background_color: rule.background.and_then(color),
        font_style: font.is_italic().then_some(gpui_kit::FontStyle::Italic),
        font_weight: font.is_bold().then_some(gpui_kit::FontWeight::BOLD),
        underline: font.is_underline().then(|| gpui_kit::UnderlineStyle {
            thickness: gpui_kit::px(1.),
            ..Default::default()
        }),
        strikethrough: font
            .is_strikethrough()
            .then(|| gpui_kit::StrikethroughStyle {
                thickness: gpui_kit::px(1.),
                ..Default::default()
            }),
        ..Default::default()
    }
}

pub(crate) fn capture(scope: &str) -> Option<&'static str> {
    fn matches(scope: &str, prefix: &str) -> bool {
        scope == prefix
            || scope
                .strip_prefix(prefix)
                .is_some_and(|s| s.starts_with('.'))
    }
    dotdir_vscode_theme::CAPTURE_SCOPES
        .iter()
        .flat_map(|&(capture, prefixes)| {
            prefixes
                .iter()
                .filter(move |prefix| matches(scope, prefix))
                .map(move |prefix| (prefix.len(), capture))
        })
        .max_by_key(|&(len, _)| len)
        .map(|(_, capture)| capture)
        .or_else(|| {
            [
                "comment",
                "string",
                "keyword",
                "variable",
                "constant",
                "punctuation",
            ]
            .into_iter()
            .find(|prefix| matches(scope, prefix))
        })
}

impl InputHighlighter for TextMate {
    fn language(&self) -> SharedString {
        self.language.clone()
    }
    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.replace(text, edit.map_or(0, |edit| edit.start_position.row));
    }
    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if range.is_empty() {
            return Vec::new();
        }
        let first = self
            .text
            .offset_to_point(range.start.min(self.text.len()))
            .row;
        let last = self
            .text
            .offset_to_point(range.end.min(self.text.len()))
            .row;
        let mut cache = self.cache.borrow_mut();
        cache.ensure_rows(&self.text, last);
        let mut start = range.start;
        let mut styles = Vec::new();
        for row in first..=last {
            let offset = self.text.line_start_offset(row);
            for token in &cache.rows[row].1 {
                let a = start.max(offset + token.start);
                let b = range.end.min(offset + token.end);
                if a >= b {
                    continue;
                }
                let style = match cache.paints[&token.scopes] {
                    Paint::Style(style) => Some(style),
                    Paint::Capture(capture) => capture.and_then(|capture| resolver.style(capture)),
                };
                if let Some(style) = style {
                    if start < a {
                        styles.push((start..a, HighlightStyle::default()));
                    }
                    styles.push((a..b, style));
                    start = b;
                }
            }
        }
        if start < range.end {
            styles.push((start..range.end, HighlightStyle::default()));
        }
        styles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::FontWeight;
    use serde_json::json;

    struct Resolver;
    impl HighlightStyleResolver for Resolver {
        fn style(&self, capture: &str) -> Option<HighlightStyle> {
            let color = match capture {
                "tag" => 0xff0000,
                "attribute" => 0x00ff00,
                "string" => 0x0000ff,
                "comment" => 0x775533,
                "keyword" => 0xff00ff,
                "preproc" => 0x0077aa,
                _ => return None,
            };
            Some(HighlightStyle {
                color: Some(gpui_kit::rgb(color).into()),
                ..Default::default()
            })
        }
    }

    fn assert_paint(grammar: &TextMate, source: &str, word: &str, capture: &str) {
        let start = source.find(word).unwrap();
        let range = start..start + word.len();
        let styles = grammar.styles(&range, &Resolver);
        assert_eq!(styles.first().unwrap().0.start, range.start);
        assert_eq!(styles.last().unwrap().0.end, range.end);
        assert!(
            styles
                .iter()
                .all(|(_, style)| Some(*style) == Resolver.style(capture)),
            "{word}: {styles:?}"
        );
    }

    fn with_catalog() -> tempfile::TempDir {
        // Stage the actual package once, then give each test an isolated installation.
        static FILES: std::sync::OnceLock<Vec<(std::path::PathBuf, Vec<u8>)>> =
            std::sync::OnceLock::new();
        let files = FILES.get_or_init(|| {
            let tmp = tempfile::tempdir().unwrap();
            let pack = tmp.path().join("pack");
            assert!(
                std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
                    .arg(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../scripts/package-textmate.py"
                    ))
                    .arg("--stage")
                    .arg(&pack)
                    .status()
                    .unwrap()
                    .success()
            );
            let mut files = vec![];
            for sub in ["", "grammars"] {
                for file in fs::read_dir(pack.join(sub)).unwrap().flatten() {
                    if file.path().is_file() {
                        files.push((
                            Path::new(sub).join(file.file_name()),
                            fs::read(file.path()).unwrap(),
                        ));
                    }
                }
            }
            files
        });
        let root = tempfile::tempdir().unwrap();
        let pack = root.path().join("pack");
        fs::create_dir_all(pack.join("grammars")).unwrap();
        for (path, bytes) in files {
            fs::write(pack.join(path), bytes).unwrap();
        }
        root
    }

    #[test]
    #[ignore = "requires a packaged TextMate extension and a fresh output directory"]
    fn install_textmate_catalog() -> Result<()> {
        let dir = std::path::PathBuf::from(std::env::var("DOTDIR_TEST_FRESH_OUTPUT")?);
        fs::create_dir(&dir)?;
        let pkg = crate::open_vsx::install_from_vsix(
            Path::new(&std::env::var("DOTDIR_TEST_TEXTMATE")?),
            &dir,
        )?;
        assert_eq!(pkg.entry.id(), "dotdirfm.textmate");
        let grammars = Grammars::discover(&dir, |e| panic!("{e}"));
        let registry = grammars.registry.unwrap();
        assert!(registry.languages().count() >= 257);
        for id in registry.languages() {
            registry.grammar(id)?;
        }
        Ok(())
    }

    #[test]
    fn empty_profile_and_outside_grammar_are_safe() {
        let root = tempfile::tempdir().unwrap();
        let empty = Grammars::discover(root.path(), |e| panic!("{e}"));
        assert!(!empty.has_language("xml"));
        let outside = root.path().join("outside.json");
        fs::write(&outside, r#"{"scopeName":"source.example"}"#).unwrap();
        let package = root.path().join("package");
        fs::create_dir(&package).unwrap();
        assert!(
            grammar_bytes(
                &package,
                Path::new("../outside.json"),
                &json!({"scopeName":"source.example"})
            )
            .is_err()
        );
    }

    #[test]
    fn catalog_xml_and_filename_fallbacks() {
        let root = with_catalog();
        let g = Grammars::discover(root.path(), |e| panic!("{e}"));
        assert_eq!(g.scope("xml"), Some("text.xml"));
        assert_eq!(g.recommendation(Path::new("x.xml"), None), None);
        assert_eq!(g.recommendation(Path::new("x.rs"), None), None);
        for path in ["file.XML", "icon.svg", "sheet.xsl"] {
            assert_eq!(g.lookup(Path::new(path)), Some(("xml", "text.xml")));
        }
        for path in [
            "Dockerfile",
            "Makefile",
            "query.sql",
            "demo.rb",
            "demo.vue",
            "demo.zig",
        ] {
            let (id, scope) = g
                .lookup(Path::new(path))
                .unwrap_or_else(|| panic!("{path}"));
            assert!(
                TextMate::new(id, scope, g.registry.clone().unwrap(), None).is_some(),
                "{path}"
            );
        }
        assert!(g.lookup(Path::new("unknown.unknown")).is_none());
        let mut grammar = TextMate::new(
            "xml",
            g.scope("xml").unwrap(),
            g.registry.clone().unwrap(),
            None,
        )
        .unwrap();
        let source = r#"<catalog title="books"><!-- note --></catalog>"#;
        grammar.replace(&Rope::from(source), 0);
        for (word, capture) in [
            ("catalog", "tag"),
            ("title", "attribute"),
            ("books", "string"),
            ("note", "comment"),
        ] {
            assert_paint(&grammar, source, word, capture);
        }
    }

    #[test]
    fn installed_language_scope_overrides_catalog_even_without_filename_rules() {
        let root = with_catalog();
        let ext = root.path().join("example");
        fs::create_dir(&ext).unwrap();
        fs::write(ext.join("package.json"),json!({"name":"fixture","publisher":"test","version":"1","contributes":{"grammars":[{"language":"xml","scopeName":"text.custom","path":"custom.json"}]}}).to_string()).unwrap();
        fs::write(
            ext.join("custom.json"),
            r#"{"scopeName":"text.custom","patterns":[]}"#,
        )
        .unwrap();
        let g = Grammars::discover(root.path(), |e| panic!("{e}"));
        assert_eq!(
            g.lookup(Path::new("file.xml")),
            Some(("xml", "text.custom"))
        );
        assert_eq!(g.scope("xml"), Some("text.custom"));
    }

    #[test]
    fn catalog_ini_colors_ini_and_conf_files() {
        let root = with_catalog();
        let grammars = Grammars::discover(root.path(), |error| panic!("{error}"));
        let source = "[section]\n# explanation\ncolor = \"blue\"\n";
        for file in ["app.ini", "app.CONF"] {
            let (language, scope) = grammars.lookup(Path::new(file)).unwrap();
            assert_eq!(language, "ini");
            let mut grammar =
                TextMate::new(language, scope, grammars.registry.clone().unwrap(), None).unwrap();
            grammar.replace(&Rope::from(source), 0);
            assert_paint(&grammar, source, "blue", "string");
            assert_paint(&grammar, source, "explanation", "comment");
        }
    }

    fn installed_grammars() -> Grammars {
        let root = std::env::var_os("DOTDIR_TEST_LSP_EXTENSIONS")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::profile::config().join("extensions"));
        Grammars::discover(&root, |err| eprintln!("{err}"))
    }

    #[test]
    fn csharp_highlights_without_a_contributed_grammar() {
        let root = with_catalog();
        let grams = Grammars::discover(root.path(), |err| panic!("{err}"));
        for filename in ["Program.cs", "Program.CS", "script.csx", "build.cake"] {
            let path = Path::new(filename);
            assert_eq!(crate::extension_adapter::language_id(path), "csharp");
            assert_eq!(grams.lookup(path), Some(("csharp", "source.cs")));
        }
        let mut grammar =
            TextMate::new("csharp", "source.cs", grams.registry.unwrap(), None).unwrap();
        let source = "class Program { string Name() { /* note */ return \"hello\"; } }";
        grammar.replace(&Rope::from(source), 0);
        assert_paint(&grammar, source, "return", "keyword");
        assert_paint(&grammar, source, "note", "comment");
        assert_paint(&grammar, source, "hello", "string");
    }

    #[test]
    fn git_files_have_catalog_grammars() {
        let root = with_catalog();
        let grams = Grammars::discover(root.path(), |error| panic!("{error}"));
        for (path, id) in [
            (".git/COMMIT_EDITMSG", "git-commit"),
            (".git/rebase-merge/done", "git-rebase"),
            ("git-rebase-todo", "git-rebase"),
            (".gitignore", "ignore"),
            (".git/info/exclude", "ignore"),
        ] {
            let (language, scope) = grams.lookup(Path::new(path)).unwrap();
            assert_eq!(language, id);
            TextMate::new(language, scope, grams.registry.clone().unwrap(), None).unwrap();
        }
        assert!(crate::syntax::textmate_hint(Path::new("done")).is_none());
    }

    #[test]
    fn jsx_and_tsx_use_component_tag_scopes_in_opening_and_closing_tags() {
        let root = with_catalog();
        let grams = Grammars::discover(root.path(), |error| panic!("{error}"));
        let theme = Arc::new(
            irosashi::Theme::parse(
                br##"{"tokenColors":[
            {"scope":"entity.name.tag","settings":{"foreground":"#39773d"}},
            {"scope":"support.class.component","settings":{"foreground":"#6d57b4"}}
        ]}"##,
            )
            .unwrap(),
        );
        let code = "const tree = <React.StrictMode><App /><div /></React.StrictMode>;";
        for path in ["main.jsx", "main.tsx"] {
            let (language, scope) = grams.lookup(Path::new(path)).unwrap();
            let mut grammar = TextMate::new(
                language,
                scope,
                grams.registry.clone().unwrap(),
                Some(theme.clone()),
            )
            .unwrap();
            grammar.replace(&Rope::from(code), 0);
            for (tag, color) in [
                ("React.StrictMode", "#6d57b4"),
                ("App", "#6d57b4"),
                ("div", "#39773d"),
            ] {
                for (start, _) in code.match_indices(tag) {
                    let range = start..start + tag.len();
                    let styles = grammar.styles(&range, &Resolver);
                    assert_eq!(
                        styles.iter().map(|(span, _)| span.len()).sum::<usize>(),
                        tag.len()
                    );
                    assert!(
                        styles.iter().all(
                            |(_, style)| style.color == crate::vscode_theme::parse_color(color)
                        ),
                        "{path} {tag}: {styles:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn catalog_grammar_includes_resolve_and_installed_scopes_take_precedence() {
        let root = with_catalog();
        let ext = root.path().join("example");
        fs::create_dir(&ext).unwrap();
        let mut manifest = json!({"name":"fixture","publisher":"test","version":"1","contributes":{
            "grammars":[{"scopeName":"text.fixture","path":"main.json"}]
        }});
        fs::write(
            ext.join("main.json"),
            json!({
                "scopeName":"text.fixture",
                "patterns":[{"begin":"^js:","end":"$","patterns":[{"include":"source.js"}]},
                            {"begin":"^ts:","end":"$","patterns":[{"include":"source.ts#type"}]}]
            })
            .to_string(),
        )
        .unwrap();
        let load = |manifest: &Value| {
            fs::write(ext.join("package.json"), manifest.to_string()).unwrap();
            let registry = Grammars::discover(root.path(), |err| panic!("{err}"))
                .registry
                .unwrap();
            TextMate::new("fixture", "text.fixture", registry, None).unwrap()
        };
        let source = "js:const value = 'hello';\nts:'world'";
        let mut grammar = load(&manifest);
        grammar.replace(&Rope::from(source), 0);
        assert_paint(&grammar, source, "hello", "string");
        assert_paint(&grammar, source, "world", "string");

        manifest["contributes"]["grammars"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "scopeName":"source.js","path":"override.json"
            }));
        fs::write(
            ext.join("override.json"),
            json!({"scopeName":"source.js","patterns":[
                {"match":"hello","name":"comment.block.fixture"}
            ]})
            .to_string(),
        )
        .unwrap();
        let mut grammar = load(&manifest);
        grammar.replace(&Rope::from(source), 0);
        assert_paint(&grammar, source, "hello", "comment");
    }

    #[test]
    #[ignore = "requires the installed Svelte for VS Code grammar pack"]
    fn installed_svelte_pack_highlights_embedded_scripts_and_template_expressions() {
        let grams = installed_grammars();
        let (language, scope) = grams.lookup(Path::new("Fixture.svelte")).unwrap();
        let mut grammar =
            TextMate::new(language, scope, grams.registry.clone().unwrap(), None).unwrap();
        for (tag, script, keyword, capture, literal) in [
            (
                "<script>",
                "const value = 'hello';",
                "const",
                "keyword",
                "hello",
            ),
            (
                "<script lang=\"ts\">",
                "import type { QueryInputTheme } from './types';",
                "import",
                "preproc",
                "./types",
            ),
        ] {
            let source = format!(
                "{tag}\n{script}\n</script>\n<button onclick={{() => (value = 'clicked')}}>Go</button>"
            );
            grammar.replace(&Rope::from(source.as_str()), 0);
            assert_paint(&grammar, &source, keyword, capture);
            assert_paint(&grammar, &source, literal, "string");
            assert_paint(&grammar, &source, "clicked", "string");
            assert_paint(&grammar, &source, "button", "tag");
        }
    }

    #[test]
    #[ignore = "requires the installed VS Code HTML grammar pack"]
    fn installed_html_pack_highlights_tags_attributes_strings_and_multiline_comments() {
        let grams = installed_grammars();
        let (language, scope) = grams.lookup(Path::new("page.HTML")).unwrap();
        assert_eq!(scope, "text.html.derivative");
        let mut grammar =
            TextMate::new(language, scope, grams.registry.clone().unwrap(), None).unwrap();
        let source = "<!-- é\r\nhello -->\n<div title=\"naïve\">☀</div>";
        grammar.replace(&Rope::from(source), 0);
        for (text, capture) in [
            ("div", "tag"),
            ("title", "attribute"),
            ("naïve", "string"),
            ("hello", "comment"),
        ] {
            assert_paint(&grammar, source, text, capture);
        }
    }

    #[test]
    fn discovers_plist_includes_and_restarts_multiline_tokenization_after_edits() {
        let root = tempfile::tempdir().unwrap();
        let ext = root.path().join("example");
        fs::create_dir(&ext).unwrap();
        fs::write(ext.join("package.json"), json!({"name":"fixture","publisher":"test","version":"1","contributes":{
            "languages":[{"id":"fixture","extensions":[".fixture"],"filenames":["BuildFixture"]}],
            "grammars":[{"language":"fixture","scopeName":"source.fixture","path":"main.json"},
                       {"scopeName":"source.shared","path":"shared.tmLanguage"}]
        }}).to_string()).unwrap();
        fs::write(
            ext.join("main.json"),
            r#"{"scopeName":"source.fixture","patterns":[{"include":"source.shared"}]}"#,
        )
        .unwrap();
        fs::write(ext.join("shared.tmLanguage"),r#"<?xml version="1.0"?><plist version="1.0"><dict><key>scopeName</key><string>source.shared</string><key>patterns</key><array><dict><key>begin</key><string>START</string><key>end</key><string>END</string><key>name</key><string>comment.block.fixture</string></dict></array></dict></plist>"#).unwrap();
        let grams = Grammars::discover(root.path(), |err| panic!("{err}"));
        let (language, scope) = grams.lookup(Path::new("BuildFixture")).unwrap();
        assert_eq!(
            grams.lookup(Path::new("demo.fixture")),
            Some((language, scope))
        );
        let registry = grams.registry.clone().unwrap();
        let mut grammar = TextMate::new(language, scope, registry.clone(), None).unwrap();
        let source = "é\nSTART\nmarked\nEND\n";
        grammar.replace(&Rope::from(source), 0);
        assert_paint(&grammar, source, "marked", "comment");
        let changed = "é\n\nmarked\nEND\n";
        grammar.replace(&Rope::from(changed), 1);
        assert!(
            grammar
                .styles(&(4..10), &Resolver)
                .iter()
                .all(|(_, s)| s.color.is_none())
        );
        let theme = irosashi::Theme::parse(br##"{"tokenColors":[{"scope":"source.fixture comment.block.fixture","settings":{"foreground":"#fedcba","fontStyle":"bold"}}]}"##).unwrap();
        let mut grammar = TextMate::new(language, scope, registry, Some(Arc::new(theme))).unwrap();
        grammar.replace(&Rope::from(source), 0);
        let style = grammar.styles(&(9..15), &Resolver)[0].1;
        assert_eq!(style.color, Some(gpui_kit::rgb(0xfedcba).into()));
        assert_eq!(style.font_weight, Some(FontWeight::BOLD));
    }
}
