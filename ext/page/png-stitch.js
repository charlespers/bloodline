// Pure-JS streaming PNG encoder for tall full-page screenshots (30,000+ px).
// Avoids Chromium's 32,767 px OffscreenCanvas / Skia limit and keeps peak RAM tiny
// by compressing RGBA scanlines incrementally via native CompressionStream('deflate').

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(parts) {
  let c = 0xffffffff;
  for (const buf of parts) {
    for (let i = 0; i < buf.length; i++) {
      c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
    }
  }
  return (c ^ 0xffffffff) >>> 0;
}

function u32be(n) {
  const b = new Uint8Array(4);
  b[0] = (n >>> 24) & 0xff;
  b[1] = (n >>> 16) & 0xff;
  b[2] = (n >>> 8) & 0xff;
  b[3] = n & 0xff;
  return b;
}

function makeChunk(typeStr, dataParts) {
  const type = new Uint8Array(4);
  for (let i = 0; i < 4; i++) type[i] = typeStr.charCodeAt(i);
  const len = dataParts.reduce((n, p) => n + p.length, 0);
  const out = new Uint8Array(12 + len);
  out.set(u32be(len), 0);
  out.set(type, 4);
  let off = 8;
  for (const p of dataParts) {
    out.set(p, off);
    off += p.length;
  }
  const crc = crc32([type, ...dataParts]);
  out.set(u32be(crc), 8 + len);
  return out;
}

const PNG_SIG = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);

export class StreamingPng {
  constructor(width, height) {
    this.width = width;
    this.height = height;
    this.rowsWritten = 0;
    this.cs = new CompressionStream('deflate');
    this.writer = this.cs.writable.getWriter();
    this.compressedChunks = [];
    this.readerDone = (async () => {
      const reader = this.cs.readable.getReader();
      while (true) {
        const { value, done } = await reader.read();
        if (done) break;
        this.compressedChunks.push(value);
      }
    })();
  }

  // Append RGBA pixel buffer of `rows` scanlines, each `this.width * 4` bytes wide.
  async appendRgba(rgba, rows) {
    const stride = this.width * 4;
    const clampedRows = Math.min(rows, this.height - this.rowsWritten);
    if (clampedRows <= 0) return;
    // Pack into one filtered block (filter type 0 = None per scanline)
    const block = new Uint8Array(clampedRows * (stride + 1));
    for (let y = 0; y < clampedRows; y++) {
      const dst = y * (stride + 1);
      block[dst] = 0;
      block.set(rgba.subarray(y * stride, (y + 1) * stride), dst + 1);
    }
    this.rowsWritten += clampedRows;
    await this.writer.write(block);
  }

  async finish() {
    await this.writer.close();
    await this.readerDone;

    const actualHeight = this.rowsWritten;
    const ihdr = new Uint8Array(13);
    ihdr.set(u32be(this.width), 0);
    ihdr.set(u32be(actualHeight), 4);
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    ihdr[10] = 0; // deflate
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // non-interlaced

    const ihdrChunk = makeChunk('IHDR', [ihdr]);
    const idatChunk = makeChunk('IDAT', this.compressedChunks);
    const iendChunk = makeChunk('IEND', []);

    const out = new Uint8Array(PNG_SIG.length + ihdrChunk.length + idatChunk.length + iendChunk.length);
    let off = 0;
    for (const part of [PNG_SIG, ihdrChunk, idatChunk, iendChunk]) {
      out.set(part, off);
      off += part.length;
    }
    return { bytes: out, width: this.width, height: actualHeight };
  }
}
