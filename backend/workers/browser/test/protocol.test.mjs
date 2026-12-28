import assert from "node:assert/strict";
import { test } from "node:test";
import { allowedOrigins, allowedUrl, BrowserIssue, parseCase } from "../src/protocol.mjs";

const env = {
  AIRSTRIKE_BROWSER_ORIGINS: JSON.stringify(["https://example.org"]),
};
const url = "https://example.org/";
const parse = (steps, extra) => parseCase(JSON.stringify({ url, steps, ...extra }), env);
const rejects = (message) => error =>
  error instanceof BrowserIssue && error.result.code === message;

test("allow only canonical HTTP origins configured by the operator", () => {
  const allowed = allowedOrigins(JSON.stringify([
    "https://EXAMPLE.org:443/", "http://127.0.0.1:8080", "https://[::1]:1234",
  ]));
  assert.deepEqual([...allowed], [
    "https://example.org", "http://127.0.0.1:8080", "https://[::1]:1234",
  ]);
  assert.equal(allowedUrl("next", allowed, url).href, url + "next");
  for (const value of [
    "ftp://example.org", "https://example.org:444", "http://example.org",
    "https://example.org.example.net", "https://user:pass@example.org/",
    "file:///etc/passwd", "blob:https://example.org/id", "//localhost/",
    "javascript:void(0)",
  ]) {
    assert.throws(() => allowedUrl(value, allowed, url), rejects("origin_denied"));
  }
  for (const value of [
    "https://*.example.org", "https://.example.org", "https://example.org/path",
    "http://a,b", "http://a;b", "http://host?query", "http://<local>",
    "http://u:p@host", "ws://localhost", "aa", "http://x/#", "http://a\\path",
  ]) {
    assert.throws(() => allowedOrigins(JSON.stringify([value])), rejects("invalid_origins"));
  }
  assert.throws(() => allowedOrigins("bad"), rejects("invalid_origins"));
  assert.throws(() => allowedOrigins("[]"), rejects("invalid_origins"));
  assert.throws(() => allowedOrigins(), rejects("missing_origins"));
});

test("preserve step identity and support multiple locator types", () => {
  const steps = [
    { id: "clear", op: "fill", selector: { label: "Title" }, value: "" },
    { op: "press", key: "Enter" },
    { op: "click", selector: { role: "button", name: "Approve" } },
    { op: "visible", selector: { text: "Accepted" } },
    { op: "hidden", selector: { test_id: "busy" }, timeout_ms: 100 },
    { op: "text", selector: "#result", value: "Done" },
    { op: "goto", url: "/other" },
    { op: "media", selector: "img", nth: 0 },
  ];
  const parsed = parse(steps);
  assert.deepEqual(parsed.steps, [{ op: "open", url }, ...steps]);
  assert.equal(parsed.timeout_ms, 10000);
  assert.equal(parsed.screenshot, false);
});

test("only fill accepts the literal data_only marker", () => {
  const fill = { op: "fill", selector: "#draft", value: "Sample", data_only: true };
  assert.deepEqual(parse([fill]).steps[1], fill);
  for (const data_only of [false, null, "true", 1]) {
    assert.throws(() => parse([{ ...fill, data_only }]), rejects("invalid_case"));
  }
  assert.throws(() => parse([{ ...fill, op: "text" }]), rejects("invalid_case"));
});

test("reject unsupported operations, invalid limits and duplicate IDs before running", () => {
  const click = { id: "save", op: "click", selector: "button" };
  for (const step of [
    null, {}, { op: "evaluate", script: "unknown" },
    { op: "visible", selector: [] }, { op: "visible", selector: { foo: "bad" } },
    { op: "click", selector: "" }, { op: "click", selector: "button >> text=abc" },
    { op: "visible", selector: "body", nth: -1 }, { op: "goto", url: "" },
    { op: "press", key: "Enter", nth: 0 }, { op: "fill", selector: "#input" },
    { op: "url", value: "" }, { op: "url", value: "x", timeout_ms: 0 },
    { op: "click", selector: ".ok", unrelated: true },
    { op: "hidden", selector: "body", id: "new\nline" },
  ]) {
    assert.throws(() => parse([click, step]), rejects("invalid_case"));
  }
  assert.throws(() => parse([click, click]), rejects("invalid_case"));
  assert.throws(() => parse([], { timeout_ms: 120001 }), rejects("invalid_case"));
  assert.throws(() => parse([], { origins: ["http://localhost"] }), rejects("invalid_case"));
  assert.throws(() => parse([click, { op: "goto", url: "//localhost" }]), rejects("origin_denied"));
  assert.throws(() => parse(Array(257).fill(click)), rejects("invalid_case"));
});

test("filesystem effects require separate operator configuration", () => {
  const upload = { op: "upload", selector: "input", file: "image.png" };
  assert.throws(() => parse([upload]), rejects("upload_denied"));
  assert.throws(() => parse([], { screenshot: true }), rejects("evidence_denied"));
  for (const file of ["../image.png", "folder/file", "/tmp/file", ".secret", "a\\b"]) {
    assert.throws(() => parse([{ ...upload, file }]), rejects("invalid_case"));
  }
});
