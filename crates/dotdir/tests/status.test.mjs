import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const source = readFileSync(new URL('../src/extension_window.mjs', import.meta.url), 'utf8');

test('both hosts distinguish Markdown status tooltips from literal text', async () => {
  for (const language of [false, true]) {
    const events = [];
    const create = Function(
      'languageSession', 'send', 'commandLog', 'EventEmitter',
      source + '\nreturn createStatusBarItem;',
    )(
      language ? { send: ({ params }) => events.push(params) } : null,
      ({ event }) => events.push(event),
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
