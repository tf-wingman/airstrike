#!/usr/bin/env node
import { BrowserIssue, exitCodes, maxInput, parseCase } from "../src/protocol.mjs";

async function readInput() {
  const chunks = [];
  let length = 0;
  for await (const chunk of process.stdin) {
    length += chunk.length;
    // Drain an oversized request so its author can still collect the receipt.
    if (length <= maxInput) chunks.push(chunk);
  }
  if (length > maxInput) throw new BrowserIssue("error", "input_too_large");
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(Buffer.concat(chunks));
  } catch {
    throw new BrowserIssue("error", "invalid_json");
  }
}

async function main() {
  // Keep debug and inspector output off the protocol channel, even in a
  // developer shell. Chromium itself receives an isolated environment.
  delete process.env.DEBUG;
  delete process.env.PWDEBUG;
  try {
    const config = parseCase(await readInput(), process.env);
    const { execute } = await import("../src/session.mjs");
    return await execute(config);
  } catch (error) {
    if (error instanceof BrowserIssue) return { ...error.result, steps: [] };
    return { status: "error", code: "worker_unavailable", steps: [] };
  }
}

const result = await main();
process.exitCode = exitCodes[result.status];
process.stdout.write(JSON.stringify(result) + "\n");
