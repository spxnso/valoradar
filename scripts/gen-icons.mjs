import { deflateSync } from "node:zlib";
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";

// Draws the app icon set without external dependencies: a chamfered navy panel
// (the 13.06 client's one cut corner) holding three ascending bars with 45°
// sheared tops, over an ink rule. Same geometry as the overlay's own frame, so
// the icon is the product's mark rather than clip art.

const PANEL = [0x0c, 0x14, 0x20];
const INK = [0xec, 0xe8, 0xe1];
const RED = [0xff, 0x46, 0x55];

const PAD = 20 / 1024; // panel inset from the canvas edge
const CUT = 128 / 1024; // 45° chamfer on the top-left corner
const STROKE = 6 / 1024; // hairline rim
const INK_RIM = 40 / 255;

const BASE_Y = 712 / 1024;
const SLOPE = 76 / 1024; // shear of each bar's top edge
const BAR_W = 128 / 1024;
const GAP = 52 / 1024;
const BAR_X = 236 / 1024;
const BAR_H = [232 / 1024, 344 / 1024, 456 / 1024];

const RULE_Y = 756 / 1024;
const RULE_T = 12 / 1024;
const RULE_X1 = 236 / 1024;
const RULE_X2 = 788 / 1024;
const RULE_ALPHA = 150 / 255;

// The panel is the canvas with its top-left corner cut off at 45°, i.e. every
// point on or below the diagonal x + y >= 2 * PAD + CUT. `inset` walks the whole
// outline inwards, diagonal included, so the rim keeps an even width.
function insidePanel(x, y, inset) {
  const lo = PAD + inset;
  const hi = 1 - PAD - inset;
  if (x < lo || x > hi || y < lo || y > hi) return false;
  return x + y >= 2 * PAD + CUT + inset * Math.SQRT2;
}

function inPolygon(x, y, points) {
  let inside = false;
  for (let i = 0, j = points.length - 1; i < points.length; j = i++) {
    const [xi, yi] = points[i];
    const [xj, yj] = points[j];
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) {
      inside = !inside;
    }
  }
  return inside;
}

const BARS = BAR_H.map((h, i) => {
  const x = BAR_X + i * (BAR_W + GAP);
  const top = BASE_Y - h;
  return [
    [x, top + SLOPE],
    [x + BAR_W, top],
    [x + BAR_W, BASE_Y],
    [x, BASE_Y],
  ];
});

function mix(base, over, alpha) {
  return [
    base[0] + (over[0] - base[0]) * alpha,
    base[1] + (over[1] - base[1]) * alpha,
    base[2] + (over[2] - base[2]) * alpha,
  ];
}

function sample(x, y) {
  if (!insidePanel(x, y, 0)) return null;
  let color = PANEL;
  if (!insidePanel(x, y, STROKE)) color = mix(color, INK, INK_RIM);
  for (const bar of BARS) {
    if (inPolygon(x, y, bar)) {
      color = RED;
      break;
    }
  }
  if (
    x >= RULE_X1 &&
    x <= RULE_X2 &&
    Math.abs(y - RULE_Y) <= RULE_T / 2 &&
    color[0] !== RED[0]
  ) {
    color = mix(color, INK, RULE_ALPHA);
  }
  return color;
}

function render(size) {
  const ss = 4;
  const out = Buffer.alloc(size * size * 4);
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let sy = 0; sy < ss; sy++) {
        for (let sx = 0; sx < ss; sx++) {
          const x = (px + (sx + 0.5) / ss) / size;
          const y = (py + (sy + 0.5) / ss) / size;
          const c = sample(x, y);
          if (!c) continue;
          r += c[0];
          g += c[1];
          b += c[2];
          a += 1;
        }
      }
      if (a === 0) continue;
      const i = (py * size + px) * 4;
      out[i] = Math.round(r / a);
      out[i + 1] = Math.round(g / a);
      out[i + 2] = Math.round(b / a);
      out[i + 3] = Math.round((a / (ss * ss)) * 255);
    }
  }
  return out;
}

const CRC_TABLE = (() => {
  const table = new Int32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (const byte of buf) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

function png(size) {
  const rgba = render(size);
  const raw = Buffer.alloc(size * (size * 4 + 1));
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0;
    rgba.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

function ico(sizes) {
  const images = sizes.map((s) => png(s));
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(images.length, 4);
  const entries = [];
  let offset = 6 + 16 * images.length;
  images.forEach((data, i) => {
    const entry = Buffer.alloc(16);
    const dim = sizes[i] >= 256 ? 0 : sizes[i];
    entry[0] = dim;
    entry[1] = dim;
    entry[2] = 0;
    entry[3] = 0;
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(data.length, 8);
    entry.writeUInt32LE(offset, 12);
    offset += data.length;
    entries.push(entry);
  });
  return Buffer.concat([header, ...entries, ...images]);
}

const outDir = join(process.cwd(), "src-tauri", "icons");
mkdirSync(outDir, { recursive: true });
const write = (name, buf) => {
  const path = join(outDir, name);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, buf);
  console.log(`${name}: ${buf.length} bytes`);
};

write("32x32.png", png(32));
write("128x128.png", png(128));
write("128x128@2x.png", png(256));
write("icon.png", png(512));
write("icon.ico", ico([16, 24, 32, 48, 64, 128, 256]));
