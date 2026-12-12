import type * as vscode from "vscode";
import { Disposable, EventEmitter, commandLog, runOwned } from "./events";
import { remoteCommands, routeCommand } from "./extension_commands";
import { providerTypes } from "./provider_types";
import { activatePackage, api, extensions } from "./vscode_host";
import { CancellationTokenSource } from "./vscode_prompts";

// Shared by both hosts. The command codec preserves prototypes and binary parts.
class LanguageModelTextPart {
  declare value: string;
  constructor(value: string) {
    this.value = value;
  }
}
class LanguageModelPromptTsxPart {
  declare value: unknown;
  constructor(value: unknown) {
    this.value = value;
  }
}
class LanguageModelDataPart {
  declare data: Uint8Array;
  declare mimeType: string;

  constructor(data: Uint8Array, mimeType: string) {
    Object.assign(this, { data, mimeType });
  }
  static image(data: Uint8Array, mime: string) {
    return new this(data, mime);
  }
  static text(value: string, mime = "text/plain") {
    return new this(new TextEncoder().encode(value), mime);
  }
  static json(value: unknown, mime = "application/json") {
    return this.text(JSON.stringify(value), mime);
  }
}
class LanguageModelToolCallPart {
  declare callId: string;
  declare name: string;
  declare input: object;
  constructor(callId: string, name: string, input: object) {
    Object.assign(this, { callId, name, input });
  }
}
class LanguageModelToolResultPart {
  declare callId: string;
  declare content: Array<
    | vscode.LanguageModelTextPart
    | vscode.LanguageModelPromptTsxPart
    | vscode.LanguageModelDataPart
    | unknown
  >;
  constructor(
    callId: string,
    content: Array<
      | vscode.LanguageModelTextPart
      | vscode.LanguageModelPromptTsxPart
      | vscode.LanguageModelDataPart
      | unknown
    >,
  ) {
    Object.assign(this, { callId, content });
  }
}
class LanguageModelToolResult {
  declare content: Array<
    | vscode.LanguageModelTextPart
    | vscode.LanguageModelPromptTsxPart
    | vscode.LanguageModelDataPart
    | unknown
  >;
  constructor(
    content: Array<
      | vscode.LanguageModelTextPart
      | vscode.LanguageModelPromptTsxPart
      | vscode.LanguageModelDataPart
      | unknown
    >,
  ) {
    this.content = content;
  }
}
class LanguageModelChatMessage {
  declare role: vscode.LanguageModelChatMessageRole;
  declare name: string | undefined;
  declare content: Array<vscode.LanguageModelInputPart>;

  constructor(
    role: vscode.LanguageModelChatMessageRole,
    content: string | Array<vscode.LanguageModelInputPart>,
    name?: string,
  ) {
    Object.assign(this, {
      role,
      name,
      content: typeof content === "string" ? [new LanguageModelTextPart(content)] : content,
    });
  }
  static User(content: string | vscode.LanguageModelInputPart[], name?: string) {
    return new this(1, content, name);
  }
  static Assistant(content: string | vscode.LanguageModelInputPart[], name?: string) {
    return new this(2, content, name);
  }
}
class LanguageModelError extends Error {
  declare code: string;

  constructor(code: string, message?: string) {
    super(message ?? code);
    this.code = code;
  }
  static NoPermissions(m: string) {
    return new this("NoPermissions", m);
  }
  static Blocked(m?: string) {
    return new this("Blocked", m);
  }
  static NotFound(m?: string) {
    return new this("NotFound", m);
  }
}
Object.assign(providerTypes, {
  LanguageModelTextPart,
  LanguageModelPromptTsxPart,
  LanguageModelDataPart,
  LanguageModelToolCallPart,
  LanguageModelToolResultPart,
  LanguageModelToolResult,
  LanguageModelChatMessage,
  LanguageModelError,
  LanguageModelChatMessageRole: { User: 1, Assistant: 2, 1: "User", 2: "Assistant" },
  LanguageModelChatToolMode: { Auto: 1, Required: 2, 1: "Auto", 2: "Required" },
});
const modelChanges = new EventEmitter<void>(),
  modelProviders = new Map<string, ModelCall>();
const modelPrefix = "_dotdir.model.";
function requireModelTrust() {
  if (!api.workspace.isTrusted)
    throw LanguageModelError.NoPermissions("Trust this workspace before using language models.");
}
function checkModelToken(token?: vscode.CancellationToken) {
  if (token?.isCancellationRequested) throw new api.CancellationError();
}
async function cancellableModel<T>(
  token: vscode.CancellationToken | undefined,
  work: () => T | PromiseLike<T>,
) {
  checkModelToken(token);
  if (!token) return work();
  let sub: { dispose(): void } | undefined;
  const cancel = new Promise<never>((_, reject) => {
    sub = token.onCancellationRequested(() => reject(new api.CancellationError()));
  });
  try {
    return await Promise.race([cancel, work()]);
  } finally {
    sub?.dispose();
  }
}
type Info = Pick<
  vscode.LanguageModelChatInformation,
  "id" | "name" | "family" | "version" | "maxInputTokens" | "maxOutputTokens" | "capabilities"
> & { vendor: string };
type Part = vscode.LanguageModelResponsePart;
type Input = string | vscode.LanguageModelChatRequestMessage;
type ModelRequest =
  | ["list"]
  | ["cancel" | "read", string]
  | ["count", string, string, Input]
  | [
      "start",
      string,
      string,
      vscode.LanguageModelChatMessage[],
      vscode.ProvideLanguageModelChatResponseOptions,
    ];
type ModelCall = (...request: ModelRequest) => Promise<unknown>;
type Pending = {
  source: CancellationTokenSource;
  parts: Part[];
  done: boolean;
  wake?: () => void;
  error?: string;
  timer?: NodeJS.Timeout;
};
function isInfo(value: unknown): value is Info {
  return (
    !!value &&
    typeof value === "object" &&
    "id" in value &&
    typeof value.id === "string" &&
    "name" in value &&
    typeof value.name === "string" &&
    "vendor" in value &&
    typeof value.vendor === "string" &&
    "family" in value &&
    typeof value.family === "string" &&
    "version" in value &&
    typeof value.version === "string" &&
    "maxInputTokens" in value &&
    typeof value.maxInputTokens === "number"
  );
}
function isPart(value: unknown): value is Part {
  return (
    value instanceof LanguageModelTextPart ||
    value instanceof LanguageModelToolCallPart ||
    value instanceof LanguageModelToolResultPart ||
    value instanceof LanguageModelDataPart
  );
}
function registerModel(vendor: string, provider: vscode.LanguageModelChatProvider) {
  if (modelProviders.has(vendor)) throw new Error(`Duplicate model vendor ${vendor}`);
  const requests = new Map<string, Pending>(),
    models = new Map<string, vscode.LanguageModelChatInformation>();
  function forget(id: string) {
    const r = requests.get(id);
    if (!r) return;
    requests.delete(id);
    clearTimeout(r.timer);
    r.source.cancel();
    r.source.dispose();
  }
  function touch(id: string, r: Pending) {
    clearTimeout(r.timer);
    r.timer = setTimeout(() => forget(id), 60000);
    r.timer.unref?.();
  }
  async function call(...request: ModelRequest) {
    const [op, id] = request;
    requireModelTrust();
    if (op === "list") {
      const source = new CancellationTokenSource();
      try {
        const items =
          (await provider.provideLanguageModelChatInformation({ silent: false }, source.token)) ??
          [];
        models.clear();
        return items.map((item) => {
          models.set(item.id, item);
          const { id, name, family, version, maxInputTokens, maxOutputTokens, capabilities } = item;
          return {
            id,
            name,
            family,
            version,
            maxInputTokens,
            maxOutputTokens,
            capabilities,
            vendor,
          };
        });
      } finally {
        source.dispose();
      }
    }
    if (op === "cancel") return forget(id);
    if (op === "read") {
      const r = requests.get(id);
      if (!r) throw LanguageModelError.NotFound();
      touch(id, r);
      if (!r.parts.length && !r.done)
        await new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, 250);
          r.wake = () => {
            clearTimeout(timer);
            resolve();
          };
        });
      const batch = { parts: r.parts.splice(0), done: r.done, error: r.error };
      if (r.done) forget(id);
      return batch;
    }
    if (request[0] !== "start" && request[0] !== "count") throw LanguageModelError.NotFound();
    const model = models.get(request[2]);
    if (!model || requests.has(id)) throw LanguageModelError.NotFound();
    const source = new CancellationTokenSource(),
      r: Pending = { source, parts: [], done: false };
    requests.set(id, r);
    touch(id, r);
    if (request[0] === "count") {
      try {
        return await cancellableModel(source.token, () =>
          provider.provideTokenCount(model, request[3], source.token),
        );
      } finally {
        forget(id);
      }
    }
    if (op !== "start") {
      forget(id);
      throw LanguageModelError.NotFound();
    }
    const progress = {
      report(part: Part) {
        if (!r.done && !source.token.isCancellationRequested) {
          r.parts.push(part);
          r.wake?.();
        }
      },
    };
    Promise.resolve()
      .then(() =>
        provider.provideLanguageModelChatResponse(
          model,
          request[3],
          request[4],
          progress,
          source.token,
        ),
      )
      .catch((e) => {
        r.error = String(e?.message ?? e);
      })
      .finally(() => {
        r.done = true;
        r.wake?.();
      });
  }
  const command = api.commands.registerCommand(modelPrefix + vendor, call);
  const change = provider.onDidChangeLanguageModelChatInformation?.(() => modelChanges.fire());
  modelProviders.set(vendor, call);
  modelChanges.fire();
  return new Disposable(() => {
    if (modelProviders.get(vendor) !== call) return;
    modelProviders.delete(vendor);
    command.dispose();
    change?.dispose();
    for (const id of requests.keys()) forget(id);
    modelChanges.fire();
  });
}
function chatModel(info: Info, call: ModelCall) {
  function begin(token?: vscode.CancellationToken) {
    requireModelTrust();
    checkModelToken(token);
    const id = globalThis.crypto.randomUUID();
    const sub = token?.onCancellationRequested(() => {
      void call("cancel", id).catch(() => {});
    });
    return { id, dispose: () => sub?.dispose() };
  }
  return {
    ...info,
    async countTokens(input: Input, token?: vscode.CancellationToken) {
      const r = begin(token);
      try {
        const count = await cancellableModel(token, () => call("count", r.id, info.id, input));
        if (typeof count !== "number") throw Error("Invalid model token count");
        return count;
      } finally {
        r.dispose();
      }
    },
    async sendRequest(
      messages: vscode.LanguageModelChatMessage[],
      options: vscode.LanguageModelChatRequestOptions = {},
      token?: vscode.CancellationToken,
    ) {
      const r = begin(token);
      try {
        await cancellableModel(token, () =>
          call("start", r.id, info.id, Array.from(messages), {
            modelOptions: options.modelOptions,
            tools: options.tools,
            toolMode: options.toolMode ?? 1,
          }),
        );
      } catch (e) {
        r.dispose();
        throw e;
      }
      // Independent iterators can consume text and structured parts at different speeds.
      const history: Part[] = [];
      let pending: Promise<void> | undefined,
        done = false,
        error: unknown;
      async function read() {
        try {
          const batch = await cancellableModel(token, () => call("read", r.id));
          if (
            !batch ||
            typeof batch !== "object" ||
            !("parts" in batch) ||
            !Array.isArray(batch.parts) ||
            !batch.parts.every(isPart) ||
            !("done" in batch) ||
            typeof batch.done !== "boolean"
          )
            throw Error("Invalid model response");
          history.push(...batch.parts);
          done = batch.done;
          if ("error" in batch && batch.error) error = new Error(String(batch.error));
        } catch (e) {
          error = e;
          done = true;
        } finally {
          pending = undefined;
          if (done) r.dispose();
        }
      }
      async function* iterate() {
        let index = 0;
        for (;;) {
          checkModelToken(token);
          while (index < history.length) {
            checkModelToken(token);
            const part = history[index++];
            yield part;
          }
          if (done) {
            if (error) throw error;
            return;
          }
          await (pending ??= read());
        }
      }
      async function* text() {
        for await (const part of iterate())
          if (part instanceof LanguageModelTextPart) yield part.value;
      }
      return { stream: iterate(), text: text() };
    },
  };
}
const languageModels = {
  registerLanguageModelChatProvider: registerModel,
  onDidChangeChatModels: modelChanges.event,
  async selectChatModels(selector: vscode.LanguageModelChatSelector = {}) {
    if (!api.workspace.isTrusted) return [];
    const calls = new Map(modelProviders);
    for (const command of remoteCommands)
      if (command.startsWith(modelPrefix)) {
        const vendor = command.slice(modelPrefix.length);
        if (!calls.has(vendor))
          calls.set(vendor, (...args) =>
            routeCommand(command, args, api.window.activeTextEditor?.document.uri),
          );
      }
    const result = [];
    for (const [vendor, call] of calls) {
      if (selector.vendor !== undefined && selector.vendor !== vendor) continue;
      const items = await call("list");
      if (!Array.isArray(items) || !items.every(isInfo)) throw Error("Invalid model catalog");
      for (const info of items) {
        if (
          (["family", "version", "id"] as const).every(
            (k) => selector[k] === undefined || selector[k] === info[k],
          )
        )
          result.push(chatModel(info, call));
      }
    }
    return result;
  },
};

class McpStdioServerDefinition {
  declare label: string;
  declare command: string;
  declare args: string[];
  declare env: Record<string, string | number | null>;
  declare version: string;

  constructor(
    label: string,
    command: string,
    args: string[] = [],
    env: Record<string, string | number | null> = {},
    version: string,
  ) {
    Object.assign(this, { label, command, args, env, version });
  }
}
class McpHttpServerDefinition {
  declare label: string;
  declare uri: vscode.Uri;
  declare headers: Record<string, string>;
  declare version: string;

  constructor(
    label: string,
    uri: vscode.Uri,
    headers: Record<string, string> = {},
    version: string,
  ) {
    Object.assign(this, { label, uri, headers, version });
  }
}
Object.assign(providerTypes, { McpStdioServerDefinition, McpHttpServerDefinition });
const registeredTools = new Map<
    string,
    {
      owner: string | undefined;
      tool: vscode.LanguageModelTool<object>;
      pending: Set<CancellationTokenSource>;
    }
  >(),
  definitionProviders = new Map<
    string,
    { provider: vscode.McpServerDefinitionProvider; owner?: string; revision: number }
  >();
function toolInfo(name: string) {
  for (const record of extensions.values()) {
    const info = record.metadata.packageJSON.contributes?.languageModelTools?.find(
      (t) => t.name === name,
    );
    if (info)
      return {
        name,
        description: info.modelDescription ?? info.displayName ?? name,
        inputSchema: info.inputSchema,
        tags: info.tags ?? [],
      };
  }
  return { name, description: name, tags: [] };
}
function registerTool(name: string, tool: vscode.LanguageModelTool<object>) {
  if (registeredTools.has(name)) throw new Error(`Duplicate tool ${name}`);
  const registration = {
    tool,
    owner: commandLog.getStore(),
    pending: new Set<CancellationTokenSource>(),
  };
  registeredTools.set(name, registration);
  return new Disposable(() => {
    if (registeredTools.get(name) !== registration) return;
    registeredTools.delete(name);
    for (const source of registration.pending) source.cancel();
  });
}
async function invokeTool(
  name: string,
  options: vscode.LanguageModelToolInvocationOptions<object>,
  token: vscode.CancellationToken,
) {
  requireModelTrust();
  checkModelToken(token);
  if (!registeredTools.has(name)) {
    const owner = [...extensions.values()].find((r) =>
      r.metadata.packageJSON.contributes?.languageModelTools?.some((t) => t.name === name),
    );
    if (owner) await activatePackage(owner);
  }
  const registration = registeredTools.get(name);
  if (!registration) throw LanguageModelError.NotFound(`No registered tool ${name}`);
  const { tool, owner, pending } = registration;
  const source = new CancellationTokenSource();
  pending.add(source);
  const link = token?.onCancellationRequested(() => source.cancel());
  if (token?.isCancellationRequested) source.cancel();
  try {
    return await runOwned(owner, () =>
      cancellableModel(source.token, async () => {
        const prepared = await tool.prepareInvocation?.({ input: options.input }, source.token);
        checkModelToken(source.token);
        const confirmation = prepared?.confirmationMessages;
        const detail =
          typeof confirmation?.message === "string"
            ? confirmation.message
            : (confirmation?.message?.value ?? "");
        const answer = await api.window.showWarningMessage(
          `Allow ${owner ?? "this extension"} to run ${name}?`,
          { modal: true, detail: [confirmation?.title, detail].filter(Boolean).join("\n") },
          "Allow",
          "Cancel",
        );
        checkModelToken(source.token);
        requireModelTrust();
        if (answer !== "Allow") throw LanguageModelError.NoPermissions("Tool invocation declined");
        return tool.invoke(options, source.token);
      }),
    );
  } finally {
    link?.dispose();
    pending.delete(source);
    source.dispose();
  }
}
function registerDefinitions(id: string, provider: vscode.McpServerDefinitionProvider) {
  if (definitionProviders.has(id)) throw new Error(`Duplicate MCP provider ${id}`);
  const entry = { provider, owner: commandLog.getStore(), revision: 0 };
  const sub = provider.onDidChangeMcpServerDefinitions?.(() => entry.revision++);
  definitionProviders.set(id, entry);
  return new Disposable(() => {
    if (definitionProviders.get(id) !== entry) return;
    definitionProviders.delete(id);
    sub?.dispose();
  });
}
// Keep secrets in the owning host. Inspection never starts a process or sends HTTP.
async function inspectDefinitions(token = new CancellationTokenSource().token, only?: string) {
  requireModelTrust();
  const choices = [];
  for (const [id, entry] of definitionProviders) {
    if (only && only !== id) continue;
    const revision = entry.revision;
    const items = await cancellableModel(token, () =>
      entry.provider.provideMcpServerDefinitions(token),
    );
    for (const server of items ?? [])
      choices.push({ label: server.label, description: id, id, entry, revision, server });
  }
  if (!choices.length)
    return api.window.showInformationMessage("No MCP server definitions in this host.");
  const choice = await api.window.showQuickPick(
    choices,
    { placeHolder: "Inspect an MCP definition without starting it" },
    token,
  );
  if (!choice) return;
  const { id, entry, revision, server } = choice;
  const valid = () => {
    requireModelTrust();
    checkModelToken(token);
    if (definitionProviders.get(id) !== entry || revision !== entry.revision)
      throw new Error("MCP definitions changed. Reopen the list.");
  };
  valid();
  let resolved: vscode.McpServerDefinition | null | undefined = server;
  if (entry.provider.resolveMcpServerDefinition) {
    if (
      (await api.window.showWarningMessage(
        `Allow ${entry.owner} to resolve ${server.label}?`,
        "Allow",
        "Cancel",
      )) !== "Allow"
    )
      return;
    valid();
    resolved = await cancellableModel(token, () =>
      entry.provider.resolveMcpServerDefinition!(server, token),
    );
    valid();
  }
  if (!resolved) return;
  const type = resolved instanceof McpHttpServerDefinition ? "HTTP" : "stdio";
  return api.window.showInformationMessage(
    `${resolved.label} (${type}). Definition available. No connection started.`,
  );
}
Object.assign(languageModels, {
  registerTool,
  invokeTool,
  registerMcpServerDefinitionProvider: registerDefinitions,
});
Object.defineProperty(languageModels, "tools", {
  enumerable: true,
  get() {
    if (!api.workspace.isTrusted) return [];
    const names = new Set(registeredTools.keys());
    for (const r of extensions.values())
      for (const t of r.metadata.packageJSON.contributes?.languageModelTools ?? [])
        names.add(t.name);
    return [...names].map(toolInfo);
  },
});

export {
  cancellableModel,
  checkModelToken,
  definitionProviders,
  inspectDefinitions,
  languageModels,
  modelChanges,
  modelPrefix,
  registerDefinitions,
  registerModel,
  registerTool,
  requireModelTrust,
};
