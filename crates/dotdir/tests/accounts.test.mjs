import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const source = readFileSync(new URL('../../../extensions/embedded/vscode-adapter/extension_accounts.mjs', import.meta.url), 'utf8');
class EventEmitter {
  listeners = new Set();
  event = (f) => {
    this.listeners.add(f);
    return { dispose: () => this.listeners.delete(f) };
  };
  fire(v) {
    for (const f of this.listeners) f(v);
  }
}
class Disposable {
  constructor(dispose) {
    this.dispose = dispose;
  }
}
test('credential isolation, consent, cancellation, session changes and sign-out', async () => {
  const data = new Map(),
    answers = [],
    changed = new EventEmitter();
  let logout;
  const api = {
    window: { showInformationMessage: () => answers.shift() },
    commands: {
      registerCommand: (id, f) => {
        logout = f;
        return new Disposable(() => {});
      },
    },
  };
  const request = ({ extension, key, action, value }) => {
    const k = JSON.stringify([extension, key]);
    if (action === 'store') data.set(k, value);
    if (action === 'delete') return data.delete(k);
    return data.get(k);
  };
  const [storage, auth] = Function(
    'api',
    'windowRequest',
    'EventEmitter',
    'Disposable',
    'commandLog',
    'createStatusBarItem',
    'showQuickPick',
    source + ';return [secretStorage,extensionAuthentication]',
  )(
    api,
    request,
    EventEmitter,
    Disposable,
    { run: (_, f) => f() },
    () => ({ show() {}, dispose() {} }),
    (rows) => rows[0],
  );
  const a = storage('a'),
    b = storage('b'),
    events = [];
  a.onDidChange((e) => events.push(e.key));
  await a.store('same', 'fixture');
  assert.equal(await b.get('same'), undefined);
  await a.delete('same');
  assert.deepEqual(events, ['same', 'same']);
  let sessions = [
    {
      id: 'one',
      accessToken: 'fixture',
      idToken: 'fixture-id',
      account: { id: 'user', label: 'User' },
      scopes: ['read'],
    },
  ];
  const registration = auth('provider').registerAuthenticationProvider('p', 'Fixture', {
    onDidChangeSessions: changed.event,
    getSessions: () => sessions,
    removeSession: () => {
      sessions = [];
      changed.fire();
    },
  });
  const get = (id, opts) => auth(id).getSession('p', ['read'], opts);
  answers.push('Cancel', 'Allow');
  assert.equal(await get('a'), undefined);
  assert.equal(await get('a'), sessions[0]);
  assert.equal((await get('a', { silent: true })).idToken, 'fixture-id');
  assert.equal(await get('b', { silent: true }), undefined);
  changed.fire();
  assert.equal(await get('a', { silent: true }), undefined);
  answers.push('Sign Out');
  await logout();
  assert.deepEqual(await auth('a').getAccounts('p'), []);
  registration.dispose();
  assert.equal(await get('a', { silent: true }), undefined);
});
