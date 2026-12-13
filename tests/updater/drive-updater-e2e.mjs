#!/usr/bin/env node
// Drives the real Clipaste settings window over the WebView2 DevTools protocol
// and walks the update flow: 关于 → 检查更新 → 下载并安装.
//
// The local update e2e (`tests/updater/run-local-update-e2e.ps1`) starts the
// installed old build with WebView2 remote debugging enabled, then calls this
// script with the debugging port. WebView2 picks its own port, so the caller
// discovers it from the running `msedgewebview2.exe` command line.

import { chromium } from "playwright";

function arg(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  return index === -1 ? fallback : process.argv[index + 1];
}

const port = Number(arg("port"));
const expectedVersion = arg("expect-version", "0.2.0");
const currentVersion = arg("current-version", "0.1.0");
const screenshot = arg("screenshot");
const installTimeoutMs = Number(arg("install-timeout-ms", "180000"));
const expectSignatureError = process.argv.includes("--expect-signature-error");
const readOnly = process.argv.includes("--read-only");

if (!port) {
  console.error("usage: drive-updater-e2e.mjs --port <cdp-port> [--expect-version 0.2.0]");
  process.exit(2);
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const stamp = () => new Date().toISOString();

const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
const pages = browser.contexts().flatMap((context) => context.pages());

let settingsPage;
for (const page of pages) {
  const search = await page.evaluate(() => location.search).catch(() => "");
  if (search.includes("window=settings")) settingsPage = page;
}
if (!settingsPage) {
  console.error("settings window target not found over CDP");
  // Do not call browser.close(): over CDP it closes WebView2 itself, which
  // takes the Clipaste windows down with it.
  process.exit(1);
}

await settingsPage.waitForSelector(".settings-nav-item", { timeout: 20000 });
await settingsPage.locator(".settings-nav-item", { hasText: "关于" }).click();
await settingsPage.waitForSelector(".about-hero", { timeout: 10000 });

const heroText = (await settingsPage.locator(".about-hero .row-sub").innerText()).trim();
if (!heroText.includes(`v${currentVersion}`)) {
  console.error(`expected the running build to be v${currentVersion}, got: ${heroText}`);
  process.exit(1);
}

if (readOnly) {
  console.log(`[e2e] ${stamp()} restarted app shows: ${heroText}`);
  console.log(JSON.stringify({ heroText, expectedVersion }, null, 2));
  process.exit(heroText.includes(`v${expectedVersion}`) ? 0 : 1);
}

const updateSection = settingsPage.locator(".section-block", { hasText: "更新" }).first();

// The app checks silently 7 seconds after launch. Give it time and record
// whether the settings page picked that check up (it shows a timestamp instead
// of "尚未检查"). A failure here is not fatal for the manual flow below.
await settingsPage
  .waitForFunction(() => !document.body.innerText.includes("尚未检查"), undefined, {
    timeout: 25000,
  })
  .catch(() => {});
const startupCheckObserved = !(await settingsPage.locator("body").innerText()).includes(
  "尚未检查"
);
console.log(`[e2e] startup silent check observed: ${startupCheckObserved}`);
const sectionBefore = (await updateSection.innerText()).trim();
console.log(`[e2e] current version row: ${heroText}`);

// 1. Manual check.
await updateSection.getByRole("button", { name: "检查更新" }).click();
await settingsPage.waitForFunction(
  (version) => document.body.innerText.includes(`发现新版本 v${version}`),
  expectedVersion,
  { timeout: 40000 }
);
const sectionAfterCheck = (await updateSection.innerText()).trim();
console.log("[e2e] check found the new version");
if (screenshot) await settingsPage.screenshot({ path: `${screenshot}-available.png` });

// 2a. Negative case: a tampered .sig must be rejected with a readable Chinese
// error and the app must keep running (no installer, no crash).
if (expectSignatureError) {
  console.log(`[e2e] ${stamp()} clicking 下载并安装 (tampered signature)`);
  await updateSection.getByRole("button", { name: "下载并安装" }).click();
  await settingsPage.waitForFunction(
    () => document.body.innerText.includes("签名校验失败"),
    undefined,
    { timeout: 120000 }
  );
  const banner = (await settingsPage.locator(".settings-status-banner.error").first().innerText()).trim();
  console.log(`[e2e] ${stamp()} rejection banner: ${banner}`);
  if (screenshot) await settingsPage.screenshot({ path: `${screenshot}-signature-error.png` });
  console.log(
    JSON.stringify(
      {
        signatureRejected: banner.includes("签名校验失败"),
        banner,
        appStillRunning: browser.isConnected(),
      },
      null,
      2
    )
  );
  process.exit(banner.includes("签名校验失败") ? 0 : 1);
}

// 2b. Happy path: download + install. The Windows updater exits the app after
// launching the NSIS installer, so this browser connection is expected to drop.
let disconnected = false;
browser.on("disconnected", () => {
  disconnected = true;
});
console.log(`[e2e] ${stamp()} clicking 下载并安装`);
await updateSection.getByRole("button", { name: "下载并安装" }).click();
if (screenshot) await settingsPage.screenshot({ path: `${screenshot}-installing.png` }).catch(() => {});

const deadline = Date.now() + installTimeoutMs;
while (!disconnected && Date.now() < deadline) {
  await sleep(500);
}

console.log(`[e2e] ${stamp()} app/CDP disconnected (installer launched)`);
console.log(
  JSON.stringify(
    {
      currentVersion,
      expectedVersion,
      startupCheckObserved,
      heroText,
      sectionBefore,
      sectionAfterCheck,
      appExitedAfterInstall: disconnected,
    },
    null,
    2
  )
);

// Same reason as above: leave the CDP connection to die with this process
// instead of closing the app's WebView2.
process.exit(disconnected ? 0 : 1);
