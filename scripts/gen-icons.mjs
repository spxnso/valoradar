import { deflateSync } from "node:zlib";
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";

// Generates the app icon set without external dependencies: a dark rounded
// square with a red chevron and radar arcs, drawn with 4x supersampling.

const BG_TOP = [15, 25, 35];
const BG_BOTTOM = [27, 39, 51];
const RED = [255, 70, 85];
const CYAN = [86, 214, 214];

function mix(a, b, t) {
  return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
}

function inRoundedRect(x, y, inset, radius) {
  const min = inset;
  const max = 1 - inset;
  if (x < min || x > max || y < min || y > max) return false;
  const cx = Math.min(Math.max(x, min + radius), max - radius);
  const cy = Math.min(Math.max(y, min + radius), max - radius);
  const dx = x - cx;
  const dy = y - cy;
  return dx * dx + dy * dy <= radius * radius;
}

function chevronSdf(x, y) {
  // Two mirrored strokes forming a "V", thick, apex near the bottom centre.
  const apexX = 0.5;
  const apexY = 0.72;
  const topY = 0.28;
  const halfWidth = 0.22;
  const thickness = 0.105;
  const slope = halfWidth / (apexY - topY);
  // Distance to either branch of the V, perpendicular to the stroke.
  const axis = Math.abs(x - apexX);
  const dist = Math.abs(axis - slope * (apexY - y)) / Math.hypot(1, slope);
  const visible = y >= topY && y <= apexY && axis <= halfWidth + thickness;
  return visible ? dist - thickness / 2 : 9;
}

function ring(x, y, radius, thickness) {
  const d = Math.hypot(x - 0.5, y - 0.5);
  return Math.abs(d - radius) - thickness / 2;
}

function sample(x, y) {
  if (!inRoundedRect(x, y, 0.02, 0.22)) return null;
  const t = (y - 0.02) / 0.96;
  let color = mix(BG_TOP, BG_BOTTOM, Math.min(1, Math.max(0, t)));

  const rings = [
    [0.30, 0.014, 0.35],
    [0.38, 0.012, 0.55],
  ];
  for (const [r, th, alpha] of rings) {
    if (ring(x, y, r, th) <= 0) {
      const arc = Math.atan2(y - 0.5, x - 0.5);
      if (arc > -0.9 && arc < -0.1) color = mix(color, CYAN, alpha);
    }
  }
  if (chevronSdf(x, y) <= 0) color = RED;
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
      const i = (py * size + px) * 4;
      if (a === 0) continue;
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
