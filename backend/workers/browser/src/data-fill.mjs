import { BrowserIssue } from "./protocol.mjs";

// This fixed function runs synchronously on the one node resolved by Playwright.
// A second locator.fill() could resolve a different node, follow a label to its
// control or direct keystrokes to a field that stole focus.
function writeData(node, value) {
  function sensitive(text) {
    // Keep short credential terms recognizable in OTPCode and pin1.
    const words = text.normalize("NFKC").replace(/([A-Z])([A-Z][a-z])/g, "$1 $2")
      .replace(/([a-z])([A-Z])/g, "$1 $2").replace(/([a-zA-Z])([0-9])/g, "$1 $2")
      .toLowerCase().replace(/[^a-z0-9]+/g, " ");
    const name = words.replaceAll(" ", "");
    return /\b(pw|pwd|pin|otp|totp|mfa|2fa|cvv|cvc|ssn|auth|key|sig)\b/.test(words) ||
      /password|passcode|passphrase|passwd|passkey|credential|secret|token|cookie|authorization|bearer|signature/.test(name) ||
      /apikey|accesskey|privatekey|securitykey|sessionid|username|email|login|signin|webauthn/.test(name) ||
      /onetime|pincode|verificationcode|recoverycode|securitycode|creditcard|cardnumber|ccnumber/.test(name);
  }

  function permitted() {
    if (!node.isConnected || node.matches(":disabled, :read-only") ||
        node.closest('[inert], [aria-disabled="true"], [aria-readonly="true"]') ||
        !node.checkVisibility({ opacityProperty: true, visibilityProperty: true }) ||
        getComputedStyle(node).webkitTextSecurity !== "none") return false;
    if (node instanceof HTMLInputElement) {
      const type = node.getAttribute("type")?.toLowerCase() || "text";
      if (!["text", "search"].includes(type) || node.type !== type) return false;
    } else if (!(node instanceof HTMLTextAreaElement)) {
      if (!node.matches("div[contenteditable], span[contenteditable], p[contenteditable]") ||
          !node.isContentEditable || node.parentElement?.isContentEditable ||
          node.closest("label") || node.querySelector("input, textarea, select, button, [contenteditable]")) return false;
    }
    const autocomplete = node.getAttribute("autocomplete")?.trim().toLowerCase();
    if (autocomplete && !["off", "on"].includes(autocomplete)) return false;
    const attributes = ["id", "name", "placeholder", "title", "aria-label", "aria-labelledby",
      "aria-placeholder", "data-testid", "data-name", "data-field"];
    if (attributes.some(key => sensitive(node.getAttribute(key) ?? ""))) return false;
    if (Array.from(node.labels ?? []).some(label => sensitive(label.textContent))) return false;
    const labelledBy = node.getAttribute("aria-labelledby")?.trim();
    if (labelledBy) {
      for (const id of labelledBy.split(/\s+/)) {
        const label = node.getRootNode().getElementById(id);
        if (!label || sensitive(label.textContent)) return false;
      }
    }
    return true;
  }

  if (!permitted()) return false;
  node.focus();
  // Focus handlers can replace, redirect or reclassify a field synchronously.
  if (node.getRootNode().activeElement !== node || !permitted()) return false;
  if (node instanceof HTMLInputElement || node instanceof HTMLTextAreaElement) {
    const proto = node instanceof HTMLInputElement ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    // Use the DOM setter so controlled components can observe the input event.
    Object.getOwnPropertyDescriptor(proto, "value").set.call(node, value);
  } else {
    node.textContent = value;
  }
  node.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, inputType: "insertText" }));
  return true;
}

export async function fillDataOnly(match, value, timeout) {
  try {
    if (await match.evaluate(writeData, value, { timeout }) === true) return;
  } catch (error) {
    if (!error.message.includes("strict mode violation")) throw error;
  }
  throw new BrowserIssue("blocked", "field_denied");
}
