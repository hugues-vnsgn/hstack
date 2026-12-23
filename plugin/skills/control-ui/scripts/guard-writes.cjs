// Playwright MCP evaluates this file as one expression, so it has no second statement and no final semicolon.
(typeof module === "object" ? module : {}).exports = async function guardWrites(target) {
  const start = target.context ? target.context() : target;
  const browser = start.browser ? start.browser() : start;
  const owner = browser ?? start;
  const guard = (owner.writeGuard ??= {
    log: [],
    allowed: new Set(),
    allow: (...writes) => writes.forEach((write) => guard.allowed.add(write)),
  });
  const record = (verdict, write) => {
    const entry = { verdict, write };
    guard.log.push(entry);
    return entry;
  };

  const install = async (context) => {
    if (context.writeGuard) return context;
    context.writeGuard = guard;
    const entries = new Map();
    const isWrite = (request) => !["GET", "HEAD", "OPTIONS"].includes(request.method());
    const entryFor = (request) => {
      if (!entries.has(request)) entries.set(request, record("MAYBE SENT", `${request.method()} ${request.url()}`));
      return entries.get(request);
    };
    context.on("request", (request) => isWrite(request) && entryFor(request));
    await context.route("**/*", (route, request) => {
      if (!isWrite(request)) return route.fallback();
      const entry = entryFor(request);
      if (!guard.allowed.has(entry.write)) return route.abort("blockedbyclient");
      entry.verdict = "ALLOWED";
      return route.fallback();
    });
    // A closing page can release a request that the guard aborted, so only the browser's own report proves the block.
    context.on("requestfailed", (request) => {
      const blocked = request.failure()?.errorText.startsWith("net::ERR_BLOCKED_BY_CLIENT");
      if (isWrite(request) && blocked) entryFor(request).verdict = "BLOCKED";
    });
    await context.routeWebSocket(/.*/, (socket) => {
      const server = socket.connectToServer();
      const write = `WS ${socket.url()}`;
      socket.onMessage((message) => {
        const isAllowed = guard.allowed.has(write);
        record(isAllowed ? "ALLOWED" : "BLOCKED", write);
        if (isAllowed) server.send(message);
      });
    });
    await context.addInitScript(() => {
      // Playwright cannot route these, or not reliably.
      for (const api of ["SharedWorker", "WebSocketStream", "WebTransport", "fetchLater"]) delete window[api];
      delete Navigator.prototype.serviceWorker;
      // A save sent while the page leaves escapes the route and the log.
      for (const type of ["visibilitychange", "pagehide", "unload"])
        window.addEventListener(type, (event) => event.stopImmediatePropagation(), true);
      // A beacon or a keepalive request outlives its page. A plain fetch ends with it.
      const { fetch } = window;
      window.fetch = (input, init) =>
        (init?.keepalive ?? input?.keepalive)
          ? fetch(new Request(input, init), { keepalive: false })
          : fetch(input, init);
      Navigator.prototype.sendBeacon = (url, body) => {
        fetch(url, { method: "POST", body, credentials: "include" }).catch(() => {});
        return true;
      };
    });
    // A service worker that a saved profile kept from an earlier visit would send the page's requests past the route.
    const bypassServiceWorker = async (page) => {
      const session = await context.newCDPSession(page);
      await session.send("Network.enable");
      await session.send("Network.setBypassServiceWorker", { bypass: true });
    };
    context.on("page", (page) => bypassServiceWorker(page).catch(() => {}));
    for (const page of context.pages()) await bypassServiceWorker(page).catch(() => {});
    return context;
  };

  for (const context of browser ? browser.contexts() : [start]) await install(context);
  if (browser && !browser.guardsNewContexts) {
    browser.guardsNewContexts = true;
    const newContext = browser.newContext.bind(browser);
    browser.newContext = async (options) => install(await newContext(options));
  }
  return guard;
}
