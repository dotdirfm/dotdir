import { isDeepStrictEqual } from 'node:util';

import type * as vscode from 'vscode';
type Settings = Record<string, unknown>;
type Target = vscode.ConfigurationTarget | boolean | null | undefined;
type Update = (key: string, value: unknown, target: Target, language?: string) => Promise<void>;
function isRecord(value: unknown): value is Settings {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}
function changedWorkspaceSettings(
  previous: Settings = {},
  next: Settings = {},
  emitter: { fire(event: vscode.ConfigurationChangeEvent): void },
  defaults: Settings = {},
  overrides: Settings = {},
  restricted: string[] = [],
  workspace?: Settings,
) {
  const changes: { key: string; languages?: string[] }[] = [];
  function compare(old: Settings, current: Settings, languages?: string[]) {
    for (const key of new Set([...Object.keys(old), ...Object.keys(current)])) {
      if (isDeepStrictEqual(old[key], current[key])) continue;
      if (!languages && key.startsWith('[') && key.endsWith(']')) {
        compare(
          isRecord(old[key]) ? old[key] : {},
          isRecord(current[key]) ? current[key] : {},
          key.slice(1, -1).split(']['),
        );
      } else {
        const effective = (layer: Settings, lang?: string) =>
          getConfiguration(
            key,
            defaults,
            workspace === undefined ? overrides : layer,
            workspace ?? layer,
            lang,
            undefined,
            restricted,
          ).get('');
        if (
          (languages ?? [undefined]).some(
            (lang) => !isDeepStrictEqual(effective(previous, lang), effective(next, lang)),
          )
        ) {
          changes.push({ key, languages });
        }
      }
    }
  }
  compare(previous, next);
  if (!changes.length) return false;
  emitter.fire({
    affectsConfiguration(section: string, scope?: vscode.ConfigurationScope) {
      return changes.some(
        ({ key, languages }) =>
          (!scope ||
            !('languageId' in scope) ||
            !scope.languageId ||
            !languages ||
            languages.includes(scope.languageId)) &&
          (section === key || key.startsWith(section + '.') || section.startsWith(key + '.')),
      );
    },
  });
  return true;
}

function configurationUpdate(key: string, value: unknown, target: Target, language?: string) {
  if (![undefined, null, false, true, 1, 2, 3].includes(target)) {
    throw new Error('Invalid configuration target');
  }
  return {
    global: target === true || target === 1,
    update: { key, value, remove: value === undefined, language },
  };
}

function getConfiguration(
  section: string | undefined,
  defaults: Settings = {},
  overrides: Settings = {},
  workspace: Settings = {},
  language: string | undefined,
  update: Update | undefined,
  restricted: string[] = [],
): vscode.WorkspaceConfiguration {
  // Keep the user and default layers intact, including their language-specific values.
  if (restricted.length) {
    const allowed = (entries: Settings, prefix: string): Settings => {
      const result = [];
      for (const [key, value] of Object.entries(entries)) {
        const name = prefix + key;
        if (!prefix && key.startsWith('[') && key.endsWith(']') && isRecord(value)) {
          result.push([key, allowed(value, '')]);
        } else if (!restricted.some((id) => name === id || name.startsWith(id + '.'))) {
          if (!restricted.some((id) => id.startsWith(name + '.'))) result.push([key, value]);
          else if (isRecord(value)) result.push([key, allowed(value, name + '.')]);
        }
      }
      return Object.fromEntries(result);
    };
    workspace = allowed(workspace, '');
  }
  function merge(prior: Settings, next: Settings): Settings;
  function merge(prior: unknown, next: unknown): unknown;
  function merge(prior: unknown, next: unknown): unknown {
    if (!isRecord(prior) || !isRecord(next)) return structuredClone(next);
    const merged = { ...prior };
    for (const [key, value] of Object.entries(next)) {
      Object.defineProperty(merged, key, {
        value: merge(Object.hasOwn(merged, key) ? merged[key] : undefined, value),
        enumerable: true,
        configurable: true,
        writable: true,
      });
    }
    return merged;
  }
  const languageValues = (layer: Settings) => {
    if (!language) return {};
    const single = '[' + language + ']';
    let result: Settings = {};
    for (const [key, block] of Object.entries(layer)) {
      if (
        key !== single &&
        key.startsWith('[') &&
        key.endsWith(']') &&
        key.slice(1, -1).split('][').includes(language) &&
        isRecord(block)
      ) {
        result = merge(result, block);
      }
    }
    return isRecord(layer[single]) ? merge(result, layer[single]) : result;
  };

  const values: Settings = Object.create(null);
  const layers = [defaults, overrides, workspace];
  const scoped = layers.map(languageValues);
  for (const layer of [...layers, ...scoped]) {
    for (const [key, value] of Object.entries(layer)) {
      if (
        section &&
        key !== section &&
        !key.startsWith(section + '.') &&
        !section.startsWith(key + '.')
      )
        continue;
      values[key] = merge(values[key], value);
    }
  }

  function valueFor(key: string) {
    if (Object.hasOwn(values, key)) return values[key];
    // A dotted query can name a member of an object-valued setting.
    for (let dot = key.lastIndexOf('.'); dot > 0; dot = key.lastIndexOf('.', dot - 1)) {
      const ancestor = key.slice(0, dot);
      if (!Object.hasOwn(values, ancestor)) continue;
      let value = values[ancestor];
      for (const part of key.slice(dot + 1).split('.')) {
        if (!isRecord(value) || !Object.hasOwn(value, part)) return undefined;
        value = value[part];
      }
      return value;
    }
    const prefix = key ? key + '.' : '';
    const result: Settings = {};
    for (const [name, value] of Object.entries(values)) {
      if (!name.startsWith(prefix)) continue;
      const parts = name.slice(prefix.length).split('.');
      if (parts.some((part) => ['__proto__', 'constructor', 'prototype'].includes(part))) continue;
      const last = parts.pop();
      let object = result;
      for (const part of parts) {
        const nested = object[part];
        object = Object.hasOwn(object, part) && isRecord(nested) ? nested : (object[part] = {});
      }
      object[last!] = structuredClone(value);
    }
    return Object.keys(result).length ? result : undefined;
  }

  const keyFor = (key: string) => [section, key].filter(Boolean).join('.');
  const result = Object.assign(Object.create(null), valueFor(section ?? ''));
  Object.defineProperties(result, {
    get: {
      value: (key: string, fallback: unknown) => {
        const value = valueFor(keyFor(key));
        return value === undefined ? fallback : value;
      },
    },
    has: { value: (key: string) => valueFor(keyFor(key)) !== undefined },
    inspect: {
      value: (key: string) => {
        const name = keyFor(key);
        if (!Object.hasOwn(values, name)) return undefined;
        const [
          defaultValue,
          globalValue,
          workspaceValue,
          defaultLanguageValue,
          globalLanguageValue,
          workspaceLanguageValue,
        ] = [...layers, ...scoped].map((layer) =>
          Object.hasOwn(layer, name) ? structuredClone(layer[name]) : undefined,
        );
        return {
          key: name,
          defaultValue,
          globalValue,
          workspaceValue,
          defaultLanguageValue,
          globalLanguageValue,
          workspaceLanguageValue,
        };
      },
    },
    update: {
      value: (key: string, value: unknown, target?: Target, overrideInLanguage?: boolean) =>
        update
          ? update(keyFor(key), value, target, overrideInLanguage ? language : undefined)
          : Promise.reject(new Error('Configuration is read-only')),
    },
  });
  return result;
}

export { changedWorkspaceSettings, configurationUpdate, getConfiguration, isDeepStrictEqual };
