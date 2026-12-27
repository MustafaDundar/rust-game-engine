#!/usr/bin/env node
// Draws the 3D golden scenes in Chrome with WebGL2 and compares them with the
// PNGs in crates/rge/tests/golden/, which Vulkan made (tests/golden.rs). Three
// times: as it is, in a browser that says that it has no float targets, and in
// one that says it has them and then fails without a word.
//
//   cargo build -p rge --example web_golden --target wasm32-unknown-unknown
//   wasm-bindgen --target web --no-typescript --out-dir target/web_golden \
//     target/wasm32-unknown-unknown/debug/examples/web_golden.wasm
//   node tools/web_golden.mjs target/web_golden
//   node tools/web_golden.mjs --self-test    # checks the comparison alone
//
// Needs Node 22 or newer (no packages), and Chrome or Chromium: the one in
// $CHROME, or google-chrome or chromium. What differs too much is written to
// target/tmp/web_golden, with a picture of the difference.
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

/// A color channel (0 to 255) may be this far off.
const TOLERANCE = 8;
/// This share of the pixels may be off by more: the edges of turned shapes land
/// on other pixels with another driver.
const MAX_DIFFERENT = 0.002;
/// And at most this many in any square of 8 x 8 pixels.
const MAX_IN_SQUARE = 16;
/// Frames of the browser between the log line about 3D and the screenshot.
const FRAMES = 10;
/// A scene that is not drawn by then never will be, and a browser that does not
/// answer for so long hangs.
const TIMEOUT_MS = 60_000;

const repository = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const goldens = path.join(repository, "crates/rge/tests/golden");
const differences = path.join(repository, "target/tmp/web_golden");

const args = process.argv.slice(2);
const isSelfTest = args.includes("--self-test");
const folder = args.find((a) => !a.startsWith("--")) ?? path.join(repository, "target/web_golden");

/// The names in the table of scenes, so that none is forgotten here.
const table = fs.readFileSync(path.join(goldens, "scenes_3d.rs"), "utf8");
const names = [...table.matchAll(/^\s*name: "(\w+)",$/gm)].map((m) => m[1]);
const count = Number(table.match(/SCENES: \[Scene3D; (\d+)\]/)?.[1]);
if (names.length === 0 || names.length !== count) {
  throw new Error(`found ${names.length} names of ${count} scenes in scenes_3d.rs`);
}

/// What the log has to say about how 3D is drawn.
const FLOAT = "3D: float target, 4 samples";
const SIMPLE = "3D: simple (no float target), 4 samples";
/// `isHidden`: the browser does not know the extensions for float targets.
/// `isBroken`: those with samples cannot be made, which only `glGetError` tells.
/// For what is simple there may be a PNG of its own, NAME.simple.png.
const runs = [
  { title: "as it is", names, says: FLOAT },
  { title: "no float targets", names, says: SIMPLE, isHidden: true },
  // Pictures that are drawn only once would stay empty.
  { title: "broken float targets", names: ["picture_3d", "bright_3d"], says: SIMPLE, isBroken: true },
];

/// Width and height, which every PNG begins with.
function sizeOf(png) {
  return [png.readUInt32BE(16), png.readUInt32BE(20)];
}

/// Serves the built example, the PNGs, and a page with nothing but the canvas.
function serve() {
  const types = { ".js": "text/javascript", ".wasm": "application/wasm", ".png": "image/png" };
  const page = (name) => `<!doctype html>
<meta charset="utf-8">
<style>
  html, body { margin: 0; }
  /* The focused canvas would get a frame. */
  canvas { display: block; width: 100vw; height: 100vh; outline: none; }
</style>
<canvas id="rge" data-scene="${name}"></canvas>
<script type="module">import init from "/web/web_golden.js"; await init();</script>`;
  const server = http.createServer((request, response) => {
    const { pathname } = new URL(request.url, "http://localhost");
    const [, kind, file = ""] = pathname.split("/");
    if (kind === "scene" || kind === "empty") {
      response.writeHead(200, { "content-type": "text/html" });
      response.end(kind === "scene" ? page(file) : "<!doctype html><title>Empty</title>");
      return;
    }
    const root = { web: folder, golden: goldens }[kind];
    // One file name, nothing above or below the folder.
    if (!root || !/^[\w.-]+$/.test(file)) {
      response.writeHead(404).end();
      return;
    }
    fs.readFile(path.join(root, file), (error, data) => {
      const type = types[path.extname(file)] ?? "application/octet-stream";
      response.writeHead(error ? 404 : 200, { "content-type": type }).end(data);
    });
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(server)));
}

/// `promise`, or an error that names `what` if it takes too long.
function inTime(promise, what) {
  let timer;
  const late = new Promise((_, fail) => {
    const message = `${what}: no answer after ${TIMEOUT_MS / 1000} s`;
    timer = setTimeout(() => fail(new Error(message)), TIMEOUT_MS);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

/// Starts Chrome with a profile of its own, and returns what talks to one page.
async function startBrowser() {
  const works = (name) => spawnSync(name, ["--version"], { encoding: "utf8", timeout: TIMEOUT_MS });
  const candidates = process.env.CHROME ? [process.env.CHROME] : ["google-chrome", "chromium"];
  const chrome = candidates.find((name) => works(name).status === 0);
  if (!chrome) throw new Error(`none of these starts: ${candidates.join(", ")} (set $CHROME)`);
  console.log(works(chrome).stdout.trim());

  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "rge-web-golden-"));
  const flags = [
    "--headless=new", "--no-first-run", "--hide-scrollbars", "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    // Drawn by the CPU, the same on every machine.
    "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-gpu-sandbox",
    "--force-device-scale-factor=1", "--force-color-profile=srgb",
  ];
  // Chrome's sandbox does not work for root.
  if (process.getuid?.() === 0) flags.push("--no-sandbox");
  const child = spawn(chrome, [...flags, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const ended = new Promise((done) => child.on("exit", done));
  // It does not outlive this script, however that ends.
  process.on("exit", () => child.kill("SIGKILL"));
  const address = new Promise((done, fail) => {
    let text = "";
    child.stderr.on("data", (data) => {
      text += data;
      const found = text.match(/ws:\/\/\S+/);
      if (found) done(found[0]);
    });
    child.on("exit", () => fail(new Error(`${chrome} ended:\n${text}`)));
  });
  const socket = new WebSocket(await inTime(address, `the start of ${chrome}`));
  await inTime(new Promise((done, fail) => {
    socket.onopen = done;
    socket.onerror = () => fail(new Error("no connection to the browser"));
  }), "the connection to the browser");
  let last = 0;
  let sessionId;
  const waiting = new Map();
  const errors = [];
  const logs = [];
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    const { method, params } = message;
    if (message.id) {
      waiting.get(message.id)(message);
      waiting.delete(message.id);
    } else if (method === "Runtime.consoleAPICalled") {
      const line = params.args.map((a) => a.value ?? a.description).join(" ");
      (["error", "assert"].includes(params.type) ? errors : logs).push(line);
    } else if (method === "Runtime.exceptionThrown") {
      const { text, exception } = params.exceptionDetails;
      errors.push(`${text} ${exception?.description ?? exception?.value ?? ""}`);
    }
  };
  // Nobody answers any more if it crashed.
  const gone = { error: { message: "the browser has ended" } };
  socket.onclose = () => waiting.forEach((answer) => answer(gone));
  const send = (method, params = {}) =>
    inTime(new Promise((done, fail) => {
      if (socket.readyState !== WebSocket.OPEN) return fail(new Error(gone.error.message));
      last += 1;
      waiting.set(last, ({ error, result }) =>
        error ? fail(new Error(`${method}: ${error.message}`)) : done(result));
      socket.send(JSON.stringify({ id: last, method, params, sessionId }));
    }), method);
  const evaluate = async (expression) => {
    const params = { expression, awaitPromise: true, returnByValue: true };
    const { result, exceptionDetails } = await send("Runtime.evaluate", params);
    if (exceptionDetails) {
      throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    }
    return result.value;
  };
  const close = async () => {
    sessionId = undefined;
    send("Browser.close").catch(() => {});
    const timer = setTimeout(() => child.kill("SIGKILL"), 5000);
    await ended;
    clearTimeout(timer);
    socket.close();
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  };

  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  ({ sessionId } = await send("Target.attachToTarget", { targetId, flatten: true }));
  await send("Page.enable");
  await send("Runtime.enable");
  let script;
  /// From the next page on.
  const setUp = async (run) => {
    if (script) await send("Page.removeScriptToEvaluateOnNewDocument", script);
    const { isHidden = false, isBroken = false } = run;
    const source = `(${watch})(${isHidden}, ${isBroken})`;
    script = await send("Page.addScriptToEvaluateOnNewDocument", { source });
  };
  return { send, evaluate, setUp, errors, logs, close };
}

/// Runs in every page before its own scripts: without `navigator.gpu` the
/// renderer takes WebGL2, and what it does with that is written down. For the
/// rest see `runs`.
function watch(isHidden, isBroken) {
  Object.defineProperty(Navigator.prototype, "gpu", { get: () => undefined });
  const seen = { contexts: [], floats: 0 };
  globalThis.seenByWebGolden = seen;
  const { getContext } = HTMLCanvasElement.prototype;
  HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
    const context = getContext.call(this, kind, ...rest);
    if (context) seen.contexts.push(kind);
    return context;
  };
  const { prototype } = WebGL2RenderingContext;
  const RGBA16F = 0x881a;
  const wrap = (name, change) => {
    const original = prototype[name];
    prototype[name] = function (...values) {
      return change((...changed) => original.apply(this, changed), ...values);
    };
  };
  wrap("texStorage2D", (make, target, levels, format, ...size) => {
    seen.floats += format === RGBA16F;
    return make(target, levels, format, ...size);
  });
  wrap("renderbufferStorageMultisample", (make, target, samples, format, ...size) => {
    seen.floats += format === RGBA16F;
    // No GPU has so many.
    return make(target, isBroken && format === RGBA16F ? 999 : samples, format, ...size);
  });
  if (!isHidden) return;
  const hidden = ["EXT_color_buffer_float", "EXT_color_buffer_half_float"];
  wrap("getSupportedExtensions", (get) => get()?.filter((name) => !hidden.includes(name)));
  wrap("getExtension", (get, name) => (hidden.includes(name) ? null : get(name)));
}

/// Runs in the browser: how much two pictures differ, and a picture of where.
/// `change` makes the second one from the first, for the self-test.
async function compare(expectedUrl, actualUrl, change, tolerance) {
  const pixelsOf = async (url) => {
    const blob = await (await fetch(url)).blob();
    const raw = { colorSpaceConversion: "none", premultiplyAlpha: "none" };
    const bitmap = await createImageBitmap(blob, raw);
    const { width, height } = bitmap;
    const context = new OffscreenCanvas(width, height).getContext("2d");
    context.drawImage(bitmap, 0, 0);
    return context.getImageData(0, 0, width, height);
  };
  const expected = await pixelsOf(expectedUrl);
  const actual = await pixelsOf(actualUrl);
  const { width, height } = expected;
  if (actual.width !== width || actual.height !== height) {
    return { problem: `${actual.width} x ${actual.height} pixels, not ${width} x ${height}` };
  }
  if (change === "moved") {
    const from = new Uint8ClampedArray(actual.data);
    actual.data.set(from.subarray(0, from.length - 4), 4);
  } else if (change === "darker") {
    actual.data.forEach((v, i) => (actual.data[i] = i % 4 === 3 ? v : v * 0.85));
  }
  const shown = new ImageData(width, height);
  // How many differ above and to the left of a pixel, for the squares.
  const sums = new Uint32Array((width + 1) * (height + 1));
  const at = (x, y) => sums[y * (width + 1) + x];
  let different = 0;
  let most = 0;
  let inSquare = 0;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      let off = 0;
      for (let c = 0; c < 4; c++) {
        off = Math.max(off, Math.abs(expected.data[i + c] - actual.data[i + c]));
      }
      const isOff = off > tolerance;
      different += isOff;
      most = Math.max(most, off);
      shown.data.set(isOff ? [255, 0, 0, 255] : [off * 16, off * 16, off * 16, 255], i);
      sums[(y + 1) * (width + 1) + x + 1] = at(x, y + 1) + at(x + 1, y) - at(x, y) + isOff;
      const [left, top] = [Math.max(x - 7, 0), Math.max(y - 7, 0)];
      const square = at(x + 1, y + 1) - at(left, y + 1) - at(x + 1, top) + at(left, top);
      inSquare = Math.max(inSquare, square);
    }
  }
  const canvas = new OffscreenCanvas(width, height);
  canvas.getContext("2d").putImageData(shown, 0, 0);
  const bytes = new Uint8Array(await (await canvas.convertToBlob()).arrayBuffer());
  const picture = btoa(Array.from(bytes, (b) => String.fromCharCode(b)).join(""));
  return { share: different / (width * height), different, inSquare, most, picture };
}

function isTooLarge({ problem, share, inSquare }) {
  return Boolean(problem) || share > MAX_DIFFERENT || inSquare > MAX_IN_SQUARE;
}

function describe({ problem, share, different, inSquare, most }) {
  if (problem) return problem;
  return `${(share * 100).toFixed(3)}% of the pixels differ (${different}), ` +
    `up to ${inSquare} in a square of 8 x 8, channels by up to ${most}`;
}

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/// Goes to a page and waits until that one is there, not the one before.
async function open({ send, evaluate }, url) {
  const { errorText } = await send("Page.navigate", { url });
  if (errorText) throw new Error(`${url}: ${errorText}`);
  const isThere = `location.href === ${JSON.stringify(url)} && document.readyState !== "loading"`;
  const start = Date.now();
  // Between two pages there may be none that could answer.
  while (!(await evaluate(isThere).catch(() => false))) {
    if (Date.now() - start > TIMEOUT_MS) throw new Error(`${url} does not open`);
    await sleep(20);
  }
}

/// A screenshot of the scene, or an error that says why there is none.
async function capture(browser, base, name, { says, isHidden, isBroken }, [width, height]) {
  const { send, evaluate, errors, logs } = browser;
  errors.length = 0;
  logs.length = 0;
  const fail = (what) => {
    throw new Error([what, ...logs, ...errors].join("\n  "));
  };
  await send("Emulation.setDeviceMetricsOverride", {
    width, height, deviceScaleFactor: 1, mobile: false,
  });
  await open(browser, `${base}/scene/${name}`);
  const start = Date.now();
  const about3D = () => logs.filter((line) => line.includes("3D: "));
  while (about3D().length === 0) {
    if (errors.length > 0) fail("it does not start");
    if (Date.now() - start > TIMEOUT_MS) fail(`nothing is drawn in 3D after ${TIMEOUT_MS / 1000} s`);
    await sleep(50);
  }
  const seen = await evaluate(`new Promise((done) => {
    const canvas = document.getElementById("rge");
    const { contexts, floats } = seenByWebGolden;
    const step = (left) => left > 0
      ? requestAnimationFrame(() => step(left - 1))
      : done({ size: [canvas.width, canvas.height], contexts, floats });
    step(${FRAMES});
  })`);
  if (!seen.contexts.includes("webgl2")) fail(`it does not use WebGL2: ${seen.contexts}`);
  if (seen.size.join() !== [width, height].join()) {
    fail(`the canvas has ${seen.size.join(" x ")} pixels, not ${width} x ${height}`);
  }
  if (!about3D().every((line) => line.includes(says))) fail(`the log should say "${says}"`);
  // Only what the browser says it can do should be tried.
  const refused = logs.filter((line) => line.includes("3D is not drawn with"));
  if (refused.length > 0 !== Boolean(isBroken)) fail(`the GPU refuses ${refused.length} ways`);
  if (Boolean(seen.floats) === Boolean(isHidden)) fail(`it makes ${seen.floats} float targets`);
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  if (errors.length > 0) fail("errors in the console");
  return data;
}

if (!isSelfTest && !fs.existsSync(path.join(folder, "web_golden.js"))) {
  console.error(`${folder} has no web_golden.js: see the top of this file for how to build it`);
  process.exit(1);
}
const server = await serve();
const base = `http://127.0.0.1:${server.address().port}`;
const browser = await startBrowser();
const compareAs = (name, actual, change) => {
  const values = [`${base}/golden/${name}.png`, actual, change, TOLERANCE];
  return browser.evaluate(`(${compare})(...${JSON.stringify(values)})`);
};
let failed = 0;
const report = (isGood, line) => {
  if (!isGood) failed += 1;
  console.log(`${isGood ? "ok    " : "FAILED"} ${line}`);
};
const selfTest = async (name) => {
  const url = `${base}/golden/${name}.png`;
  await open(browser, `${base}/empty`);
  for (const change of ["same", "moved", "darker"]) {
    const difference = await compareAs(name, url, change);
    const isGood = isTooLarge(difference) === (change !== "same");
    report(isGood, `${name}, ${change}: ${describe(difference)}`);
  }
};
const test = async (name, run) => {
  const simple = `${name}.simple`;
  const hasSimple = run.says === SIMPLE && fs.existsSync(path.join(goldens, `${simple}.png`));
  const expected = hasSimple ? simple : name;
  const golden = fs.readFileSync(path.join(goldens, `${expected}.png`));
  let actual;
  try {
    actual = await capture(browser, base, name, run, sizeOf(golden));
  } catch (error) {
    report(false, `${name}: ${error.message}`);
    return;
  }
  // Nothing else runs in the page that compares.
  await open(browser, `${base}/empty`);
  const difference = await compareAs(expected, `data:image/png;base64,${actual}`, "same");
  const isGood = !isTooLarge(difference);
  report(isGood, `${expected}: ${describe(difference)}`);
  if (!isGood) {
    fs.mkdirSync(differences, { recursive: true });
    const start = `${name}.${run.title.replaceAll(" ", "_")}`;
    const write = (what, data) =>
      fs.writeFileSync(path.join(differences, `${start}.${what}.png`), data, "base64");
    write("actual", actual);
    if (difference.picture) write("difference", difference.picture);
  }
};
try {
  if (isSelfTest) {
    for (const name of names) await selfTest(name);
  } else {
    for (const run of runs) {
      console.log(`${run.title}:`);
      await browser.setUp(run);
      for (const name of run.names) await test(name, run);
    }
  }
} finally {
  await browser.close();
  server.close();
}
if (failed > 0) {
  if (!isSelfTest) console.log(`Pictures: ${differences}`);
  process.exitCode = 1;
}
