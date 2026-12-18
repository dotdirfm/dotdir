import type { CommandPackage, Request as WireRequest } from "./generated";
import type { InputEvent } from "./vscode_prompts";

type Message<K extends WireRequest["type"]> = Extract<WireRequest, { type: K }>;
export type Configuration = Omit<Message<"initialize">, "type">;

// The language host adds activation context to the shared package descriptor.
export type Activation = CommandPackage &
  Pick<Configuration, "isTrusted" | "restrictedConfigurations" | "storage" | "configuration"> & {
    workspaceOverrides?: Configuration["overrides"];
    excludedWorkspaceKeys?: string[];
    dependencies?: CommandPackage[];
    configurationOverrides: Configuration["overrides"];
  };

// Rust forwards these service-specific JSON values without interpreting them.
// Narrow only those payloads here. All other fields come from the wire types.
type Payloads = {
  window: { event: { protocol: number; event: import("./extension_window.js").WindowMessage } };
  filesystem: {
    message: {
      protocol: number;
      event: Parameters<typeof import("./vscode_fs.js").receiveFilesystem>[0];
    };
  };
  prompt_event: { event: InputEvent };
  restore_panel: import("./extension_webviews.js").PanelRestore;
};

export type Request =
  | Exclude<WireRequest, { type: keyof Payloads }>
  | { [K in keyof Payloads]: Message<K> & Payloads[K] }[keyof Payloads];

// Language requests arrive from the desktop over JSON-RPC. Keep method and
// parameters together so narrowing a method also narrows its payload.
type Point = import("./generated.js").Position;
type Range = { start: Point; end: Point };
type Doc = { textDocument: { uri: string } };
type Versioned = { textDocument: { uri: string; version: number } };
type At = Doc & { position: Point };
type Selection = Doc & { anchor: Point; active: Point };
type Moves = { files: { oldUri: string; newUri: string }[] };
type Paths = { files: string[] };
type Formatting = Doc & { options: import("vscode").FormattingOptions };
type Lookup = At & { context?: { triggerKind?: number; triggerCharacter?: string } };
export type LanguageParams = {
  initialize: {
    initializationOptions: Activation;
    workspaceFolders?: { uri: string; name: string }[];
  };
  initialized: unknown;
  shutdown: unknown;
  "dotdir/configurationChanged": Record<string, unknown>;
  "dotdir/userConfigurationChanged": Record<string, unknown>;
  "dotdir/willSave": Versioned;
  "dotdir/prepareCreate": Paths;
  "dotdir/prepareDelete": Paths;
  "dotdir/didCreate": Paths;
  "dotdir/didDelete": Paths;
  "dotdir/prepareRename": Moves;
  "dotdir/didRenameFiles": Moves;
  "dotdir/restorePanel": import("./extension_webviews.js").PanelRestore;
  "dotdir/uriCallback": { extension: string; uri: string };
  "dotdir/activate": unknown;
  "dotdir/closeVirtualDocument": { view: number };
  "textDocument/didOpen": Versioned & { textDocument: { languageId: string; text: string } };
  "textDocument/didChange": Versioned & {
    contentChanges: { range?: Range; text: string }[];
    dotdirHistory?: string;
  };
  "textDocument/didSave": Doc;
  "textDocument/didClose": Doc;
  "dotdir/executeCommand": Selection & {
    command: string;
    arguments?: unknown[];
    hint?: { id: number; part: number };
    lens?: { version: number; generation: number; index: number };
  };
  "dotdir/performCodeAction": Selection & { action: { uri: string; version: number; id: number } };
  "dotdir/openNavigationTarget": { uri: string; range: Range };
  "dotdir/acceptInline": { id: number };
  "textDocument/inlineCompletion": At & { context: { triggerKind: number } };
  "dotdir/semanticTokens": Doc & { version: number; generation: number; range?: Range };
  "dotdir/visibleLenses": Doc & { version: number; generation: number; rows: number[] };
  "inlayHint/resolve": { data: { dotdirHint: number } };
  "textDocument/inlayHint": Doc & { range: Range };
  "textDocument/signatureHelp": At & { context?: import("vscode").SignatureHelpContext };
  "dotdir/documentSymbols": Doc & { query?: string };
  "dotdir/workspaceSymbols": { query: string };
  "dotdir/resolveWorkspaceSymbol": { id: number };
  "textDocument/implementation": At;
  "textDocument/declaration": At;
  "textDocument/typeDefinition": At;
  "textDocument/onTypeFormatting": At & Formatting & { ch: string };
  "textDocument/linkedEditingRange": At;
  "textDocument/formatting": Formatting;
  "textDocument/rangeFormatting": Formatting & { range: Range };
  "textDocument/references": At & { context: import("vscode").ReferenceContext };
  "textDocument/prepareRename": At;
  "dotdir/renameSymbol": At & { newName: string };
  "textDocument/codeAction": Doc & { version: number; range: Range };
  "completionItem/resolve": { data?: { uri: string; list: number; index: number } };
  "dotdir/selectionRanges": At;
  "textDocument/hover": Lookup;
  "textDocument/definition": Lookup;
  "textDocument/completion": Lookup;
};
