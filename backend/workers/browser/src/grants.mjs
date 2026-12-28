import { constants, promises as fs } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";
import { allowedUrl, BrowserIssue } from "./protocol.mjs";

// Deny outbound requests by default at the Chromium network layer, including
// redirects which may not trigger a second Playwright route. A private listener
// discards non-allowlisted traffic without forwarding it anywhere.
export async function networkGuard(origins) {
  const sink = createServer(socket => socket.destroy());
  await new Promise((resolve, reject) => {
    sink.once("error", reject);
    sink.listen(0, "127.0.0.1", resolve);
  });
  const rules = [...origins].map(origin => {
    const { protocol, hostname, port } = new URL(origin);
    return protocol + "//" + hostname + ":" + (port || (protocol === "http:" ? 80 : 443));
  });
  return {
    args: [
      "--proxy-server=http://127.0.0.1:" + sink.address().port,
      "--proxy-bypass-list=<-loopback>;" + rules.join(";"),
      "--disable-quic",
      "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
    ],
    close: () => sink.close(),
  };
}

async function watchRedirects(session, page, guard, permitted) {
  // A rejected proxy connection can settle before Playwright sees a second
  // request. Decide from each redirect's Location while Chromium is paused.
  session.on("Fetch.requestPaused", async response => {
    const { requestId, responseStatusCode, responseHeaders, resourceType, request } = response;
    const redirect = [301, 302, 303, 307, 308].includes(responseStatusCode);
    const location = redirect && responseHeaders?.find(h => h.name.toLowerCase() === "location");
    try {
      if (location && !permitted(location.value, request.url)) {
        guard.blocked++;
        if (resourceType === "Document") guard.issue ??= new BrowserIssue("blocked", "origin_denied");
        await session.send("Fetch.failRequest", { requestId, errorReason: "BlockedByClient" });
      } else {
        await session.send("Fetch.continueRequest", { requestId });
      }
    } catch (error) {
      // Navigation may cancel an asset after the pause event but before its
      // acknowledgement. Chromium has already discarded that interception.
      if (page.isClosed() || error.message.endsWith("Invalid InterceptionId.")) return;
      guard.issue ??= new BrowserIssue("error", "network_error");
      await page.close().catch(() => {});
    }
  });
  await session.send("Fetch.enable", { patterns: [{ requestStage: "Response" }] });
}

export async function watchPage(context, page, origins) {
  const guard = { issue: undefined, blocked: 0 };
  const block = code => { guard.issue ??= new BrowserIssue("blocked", code); };
  const permitted = (url, base) => {
    try {
      allowedUrl(url, origins, base);
      return true;
    } catch {
      return false;
    }
  };
  const mainDocument = request => {
    if (!request.isNavigationRequest()) return false;
    // A new tab's first navigation can precede its frame.
    try { return request.frame() === page.mainFrame(); } catch { return false; }
  };

  // A final click can finish before the popup loads or a download response
  // arrives. Observe window creation directly and intercept native download
  // links in an isolated script world, without adding globals to the app.
  const session = await context.newCDPSession(page);
  await watchRedirects(session, page, guard, permitted);
  await session.send("Page.enable");
  await session.send("Runtime.enable");
  session.on("Page.windowOpen", () => block("popup_denied"));
  session.on("Runtime.bindingCalled", ({ name }) => {
    if (name === "denyDownload") block("download_denied");
  });
  const worldName = "airstrike-guard";
  await session.send("Runtime.addBinding", { name: "denyDownload", executionContextName: worldName });
  await session.send("Page.addScriptToEvaluateOnNewDocument", {
    worldName,
    source: `
      window.addEventListener("click", event => {
        if (event.composedPath().some(node => node instanceof HTMLAnchorElement &&
            node.hasAttribute("href") && node.hasAttribute("download"))) {
          event.preventDefault();
          denyDownload("");
        }
      }, true);
    `,
  });

  // A subresource outside the grant is denied and counted. A forbidden
  // navigation, download or popup ends the test with a distinct reason.
  context.on("request", request => {
    if (!permitted(request.url())) {
      guard.blocked++;
      if (request.isNavigationRequest()) block("origin_denied");
    }
  });
  await context.route("**/*", route =>
    !guard.issue && permitted(route.request().url()) ? route.continue() : route.abort("blockedbyclient"));
  context.on("page", popup => {
    block("popup_denied");
    popup.close().catch(() => {});
  });
  page.on("download", download => {
    block("download_denied");
    download.cancel().catch(() => {});
  });
  page.on("framenavigated", frame => {
    if (frame === page.mainFrame() && !permitted(frame.url()) &&
        !frame.url().startsWith("chrome-error:")) block("origin_denied");
  });
  page.on("response", response => {
    if (!mainDocument(response.request())) return;
    if (/^attachment\b/i.test(response.headers()["content-disposition"] ?? "")) {
      block("download_denied");
    } else if (response.status() >= 400) {
      guard.issue ??= new BrowserIssue("fail", "http_status", response.status());
    }
  });
  page.on("requestfailed", request => {
    if (mainDocument(request) && request.failure()?.errorText !== "net::ERR_ABORTED") {
      guard.issue ??= new BrowserIssue("error", "network_error");
    }
  });
  return guard;
}

const contentTypes = new Map(Object.entries({
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif",
  webp: "image/webp", avif: "image/avif", svg: "image/svg+xml",
  mp4: "video/mp4", webm: "video/webm", mp3: "audio/mpeg", wav: "audio/wav",
  txt: "text/plain", json: "application/json", csv: "text/csv", pdf: "application/pdf",
}));

export async function stagedFile(directory, name) {
  let file;
  try {
    if (!constants.O_NOFOLLOW || !(await fs.lstat(directory)).isDirectory()) throw new Error();
    // Input validation already rejects paths. Open once and read the verified
    // descriptor so a changed symlink cannot affect Playwright's later upload.
    file = await fs.open(join(directory, name),
      constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    const stat = await file.stat();
    if (!stat.isFile() || stat.size > 16 * 1024 * 1024) throw new Error();
    const buffer = Buffer.alloc(stat.size);
    const { bytesRead } = await file.read(buffer, 0, stat.size, 0);
    if (bytesRead !== stat.size) throw new Error();
    const mimeType = contentTypes.get(name.split(".").pop().toLowerCase()) ?? "application/octet-stream";
    return { name, mimeType, buffer };
  } catch {
    throw new BrowserIssue("blocked", "upload_denied");
  } finally {
    await file?.close();
  }
}

export async function screenshot(page, directory, timeout) {
  const name = "browser.png";
  try {
    if (!(await fs.lstat(directory)).isDirectory()) throw new Error();
    const bytes = await page.screenshot({
      type: "png", animations: "disabled", timeout,
      mask: [page.locator('input[type="password"]')],
    });
    await fs.writeFile(join(directory, name), bytes, { mode: 0o600, flag: "wx" });
    return name;
  } catch {
    throw new BrowserIssue("error", "screenshot_error");
  }
}
