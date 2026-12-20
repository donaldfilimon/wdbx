import { resolve, sep } from 'node:path';

// Regular suites keep their preview and work/ defaults. Opt in to a fresh
// built application and a private output directory for an offline replay.
export const origin = 'http://127.0.0.1';
const profile = process.env.STUDIO_TEST_PROFILE;
export const offline = Boolean(profile);
export const base = offline
  ? origin
  : (process.env.STUDIO_URL ?? 'http://localhost:3000');
export const out = profile
  ? resolve(profile) + sep
  : new URL('../work/', import.meta.url).pathname;

export async function routeOfflineStudio(context) {
  await context.setOffline(true);
  const unexpected = [];
  const modules = new Set();
  globalThis.fetch = async () => {
    throw Error('No network access in the offline Studio replay');
  };
  const server = (await import('../dist/server/index.js')).default;
  async function routeStudio(route) {
    const req = route.request();
    const url = new URL(req.url());
    const path = url.pathname;
    if (url.origin !== origin || req.method() !== 'GET') {
      unexpected.push(path);
      return route.abort();
    }
    if (path.startsWith('/_next/static/') || path === '/favicon.svg') {
      if (path.endsWith('.wasm')) modules.add(path);
      return route.fulfill({ path: 'dist/client' + path });
    }
    if (path === '/' || path === '/index.rsc') {
      const res = await server.fetch(
        new Request(req.url(), { headers: req.headers() }),
        {},
        {
          waitUntil: (p) => p.catch((error) => unexpected.push(error.message)),
        },
      );
      return route.fulfill({
        status: res.status,
        headers: Object.fromEntries(res.headers),
        body: Buffer.from(await res.arrayBuffer()),
      });
    }
    unexpected.push(path);
    return route.abort();
  }

  await context.route('**/*', routeStudio);
  return { modules, unexpected };
}
