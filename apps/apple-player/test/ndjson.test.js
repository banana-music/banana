'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { LineSplitter, encodeLine } = require('../lib/ndjson');

test('splits lines across chunks and handles CRLF and blank lines', () => {
  const s = new LineSplitter({ maxBytes: 100 });
  assert.deepEqual(s.push('{"a":1}\n{"b"'), [{ line: '{"a":1}' }]);
  assert.deepEqual(s.push(':2}\r\n\n\n{"c":3}\n'), [{ line: '{"b":2}' }, { line: '{"c":3}' }]);
  assert.deepEqual(s.push(''), []);
});

test('multi-byte characters survive a chunk boundary', () => {
  const s = new LineSplitter({ maxBytes: 100 });
  const bytes = Buffer.from('{"t":"\u00e9\u4e2d"}\n');
  const cut = 8;
  assert.deepEqual(s.push(bytes.subarray(0, cut)), []);
  assert.deepEqual(s.push(bytes.subarray(cut)), [{ line: '{"t":"\u00e9\u4e2d"}' }]);
});

test('an oversized line reports overflow once and is dropped up to the newline', () => {
  const s = new LineSplitter({ maxBytes: 10 });
  const out = [...s.push('x'.repeat(8)), ...s.push('x'.repeat(8)), ...s.push('x'.repeat(50)), ...s.push('\nok\n')];
  assert.deepEqual(out, [{ overflow: true }, { line: 'ok' }]);
});

test('an unterminated flood stays bounded', () => {
  const s = new LineSplitter({ maxBytes: 1024 });
  let overflows = 0;
  for (let i = 0; i < 2000; i++) overflows += s.push(Buffer.alloc(4096, 0x61)).filter((x) => x.overflow).length;
  assert.equal(overflows, 1);
  assert.ok(s.size <= 1024);
});

test('exactly maxBytes is accepted', () => {
  const s = new LineSplitter({ maxBytes: 5 });
  assert.deepEqual(s.push('abcde\n'), [{ line: 'abcde' }]);
});

test('encodeLine appends one newline and enforces the cap', () => {
  assert.equal(encodeLine({ a: 1 }, 100), '{"a":1}\n');
  assert.equal(encodeLine({ a: 'x'.repeat(100) }, 50), null);
  assert.equal(encodeLine(undefined, 50), null);
});
