import type * as vscode from 'vscode';
import { Uri, api, extensionMetadata, extensions, registered } from './vscode_host.js';
import { isAbsolute, relative, resolve, sep } from 'node:path';
import { Disposable, EventEmitter } from './events.js';
import { filesystemRequest } from './vscode_fs.js';
import { remoteCommands } from './extension_commands.js';
// Fallback exports live in the consuming host. Installed packages always win.
const bundledGit = new Map();
function gitFallback(id: string) {
  if (id !== 'vscode.git' && id !== 'vscode.git-base') return;
  if (api.workspace.getConfiguration('dotdir.git').get<boolean>('enabled', true) === false) return;
  if (!bundledGit.has(id)) {
    type GitExports = {
      readonly enabled: boolean;
      onDidChangeEnablement: vscode.Event<boolean>;
      getAPI(
        version: number,
      ): Awaited<ReturnType<typeof createGitService>> | ReturnType<typeof createGitBase>;
    };
    let pending: Promise<GitExports> | undefined, exports: GitExports | undefined;
    const changed = new EventEmitter<boolean>();
    const metadata = {
      id,
      extensionKind: 2,
      extensionPath: '',
      extensionUri: Uri.parse(`dotdir:/${id}`),
      packageJSON: { publisher: 'vscode', name: id.slice(7), version: '1.0.0', isBuiltin: true },
      get isActive() {
        return !!exports;
      },
      get exports() {
        return exports;
      },
      activate() {
        return (pending ??= (async () => {
          const service = id === 'vscode.git' ? await createGitService() : createGitBase();
          const enabled = () =>
            id !== 'vscode.git' ||
            api.workspace.getConfiguration('git').get<boolean>('enabled', true) !== false;
          let previous = enabled();
          api.workspace.onDidChangeConfiguration(() => {
            if (previous !== enabled()) changed.fire((previous = enabled()));
          });
          return (exports = {
            get enabled() {
              return enabled();
            },
            onDidChangeEnablement: changed.event,
            getAPI(version: number) {
              if (!enabled()) throw Error(`${id} is disabled`);
              if (version !== 1) throw Error(`Unsupported Git API version ${version}`);
              return service;
            },
            ...(id === 'vscode.git'
              ? {
                  getGitPath: async () =>
                    (service as Awaited<ReturnType<typeof createGitService>>).git.path,
                  getRepositories: async () =>
                    (service as Awaited<ReturnType<typeof createGitService>>).repositories,
                }
              : {}),
          });
        })().catch((error) => {
          pending = undefined;
          throw error;
        }));
      },
    };
    bundledGit.set(id, metadata);
  }
  return bundledGit.get(id);
}
type RemoteSource = { name: string; url: string | string[] };
type SourceProvider = {
  name: string;
  label?: string;
  placeholder?: string;
  supportsQuery?: boolean;
  getRemoteSources(query?: string): vscode.ProviderResult<RemoteSource[]>;
  getRecentRemoteSources?(): vscode.ProviderResult<{ name: string; url: string }[]>;
  getRemoteSourceActions?(url: string): vscode.ProviderResult<unknown[]>;
  getBranches?(url: string): vscode.ProviderResult<string[]>;
};
function createGitBase() {
  const providers = new Set<SourceProvider>();
  return {
    registerRemoteSourceProvider(provider: SourceProvider) {
      providers.add(provider);
      return new Disposable(() => providers.delete(provider));
    },
    async getRemoteSourceActions(url: string) {
      return (
        await Promise.all(
          [...providers].map(async (p) => (await p.getRemoteSourceActions?.(url)) ?? []),
        )
      ).flat();
    },
    async pickRemoteSource(
      options: {
        title?: string;
        placeholder?: string;
        providerName?: string;
        providerLabel?: (provider: SourceProvider) => string;
        branch?: boolean;
        urlLabel?: string;
        showRecentSources?: boolean;
      } = {},
    ) {
      const { title, placeholder: placeHolder, providerName, providerLabel, branch } = options;
      let provider = [...providers].find((p) => p.name === providerName);
      let url: string | string[] | undefined;
      if (!providerName) {
        const items: { label: string; provider?: typeof provider; url?: string }[] = [
          ...providers,
        ].map((p) => ({
          label: providerLabel?.(p) ?? p.label ?? p.name,
          provider: p,
        }));
        items.push({
          label: typeof options.urlLabel === 'string' ? options.urlLabel : 'Enter repository URL…',
        });
        if (options.showRecentSources)
          for (const p of providers)
            for (const source of (await p.getRecentRemoteSources?.()) ?? [])
              items.push({ label: source.name, provider: p, url: source.url });
        const choice = await api.window.showQuickPick(items, { title, placeHolder });
        if (!choice) return;
        provider = choice.provider;
        url = choice.url;
        if (!provider) url = await api.window.showInputBox({ title, placeHolder });
      }
      if (provider && !url) {
        const query = provider.supportsQuery
          ? await api.window.showInputBox({
              title,
              placeHolder: provider.placeholder ?? placeHolder,
            })
          : undefined;
        if (provider.supportsQuery && query === undefined) return;
        const sources = (await provider.getRemoteSources(query)) ?? [];
        const choice = await api.window.showQuickPick(
          sources.map((s) => ({ ...s, label: s.name })),
          { title, placeHolder },
        );
        url = choice?.url;
      }
      if (Array.isArray(url))
        url = url.length === 1 ? url[0] : await api.window.showQuickPick(url, { title });
      if (!url || !branch) return url;
      const branches = await provider?.getBranches?.(url);
      if (!branches?.length) return { url };
      const selected = await api.window.showQuickPick(branches, {
        title,
        placeHolder: 'Select a branch',
      });
      return selected ? { url, branch: selected } : undefined;
    },
  };
}

const gitStatuses =
  'INDEX_MODIFIED INDEX_ADDED INDEX_DELETED INDEX_RENAMED INDEX_COPIED MODIFIED DELETED UNTRACKED IGNORED INTENT_TO_ADD INTENT_TO_RENAME TYPE_CHANGED ADDED_BY_US ADDED_BY_THEM DELETED_BY_US DELETED_BY_THEM BOTH_ADDED BOTH_DELETED BOTH_MODIFIED'.split(
    ' ',
  );
// Rust canonicalizes Windows roots to extended paths. Keep those for native
// operations and expose ordinary drive/UNC paths to URI consumers.
function gitDisplayPath(path: string) {
  if (process.platform !== 'win32') return path;
  return path.replace(/^\\\\\?\\UNC\\/i, '\\\\\\\\').replace(/^\\\\\?\\(?=[A-Za-z]:)/, '');
}
function gitContains(root: string, path: string) {
  const rel = relative(gitDisplayPath(root), gitDisplayPath(path));
  return rel !== '..' && !rel.startsWith(`..${sep}`) && !isAbsolute(rel);
}
type GitRef = { type: number; name: string };
type RefQuery = {
  contains?: string;
  sort?: string;
  pattern?: string | string[];
  count?: number;
  remote?: boolean;
};
type ChangeGroup = 'indexChanges' | 'mergeChanges' | 'workingTreeChanges';
type GitSnapshot = {
  root: string;
  HEAD: GitRef;
  refs: GitRef[];
  remotes: unknown[];
  submodules: unknown[];
  files: { path: string; previous?: string; status: string; group: ChangeGroup }[];
};
type GitChange = {
  uri: vscode.Uri;
  originalUri: vscode.Uri;
  renameUri?: vscode.Uri;
  status: number;
};
type Repository = ReturnType<typeof gitRepository>['repo'];
function gitRepository(
  root: string,
  refresh: (operation?: Record<string, unknown>) => Promise<void>,
) {
  const displayRoot = gitDisplayPath(root);
  const changed = new EventEmitter<void>(),
    committed = new EventEmitter<void>(),
    checkedOut = new EventEmitter<void>();
  const state = {
    HEAD: { name: '', type: 0 } as GitRef,
    refs: [] as GitRef[],
    remotes: [] as unknown[],
    submodules: [] as unknown[],
    indexChanges: [] as GitChange[],
    mergeChanges: [] as GitChange[],
    workingTreeChanges: [] as GitChange[],
    onDidChange: changed.event,
    worktrees: [],
    untrackedChanges: [],
  };
  let signature: string | undefined;
  const update = (raw: GitSnapshot) => {
    const next = JSON.stringify(raw);
    if (signature === next) return;
    const { HEAD, refs, remotes, submodules, files } = raw;
    const switched = signature !== undefined && state.HEAD.name !== HEAD.name;
    Object.assign(state, {
      HEAD,
      refs,
      remotes,
      submodules,
      indexChanges: [],
      mergeChanges: [],
      workingTreeChanges: [],
    });
    for (const file of files) {
      const uri = Uri.file(resolve(displayRoot, file.path));
      const originalUri = file.previous ? Uri.file(resolve(displayRoot, file.previous)) : uri;
      state[file.group].push({
        uri,
        originalUri,
        renameUri: file.previous ? uri : undefined,
        status: gitStatuses.indexOf(file.status),
      });
    }
    const notify = signature !== undefined;
    signature = next;
    if (notify) changed.fire();
    if (switched) checkedOut.fire();
  };
  const change = (action: string, paths: (string | vscode.Uri)[]) =>
    refresh({
      root,
      action,
      paths: paths.map((p) =>
        resolve(
          root,
          relative(
            displayRoot,
            resolve(displayRoot, gitDisplayPath(typeof p === 'string' ? p : p.fsPath)),
          ),
        ),
      ),
    });
  const filter = (refs: GitRef[], query: RefQuery = {}) => {
    if (query.contains || (query.sort && query.sort !== 'alphabetically'))
      throw Error('Unsupported Git ref query');
    const patterns = [query.pattern ?? ''].flat();
    return refs.filter((r) => patterns.some((p) => r.name.startsWith(p))).slice(0, query.count);
  };
  const repo = {
    rootUri: Uri.file(displayRoot),
    kind: 'repository',
    isUsingVirtualFileSystem: false,
    state,
    onDidCommit: committed.event,
    onDidCheckout: checkedOut.event,
    checkout: (branch: string) =>
      refresh({ root, action: 'checkout', branch, current: state.HEAD.name }),
    status: () => refresh(),
    add: (paths: (string | vscode.Uri)[]) => change('stage', paths),
    revert: (paths: (string | vscode.Uri)[]) => change('unstage', paths),
    async commit(message: string, options: Record<string, unknown> = {}) {
      if (Object.values(options).some(Boolean)) throw Error('Only staged commits are supported');
      await refresh({ root, action: 'commit', message });
      committed.fire();
    },
    async getRefs(query: RefQuery) {
      return filter(state.refs, query);
    },
    async getBranches(query: RefQuery = {}) {
      return filter(
        state.refs.filter((r) => r.type === 0 || (query.remote && r.type === 1)),
        query,
      );
    },
    async getBranch(name: string) {
      const ref =
        state.HEAD.name === name
          ? state.HEAD
          : state.refs.find((r) => r.type !== 2 && r.name === name);
      if (!ref) throw Error(`Unknown Git branch ${name}`);
      return ref;
    },
  };
  return { repo, update };
}

async function createGitService() {
  const base = await extensionMetadata('vscode.git-base').activate();
  const opened = new EventEmitter<Repository>(),
    closed = new EventEmitter<Repository>();
  const records = new Map<string, ReturnType<typeof gitRepository>>(),
    folders = new Set<string>();
  let queue = Promise.resolve(),
    generation = 0,
    busy = 0;
  // Serialize mutations and polling. Never publish a reply for a previous folder.
  function refresh(operation: Record<string, unknown> = {}) {
    const current = generation;
    busy++;
    const result = queue
      .then(async () => {
        if (current !== generation) throw Error('Git workspace changed');
        const snapshots = await filesystemRequest<GitSnapshot[]>({
          kind: 'nativeGit',
          folders: [...folders],
          ...operation,
        });
        if (current !== generation) return;
        for (const [root, { repo }] of records)
          if (!snapshots.some((s) => s.root === root)) {
            records.delete(root);
            closed.fire(repo);
          }
        for (const raw of snapshots) {
          const old = records.get(raw.root);
          const record = old ?? gitRepository(raw.root, refresh);
          record.update(raw);
          if (!old) {
            records.set(raw.root, record);
            opened.fire(record.repo);
          }
        }
      })
      .finally(() => busy--);
    queue = result.catch(() => {});
    return result;
  }
  const warn = (error: unknown) =>
    console.warn('Git refresh failed:', error instanceof Error ? error.message : error);
  api.workspace.onDidChangeWorkspaceFolders(() => {
    generation++;
    folders.clear();
    const folder = api.workspace.workspaceFolders?.[0]?.uri;
    for (const [root, { repo }] of records) {
      if (folder?.scheme === 'file' && gitContains(root, folder.fsPath)) continue;
      records.delete(root);
      closed.fire(repo);
    }
    refresh().catch(warn);
  });
  await refresh().catch(warn);
  setInterval(() => {
    if (!busy) refresh().catch(warn);
  }, 2500).unref();
  return {
    refresh,
    ready: () => queue,
    state: 'initialized',
    onDidChangeState: new EventEmitter<string>().event,
    git: { path: 'git' },
    onDidOpenRepository: opened.event,
    onDidCloseRepository: closed.event,
    get repositories() {
      return [...records.values()].map((r) => r.repo);
    },
    getRepository(uri: vscode.Uri) {
      if (uri?.scheme !== 'file') return null;
      return (
        this.repositories
          .filter((r) => gitContains(r.rootUri.fsPath, uri.fsPath))
          .sort((a, b) => b.rootUri.fsPath.length - a.rootUri.fsPath.length)[0] ?? null
      );
    },
    async openRepository(uri: vscode.Uri) {
      if (uri?.scheme !== 'file') return null;
      folders.add(uri.fsPath);
      await refresh();
      return this.getRepository(uri);
    },
    async getRepositoryRoot(uri: vscode.Uri) {
      return (await this.openRepository(uri))?.rootUri ?? null;
    },
    registerRemoteSourceProvider: (provider: SourceProvider) =>
      base.getAPI(1).registerRemoteSourceProvider(provider),
  };
}

const gitCommands = [
  'git.api.getRepositories',
  'git.api.getRepositoryState',
  'git.api.getRemoteSources',
  'git-base.api.getRemoteSources',
  'git.refresh',
  'git.stage',
  'git.unstage',
];
function nativeGitCommand(id: string) {
  const owner = id.startsWith('git-base.') ? 'vscode.git-base' : 'vscode.git';
  return (
    gitCommands.includes(id) &&
    !extensions.has(owner) &&
    !registered.has(id) &&
    !remoteCommands.has(id) &&
    !!gitFallback(owner)
  );
}
async function runGitCommand(id: string, args: unknown[]) {
  if (id.endsWith('.getRemoteSources')) {
    if (id === 'git.api.getRemoteSources')
      return api.commands.executeCommand('git-base.api.getRemoteSources', ...args);
    return (await extensionMetadata('vscode.git-base').activate())
      .getAPI(1)
      .pickRemoteSource(args[0]);
  }
  const git = (await extensionMetadata('vscode.git').activate()).getAPI(1);
  await git.ready();
  if (id === 'git.refresh') return git.refresh();
  if (id === 'git.api.getRepositories')
    return git.repositories.map((r: Repository) => r.rootUri.toString());
  if (id === 'git.api.getRepositoryState') {
    if (typeof args[0] !== 'string') throw TypeError('Expected a repository URI');
    const state = git.getRepository(Uri.parse(args[0]))?.state;
    if (!state) return null;
    const ref = (r: GitRef) => ({ ...r, type: ['Head', 'RemoteHead', 'Tag'][r.type] });
    const changes = (items: GitChange[]) =>
      items.map((c) => ({
        uri: c.uri.toString(),
        originalUri: c.originalUri.toString(),
        renameUri: c.renameUri?.toString(),
        status: gitStatuses[c.status],
      }));
    return {
      HEAD: ref(state.HEAD),
      refs: state.refs.map(ref),
      remotes: state.remotes,
      submodules: state.submodules,
      mergeChanges: changes(state.mergeChanges),
      indexChanges: changes(state.indexChanges),
      workingTreeChanges: changes(state.workingTreeChanges),
    };
  }
  const paths = new Map();
  for (const arg of args.flat()) {
    const uri = arg && typeof arg === 'object' && 'resourceUri' in arg ? arg.resourceUri : arg;
    if (!uri || typeof uri !== 'object' || !('fsPath' in uri) || typeof uri.fsPath !== 'string')
      throw Error('Expected a file URI');
    const repo = git.getRepository(uri);
    if (!repo) throw Error('Select a file in an open Git repository');
    if (!paths.has(repo)) paths.set(repo, []);
    paths.get(repo).push(uri.fsPath);
  }
  if (!paths.size) throw Error('Specify files to change');
  for (const [repo, files] of paths) await repo[id === 'git.stage' ? 'add' : 'revert'](files);
}

export { gitCommands, gitFallback, nativeGitCommand, runGitCommand };
