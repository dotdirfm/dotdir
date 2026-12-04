// Appended to each actual host immediately before its transport starts.
{
  const assert = (await import('node:assert/strict')).default;
  const fs = await import('node:fs');
  const { dirname, join } = await import('node:path');
  const root = dirname(process.argv[1]);
  installPackages([{ extension: 'audit.fixture', root, localization: { packageJson: {} } }]);
  const requireFixture = (await import('node:module')).createRequire(import.meta.url);
  const v = commandLog.run('audit.fixture', () => requireFixture('vscode'));
  assert.equal(v.version, process.env.EXPECTED_VERSION);
  assert.equal(
    v.l10n.t('{name} {count} {flag}', { name: 'ok', count: 2, flag: false }),
    'ok 2 false',
  );
  let state;
  transmitQuickInput = (request) => {
    state = request.state;
  };
  const picker = v.window.createQuickPick();
  picker.prompt = 'Choose a file';
  picker.items = [{ resourceUri: v.Uri.parse('file:///demo/example.ts') }];
  const locations = ['Title', 'Inline', 'Input'].map((k) => v.QuickInputButtonLocation[k]);
  assert.deepEqual(locations, [1, 2, 3]);
  picker.buttons = locations.map((location) => ({
    location,
    iconPath: new v.ThemeIcon('check'),
    toggle: { checked: false },
  }));
  picker.show();
  assert.equal(state.prompt, picker.prompt);
  assert.equal(state.rows[0].label, 'example.ts');
  assert.equal(state.rows[0].description, '/demo');
  assert.deepEqual(
    state.buttons.map((b) => b.location),
    locations,
  );
  visibleQuickInput.receive({
    id: visibleQuickInput.id,
    kind: 'button',
    button: state.buttons[0].id,
  });
  await Promise.resolve();
  assert.equal(state.buttons[0].toggled, true);
  picker.dispose();
  const verified = new Set(['version', 'l10n.t', 'window.createQuickPick']);
  if (languageSession) {
    const event = new v.EventEmitter();
    const key = 'languages.registerDocumentRangeSemanticTokensProvider';
    const registration = v.languages.registerDocumentRangeSemanticTokensProvider(
      'typescript',
      { onDidChangeSemanticTokens: event.event },
      { tokenTypes: [], tokenModifiers: [] },
    );
    const generation = languageSession.semanticGeneration;
    event.fire();
    assert.equal(languageSession.semanticGeneration, generation + 1);
    registration.dispose();
    const disposed = languageSession.semanticGeneration;
    event.fire();
    assert.equal(languageSession.semanticGeneration, disposed);
    verified.add(key);
  }
  function classify(path) {
    let owner,
      value = v;
    for (const part of path.split('.')) {
      owner = value;
      if (owner == null || (!(part in owner) && typeof owner[part] !== 'function'))
        return 'missing';
      const descriptor = Object.getOwnPropertyDescriptor(owner, part);
      if (descriptor?.get) return 'unverified';
      value = owner[part];
    }
    if (value === unsupportedRegistration || value === inactiveEvent) return 'placeholder';
    if (verified.has(path)) return 'working (probe)';
    if (path === 'comments.createCommentController' || path === 'window.registerUriHandler')
      return 'partial';
    if (owner === v.languages && !Object.hasOwn(api.languages, path.split('.')[1]))
      return 'dynamic (unverified)';
    return 'unverified';
  }
  assert.equal(classify('workspace.__absentFixture'), 'missing');
  v.__noopFixture = unsupportedRegistration;
  assert.equal(classify('__noopFixture'), 'placeholder');
  delete v.__noopFixture;
  const dir = process.env.DOTDIR_API_AUDIT_DIR;
  if (dir) {
    const names = JSON.parse(fs.readFileSync(join(dir, 'exports.json')));
    const rows = Object.fromEntries(names.map((name) => [name, classify(name)]));
    fs.writeFileSync(join(dir, process.env.AUDIT_HOST + '.json'), JSON.stringify(rows, null, 2));
  }
}
