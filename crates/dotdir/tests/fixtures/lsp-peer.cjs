// Deterministic LSP peer for protocol resilience tests.
// Modes: echo (default), reorder, server-request, delay, disconnect,
// incremental, full, close, no-open-close, no-save, save-text, cancel.
'use strict';

const fs = require('node:fs');
const mode = process.argv[2] || 'echo';
const exitMarker = process.argv[3];
let buffer = Buffer.alloc(0);
let configResult = null;
let firstHover = null;
let pendingHovers = [];
let pendingReports = [];
const events = [];

function send(message) {
  const body = JSON.stringify(message);
  process.stdout.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
}
function respond(id, result) {
  send({ jsonrpc: '2.0', id, result });
}
function hover(value) {
  return { contents: { kind: 'plaintext', value } };
}
function answerHover(message) {
  respond(message.id, hover(`line-${message.params.position.line}`));
}

function onMessage(message) {
  if (message.method === '$/cancelRequest') {
    events.push({ method: message.method, params: message.params });
    return;
  }
  if (
    message.method === 'textDocument/didOpen' ||
    message.method === 'textDocument/didChange' ||
    message.method === 'textDocument/didClose' ||
    message.method === 'textDocument/didSave'
  ) {
    events.push({ method: message.method, params: message.params });
    if (mode === 'close' && message.method === 'textDocument/didClose') {
      for (const report of pendingReports.splice(0)) {
        respond(report.id, { events });
      }
    }
  }
  if (message.method === 'initialize') {
    const sync = {
      openClose: mode !== 'no-open-close',
      change: mode === 'full' ? 1 : 2
    };
    if (mode === 'no-save') sync.save = false;
    if (mode === 'save-text') sync.save = { includeText: true };
    respond(message.id, {
      capabilities: { textDocumentSync: sync, hoverProvider: true },
      serverInfo: { name: 'fake-peer' }
    });
    return;
  }
  if (message.method === 'fake/report') {
    if (mode === 'close') {
      pendingReports.push(message);
    } else {
      respond(message.id, { events });
    }
    return;
  }
  if (message.method === 'initialized') {
    if (mode === 'server-request') {
      send({
        jsonrpc: '2.0',
        id: 900,
        method: 'workspace/configuration',
        params: { items: [{ section: 'fake.section' }] }
      });
    }
    if (mode === 'disconnect') process.exit(0);
    return;
  }
  if (message.method === 'shutdown') {
    respond(message.id, null);
    return;
  }
  if (message.method === 'exit') {
    if (exitMarker) fs.writeFileSync(exitMarker, 'exit');
    process.exit(0);
  }
  if (message.method === 'textDocument/hover') {
    // The cancel mode holds replies until the client cancels them.
    if (mode === 'cancel') return;
    if (mode === 'reorder') {
      if (!firstHover) {
        firstHover = message;
      } else {
        const second = message;
        answerHover(second);
        answerHover(firstHover);
        firstHover = null;
      }
      return;
    }
    if (mode === 'delay') {
      setTimeout(() => answerHover(message), 250);
      return;
    }
    if (mode === 'server-request') {
      if (configResult === null) {
        pendingHovers.push(message);
      } else {
        respond(message.id, hover(`config-${JSON.stringify(configResult)}`));
      }
      return;
    }
    if (mode === 'stray') {
      // A response for a request this client never made must be ignored.
      respond(999999, hover('stray'));
    }
    answerHover(message);
    return;
  }
  if (message.id === 900 && message.method === undefined) {
    configResult = message.result;
    for (const pending of pendingHovers.splice(0)) {
      respond(pending.id, hover(`config-${JSON.stringify(configResult)}`));
    }
  }
}

process.stdin.on('data', chunk => {
  buffer = Buffer.concat([buffer, chunk]);
  while (true) {
    const headerEnd = buffer.indexOf('\r\n\r\n');
    if (headerEnd < 0) return;
    const header = buffer.subarray(0, headerEnd).toString('ascii');
    const match = /Content-Length:\s*(\d+)/i.exec(header);
    if (!match) {
      buffer = buffer.subarray(headerEnd + 4);
      continue;
    }
    const length = Number(match[1]);
    const start = headerEnd + 4;
    if (buffer.length < start + length) return;
    const body = buffer.subarray(start, start + length).toString('utf8');
    buffer = buffer.subarray(start + length);
    onMessage(JSON.parse(body));
  }
});
