import type * as vscode from "vscode";
import { Position, Range } from "./positions";
import { api } from "./vscode_host";

class SnippetString {
  declare value: string;

  #next = 1;
  constructor(value = "") {
    this.value = value;
  }
  appendText(text: string) {
    this.value += text.replace(/[\\$}]/g, "\\$&");
    return this;
  }
  appendTabstop(number = this.#next++) {
    this.value += `$${number}`;
    return this;
  }
  #nested(value: string | ((snippet: SnippetString) => void)) {
    const child = new SnippetString();
    child.#next = this.#next;
    if (typeof value === "function") value(child);
    else child.appendText(value);
    this.#next = child.#next;
    return child.value;
  }
  appendPlaceholder(value: string | ((snippet: SnippetString) => void), number = this.#next++) {
    this.value += `\${${number}:${this.#nested(value)}}`;
    return this;
  }
  appendChoice(values: string[], number = this.#next++) {
    const choices = values.map((value) => value.replace(/[\\,|]/g, "\\$&"));
    this.value += `\${${number}|${choices.join(",")}|}`;
    return this;
  }
  appendVariable(name: string, fallback?: string | ((snippet: SnippetString) => void)) {
    this.value += `\${${name}${fallback === undefined ? "" : `:${this.#nested(fallback)}`}}`;
    return this;
  }
}

export class MarkdownString {
  declare value: string;
  declare supportThemeIcons: boolean;

  constructor(value = "", supportThemeIcons = false) {
    this.value = value;
    this.supportThemeIcons = supportThemeIcons;
  }
  appendMarkdown(value: string) {
    this.value += value;
    return this;
  }
  appendText(value: string) {
    return this.appendMarkdown(value.replace(/[\\`*_{}[\]()#+.!<>~-]/g, "\\$&"));
  }
  appendCodeblock(value: string, language = "") {
    return this.appendMarkdown(`\n\`\`\`${language}\n${value}\n\`\`\`\n`);
  }
}

export function enumValues(names: string[], first = 0) {
  return Object.fromEntries(
    names.flatMap((name: string, i: number) => [
      [name, first + i],
      [first + i, name],
    ]),
  );
}

export const providerTypes = {
  InlineCompletionTriggerKind: enumValues(["Invoke", "Automatic"]),
  SemanticTokensEdit: class SemanticTokensEdit {
    declare start: number;
    declare deleteCount: number;
    declare data: Uint32Array | undefined;
    constructor(start: number, deleteCount: number, data: Uint32Array) {
      Object.assign(this, { start, deleteCount, data });
    }
  },
  SemanticTokensEdits: class SemanticTokensEdits {
    declare edits: vscode.SemanticTokensEdit[];
    declare resultId: string | undefined;
    constructor(edits: vscode.SemanticTokensEdit[], resultId: string) {
      Object.assign(this, { edits, resultId });
    }
  },
  Color: class Color {
    declare red: number;
    declare green: number;
    declare blue: number;
    declare alpha: number;
    constructor(red: number, green: number, blue: number, alpha: number) {
      Object.assign(this, { red, green, blue, alpha });
    }
  },
  ColorInformation: class ColorInformation {
    declare range: vscode.Range;
    declare color: vscode.Color;
    constructor(range: vscode.Range, color: vscode.Color) {
      Object.assign(this, { range, color });
    }
  },
  ColorPresentation: class ColorPresentation {
    declare label: string;
    constructor(label: string) {
      this.label = label;
    }
  },
  InlineCompletionItem: class InlineCompletionItem {
    declare insertText: string | vscode.SnippetString;
    declare range: vscode.Range;
    declare command: vscode.Command;
    constructor(
      insertText: string | vscode.SnippetString,
      range: vscode.Range,
      command: vscode.Command,
    ) {
      Object.assign(this, { insertText, range, command });
    }
  },
  InlineCompletionList: class InlineCompletionList {
    declare items: vscode.InlineCompletionItem[];
    constructor(items: vscode.InlineCompletionItem[] = []) {
      this.items = items;
    }
  },
  TextEditorCursorStyle: enumValues(
    ["Line", "Block", "Underline", "LineThin", "BlockOutline", "UnderlineThin"],
    1,
  ),
  TextEditorLineNumbersStyle: enumValues(["Off", "On", "Relative", "Interval"]),
  TextEditorRevealType: enumValues(["Default", "InCenter", "InCenterIfOutsideViewport", "AtTop"]),
  MarkdownString,
  CodeActionKind: class CodeActionKind {
    declare static Source: CodeActionKind;
    declare value: string;

    constructor(value: string) {
      this.value = value;
    }
    append(value: string) {
      return new CodeActionKind([this.value, value].filter(Boolean).join("."));
    }
    contains(kind: vscode.CodeActionKind) {
      return !this.value || kind.value === this.value || kind.value.startsWith(`${this.value}.`);
    }
    intersects(kind: vscode.CodeActionKind) {
      return this.contains(kind) || kind.contains(this);
    }
  },

  Diagnostic: class Diagnostic {
    declare range: vscode.Range;
    declare message: string;
    declare severity: vscode.DiagnosticSeverity;
    constructor(range: vscode.Range, message: string, severity = 0) {
      Object.assign(this, { range, message, severity });
    }
  },
  DiagnosticRelatedInformation: class DiagnosticRelatedInformation {
    declare location: vscode.Location;
    declare message: string;
    constructor(location: vscode.Location, message: string) {
      Object.assign(this, { location, message });
    }
  },
  CodeAction: class CodeAction {
    declare title: string;
    declare kind: vscode.CodeActionKind;
    constructor(title: string, kind: vscode.CodeActionKind) {
      Object.assign(this, { title, kind });
    }
  },
  CodeActionTriggerKind: enumValues(["Invoke", "Automatic"], 1),
  CodeLens: class CodeLens {
    declare range: vscode.Range;
    declare command: vscode.Command;

    constructor(range: vscode.Range, command: vscode.Command) {
      this.range = range;
      this.command = command;
    }
    get isResolved() {
      return this.command !== undefined;
    }
  },
  InlayHint: class InlayHint {
    declare position: vscode.Position;
    declare label: string | vscode.InlayHintLabelPart[];
    declare kind: vscode.InlayHintKind;
    constructor(
      position: vscode.Position,
      label: string | vscode.InlayHintLabelPart[],
      kind: vscode.InlayHintKind,
    ) {
      Object.assign(this, { position, label, kind });
    }
  },
  InlayHintLabelPart: class InlayHintLabelPart {
    declare value: string;
    constructor(value: string) {
      this.value = value;
    }
  },
  InlayHintKind: enumValues(["Type", "Parameter"], 1),
  SignatureHelp: class SignatureHelp {
    signatures = [];
    activeSignature = 0;
    activeParameter = 0;
  },
  SignatureInformation: class SignatureInformation {
    declare label: string;
    declare documentation: string | vscode.MarkdownString;
    parameters = [];
    constructor(label: string, documentation: string | vscode.MarkdownString) {
      Object.assign(this, { label, documentation });
    }
  },
  ParameterInformation: class ParameterInformation {
    declare label: string | [number, number];
    declare documentation: string | vscode.MarkdownString;
    constructor(label: string | [number, number], documentation: string | vscode.MarkdownString) {
      Object.assign(this, { label, documentation });
    }
  },
  SignatureHelpTriggerKind: enumValues(["Invoke", "TriggerCharacter", "ContentChange"], 1),
  DocumentSymbol: class DocumentSymbol {
    declare name: string;
    declare detail: string;
    declare kind: vscode.SymbolKind;
    declare range: vscode.Range;
    declare selectionRange: vscode.Range;
    children = [];
    constructor(
      name: string,
      detail: string,
      kind: vscode.SymbolKind,
      range: vscode.Range,
      selectionRange: vscode.Range,
    ) {
      Object.assign(this, { name, detail, kind, range, selectionRange });
    }
  },
  SymbolInformation: class SymbolInformation {
    declare containerName: string;
    declare location: vscode.Location;
    declare name: string;
    declare kind: vscode.SymbolKind;

    constructor(
      name: string,
      kind: vscode.SymbolKind,
      container: string,
      location: vscode.Location,
    );
    constructor(
      name: string,
      kind: vscode.SymbolKind,
      range: vscode.Range,
      uri?: vscode.Uri,
      containerName?: string,
    );
    constructor(
      name: string,
      kind: vscode.SymbolKind,
      container: string | vscode.Range,
      location?: vscode.Location | vscode.Uri,
      containerName = "",
    ) {
      if (typeof container === "string") {
        if (!location || !("range" in location)) throw TypeError("Expected a symbol location");
        this.containerName = container;
        this.location = location;
      } else {
        const uri =
          location && "scheme" in location ? location : api.window.activeTextEditor?.document.uri;
        if (!uri) throw Error("A symbol requires a URI when no editor is active");
        this.containerName = containerName;
        this.location = new api.Location(uri, container);
      }
      Object.assign(this, { name, kind });
    }
  },
  SymbolKind: enumValues([
    "File",
    "Module",
    "Namespace",
    "Package",
    "Class",
    "Method",
    "Property",
    "Field",
    "Constructor",
    "Enum",
    "Interface",
    "Function",
    "Variable",
    "Constant",
    "String",
    "Number",
    "Boolean",
    "Array",
    "Object",
    "Key",
    "Null",
    "EnumMember",
    "Struct",
    "Event",
    "Operator",
    "TypeParameter",
  ]),
  SymbolTag: { Deprecated: 1 },
  CompletionItem: class CompletionItem {
    declare label: string | vscode.CompletionItemLabel;
    declare kind?: vscode.CompletionItemKind;
    constructor(label: string | vscode.CompletionItemLabel, kind?: vscode.CompletionItemKind) {
      Object.assign(this, { label, kind });
    }
  },
  CompletionList: class CompletionList {
    declare items: vscode.CompletionItem[];
    declare isIncomplete: boolean;
    constructor(items: vscode.CompletionItem[] = [], isIncomplete = false) {
      Object.assign(this, { items, isIncomplete });
    }
  },
  SnippetTextEdit: class SnippetTextEdit {
    declare range: vscode.Range;
    declare snippet: vscode.SnippetString;

    static replace(range: vscode.Range, snippet: vscode.SnippetString) {
      return new this(range, snippet);
    }
    static insert(position: vscode.Position, snippet: vscode.SnippetString) {
      return new this(new Range(position, position), snippet);
    }
    constructor(range: vscode.Range, snippet: vscode.SnippetString) {
      Object.assign(this, { range, snippet });
    }
  },
  SnippetString,
  Hover: class Hover {
    declare contents: Array<vscode.MarkdownString | vscode.MarkedString>;
    declare range?: vscode.Range;
    constructor(
      contents:
        | vscode.MarkdownString
        | vscode.MarkedString
        | Array<vscode.MarkdownString | vscode.MarkedString>,
      range?: vscode.Range,
    ) {
      this.contents = Array.isArray(contents) ? contents : [contents];
      this.range = range;
    }
  },
  Location: class Location {
    declare uri: vscode.Uri;
    declare range: vscode.Range;
    constructor(uri: vscode.Uri, range: vscode.Range | vscode.Position) {
      Object.assign(this, {
        uri,
        range: range instanceof Position ? new Range(range, range) : range,
      });
    }
  },
  DiagnosticSeverity: enumValues(["Error", "Warning", "Information", "Hint"]),
  DiagnosticTag: enumValues(["Unnecessary", "Deprecated"], 1),
  CompletionTriggerKind: enumValues([
    "Invoke",
    "TriggerCharacter",
    "TriggerForIncompleteCompletions",
  ]),
  CompletionItemKind: enumValues([
    "Text",
    "Method",
    "Function",
    "Constructor",
    "Field",
    "Variable",
    "Class",
    "Interface",
    "Module",
    "Property",
    "Unit",
    "Value",
    "Enum",
    "Keyword",
    "Snippet",
    "Color",
    "File",
    "Reference",
    "Folder",
    "EnumMember",
    "Constant",
    "Struct",
    "Event",
    "Operator",
    "TypeParameter",
    "User",
    "Issue",
  ]),
  CompletionItemTag: enumValues(["Deprecated"], 1),
};
