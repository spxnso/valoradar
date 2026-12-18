// Bumps the app version in the three places Tauri reads it:
//   src-tauri/tauri.conf.json  - the source of truth (Tauri's schema docs
//                                recommend managing versioning in the config;
//                                Cargo.toml is only the fallback)
//   src-tauri/Cargo.toml       - the [package] version (must stay in sync)
//   src-tauri/Cargo.lock       - the valoradar [[package]] entry
//
// Usage: node scripts/bump-version.mjs 0.2.0
// Then:  git add -A && git commit -m "Bump version to 0.2.0"
//        git tag v0.2.0 && git push origin main v0.2.0
// Pushing the tag triggers .github/workflows/release.yml, which verifies the
// tag matches the config version and publishes the NSIS installer to a
// GitHub Release.

import { readFileSync, writeFileSync } from "node:fs";

const next = process.argv[2];
if (!next || !/^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$/.test(next)) {
  console.error("usage: node scripts/bump-version.mjs <semver>");
  process.exit(1);
}

const edit = (path, transform) => {
  const before = readFileSync(path, "utf8");
  const after = transform(before);
  if (after === before) {
    console.error(
      `no change made in ${path} (already at ${next}, or the pattern missed)`,
    );
    process.exit(1);
  }
  writeFileSync(path, after);
  console.log(`${path} -> ${next}`);
};

// tauri.conf.json: the top-level "version" field (source of truth).
edit("src-tauri/tauri.conf.json", (text) =>
  text.replace(/("version"\s*:\s*")[^"]+(")/, `$1${next}$2`),
);

// Cargo.toml: the version line inside [package].
edit("src-tauri/Cargo.toml", (text) =>
  text.replace(/(^\[package\][\s\S]*?^version\s*=\s*")[^"]+(")/m, `$1${next}$2`),
);

// Cargo.lock: the valoradar [[package]] entry (CRLF-tolerant).
edit("src-tauri/Cargo.lock", (text) =>
  text.replace(/(name = "valoradar"\r?\nversion = ")[^"]+(")/, `$1${next}$2`),
);

console.log(`\nNext: review, commit, then tag and push:\n  git tag v${next} && git push origin v${next}`);
