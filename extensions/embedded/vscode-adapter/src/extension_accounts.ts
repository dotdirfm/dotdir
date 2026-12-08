import type * as vscode from 'vscode';
import { Disposable, EventEmitter, commandLog } from './events.js';
import { windowRequest } from './extension_commands.js';
import { api } from './vscode_host.js';
import { showQuickPick } from './vscode_prompts.js';
import { createStatusBarItem } from './extension_window.js';
// No session tokens or consent decisions are written to extension mementos.
// Grants live only for this provider registration in this host.
type AccountProvider = {
  info: vscode.AuthenticationProviderInformation;
  provider: vscode.AuthenticationProvider;
  grants: Set<string>;
  owner: string;
};
const accountProviders = new Map<string, AccountProvider>(),
  accountChanges = new EventEmitter();
function secretStorage(extension: string) {
  const changed = new EventEmitter();
  const request = <T>(action: string, key: string, value?: string) => {
    if (typeof key !== 'string' || (action === 'store' && typeof value !== 'string'))
      throw new TypeError('Expected a string key and value');
    return windowRequest<T>({ kind: 'secret', extension, action, key, value });
  };
  return {
    onDidChange: changed.event,
    async get(key: string) {
      return (await request<string | null>('get', key)) ?? undefined;
    },
    async store(key: string, value: string) {
      await request('store', key, value);
      changed.fire({ key });
    },
    async delete(key: string) {
      if (await request<boolean>('delete', key)) changed.fire({ key });
    },
  };
}
function extensionAuthentication(extension: string) {
  const ask = (...args: [string, ...string[]]) =>
    commandLog.run(extension, () => api.window.showInformationMessage(...args));
  return {
    onDidChangeSessions: accountChanges.event,
    registerAuthenticationProvider(
      id: string,
      label: string,
      provider: vscode.AuthenticationProvider,
      _options: vscode.AuthenticationProviderOptions = {},
    ) {
      if (accountProviders.has(id))
        throw new Error('Authentication provider already registered: ' + id);
      const info = { id, label },
        grants = new Set<string>();
      const entry = { info, provider, grants, owner: extension };
      const notify = () => {
        grants.clear();
        accountChanges.fire({ provider: info });
      };
      const sub = provider.onDidChangeSessions(notify);
      const command = 'dotdir.accounts.' + id;
      const action = commandLog.run(extension, () =>
        api.commands.registerCommand(command, async () => {
          const sessions = await provider.getSessions(undefined, {});
          const selected = await showQuickPick(
            sessions.map((s) => ({
              label: s.account.label,
              description: s.scopes.join(', '),
              id: s.id,
            })),
            { title: 'Sign out of ' + label },
          );
          if (!selected || accountProviders.get(id) !== entry) return;
          if (
            (await ask(
              'Sign out of ' + label + ' as ' + selected.label + '?',
              'Sign Out',
              'Cancel',
            )) !== 'Sign Out'
          )
            return;
          await provider.removeSession(selected.id);
          grants.clear();
        }),
      );
      const status = commandLog.run(extension, () => createStatusBarItem(command, 2, 0));
      status.text = '$(account) ' + label;
      status.tooltip = 'Manage accounts';
      status.command = command;
      status.show();
      accountProviders.set(id, entry);
      notify();
      return new Disposable(() => {
        if (accountProviders.get(id) !== entry) return;
        accountProviders.delete(id);
        sub.dispose();
        action.dispose();
        status.dispose();
        notify();
      });
    },
    async getAccounts(id: string) {
      const entry = accountProviders.get(id);
      if (!entry) throw new Error('No authentication provider for ' + id);
      const sessions = await entry.provider.getSessions(undefined, {});
      return [
        ...new Map(
          sessions.map((s: vscode.AuthenticationSession) => [s.account.id, s.account]),
        ).values(),
      ];
    },
    async getSession(
      id: string,
      scopes: readonly string[],
      options: vscode.AuthenticationGetSessionOptions = {},
    ) {
      const entry = accountProviders.get(id);
      if (!entry) {
        if (options.silent) return;
        throw new Error('No authentication provider for ' + id);
      }
      const { provider, grants, info } = entry;
      const requested = [...new Set(scopes)].sort();
      const key = (s: vscode.AuthenticationSession) =>
        JSON.stringify([extension, s.account.id, s.id, requested, [...s.scopes].sort()]);
      const matches = (s: vscode.AuthenticationSession) =>
        (!options.account || options.account.id === s.account.id) &&
        requested.every((scope) => s.scopes.includes(scope));
      const sessions = (await provider.getSessions(requested, { account: options.account })).filter(
        matches,
      );
      if (!options.forceNewSession && !options.clearSessionPreference) {
        const allowed = sessions.find((s: vscode.AuthenticationSession) => grants.has(key(s)));
        if (allowed) return allowed;
      }
      if (options.silent) return;
      let session = options.forceNewSession ? undefined : sessions[0];
      if (session && sessions.length > 1) {
        const choice = await showQuickPick(
          sessions.map((s: vscode.AuthenticationSession) => ({
            label: s.account.label,
            session: s,
          })),
          { title: 'Choose account for ' + extension },
        );
        if (!choice) return;
        session = (choice as { session: vscode.AuthenticationSession }).session;
      }
      if (!session) {
        if (!options.createIfNone && !options.forceNewSession) return;
        if (
          (await ask(
            extension + ' requests sign-in with ' + info.label + ' (' + requested.join(', ') + ').',
            'Continue',
            'Cancel',
          )) !== 'Continue'
        )
          throw new Error('Sign-in cancelled');
        session = await provider.createSession(requested, { account: options.account });
        if (!matches(session)) throw new Error('The selected account or scopes do not match');
      }
      const grant = key(session);
      const decision = await ask(
        'Allow ' +
          extension +
          ' to use ' +
          info.label +
          ' (' +
          entry.owner +
          ') as ' +
          session.account.label +
          '? Permissions: ' +
          (session.scopes.join(', ') || 'account access'),
        'Allow',
        'Cancel',
      );
      if (decision !== 'Allow' || accountProviders.get(id) !== entry) {
        if (options.createIfNone || options.forceNewSession)
          throw new Error('Account access cancelled');
        return;
      }
      const current = (await provider.getSessions(requested, { account: session.account })).find(
        (s: vscode.AuthenticationSession) => key(s) === grant,
      );
      if (!current || accountProviders.get(id) !== entry)
        throw new Error('Account changed during authorization');
      grants.add(grant);
      return current;
    },
  };
}

export { extensionAuthentication, secretStorage };
