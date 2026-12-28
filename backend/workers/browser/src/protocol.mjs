import { isAbsolute } from "node:path";

export const exitCodes = { pass: 0, fail: 1, error: 2, blocked: 3 };
export const maxInput = 1024 * 1024;

// Only these explicit diagnostics can cross the worker boundary. Playwright
// exceptions can contain URLs, form entries, source fragments and filesystem paths.
export class BrowserIssue extends Error {
  constructor(status, code, httpStatus) {
    super(code);
    this.result = { status, code };
    if (httpStatus !== undefined) this.result.http_status = httpStatus;
  }
}

function requireValid(condition, code = "invalid_case") {
  if (!condition) throw new BrowserIssue("error", code);
}

const isString = (value, max = 4096) =>
  typeof value === "string" && value.length > 0 && value.length <= max;
const timeout = (value) =>
  Number.isInteger(value) && value >= 1 && value <= 120000;

function onlyFields(object, fields) {
  return object !== null && typeof object === "object" &&
    !Array.isArray(object) && Object.keys(object).every(key => fields.includes(key));
}

// Origins are supplied by the operator and never read from a test definition.
// Restrict host syntax as each origin also becomes a Chromium proxy exception.
export function allowedOrigins(value) {
  if (!value) throw new BrowserIssue("blocked", "missing_origins");
  let entries;
  try {
    entries = JSON.parse(value);
  } catch {
    throw new BrowserIssue("error", "invalid_origins");
  }
  const valid = condition => requireValid(condition, "invalid_origins");
  valid(Array.isArray(entries) && entries.length > 0 && entries.length <= 128);
  return new Set(entries.map(entry => {
    valid(isString(entry) && /^https?:\/\/[^/?#@\\\s,;]+\/?$/i.test(entry));
    const url = URL.parse(entry);
    valid(url && url.pathname === "/" &&
      (/^[a-z0-9_-][a-z0-9_.-]*$/i.test(url.hostname) || /^\[[0-9a-f:]+\]$/i.test(url.hostname)));
    return url.origin;
  }));
}

export function allowedUrl(value, origins, base) {
  const url = URL.parse(value, base);
  if (!url || !["http:", "https:"].includes(url.protocol) ||
      url.username || url.password || !origins.has(url.origin)) {
    throw new BrowserIssue("blocked", "origin_denied");
  }
  return url;
}

function validSelector(selector) {
  if (typeof selector === "string") {
    return isString(selector) && !selector.includes(">>");
  }
  if (onlyFields(selector, ["role", "name"]) && isString(selector.role, 64)) {
    return selector.name === undefined || isString(selector.name);
  }
  return ["label", "text", "placeholder", "test_id"].some(key =>
    onlyFields(selector, [key]) && isString(selector[key]));
}

const locatorFields = ["selector", "nth"];
const actions = new Map([
  ["goto", ["url"]],
  ["click", locatorFields],
  ["fill", [...locatorFields, "value", "data_only"]],
  ["press", [...locatorFields, "key"]],
  ["upload", [...locatorFields, "file"]],
  ["visible", locatorFields],
  ["hidden", locatorFields],
  ["text", [...locatorFields, "value"]],
  ["url", ["value"]],
  ["media", locatorFields],
]);

function validateStep(step, ids, origins, initialUrl) {
  const fields = actions.get(step?.op);
  requireValid(fields && onlyFields(step, [...fields, "op", "timeout_ms", "id"]));
  if (step.id !== undefined) {
    requireValid(isString(step.id, 64) && /^[A-Za-z0-9_.-]+$/.test(step.id) && !ids.has(step.id));
    ids.add(step.id);
  }
  if (step.timeout_ms !== undefined) requireValid(timeout(step.timeout_ms));
  if (step.data_only !== undefined) requireValid(step.data_only === true);
  if (fields.includes("selector") && (step.op !== "press" || step.selector !== undefined)) {
    requireValid(validSelector(step.selector));
  }
  if (step.nth !== undefined) {
    requireValid(step.selector !== undefined && Number.isSafeInteger(step.nth) && step.nth >= 0);
  }
  if (step.op === "goto") {
    requireValid(isString(step.url, 16384));
    // Recheck against the actual current URL when following a relative link.
    allowedUrl(step.url, origins, initialUrl);
  }
  if (step.op === "press") requireValid(isString(step.key, 128));
  if (step.op === "upload") {
    requireValid(isString(step.file, 240) && /^[a-zA-Z0-9_-][a-zA-Z0-9_. -]*$/.test(step.file));
  }
  if (fields.includes("value")) {
    requireValid(isString(step.value, 65536) || (step.op === "fill" && step.value === ""));
  }
}

// Check the entire case before opening the first page or producing side effects.
export function parseCase(input, env) {
  let request;
  try {
    request = JSON.parse(input);
  } catch {
    throw new BrowserIssue("error", "invalid_json");
  }
  requireValid(onlyFields(request, ["url", "steps", "timeout_ms", "screenshot"]));
  requireValid(isString(request.url, 16384));
  const { steps = [], timeout_ms = 10000, screenshot = false } = request;
  requireValid(Array.isArray(steps) && steps.length <= 256);
  requireValid(timeout(timeout_ms) && typeof screenshot === "boolean");
  const origins = allowedOrigins(env.AIRSTRIKE_BROWSER_ORIGINS);
  const url = allowedUrl(request.url, origins).href;
  const ids = new Set();
  for (const step of steps) validateStep(step, ids, origins, url);

  const executable = env.AIRSTRIKE_CHROMIUM ?? "/usr/bin/chromium";
  const uploads = env.AIRSTRIKE_UPLOAD_DIR;
  const evidence = env.AIRSTRIKE_EVIDENCE_DIR;
  requireValid(isAbsolute(executable), "invalid_executable");
  if (screenshot && (!evidence || !isAbsolute(evidence))) {
    throw new BrowserIssue("blocked", "evidence_denied");
  }
  if (steps.some(step => step.op === "upload") && (!uploads || !isAbsolute(uploads))) {
    throw new BrowserIssue("blocked", "upload_denied");
  }
  return {
    origins, executable, uploads, evidence, screenshot, timeout_ms,
    steps: [{ op: "open", url }, ...steps],
  };
}
