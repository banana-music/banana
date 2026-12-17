'use strict';
// Newline-delimited JSON framing with a hard line cap, so one huge or unterminated line cannot grow memory.

class LineSplitter {
  constructor({ maxBytes }) {
    this.maxBytes = maxBytes;
    this.chunks = [];
    this.size = 0;
    this.skipping = false;
  }

  /** Feed bytes (Buffer or string). Returns a list of { line } or { overflow: true } items, in order. */
  push(data) {
    const buf = Buffer.isBuffer(data) ? data : Buffer.from(String(data), 'utf8');
    const out = [];
    let start = 0;
    while (start < buf.length) {
      const nl = buf.indexOf(0x0a, start);
      const end = nl === -1 ? buf.length : nl;
      const piece = buf.subarray(start, end);
      if (this.skipping) {
        // Dropping the rest of an oversized line.
      } else if (this.size + piece.length > this.maxBytes) {
        this.skipping = true;
        this.chunks = [];
        this.size = 0;
        out.push({ overflow: true });
      } else if (piece.length > 0) {
        this.chunks.push(piece);
        this.size += piece.length;
      }
      if (nl === -1) break;
      if (!this.skipping && this.size > 0) {
        const line = Buffer.concat(this.chunks).toString('utf8').replace(/\r$/, '');
        if (line.length > 0) out.push({ line });
      }
      this.chunks = [];
      this.size = 0;
      this.skipping = false;
      start = nl + 1;
    }
    return out;
  }
}

function encodeLine(obj, maxBytes) {
  const text = JSON.stringify(obj);
  if (typeof text !== 'string') return null;
  if (Buffer.byteLength(text, 'utf8') > maxBytes) return null;
  return text + '\n';
}

module.exports = { LineSplitter, encodeLine };
