import type { Activation, Request } from './protocol.js';
import {
  TextDocument,
  activatePackage,
  collectSaveEdits,
  commandConfiguration,
  commandConfigurationChanged,
  commandWorkspaceValues,
  configurationReplies,
  acknowledgeEdit,
  commandRunning,
  deliverCallback,
  extensions,
  installPackages,
  languageSession,
  messageContext,
  messageReplies,
  progressTasks,
  registered,
  restorePanel,
  run,
  send,
  setCommandConfiguration,
  setCommandWorkspace,
  setCurrentExtension,
  updateEnvironment,
} from './vscode_host.mjs';
import { createInterface } from 'node:readline';
import { participants } from './chat.mjs';
import { definitionProviders } from './models.mjs';
import { customProviders } from './extension_custom.mjs';
import { taskProviders } from './extension_tasks.mjs';
import { extensionTrees } from './extension_trees.mjs';
import { hierarchyDirections } from './hierarchy.mjs';
import { publishCommandCatalog } from './extension_commands.mjs';
import {
  publishTerminalProviders,
  receiveServiceFrame,
  servicePayload,
} from './extension_window.mjs';
import { changedWorkspaceSettings } from './vscode_configuration.mjs';
import { commandLog } from './events.js';
import { receiveFilesystem } from './vscode_fs.mjs';
import { visibleQuickInput } from './vscode_prompts.js';
export function startTransport() {
  if (languageSession) {
    languageSession.registeredCommands = () => [
      ...registered.keys(),
      ...Array.from(participants.keys(), (id) => 'dotdir.chat.' + id),
      ...Array.from(definitionProviders.keys(), (id) => 'dotdir.mcp.' + id),
      ...Array.from(customProviders.keys(), (id) => 'dotdir.custom.' + id),
      ...Array.from(taskProviders.keys(), (entry) => 'dotdir.task.' + entry.type),
      ...Array.from(extensionTrees.keys(), (id) => 'dotdir.view.' + id),
      'dotdir.colorPresentation',
      ...Object.keys(hierarchyDirections).map((id) => 'dotdir.hierarchy.' + id),
    ];
    languageSession.start(async (request: Activation, context: unknown) => {
      updateEnvironment(request.configurationOverrides);
      installPackages([request, ...(request.dependencies ?? [])]);
      publishCommandCatalog();
      for (const dep of request.dependencies ?? []) {
        extensions.get(dep.extension).context = languageSession.context({ ...request, ...dep });
      }
      const record = extensions.get(request.extension);
      record.context = context;
      setCurrentExtension(request.extension);
      await activatePackage(record);
      languageSession.deactivate = async () => {
        for (const item of extensions.values()) if (item.active) await item.deactivate?.();
      };
    });
  } else {
    const input = createInterface({ input: process.stdin, crlfDelay: Infinity });
    input.on('line', (line) => {
      const message: Request = JSON.parse(line);
      if (message.type === 'initialize') {
        updateEnvironment(message.overrides);
        installPackages(message.packages);
        setCommandConfiguration(message);
        publishCommandCatalog();
        if (
          [...extensions.values()].some(
            (r) => r.metadata.packageJSON.contributes?.terminal?.profiles,
          )
        )
          publishTerminalProviders();
      } else if (message.type === 'user_configuration') {
        const previous = commandConfiguration.overrides;
        commandConfiguration.overrides = message.overrides;
        changedWorkspaceSettings(
          previous,
          message.overrides,
          commandConfigurationChanged,
          commandConfiguration.configuration,
          undefined,
          commandConfiguration.restrictedConfigurations,
          commandWorkspaceValues,
        );
      } else if (message.type === 'workspace') {
        setCommandWorkspace(message.directory, message.values);
      } else if (message.type === 'will_save') {
        const document = new TextDocument(message.editor);
        document.isDirty = message.dirty;
        void collectSaveEdits(document).then((batches) =>
          send({ type: 'save_edits', id: message.id, batches }),
        );
      } else if (message.type === 'configuration_result') {
        configurationReplies.get(message.id)?.(message.result);
        configurationReplies.delete(message.id);
      } else if (message.type === 'restore_panel') {
        void restorePanel(message, () => activatePackage(extensions.get(message.extension)));
      } else if (message.type === 'uri_callback') {
        void deliverCallback(message.extension, message.uri, true);
      } else if (message.type === 'activate') {
        const record = extensions.get(message.extension);
        if (record) {
          void activatePackage(record).catch((error) =>
            commandLog.run(message.extension, () =>
              console.error('Extension activation failed:', error),
            ),
          );
        }
      } else if (message.type === 'prompt_event') {
        visibleQuickInput?.receive?.(message.event);
      } else if (message.type === 'window') {
        receiveServiceFrame(message.event);
        // The replacement host starts with the newly enabled extensions.
        const event = message.event.event;
        if (event.kind === 'grantTrust' || (event.kind === 'registry' && event.retiring))
          setImmediate(() => process.exit(0));
      } else if (message.type === 'cancel_progress') {
        progressTasks.get(message.id)?.();
      } else if (message.type === 'message_choice') {
        messageReplies.get(message.id)?.(message.choice);
      } else if (message.type === 'filesystem') {
        void receiveFilesystem(servicePayload(message.message));
      } else if (message.type === 'ack') {
        acknowledgeEdit(message);
      } else if (message.type === 'run' && !commandRunning()) {
        void commandLog.run(message.extension, () =>
          messageContext.run({ command: message.id }, () => run(message)),
        );
      }
    });
  }
}
