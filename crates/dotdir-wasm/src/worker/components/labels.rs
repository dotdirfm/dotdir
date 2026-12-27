//! Zed 0.7 WIT. The order of these variants is the LSP numeric order.
use super::*;
use dotdir_provider_api::component::{CodeLabel, LABEL_BATCH, LabelInput, LabelSpan, LabelTarget};

macro_rules! lsp_kind {
    ($name:ident, $($i:literal $variant:ident $wire:literal),+) => {
        #[derive(ComponentType,Lower)]
        #[component(variant)]
        enum $name {
            $(#[component(name=$wire)] $variant,)+
            #[component(name="other")] Other(i32)
        }
        impl From<i32> for $name {
            fn from(n:i32)->Self {
                match n { $($i=>Self::$variant,)+ _=>Self::Other(n) }
            }
        }
    }
}
lsp_kind!(CompletionKind,
1 Text "text",
2 Method "method",
3 Function "function",
4 Constructor "constructor",
5 Field "field",
6 Variable "variable",
7 Class "class",
8 Interface "interface",
9 Module "module",
10 Property "property",
11 Unit "unit",
12 Value "value",
13 Enum "enum",
14 Keyword "keyword",
15 Snippet "snippet",
16 Color "color",
17 File "file",
18 Reference "reference",
19 Folder "folder",
20 EnumMember "enum-member",
21 Constant "constant",
22 Struct "struct",
23 Event "event",
24 Operator "operator",
25 TypeParameter "type-parameter");
lsp_kind!(SymbolKind,
1 File "file",
2 Module "module",
3 Namespace "namespace",
4 Package "package",
5 Class "class",
6 Method "method",
7 Property "property",
8 Field "field",
9 Constructor "constructor",
10 Enum "enum",
11 Interface "interface",
12 Function "function",
13 Variable "variable",
14 Constant "constant",
15 String "string",
16 Number "number",
17 Boolean "boolean",
18 Array "array",
19 Object "object",
20 Key "key",
21 Null "null",
22 EnumMember "enum-member",
23 Struct "struct",
24 Event "event",
25 Operator "operator",
26 TypeParameter "type-parameter");
lsp_kind!(InsertTextFormat,
1 PlainText "plain-text",
2 Snippet "snippet");
#[derive(ComponentType, Lower)]
#[component(record)]
struct Completion {
    label: String,
    #[component(name = "label-details")]
    details: Option<Details>,
    detail: Option<String>,
    kind: Option<CompletionKind>,
    #[component(name = "insert-text-format")]
    format: Option<InsertTextFormat>,
}
#[derive(ComponentType, Lower)]
#[component(record)]
struct Details {
    detail: Option<String>,
    description: Option<String>,
}
#[derive(ComponentType, Lower)]
#[component(record)]
struct Symbol {
    kind: SymbolKind,
    name: String,
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Label {
    code: String,
    spans: Vec<Span>,
    #[component(name = "filter-range")]
    filter: Range,
}
#[derive(ComponentType, Lift)]
#[component(variant)]
enum Span {
    #[component(name = "code-range")]
    Code(Range),
    #[component(name = "literal")]
    Literal(Literal),
}
#[derive(ComponentType, Lift)]
#[component(record)]
struct Literal {
    text: String,
    #[component(name = "highlight-name")]
    highlight: Option<String>,
}
fn range(r: Range) -> std::ops::Range<usize> {
    r.start as usize..r.end as usize
}
fn checked(raw: Label) -> Option<CodeLabel> {
    let label = CodeLabel {
        code: raw.code,
        spans: raw
            .spans
            .into_iter()
            .map(|s| match s {
                Span::Code(r) => LabelSpan::Code(range(r)),
                Span::Literal(l) => LabelSpan::Literal {
                    text: l.text,
                    highlight: l.highlight,
                },
            })
            .collect(),
        filter: range(raw.filter),
    };
    label.display()?;
    Some(label)
}

pub(super) fn call(
    instance: Instance,
    id: String,
    target: LabelTarget,
    items: Vec<LabelInput>,
    store: &mut Store<State>,
) -> Result<Reply> {
    let count = items.len();
    ensure!(count <= LABEL_BATCH, "Too many label requests");
    type Output = (Result<Vec<Option<Label>>, String>,);
    let result = match target {
        LabelTarget::Completions => {
            let input = items
                .into_iter()
                .map(|item| Completion {
                    label: item.label,
                    detail: item.detail,
                    details: item.label_details.map(|d| Details {
                        detail: d.detail,
                        description: d.description,
                    }),
                    kind: item.kind.map(Into::into),
                    format: item.insert_text_format.map(Into::into),
                })
                .collect();
            instance
                .get_typed_func::<(String, Vec<Completion>), Output>(
                    &mut *store,
                    "labels-for-completions",
                )?
                .call(store, (id, input))?
        }
        LabelTarget::Symbols => {
            let input = items
                .into_iter()
                .map(|item| Symbol {
                    name: item.label,
                    kind: item.kind.unwrap_or(0).into(),
                })
                .collect();
            instance
                .get_typed_func::<(String, Vec<Symbol>), Output>(&mut *store, "labels-for-symbols")?
                .call(store, (id, input))?
        }
    }
    .0
    .map_err(anyhow::Error::msg)?;
    ensure!(result.len() <= count, "Unexpected extra labels");
    Ok(Reply::Labels {
        items: result.into_iter().map(|l| l.and_then(checked)).collect(),
    })
}
