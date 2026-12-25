// End-to-end test of the map UI: indexes the TypeScript fixture, starts `atlas serve` on port 47123,
// and drives the real page in the installed Google Chrome through playwright-core (no browser is
// downloaded). Checks every plate, keyboard search, error recovery, labelled controls and the colour
// contrast of the palette. Run from ui/: `npm run e2e` (after `npm run build` and a cargo build).
//
// ATLAS_BIN=<path>       test that binary instead of target/release or target/debug.
// ATLAS_E2E_UI=embedded  serve the UI built into the binary (a release check) instead of ui/dist;
//                        the test then also checks that the binary embeds the bundle in ui/dist.

import { chromium } from "playwright-core";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const PORT = Number(process.env.ATLAS_E2E_PORT ?? 47123);
const BASE = `http://127.0.0.1:${PORT}`;
const exe = process.platform === "win32" ? "atlas.exe" : "atlas";
const bin = [process.env.ATLAS_BIN, path.join(root, "target/release", exe), path.join(root, "target/debug", exe)].find((p) => p && fs.existsSync(p));
const chrome = [process.env.CHROME_PATH, "C:/Program Files/Google/Chrome/Application/chrome.exe", "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe", "/usr/bin/google-chrome", "/usr/bin/chromium"].find(
  (p) => p && fs.existsSync(p),
);

let passed = 0;
let failed = 0;
const results = [];
function check(name, ok, detail = "") {
  if (ok) passed++;
  else failed++;
  results.push(`${ok ? "ok  " : "FAIL"} ${name}${detail ? `: ${detail}` : ""}`);
  console.log(results[results.length - 1]);
}

if (!bin) {
  console.error("atlas binary not found: run `cargo build --release` first (or set ATLAS_BIN)");
  process.exit(1);
}
if (!chrome) {
  console.error("Google Chrome not found: set CHROME_PATH");
  process.exit(1);
}
const embeddedUi = process.env.ATLAS_E2E_UI === "embedded";
const distIndex = path.join(root, "ui/dist/index.html");
if (!embeddedUi && !fs.existsSync(distIndex)) {
  console.error("ui/dist is missing: run `npm run build` in ui/ first");
  process.exit(1);
}
const version = spawnSync(bin, ["--version"], { encoding: "utf8" }).stdout?.trim();
console.log(`binary: ${bin} (${version || "no --version output"}); UI: ${embeddedUi ? "embedded in the binary" : "ui/dist"}`);

// ---- contrast of the palette (WCAG 2.x relative luminance) ----------------------------------------
const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255);
const lum = (rgb) => {
  const [r, g, b] = rgb.map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [x, y] = [lum(hex(a)), lum(hex(b))].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
// The colours are read from the :root block of the stylesheet, so the check follows any change to
// the palette (it used to compare copies of the hex values).
const rootBlock = fs.readFileSync(path.join(root, "ui/src/style.css"), "utf8").match(/:root\s*\{([^}]*)\}/)?.[1] ?? "";
const cssColor = (name) => rootBlock.match(new RegExp(`(?:^|[;\\s])${name}\\s*:\\s*(#[0-9a-fA-F]{6})\\s*;`))?.[1];
const PAPER = ["--paper", "--paper-2", "--paper-3"].map((v) => [v, cssColor(v)]);
for (const [name, label, min] of [
  ["--ink", "ink", 4.5],
  ["--ink-2", "ink-2 (secondary text)", 4.5],
  ["--ink-3", "ink-3 (faint text)", 4.5],
  ["--oxide", "oxide (cycles, hotspots)", 4.5],
]) {
  const color = cssColor(name);
  const missing = [[name, color], ...PAPER].filter(([, c]) => !c).map(([v]) => v);
  if (missing.length) {
    check(`contrast of ${label} on every paper tone >= ${min}:1`, false, `${missing.join(", ")} not found as #rrggbb in the :root block of ui/src/style.css`);
    continue;
  }
  const worst = Math.min(...PAPER.map(([, p]) => ratio(color, p)));
  check(`contrast of ${label} (${color}) on every paper tone >= ${min}:1`, worst >= min, `${worst.toFixed(2)}:1`);
}

// ---- index the fixture and start the server ----------------------------------------------------------
// Scratch files stay inside the project (target/ is ignored by git).
fs.mkdirSync(path.join(root, "target/tmp"), { recursive: true });
const tmp = fs.mkdtempSync(path.join(root, "target/tmp", "atlas-e2e-"));
const repo = path.join(tmp, "ts-app");
fs.cpSync(path.join(root, "tests/fixtures/ts-app"), repo, { recursive: true });
const db = path.join(tmp, "atlas.db");
const ix = spawnSync(bin, ["index", repo, "--db", db, "--no-git"], { encoding: "utf8" });
check("atlas index of the fixture exits 0", ix.status === 0, ix.status === 0 ? "" : ix.stderr);

const uiArgs = embeddedUi ? [] : ["--ui-dir", path.join(root, "ui/dist")];
const server = spawn(bin, ["serve", repo, "--db", db, "--port", String(PORT), ...uiArgs], { stdio: ["ignore", "pipe", "pipe"] });
let serverLog = "";
server.stdout.on("data", (d) => (serverLog += d));
server.stderr.on("data", (d) => (serverLog += d));

async function waitForServer() {
  const t0 = Date.now();
  while (Date.now() - t0 < 15000) {
    try {
      const r = await fetch(`${BASE}/api/health`);
      if (r.ok) return Date.now() - t0;
    } catch {
      // not up yet
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`server did not start: ${serverLog}`);
}

let browser;
try {
  const ms = await waitForServer();
  check("server answers /api/health", true, `${ms} ms after spawn`);
  if (embeddedUi && fs.existsSync(distIndex)) {
    // index.html names the hashed bundle, so equal pages mean the binary carries this build of the UI.
    const served = await (await fetch(`${BASE}/`)).text();
    const bundle = (html) => html.match(/assets\/index-[\w-]+\.js/)?.[0] ?? "no bundle named";
    check("the binary embeds the UI built in ui/dist", served === fs.readFileSync(distIndex, "utf8"), `served ${bundle(served)}, ui/dist has ${bundle(fs.readFileSync(distIndex, "utf8"))}`);
  }

  browser = await chromium.launch({ executablePath: chrome, headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(`console: ${m.text()}`);
  });

  // SVG labels must draw at the size the chart code gives them (its label placement assumes it);
  // a CSS class such as .mono must not override it.
  const labelSizes = (where) =>
    page.evaluate((w) => {
      const wrong = [];
      const all = [...document.querySelectorAll("svg text[font-size], svg tspan[font-size]")];
      for (const el of all) {
        const asked = parseFloat(el.getAttribute("font-size"));
        const drawn = parseFloat(getComputedStyle(el).fontSize);
        if (Math.abs(asked - drawn) > 0.01) wrong.push(`"${el.textContent.slice(0, 20)}" ${drawn}px, asked ${asked}`);
      }
      return { where: w, count: all.length, wrong };
    }, where);
  const checkLabelSizes = async (where) => {
    const r = await labelSizes(where);
    check(`${r.where}: ${r.count} SVG labels draw at the size the code gives them`, r.count > 0 && r.wrong.length === 0, r.wrong.slice(0, 3).join("; ") + (r.wrong.length > 3 ? ` and ${r.wrong.length - 3} more` : ""));
  };

  const plate = async (hash, title) => {
    await page.goto(`${BASE}/${hash}`);
    await page.waitForFunction((t) => document.querySelector(".plate-title h1")?.textContent?.includes(t), title, { timeout: 15000 });
  };

  // I. Map
  await plate("#/map", "Architecture");
  check("map plate shows the survey facts", (await page.locator(".facts-table").first().innerText()).includes("13"));
  check("map draws on a canvas with a size", await page.evaluate(() => (document.querySelector(".neatline canvas")?.clientWidth ?? 0) > 200));
  const terr = await page.locator("text=Territories").count();
  check("map margin lists the territories", terr > 0);

  // Keyboard: "/" focuses the search, arrows and Enter open a result.
  await page.locator("body").click({ position: { x: 5, y: 890 } });
  await page.keyboard.press("/");
  check("'/' focuses the search box", await page.evaluate(() => document.activeElement?.getAttribute("aria-label") === "Find a file or symbol"));
  await page.keyboard.type("button");
  await page.waitForSelector("#search-results [role=option]", { timeout: 5000 });
  const optionText = await page.locator("#search-results [role=option]").first().innerText();
  check("search lists button.tsx", optionText.includes("button.tsx"), optionText.replace(/\s+/g, " "));
  await page.keyboard.press("Enter");
  await page.waitForSelector(".path-title", { timeout: 10000 });
  const fileTitle = await page.locator(".path-title").innerText();
  check("Enter opens the file survey", fileTitle.includes("src/ui/button.tsx"), fileTitle.split("\n")[0]);
  check("file survey shows its metrics", (await page.locator(".strip").innerText()).includes("complexity"));

  // An import() inside a function runs when the function is called: the survey tags it as deferred.
  const found = await (await fetch(`${BASE}/api/search?q=app.tsx`)).json();
  const appFile = found.files.find((f) => f.path === "src/app.tsx");
  await page.goto(`${BASE}/#/file/${appFile?.id}`);
  await page.waitForFunction(() => document.querySelector(".path-title")?.textContent?.includes("src/app.tsx"), null, { timeout: 10000 });
  const lazyRow = await page.locator("ul.list li", { hasText: "lazy.ts" }).first().innerText();
  check("import() inside a function is tagged deferred", lazyRow.includes("deferred"), lazyRow.replace(/\s+/g, " "));
  await page.waitForSelector("svg.chart text", { timeout: 10000 });
  await checkLabelSizes("file survey (call graph)");

  // II. Network (WebGL through sigma.js)
  await plate("#/network", "Import network");
  await page.waitForFunction(() => document.querySelector(".map-note")?.textContent?.includes("ForceAtlas2"), null, { timeout: 15000 });
  check("network canvas is drawn", await page.evaluate(() => [...document.querySelectorAll(".sigma canvas")].some((c) => c.clientWidth > 200)));

  // III. Cycles
  await plate("#/cycles", "Import cycles");
  const cycleList = await page.locator(".margin").innerText();
  check("cycles plate lists the runtime cycle of 3 files", /Cycle 1\s*·\s*3 files/.test(cycleList), cycleList.split("\n").slice(0, 3).join(" | "));
  check("cycles plate lists the type-only cycle", cycleList.toLowerCase().includes("only through type or deferred imports"));

  // IV. Hotspots without history: ranked by complexity alone, and says so.
  await plate("#/hotspots", "Hotspots");
  check("hotspots explain that there is no history", (await page.locator(".lede").innerText()).includes("no git history"));
  check("hotspots draw one dot per source file", (await page.locator(".neatline circle").count()) >= 10);
  await checkLabelSizes("hotspots");

  // V. Evolution without history.
  await plate("#/evolution", "Evolution");
  check("evolution says the index has no git history", (await page.locator(".empty").innerText()).includes("no git history"));
  const pressed = await page.locator(".seg button[aria-pressed=true]").innerText();
  check("bucket switch marks the pressed button", pressed === "Months", pressed);

  // VI. Impact: landing, then a file.
  await plate("#/impact", "Impact");
  const firstTarget = page.locator(".ledger tbody a").first();
  const targetName = await firstTarget.innerText();
  await firstTarget.click();
  await page.waitForFunction(() => document.querySelector(".lede")?.textContent?.includes("Changing"), null, { timeout: 10000 });
  const lede = await page.locator(".lede").innerText();
  check("impact of the widest-reaching file", /can reach \d+ files?/.test(lede), `${targetName.replace(/\s+/g, "")}: ${lede}`);
  check("impact draws range rings", (await page.locator(".impact circle").count()) > 3);
  await checkLabelSizes("impact");
  await page.locator("label.toggle input[type=checkbox]").check();
  await page.waitForFunction(() => location.hash.includes("types=1"), null, { timeout: 5000 });
  check("type-only toggle reloads the impact with types=1", true);

  // VII. Dead code: the three fixture candidates.
  await plate("#/dead", "Dead code");
  const deadText = await page.locator(".ledger").first().innerText();
  check("dead code lists deadHelper, UnusedIcon and lonely", ["deadHelper", "UnusedIcon", "lonely"].every((n) => deadText.includes(n)));
  await page.locator(".seg button", { hasText: "High" }).click();
  const highRows = await page.locator(".ledger").first().locator("tbody tr").count();
  check("confidence filter keeps only high-confidence rows", highRows === 1, `${highRows} rows`);

  // Error recovery: an unknown file shows a message, and the next plate still opens.
  await page.goto(`${BASE}/#/file/99999`);
  await page.waitForSelector(".error-box", { timeout: 10000 });
  check("unknown file shows an error message", (await page.locator(".error-box").innerText()).includes("99999"));
  await plate("#/map", "Architecture");
  check("the atlas recovers after an error", true);

  // Accessibility: labelled controls, keyboard focus is visible, plates are links.
  const unlabelled = await page.evaluate(() => {
    const out = [];
    for (const el of document.querySelectorAll("input, select, button, a[href]")) {
      const name = el.getAttribute("aria-label") || el.textContent?.trim() || (el.id && document.querySelector(`label[for="${el.id}"]`)?.textContent) || el.closest("label")?.textContent?.trim() || el.getAttribute("title");
      if (!name) out.push(el.outerHTML.slice(0, 80));
    }
    return out;
  });
  check("every control on the map plate has an accessible name", unlabelled.length === 0, unlabelled.join(" ; "));
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  const outline = await page.evaluate(() => {
    const el = document.activeElement;
    const st = el ? getComputedStyle(el) : null;
    return st ? `${el.tagName} ${st.outlineStyle} ${st.outlineWidth}` : "none";
  });
  check("keyboard focus draws a visible outline", /solid [1-9]/.test(outline), outline);
  const plateLinks = await page.locator("nav.plates a").count();
  check("seven plates are reachable as links", plateLinks === 7, String(plateLinks));
  for (const view of ["#/hotspots", "#/dead"]) {
    await page.goto(`${BASE}/${view}`);
    await page.waitForSelector(".plate-title", { timeout: 10000 });
  }
  const keyboardRows = await page.locator(".ledger a").count();
  check("dead-code rows link to file surveys (keyboard route)", keyboardRows > 0, String(keyboardRows));

  const unexpected = errors.filter((e) => !e.includes("404"));
  check("no unexpected console or page errors", unexpected.length === 0, unexpected.join(" | "));
} catch (err) {
  check("run without exceptions", false, err instanceof Error ? err.stack ?? err.message : String(err));
} finally {
  await browser?.close();
  server.kill();
  fs.rmSync(tmp, { recursive: true, force: true });
}

console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
