#!/usr/bin/env node
// Builds the Tauri updater manifest (`latest.json`) from a signed Windows
// installer. Used by the tag-push path in `.github/workflows/build.yml` and can
// be dry-run locally:
//
//   node scripts/generate-latest-json.mjs \
//     --bundle src-tauri/target/release/bundle/nsis/Clipaste_0.2.0_x64-setup.exe \
//     --signature src-tauri/target/release/bundle/nsis/Clipaste_0.2.0_x64-setup.exe.sig \
//     --repo Shu0T1an/clipaste-desktop \
//     --out latest.json
//
// `--version` defaults to the version in `src-tauri/tauri.conf.json`, `--tag`
// defaults to `v<version>`, and `--now` (ISO-8601) pins the publish date so a
// dry run is reproducible. `--download-url` replaces the GitHub release URL,
// which is what the local updater e2e uses to point at 127.0.0.1.

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (!token.startsWith("--")) throw new Error(`unexpected argument: ${token}`);
    const key = token.slice(2);
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`--${key} needs a value`);
    }
    args[key] = value;
    i += 1;
  }
  return args;
}

function fail(message) {
  console.error(`::error::${message}`);
  process.exit(1);
}

const args = parseArgs(process.argv.slice(2));
const configPath = resolve(args.config ?? join(repoRoot, "src-tauri/tauri.conf.json"));
const config = JSON.parse(readFileSync(configPath, "utf8"));

const version = (args.version ?? config.version ?? "").trim().replace(/^v/, "");
if (!version) fail(`cannot read the version from ${configPath}`);

const tag = args.tag ?? `v${version}`;
if (tag !== `v${version}`) {
  fail(`tag ${tag} does not match the application version v${version}`);
}

const repo = args.repo ?? process.env.GITHUB_REPOSITORY;
if (!repo || !/^[^/]+\/[^/]+$/.test(repo)) {
  fail("--repo (or GITHUB_REPOSITORY) must look like owner/name");
}

const bundle = args.bundle;
const signaturePath = args.signature;
if (!bundle) fail("--bundle is required");
if (!signaturePath) fail("--signature is required");

let signature;
try {
  signature = readFileSync(resolve(signaturePath), "utf8").trim();
} catch (error) {
  fail(`cannot read the signature file ${signaturePath}: ${error.message}`);
}
if (!signature) fail(`the signature file ${signaturePath} is empty`);

const bundleName = basename(bundle);
if (/\.(msi)$/i.test(bundleName)) {
  // NSIS is the updater format on Windows; an MSI cannot be installed silently
  // by the in-app updater without an msiexec prompt.
  fail(`expected an NSIS installer (*-setup.exe), got ${bundleName}`);
}

let notes = "";
if (args["notes-file"]) {
  notes = readFileSync(resolve(args["notes-file"]), "utf8").trim();
}
if (notes.length > 8000) notes = `${notes.slice(0, 8000)}\n…`;

const pubDate = args.now ? new Date(args.now) : new Date();
if (Number.isNaN(pubDate.getTime())) fail(`--now is not a valid date: ${args.now}`);

const manifest = {
  version,
  ...(notes ? { notes } : {}),
  pub_date: pubDate.toISOString().replace(/\.\d{3}Z$/, "Z"),
  platforms: {
    "windows-x86_64": {
      signature,
      url:
        args["download-url"] ??
        `https://github.com/${repo}/releases/download/${tag}/${bundleName}`,
    },
  },
};

const outPath = resolve(args.out ?? join(repoRoot, "latest.json"));
writeFileSync(outPath, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
console.log(`wrote ${outPath}`);
console.log(JSON.stringify(manifest, null, 2));
