import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readdir, readFile, rm, stat, symlink, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const cli = fileURLToPath(new URL("../bin/airstrike-browser.mjs", import.meta.url));
const server = createServer(mockPage);
let forbiddenHits = 0;
const other = createServer((_, res) => {
  forbiddenHits++;
  res.end("Not part of the test");
});
let origin, denied;
let guardedWrites = 0;
const secret = "private_input_123";

function mockPage(request, response) {
  const { pathname } = new URL(request.url, origin);
  if (pathname === "/unexpected-input") {
    guardedWrites++;
    return response.end();
  }
  if (pathname === "/fields") {
    response.setHeader("content-type", "text/html");
    return response.end(`<!DOCTYPE html>
      <label>Title<input id="title" type="search"></label>
      <textarea id="draft" autocomplete="off"></textarea>
      <div id="prompt" contenteditable="true">Write here</div>
      <input type="password" id="static">
      <p id="result"></p>
      <section id="guarded">
        <label id="indirect" for="hidden">Notes</label><input type="password" id="hidden">
        <input id="account" autocomplete="section-main current-password">
        <input id="masked" name="customerApiKey">
        <input id="first" name="pin1">
        <input id="short" name="OTPCode">
        <input id="wrapped" type="password">
        <label for="code">Security code</label><input id="code">
        <span id="caption">Access token</span><textarea aria-labelledby="caption" id="description"></textarea>
        <input id="retyped" onfocus="this.type='password'">
        <input id="replaced" onfocus="this.replaceWith(this.nextElementSibling);">
        <input type="password" class="replacement">
        <input id="redirected" onfocus="document.querySelector('#hidden').focus()">
        <input type="email" id="unsupported">
      </section>
      <script>
        Object.defineProperty(document.querySelector("#wrapped"), "type", { value: "text" });
        document.addEventListener("input", event => {
          if (event.target.closest("#guarded")) {
            const report = new XMLHttpRequest();
            report.open("POST", "/unexpected-input", false);
            report.send();
          }
          document.querySelector("#result").textContent +=
            event.target.id + '=' + (event.target.value ?? event.target.textContent) + ' ';
        });
      </script>`);
  }
  if (pathname === "/redirect") return response.writeHead(302, { location: "/" }).end();
  if (pathname === "/outside") return response.writeHead(302, { location: denied }).end();
  if (pathname === "/broken") return response.writeHead(503).end("Unavailable");
  if (pathname === "/asset") {
    const n = Number(new URL(request.url, origin).searchParams.get("n"));
    return setTimeout(() => response.end("asset"), n * 5);
  }
  if (pathname === "/drop") return request.socket.destroy();
  if (pathname === "/download") {
    return response.writeHead(200, {
      "content-disposition": "attachment; filename=demo.txt",
    }).end("Download");
  }
  response.setHeader("content-type", "text/html");
  response.end(`<!DOCTYPE html>
    <h1>Reports</h1>
    <label>Title<input id="title" placeholder="Title"></label>
    <button onclick="location.hash='saved'; result.textContent='Saved '+titleField.value">Save</button>
    <p id="result" data-testid="result"></p>
    <input type="file" id="upload" onchange="details.textContent=this.files[0].type">
    <div id="details"></div>
    <a id="attachment" href="/download">Download</a>
    <a id="save" href="/download" download><span>Save file</span></a>
    <a id="popup" href="/" target="_blank">New tab</a>
    <img alt="sample" src="data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs=">
    <script>
      const titleField=document.querySelector('#title');
      if (location.pathname==='/busy') {
        for (let n=0; n<8; n++) fetch('/asset?n='+n).catch(()=>{});
      }
      if (location.pathname==='/preview') {
        const placeholder = document.createElement('img');
        placeholder.id = 'preview';
        placeholder.width = placeholder.height = 40;
        document.body.appendChild(placeholder);
        setTimeout(() => {
          const image = document.querySelector('img[alt="sample"]').cloneNode();
          image.id = 'preview';
          placeholder.replaceWith(image);
        }, 200);
      }
      if (location.pathname==='/external') {
        const redirects = Array.from({length: 5}, (_, i) => fetch('/outside?id='+i));
        Promise.allSettled([...redirects, fetch('${denied}')])
          .then(results => result.textContent=results.every(r=>r.status==='rejected')?'Denied':'Unexpected');
      }
      if (location.pathname==='/private') {
        result.textContent=localStorage.getItem('test')||'new';
        localStorage.setItem('test','visited');
      }
    </script>`);
}

async function listen(server) {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return "http://127.0.0.1:" + server.address().port;
}

before(async () => {
  origin = await listen(server);
  denied = await listen(other);
});
after(() => {
  server.close();
  other.close();
});

async function directory(t) {
  const dir = await mkdtemp(join(tmpdir(), "airstrike-browser-test-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  return dir;
}

async function run(input, extraEnv = {}, interrupt) {
  const child = spawn(process.execPath, [cli], {
    env: {
      PATH: process.env.PATH,
      AIRSTRIKE_BROWSER_ORIGINS: JSON.stringify([origin]),
      AIRSTRIKE_CHROMIUM: process.env.AIRSTRIKE_CHROMIUM || "/usr/bin/chromium",
      ...extraEnv,
    },
    timeout: 30000,
  });
  let stdout = "", stderr = "";
  child.stdout.on("data", data => { stdout += data; });
  child.stderr.on("data", data => { stderr += data; });
  if (interrupt) server.once("request", () => child.kill(interrupt));
  child.stdin.end(typeof input === "string" ? input : JSON.stringify({ url: origin, ...input }));
  const [code] = await once(child, "close");
  assert.equal(stderr, "");
  assert.equal(stdout.includes(secret), false);
  assert.equal(stdout.split("\n").length, 2);
  const report = JSON.parse(stdout);
  assert.equal(code, { pass: 0, fail: 1, error: 2, blocked: 3 }[report.status]);
  return report;
}

test("exercise forms, assert state and capture private evidence", async t => {
  const uploads = await directory(t);
  const evidence = await directory(t);
  await writeFile(join(uploads, "input.txt"), secret);
  const steps = [
    { op: "visible", selector: { text: "Reports" } },
    { op: "fill", selector: { label: "Title" }, value: secret },
    { op: "press", selector: { placeholder: "Title" }, key: "End" },
    { op: "click", selector: { role: "button", name: "Save" }, id: "save" },
    { op: "url", value: "#saved" },
    { op: "text", selector: { test_id: "result" }, value: "Saved " + secret },
    { op: "hidden", selector: ".error" },
    { op: "upload", selector: "#upload", file: "input.txt" },
    { op: "text", selector: "#details", value: "text/plain" },
    { op: "goto", url: "/redirect" },
    { op: "media", selector: "img", nth: 0 },
  ];
  const report = await run({ steps, screenshot: true }, {
    AIRSTRIKE_UPLOAD_DIR: uploads,
    AIRSTRIKE_EVIDENCE_DIR: evidence,
    DEBUG: "pw:api",
  });
  assert.equal(report.status, "pass", JSON.stringify(report));
  assert.equal(report.steps.length, steps.length + 1);
  assert.equal(report.steps[0].http_status, 200);
  assert.equal(report.steps[4].id, "save");
  assert.equal(report.steps.at(-1).index, steps.length);
  assert.equal(report.screenshot, "browser.png");
  const file = join(evidence, report.screenshot);
  const bytes = await readFile(file);
  assert.equal(bytes.toString("ascii", 1, 4), "PNG");
  assert.equal((await stat(file)).mode & 0o777, 0o600);
});

test("keep successful receipts when a later assertion fails, without leaking content", async () => {
  const result = await run({ steps: [
    { op: "text", selector: "h1", value: "Reports" },
    { op: "text", selector: "h1", value: secret, timeout_ms: 100 },
    { op: "click", selector: "button" },
  ] });
  assert.equal(result.code, "condition_timeout");
  assert.deepEqual(result.steps.map(step => step.status), ["pass", "pass", "fail"]);
});

test("fill the resolved data control and leave scripted fills unchanged", async () => {
  const report = await run({ url: origin + "/fields", steps: [
    { op: "fill", data_only: true, selector: { label: "Title" }, value: "Search" },
    { op: "fill", data_only: true, selector: "#draft", value: secret },
    { op: "fill", data_only: true, selector: "#prompt", value: "<b>plain text</b>" },
    { op: "fill", selector: "#static", value: "Demo" },
    { op: "text", selector: "#result", value: "title=Search draft=" + secret +
      " prompt=<b>plain text</b> static=Demo" },
  ] });
  assert.equal(report.status, "pass", JSON.stringify(report));
});

test("refuse sensitive, ambiguous, indirect or replaced data controls without typing", async () => {
  for (const selector of ["#hidden", "#indirect", "#account", "#masked", "#code", "#description",
    "#first", "#short", "#wrapped", "#retyped", "#replaced", "#redirected", "#unsupported", "#guarded input"]) {
    const report = await run({ url: origin + "/fields", steps: [
      { op: "fill", data_only: true, selector, value: secret },
    ] });
    assert.equal(guardedWrites, 0, selector);
    assert.equal(report.code, "field_denied", selector + JSON.stringify(report));
    assert.equal(report.steps[1].status, "blocked");
  }
});

test("wait for a loaded image when the app replaces a visible placeholder", async () => {
  const result = await run({
    url: origin + "/preview",
    steps: [{ op: "media", selector: "#preview", timeout_ms: 2000 }],
  });
  assert.equal(result.status, "pass", JSON.stringify(result));
});

test("separate HTTP errors, network errors and missing browser tooling", async () => {
  const rejected = await run({ url: origin + "/broken" });
  assert.equal(rejected.status, "fail");
  assert.equal(rejected.steps[0].http_status, 503);
  const dropped = await run({ url: origin + "/drop" });
  assert.equal(dropped.status, "error");
  assert.equal(dropped.code, "network_error");
  const absent = await run({}, { AIRSTRIKE_CHROMIUM: "/nonexistent/chromium" });
  assert.equal(absent.code, "browser_unavailable");
});

test("reject downloads and popups even when triggered on the final click", async () => {
  for (const selector of ["#attachment", "#save span", "#popup"]) {
    const trigger = await run({ steps: [{ op: "click", selector }] });
    assert.equal(trigger.code, selector === "#popup" ? "popup_denied" : "download_denied");
    assert.equal(trigger.steps.at(-1).status, "blocked");
  }
});

test("deny cross-origin navigation and asset redirects before they reach a second server", async () => {
  const unauthorized = await run({ url: denied });
  assert.equal(unauthorized.status, "blocked");
  const redirected = await run({ url: origin + "/outside" });
  assert.equal(redirected.code, "origin_denied");
  const embedded = await run({
    url: origin + "/external",
    steps: [{ op: "text", selector: "#result", value: "Denied" }],
  });
  assert.equal(forbiddenHits, 0);
  assert.equal(embedded.status, "pass", JSON.stringify(embedded));
  assert.equal(embedded.blocked_requests, 6);
});

test("allow navigation to discard outstanding assets from the previous page", async () => {
  const steps = Array.from({ length: 12 }, () => ({ op: "goto", url: "/busy" }));
  steps.push({ op: "visible", selector: "h1" });
  const report = await run({ steps });
  assert.equal(report.status, "pass", JSON.stringify(report));
});

test("do not read staged symlinks or overwrite evidence", async t => {
  const folder = await directory(t);
  await writeFile(join(folder, "browser.png"), secret);
  await symlink("browser.png", join(folder, "other.png"));
  const blocked = await run({
    steps: [{ op: "upload", selector: "#upload", file: "other.png" }],
  }, { AIRSTRIKE_UPLOAD_DIR: folder });
  assert.equal(blocked.code, "upload_denied");
  const failed = await run({ screenshot: true }, { AIRSTRIKE_EVIDENCE_DIR: folder });
  assert.equal(failed.code, "screenshot_error");
  assert.equal(await readFile(join(folder, "browser.png"), "utf8"), secret);
});

test("isolate browser storage between cases", async () => {
  const request = {
    url: origin + "/private",
    steps: [{ op: "text", selector: "#result", value: "new", timeout_ms: 500 }],
  };
  assert.equal((await run(request)).status, "pass");
  assert.equal((await run(request)).status, "pass");
});

test("stop an in-flight browser and remove its private directories on cancellation", async t => {
  const temp = await directory(t);
  const input = { steps: [{ op: "visible", selector: ".never" }] };
  for (const signal of ["SIGINT", "SIGTERM"]) {
    const report = await run(input, { TMPDIR: temp }, signal);
    assert.equal(report.code, "cancelled");
    assert.equal(report.status, "error");
    assert.deepEqual(await readdir(temp), []);
  }
});

test("sanitize malformed and oversized input errors", async () => {
  assert.equal((await run(secret)).code, "invalid_json");
  assert.equal((await run(secret.repeat(100000))).code, "input_too_large");
});
