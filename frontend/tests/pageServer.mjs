// A made-up server for pages a bot shared. It keeps the line the page and the server agreed on for
// GET and HEAD /api/attachments/:id/page, over real HTTP, and the browser itself applies the rule.
import http from 'node:http';

export const RULE = "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";

/**
 * `files`: id -> { name, html, by: 'bot' | 'you' }. `answer(id, req, res)` may answer first (true: it did), for a server
 * that is older, slow or broken. Everything asked for is in `asked`.
 */
export async function pageServer(files, answer = () => false) {
  const asked = [], refused = [];
  const server = http.createServer(async (req, res) => {
    asked.push({ method: req.method, path: req.url, dest: req.headers['sec-fetch-dest'] ?? '' });
    const id = /^\/api\/attachments\/([^/]+)\/page$/.exec(req.url)?.[1];
    if (await answer(id, req, res)) return;
    const file = files[id];
    if (!file || file.by !== 'bot' || !/\.html?$/i.test(file.name)) {
      res.writeHead(404, { 'content-type': 'application/json' }).end('{"error":"not found"}');
      return;
    }
    // No browser says what it wants a page for over plain http from another machine: then nobody gets it.
    if (!req.headers['sec-fetch-dest']) {
      res.writeHead(409, { 'content-type': 'application/json' }).end(req.method === 'HEAD' ? undefined : '{"error":"not here","code":"no_frame"}');
      return;
    }
    res.writeHead(200, {
      'content-type': 'text/html; charset=utf-8', 'x-content-type-options': 'nosniff', 'referrer-policy': 'no-referrer', 'content-security-policy': RULE,
      ...(req.headers['sec-fetch-dest'] === 'iframe' ? {} : { 'content-disposition': `attachment; filename="${file.name}"` }),
    });
    res.end(req.method === 'HEAD' ? undefined : file.html);
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  return {
    asked,
    refused,
    url: `http://127.0.0.1:${server.address().port}`,
    close: () => new Promise((r) => { server.closeAllConnections(); server.close(r); }),
  };
}

/**
 * Sends the app's page requests in `page` to this server, and every other site's to `outside`, a list of addresses.
 * `plain`: as over plain http from another machine, where no browser sends `Sec-Fetch-*`.
 */
export async function usePageServer(page, server, outside = [], { plain = false } = {}) {
  await page.route((url) => url.hostname !== 'localhost', (route) => {
    outside.push(route.request().url());
    return route.fulfill({ contentType: 'text/html', body: '<p id="outside">Another site</p>' });
  });
  await page.route(/\/api\/attachments\/[^/]+\/page(#.*)?$/, async (route) => {
    const r = route.request();
    // The browser adds Sec-Fetch-Dest only after this point, so it is said here: a frame's page, or the app's own look.
    const headers = { ...r.headers(), ...(!plain && { 'sec-fetch-dest': r.isNavigationRequest() && r.frame().parentFrame() ? 'iframe' : 'empty' }) };
    try {
      await route.fulfill({ response: await route.fetch({ url: server.url + new URL(r.url()).pathname, headers, maxRedirects: 0 }) });
    } catch {
      if (!page.isClosed()) await route.abort().catch(() => {});
    }
  });
  // A link in the page to any other address of kwant's: the server refuses it (403), and the browser still reports a load.
  await page.route((url) => url.hostname === 'localhost' && url.pathname.startsWith('/api/') && !url.pathname.endsWith('/page'), (route) => {
    const r = route.request();
    if (!r.isNavigationRequest() || !r.frame().parentFrame()) return route.fallback();
    server.refused.push(new URL(r.url()).pathname);
    return route.fulfill({ status: 403, contentType: 'application/json', body: '{"error":"not from a frame"}' });
  });
  return outside;
}
