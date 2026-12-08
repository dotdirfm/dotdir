import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const source = ['extension_status', 'extension_window']
  .map(name => readFileSync(new URL('../../../extensions/embedded/vscode-adapter/' + name + '.mjs', import.meta.url), 'utf8')).join('\n');

test('both hosts distinguish Markdown status tooltips from literal text', async () => {
  for (const language of [false, true]) {
    const events = [];
    const create = Function(
      'extensions', 'languageSession', 'send', 'commandLog', 'EventEmitter',
      source + '\nreturn createStatusBarItem;',
    )(
      new Map(),
      language ? { send: ({ params }) => events.push(params.event) } : null,
      ({ event }) => events.push(event.event),
      { getStore: () => 'fixture' },
      class {},
    );
    const item = create('fixture.status');
    const text = 'Extension v1\n\n---\n\n**Disabled**';
    item.text = 'fixture';
    // Oxc assigns the MarkdownString before filling in its value.
    item.tooltip = { value: '' };
    item.tooltip.value = text;
    item.show();
    await Promise.resolve();
    assert.equal(events.at(-1).value.markdown, true);
    assert.equal(events.at(-1).value.tooltip, text);
    item.tooltip = text;
    await Promise.resolve();
    assert.equal(events.at(-1).value.markdown, false);
    assert.equal(events.at(-1).value.tooltip, text);
    item.dispose();
  }
});

test('tooltip links honor command trust, arguments, item lifetime and ordinary status clicks', async () => {
  const events = [], calls = [];
  const { create, receive } = Function(
    'extensions',
    'languageSession', 'send', 'commandLog', 'EventEmitter', 'api',
    source + '\nreturn {create:createStatusBarItem,receive:receiveWindow};',
  )(new Map(), null, ({event}) => events.push(event.event), {getStore: () => 'fixture', run: (_, f) => f()},
    class {}, {commands:{executeCommand: (...args) => calls.push(args)}});
  const item = create('fixture.status');
  item.text = '$(source-control)';
  item.command = 'fixture.main';
  item.tooltip = {value:'[$(terminal) Open](command:fixture.open)', supportThemeIcons:true};
  item.show();
  await Promise.resolve();
  const click = (link, revision = events.at(-1).value?.revision) =>
    receive({kind:'statusClick', handle:events[0].handle, link, revision});
  click('command:fixture.open');
  item.tooltip = {...item.tooltip, isTrusted:{enabledCommands:['fixture.open']}};
  await Promise.resolve();
  assert.equal(events.at(-1).value.icons, true);
  assert.deepEqual(events.at(-1).value.commands, ['fixture.open']);
  click('command:fixture.open', events[0].value.revision);
  click('command:fixture.other');
  click('command:fixture.open?%5B42%5D');
  click(null);
  item.dispose();
  click('command:fixture.open');
  assert.deepEqual(calls, [['fixture.open',42], ['fixture.main']]);
});
