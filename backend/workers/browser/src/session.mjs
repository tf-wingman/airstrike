import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, errors } from "playwright-core";
import { allowedUrl, BrowserIssue } from "./protocol.mjs";
import { networkGuard, screenshot, stagedFile, watchPage } from "./grants.mjs";
import { fillDataOnly } from "./data-fill.mjs";

function locate(page, selector, nth) {
  let match;
  if (typeof selector === "string") match = page.locator("css=" + selector);
  else if (selector.role) match = page.getByRole(selector.role, { name: selector.name, exact: true });
  else if (selector.text) match = page.getByText(selector.text, { exact: true });
  else if (selector.label) match = page.getByLabel(selector.label, { exact: true });
  else if (selector.placeholder) match = page.getByPlaceholder(selector.placeholder, { exact: true });
  else match = page.getByTestId(selector.test_id);
  return nth === undefined ? match : match.nth(nth);
}

async function waitForMedia(page, match, timeout) {
  const deadline = performance.now() + timeout;
  const remaining = () => Math.max(1, deadline - performance.now());
  // A single-page app may replace a placeholder with an entirely new node.
  // Reacquire the locator on replacement without restarting the deadline.
  do {
    await match.waitFor({ state: "visible", timeout: remaining() });
    const element = await match.elementHandle({ timeout: remaining() });
    let state;
    try {
      state = await page.waitForFunction(node => {
        if (!node.isConnected) return "replaced";
        if (node instanceof HTMLImageElement) return node.complete && node.naturalWidth > 0;
        if (node instanceof HTMLMediaElement) return !node.error && node.readyState >= 2;
        return false;
      }, element, { timeout: remaining() });
      if (await state.jsonValue() === true && await match.isVisible()) return;
    } finally {
      await state?.dispose();
      await element.dispose();
    }
  } while (performance.now() < deadline);
  throw new errors.TimeoutError();
}

async function act(page, step, config) {
  const timeout = step.timeout_ms ?? config.timeout_ms;
  const match = step.selector && locate(page, step.selector, step.nth);
  switch (step.op) {
    case "open":
    case "goto": {
      const url = allowedUrl(step.url, config.origins, page.url());
      const response = await page.goto(url.href, { waitUntil: "domcontentloaded", timeout });
      return response ? { http_status: response.status() } : {};
    }
    case "click":
      return match.click({ timeout });
    case "fill":
      if (step.data_only) return fillDataOnly(match, step.value, timeout);
      return match.fill(step.value, { timeout });
    case "press":
      return match ? match.press(step.key, { timeout }) : page.keyboard.press(step.key);
    case "upload":
      return match.setInputFiles(await stagedFile(config.uploads, step.file), { timeout });
    case "visible":
    case "hidden":
      return match.waitFor({ state: step.op, timeout });
    case "text":
      return match.filter({ hasText: step.value }).waitFor({ state: "visible", timeout });
    case "url":
      return page.waitForURL(url => url.href.includes(step.value), { waitUntil: "domcontentloaded", timeout });
    case "media":
      return waitForMedia(page, match, timeout);
    default:
      throw new BrowserIssue("error", "invalid_case");
  }
}

const ok = { status: "pass", code: "ok" };

function diagnose(error, op) {
  if (error instanceof BrowserIssue) return error.result;
  const navigation = op === "goto" || op === "open";
  if (error instanceof errors.TimeoutError) {
    if (navigation) return { status: "error", code: "navigation_timeout" };
    return { status: "fail", code: "condition_timeout" };
  }
  return { status: "error", code: navigation ? "network_error" : "action_error" };
}

export async function execute(config) {
  const steps = [];
  let browser, proxy, home, guard, artifact, cancelled;
  let result = ok;
  // Playwright's default SIGINT handler exits the process, skipping our cleanup
  // and receipt. Close the browser ourselves to interrupt any pending action.
  const signals = ["SIGINT", "SIGTERM", "SIGHUP"];
  const cancel = () => {
    cancelled ??= new BrowserIssue("error", "cancelled");
    browser?.close().catch(() => {});
  };
  for (const signal of signals) process.on(signal, cancel);
  try {
    proxy = await networkGuard(config.origins);
    // Chromium creates a Unix socket under this path. Keep it short.
    home = await mkdtemp(join(tmpdir(), "as-"));
    if (cancelled) throw cancelled;
    browser = await chromium.launch({
      executablePath: config.executable,
      headless: true,
      chromiumSandbox: true,
      handleSIGINT: false,
      handleSIGTERM: false,
      handleSIGHUP: false,
      env: { HOME: home, TMPDIR: home, PATH: "/usr/bin:/bin", LANG: "C.UTF-8" },
      args: proxy.args,
    });
    if (cancelled) throw cancelled;
    const context = await browser.newContext({
      acceptDownloads: false,
      serviceWorkers: "block",
      viewport: { width: 1280, height: 720 },
      locale: "en-US",
      timezoneId: "UTC",
      reducedMotion: "reduce",
    });
    const page = await context.newPage();
    guard = await watchPage(context, page, config.origins);
    for (const [index, step] of config.steps.entries()) {
      const start = performance.now();
      let receipt;
      try {
        if (guard.issue) throw guard.issue;
        const details = await act(page, step, config);
        if (guard.issue) throw guard.issue;
        receipt = { ...ok, ...details };
      } catch (error) {
        result = receipt = diagnose(cancelled ?? guard.issue ?? error, step.op);
      }
      steps.push({
        index, id: step.id, op: step.op,
        duration_ms: Math.round(performance.now() - start),
        ...receipt,
      });
      if (receipt.status !== "pass") break;
    }
    if (config.screenshot && ["pass", "fail"].includes(result.status)) {
      artifact = await screenshot(page, config.evidence, config.timeout_ms);
    }
    if (guard.issue) result = guard.issue.result;
  } catch (error) {
    result = error instanceof BrowserIssue
      ? error.result : { status: "error", code: "browser_unavailable" };
  } finally {
    try {
      try {
        await browser?.close();
      } finally {
        if (home) await rm(home, { recursive: true, force: true, maxRetries: 2 });
      }
      if (cancelled) result = cancelled.result;
    } catch {
      result = { status: "error", code: "cleanup_error" };
    }
    proxy?.close();
    for (const signal of signals) process.off(signal, cancel);
  }
  return { ...result, steps, screenshot: artifact, blocked_requests: guard?.blocked ?? 0 };
}
