// Desktop -> command host. Keep in sync with Request in crates/dotdir/src/vscode.rs.
// Extension-owned payloads remain opaque until their service decodes them.
import type { InputEvent } from './vscode_prompts.js';

type Settings = Record<string, unknown>;
type Point = { line: number; character: number };
type Snapshot = {
  fileName: string;
  languageId: string;
  version: number;
  text: string;
  anchor: Point;
  active: Point;
};
type Package = { extension: string; root: string; main: string; localization: unknown };
export type Configuration = {
  stateDatabase: string;
  packages: Package[];
  isTrusted: boolean;
  restrictedConfigurations: string[];
  configuration: Settings;
  overrides: Settings;
};
export type Activation = Package & { dependencies?: Package[]; configurationOverrides: Settings };
export type Request =
  | ({ type: 'initialize' } & Configuration)
  | { type: 'user_configuration'; overrides: Settings }
  | { type: 'workspace'; directory: string | null; values: Settings }
  | { type: 'will_save'; id: number; editor: Snapshot; dirty: boolean }
  | { type: 'configuration_result'; id: number; result: unknown }
  | { type: 'restore_panel'; extension: string }
  | { type: 'uri_callback'; extension: string; uri: string }
  | { type: 'activate'; extension: string }
  | { type: 'prompt_event'; event: InputEvent }
  | { type: 'window'; event: { protocol: number; event: { kind: string; retiring?: boolean } } }
  | { type: 'cancel_progress'; id: number }
  | { type: 'message_choice'; id: number; choice: number | null }
  | { type: 'filesystem'; message: unknown }
  | { type: 'ack'; id: number; serial: number; editor: Snapshot | null }
  | {
      type: 'run';
      id: number;
      extension: string;
      command: string;
      editor: Snapshot | null;
      args?: unknown;
    };
