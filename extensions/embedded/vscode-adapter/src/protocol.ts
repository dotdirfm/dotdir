import type { CommandPackage, Request as WireRequest } from './generated.js';
import type { InputEvent } from './vscode_prompts.js';

type Message<K extends WireRequest['type']> = Extract<WireRequest, { type: K }>;
export type Configuration = Omit<Message<'initialize'>, 'type'>;

// The language host adds activation context to the shared package descriptor.
export type Activation = CommandPackage &
  Pick<Configuration, 'isTrusted' | 'restrictedConfigurations' | 'storage' | 'configuration'> & {
    workspaceOverrides?: Configuration['overrides'];
    excludedWorkspaceKeys?: string[];
    dependencies?: CommandPackage[];
    configurationOverrides: Configuration['overrides'];
  };

// Rust forwards these service-specific JSON values without interpreting them.
// Narrow only those payloads here. All other fields come from the wire types.
type Payloads = {
  window: { event: { protocol: number; event: { kind: string; retiring?: boolean } } };
  prompt_event: { event: InputEvent };
  restore_panel: import('./extension_webviews.js').PanelRestore;
};

export type Request =
  | Exclude<WireRequest, { type: keyof Payloads }>
  | { [K in keyof Payloads]: Message<K> & Payloads[K] }[keyof Payloads];
