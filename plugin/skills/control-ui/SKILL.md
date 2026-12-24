---
name: control-ui
description: Build or adapt a local browser/CDP harness to drive and inspect a web, IDE, or Electron UI. Use for local UI verification, screenshots, accessibility snapshots, perf profiles, visual diffs, or reproducing UI bugs.
disable-model-invocation: true
---

## Host invocation contract

Before tools, read [host contract](../../adapters/host.md) in full, then apply.
The host contract governs how this skill reaches any sibling dependency.

# Control UI

Use local browser automation to verify UI behavior with evidence. First reuse the repo's own Playwright, browser, or Electron harness if it exists; otherwise assemble a temporary local harness around the app's dev server or Chromium debug port.

## What It Is Used For

- Reproducing UI bugs that depend on real browser focus, keyboard input, scrolling, resizing, or rendering.
- Verifying visual or accessibility changes with screenshots and snapshots.
- Checking local web, IDE, or Electron behavior before shipping.
- Capturing console logs, network logs, CPU profiles, traces, or heap snapshots.
- Creating before/after evidence for `verify-this`.

## Setup Pattern

1. Start the app locally using the repo's documented dev command.
2. Discover existing local harnesses: Playwright tests, Cypress specs, Storybook, browser scripts, Electron launch scripts, or snapshot tools.
3. For a web app, connect to the local URL with the existing browser tooling.
4. For Electron/Chromium, enable a remote debugging port when supported.
5. Select the correct page by stable app markers, not by tab order alone.
6. Prefer accessibility roles, labels, and stable `data-*` selectors over coordinates.

## Generic Web Harness

Use the repo's installed browser tooling when possible. If the repo already has Playwright, a minimal one-off probe looks like:

```javascript
import { chromium } from "playwright";

const browser = await chromium.launch();
// If the backend may be live, install the write guard here. See Live Backend.
const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
await page.goto("http://127.0.0.1:<port>");
await page.getByRole("button", { name: /submit/i }).click();
await page.screenshot({ path: "/tmp/ui-harness-after.png", fullPage: true });
await browser.close();
```

Do not add Playwright as a project dependency just for this probe unless the user asks. Prefer existing dev dependencies or external browser tools already available in the environment.

## Generic CDP Harness

For Electron or a Chromium app launched with `--remote-debugging-port=<port>`, connect over CDP:

```javascript
import { chromium } from "playwright";

const browser = await chromium.connectOverCDP("http://127.0.0.1:<debug-port>");
const pages = browser.contexts().flatMap((context) => context.pages());
let page;
for (const candidate of pages) {
  if (await candidate.locator("<app-root-selector>").count()) {
    page = candidate;
    break;
  }
}

if (!page) {
  console.log(await Promise.all(pages.map(async (p) => ({
    title: await p.title(),
    url: p.url(),
  }))));
  throw new Error("No matching app page found");
}

await page.screenshot({ path: "/tmp/ui-harness-cdp.png", fullPage: true });
await browser.close();
```

Replace `<app-root-selector>` with a stable marker from the current repo, such as a root app node, landmark, or product-specific `data-*` attribute.

## Live Backend

A local page can talk to a live backend. If this one does, or you cannot tell, follow these rules:

- Every request that is not GET, HEAD or OPTIONS is a write until the server code proves otherwise. A name or a label is no proof.
- A yes given in advance names each write by exact method and path, including the login request. A table that calls a write safe by inference is no yes. For GraphQL, RPC or a socket, one address carries every operation, so say so when you ask.
- Install the write guard before the first navigation. It logs each write it sees and aborts those without a yes, in every context and page of the browser, also ones you open later. Use Chromium, because no other browser was tried.

```javascript
import guardWrites from "<skill dir>/scripts/guard-writes.cjs"; // <skill dir> holds this file

const guard = await guardWrites(browser); // or a context or a page
guard.allow("POST https://api.example.com/session"); // the full URL with its query, or "WS <socket URL>"
console.log(guard.log);
```

A yes that comes mid-run is one more `guard.allow(...)`, and the log keeps its lines.

**In Playwright MCP,** copy the file into the workspace, because MCP refuses files outside it. Call `browser_run_code_unsafe` with `filename` set to the copy before `browser_navigate`, then delete the copy. Later calls use `async (page) => page.context().writeGuard.allow("...")` and `async (page) => page.context().writeGuard.log`. Closing the browser drops the guard and its log, so read the log first and install the guard again. If your browser tool cannot run Playwright code, as in Chrome DevTools MCP, use your own Playwright script.

**Read the log like this:**

- `BLOCKED`: the browser confirmed that the write was stopped.
- `ALLOWED`: it had a yes, and the guard let it through.
- `MAYBE SENT`: the guard cannot know, so treat it as sent. This happens to the target of a redirect, to a request that a later `route()` handler took without `fallback()`, and to one still held when its page closed. Wait a second before you leave or close a page, so that its lines change to `BLOCKED`. A write sent just before a close can go out, even without a line.

**The guard is blind to some writes,** and this list may be incomplete: a GET that writes, a socket from a worker, your own calls such as `context.request` or `curl`, a tab that was open before the guard, and an old service worker in a saved profile when the app opens a popup. If a tab is already open on the app, ask the user before you touch it. The guard also turns off service workers, shared workers, WebTransport and handlers that run as a page hides or unloads. It logs nothing for them, and you cannot check such a feature under it. It sends beacons and keepalive requests as plain fetches, so one sent as the page leaves can be lost even with a yes.

**In the final status,** never write "no data was written". List every log line with its verdict, or write "the guard saw no write". Then name each blind spot that the app's source does not rule out. Replace a token or other secret in a URL with `***`. Without a guard, say that writes were not checked.

## Interaction Loop

1. Capture a page snapshot or screenshot before acting.
2. Choose a target from the latest page structure.
3. Perform exactly one structural action: click, type, keypress, drag, scroll, navigate, or resize.
4. Capture a fresh snapshot/screenshot.
5. Verify the expected state change.
6. Save artifacts for before/after comparisons when the user asked for proof.

## CDP Capabilities

Use raw CDP only when higher-level browser APIs are insufficient:

- Performance: CPU profiles, traces, paint flashing, FPS meter, layout shift inspection.
- Memory: heap snapshots and forced GC for leak investigations.
- Network: request blocking, throttling, cache disablement, request/response logs.
- Rendering: viewport changes, color scheme emulation, reduced motion, accessibility checks.
- Debugging: console streaming, exception capture, DOM snapshots.

## Page Selection

When multiple app windows/tabs share a debug port:

- Prefer a positive marker for the surface under test, such as an app root selector.
- Use a negative marker to avoid the wrong surface when necessary.
- If no page matches, list available page titles and URLs instead of guessing.

## Guardrails

- Do not rely on stale element references after navigation or structural changes.
- Avoid coordinate clicks unless a fresh screenshot was captured immediately before the click.
- Keep test data local and disposable.
- Before any action that may write to the server (save, submit, delete, approve, or typing into an existing record), stop and get a yes from the user. If you are a worker, the coordinator can pass on the user's yes, but cannot give its own. [Live Backend](#live-backend) says what counts as a write and as a yes.
- To log in, get the user's yes in the same way before you read credentials from the project's secret file (for example `.env`). Fill the form with code that never prints, returns or logs them, and never put them in tool arguments. If no secret file exists, ask the user to log in in the browser, then continue.
- Do not store screenshots or heap snapshots from privacy-sensitive workspaces unless the user explicitly agrees.
- Do not hard-code selectors, ports, or script paths from another repository. Discover the current repo's local app markers.
- Clean up dev servers, debug sessions, and temp profiles when done.
