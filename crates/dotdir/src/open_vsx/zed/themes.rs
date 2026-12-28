use super::*;

fn color_theme(theme: &Value) -> Value {
    let s = &theme["style"];
    let mut colors = json!({});
    for (from, to) in [
        ("background", "sideBar.background"),
        ("text", "foreground"),
        ("text.muted", "descriptionForeground"),
        ("editor.background", "editor.background"),
        ("editor.foreground", "editor.foreground"),
        ("editor.line_number", "editorLineNumber.foreground"),
        (
            "editor.active_line.background",
            "editor.lineHighlightBackground",
        ),
        ("border", "panel.border"),
        ("border", "input.border"),
        ("border.focused", "focusBorder"),
        ("element.background", "input.background"),
        ("text", "input.foreground"),
        ("element.hover", "list.hoverBackground"),
        ("element.selected", "list.activeSelectionBackground"),
        ("status_bar.background", "statusBar.background"),
        ("title_bar.background", "titleBar.activeBackground"),
        ("tab.active_background", "tab.activeBackground"),
        ("terminal.background", "terminal.background"),
        ("terminal.foreground", "terminal.foreground"),
        ("error", "errorForeground"),
        ("created", "gitDecoration.addedResourceForeground"),
        ("modified", "gitDecoration.modifiedResourceForeground"),
        ("deleted", "gitDecoration.deletedResourceForeground"),
    ] {
        if s[from].is_string() {
            colors[to] = s[from].clone();
        }
    }
    let tokens = s["syntax"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, v)| {
            let color = v["color"].as_str()?;
            let scope = match name.as_str() {
                "function" => "entity.name.function",
                "type" => "entity.name.type",
                "property" => "variable.other.property",
                "constructor" => "support.class",
                "attribute" => "entity.other.attribute-name",
                "number" => "constant.numeric",
                "boolean" => "constant.language.boolean",
                "operator" => "keyword.operator",
                "tag" => "entity.name.tag",
                other => other,
            };
            let mut styles = vec![];
            if v["font_style"] == "italic" {
                styles.push("italic");
            }
            if v["font_weight"].as_u64().unwrap_or_default() >= 600 {
                styles.push("bold");
            }
            Some(
                json!({"scope":scope,"settings":{"foreground":color,"fontStyle":styles.join(" ")}}),
            )
        })
        .collect::<Vec<_>>();
    json!({"name":theme["name"],"type":theme["appearance"],"colors":colors,"tokenColors":tokens})
}

pub(super) fn colors(src: &mut Source, out: &mut Package) -> Result<Value> {
    colors_from(
        src,
        out,
        &[
            "themes/catppuccin-mauve.json".into(),
            "themes/catppuccin-no-italics-mauve.json".into(),
        ],
    )
}

pub(super) fn colors_from(src: &mut Source, out: &mut Package, paths: &[String]) -> Result<Value> {
    let mut themes = vec![];
    for path in paths {
        let family: Value = serde_json::from_slice(&src.read(path)?)?;
        for theme in family["themes"].as_array().context("Missing themes")? {
            let path = format!("theme-{}.json", themes.len());
            out.put(&path, &serde_json::to_vec(&color_theme(theme))?)?;
            let ui = if theme["appearance"] == "light" {
                "vs"
            } else {
                "vs-dark"
            };
            themes.push(json!({"label":theme["name"],"uiTheme":ui,"path":path}));
        }
    }
    Ok(json!({"themes":themes}))
}

pub(super) fn icons(src: &mut Source, out: &mut Package) -> Result<Value> {
    icons_from(src, out, "icon_themes/catppuccin-icons.json")
}

pub(super) fn icons_from(src: &mut Source, out: &mut Package, path: &str) -> Result<Value> {
    let family: Value = serde_json::from_slice(&src.read(path)?)?;
    let mut themes = vec![];
    let mut assets = BTreeMap::new();
    for theme in family["themes"].as_array().context("Missing icon themes")? {
        let mut definitions = json!({});
        let mut add = |id: &str, raw: &Value| -> Result<()> {
            let path = raw
                .as_str()
                .context("Missing icon path")?
                .trim_start_matches("./");
            ensure!(
                path.starts_with("icons/") && path.ends_with(".svg"),
                "Unexpected icon type"
            );
            let index = assets.len();
            if !assets.contains_key(path) {
                let bytes = src.read(path)?;
                let dest = format!("icons/{index}.svg");
                out.put(&dest, &bytes)?;
                assets.insert(path.to_owned(), dest);
            }
            definitions[id] = json!({"iconPath":assets[path]});
            Ok(())
        };
        for (id, icon) in theme["file_icons"]
            .as_object()
            .context("Missing file icons")?
        {
            add(id, &icon["path"])?;
        }
        let mut result =
            json!({"fileNames":theme["file_stems"],"fileExtensions":theme["file_suffixes"]});
        for (state, key, named) in [
            ("collapsed", "folder", "folderNames"),
            ("expanded", "folderExpanded", "folderNamesExpanded"),
        ] {
            add(key, &theme["directory_icons"][state])?;
            result[key] = json!(key);
            for (name, icons) in theme["named_directory_icons"]
                .as_object()
                .into_iter()
                .flatten()
            {
                let id = format!("{key}:{name}");
                add(&id, &icons[state])?;
                result[named][name] = json!(id);
            }
        }
        result["iconDefinitions"] = definitions;
        let id = format!("zed-icons-{}", themes.len());
        let path = format!("{id}.json");
        out.put(&path, &serde_json::to_vec(&result)?)?;
        themes.push(json!({"label":theme["name"],"id":id,"path":path}));
    }
    Ok(json!({"iconThemes":themes}))
}
