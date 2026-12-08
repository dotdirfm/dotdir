if (languageSession) {
  languageSession.registeredCommands = () => [...registered.keys(), ...Array.from(participants.keys(),id=>"dotdir.chat."+id), ...Array.from(definitionProviders.keys(),id=>"dotdir.mcp."+id), ...Array.from(customProviders.keys(),id=>"dotdir.custom."+id), ...Array.from(taskProviders.keys(),entry=>"dotdir.task."+entry.type), ...Array.from(extensionTrees.keys(),id=>"dotdir.view."+id), "dotdir.colorPresentation", ...Object.keys(hierarchyDirections).map(id => "dotdir.hierarchy." + id)];
  languageSession.start(async (request, context) => {
    updateEnvironment(request.configurationOverrides);
    installPackages([request,...(request.dependencies ?? [])]);
    publishCommandCatalog();
    for (const dep of request.dependencies ?? []) {
      extensions.get(dep.extension).context=languageSession.context({...request,...dep});
    }
    const record = extensions.get(request.extension);
    record.context = context;
    current = { extensionId: request.extension };
    await activatePackage(record);
    languageSession.deactivate = async () => {
      for (const item of extensions.values()) if (item.active) await item.deactivate?.();
    };
  });
} else {
  const input = createInterface({ input: process.stdin, crlfDelay: Infinity });
  input.on('line', (line) => {
    const message = JSON.parse(line);
    if (message.type === 'initialize') {
      updateEnvironment(message.overrides);
      installPackages(message.packages);
      commandConfiguration = message;
      publishCommandCatalog();
      if([...extensions.values()].some(r=>r.metadata.packageJSON.contributes?.terminal?.profiles))publishTerminalProviders();
    } else if (message.type === 'user_configuration') {
      const previous = commandConfiguration.overrides;
      commandConfiguration.overrides = message.overrides;
      changedWorkspaceSettings(previous, message.overrides, commandConfigurationChanged,
        commandConfiguration.configuration, undefined, commandConfiguration.restrictedConfigurations, commandWorkspaceValues);
    } else if (message.type === 'workspace') {
      setCommandWorkspace(message.directory, message.values);
    } else if (message.type === 'will_save') {
      const document = new TextDocument(message.editor);
      document.isDirty = message.dirty;
      void collectSaveEdits(document).then(batches => send({ type: 'save_edits', id: message.id, batches }));
    } else if (message.type === 'configuration_result') {
      configurationReplies.get(message.id)?.(message.result);
      configurationReplies.delete(message.id);
    } else if(message.type==='restore_panel'){
      void restorePanel(message,()=>activatePackage(extensions.get(message.extension)));
    } else if(message.type==='uri_callback'){
      void deliverCallback(message.extension,message.uri,true);
    } else if (message.type === 'activate') {
      const record = extensions.get(message.extension);
      if (record) {
        void activatePackage(record).catch(error =>
          commandLog.run(message.extension, () => console.error('Extension activation failed:', error)));
      }
    } else if (message.type === 'prompt_event') {
      visibleQuickInput?.receive(message.event);
    } else if (message.type === 'window') {receiveServiceFrame(message.event);
      // The replacement host starts with the newly enabled extensions.
      if(message.event.kind==='grantTrust'||(message.event.kind==='registry'&&message.event.retiring))setImmediate(()=>process.exit(0));
    } else if (message.type === 'cancel_progress') {
      progressTasks.get(message.id)?.();
    } else if (message.type === 'message_choice') {
      messageReplies.get(message.id)?.(message.choice);
    } else if (message.type === 'filesystem') {
      void receiveFilesystem(servicePayload(message.message));
    } else if (message.type === 'ack') {
      if (current?.id !== message.id) return;
      const finish = current.edits.get(message.serial);
      current.edits.delete(message.serial);
      finish?.(message.editor);
    } else if (message.type === 'run' && !current) {
      void commandLog.run(message.extension, () => messageContext.run({command: message.id}, () => run(message)));
    }
  });
}

// Present contributed walkthrough actions in the native picker. Only offer
// argument-free commands declared by the extension that owns the walkthrough.
async function openWalkthrough(target) {
  const key = typeof target === 'string' ? target : target?.category;
  const owner = extensions.get(commandLog.getStore());
  const contributions = owner?.metadata.packageJSON.contributes;
  const tour = contributions?.walkthroughs?.find(item =>
    key === item.id || key === owner.metadata.id + '#' + item.id);
  if (!tour) throw Error('Unknown walkthrough ' + key);
  const commands = new Set((contributions.commands ?? []).map(item => item.command));
  const items = [];
  for (const step of tour.steps ?? []) {
    const text = step.description ?? '';
    const links = [...text.matchAll(/\[([^\]]+)\]\(command:([\w.-]+)\)/g)]
      .filter(([, , command]) => commands.has(command));
    const detail = text.replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/\*\*|__/g,'').replace(/\s+/g,' ');
    if (!links.length) items.push({label:step.title, detail});
    for (const [,label,command] of links) items.push({label,description:step.title,detail,command});
  }
  const choice = await showQuickPick(items,{title:tour.title,placeHolder:tour.description,matchOnDetail:true});
  if (choice?.command) return api.commands.executeCommand(choice.command);
}
