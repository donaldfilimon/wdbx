// Standalone offline Playwright check after bun run build. Only a fresh
// disposable profile under the supplied scratch directory is ever opened.
import { driveIdle } from './idle-driver';
import fixture from '../conformance/trace-idle-v1.json';
import support from '../conformance/support-context-v1.json';
import { chromium } from '@playwright/test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

const {
  values: { profile },
} = parseArgs({ options: { profile: { type: 'string' } } });
assert(profile, 'Pass --profile <disposable scratch directory>');
const origin = 'http://127.0.0.1';
const assets = 'dist/client/_next/static';
async function select(dir, pattern) {
  const names = (await readdir(dir)).filter((n) => pattern.test(n));
  assert.equal(
    names.length,
    1,
    'Expected one current built asset for ' + pattern,
  );
  return names[0];
}
const worker =
  '/_next/static/' + (await select(assets, /^kernel-worker-[\w-]+\.js$/));
const wasm =
  '/_next/static/media/' +
  (await select(assets + '/media', /^specimen_wasm\.[\w-]+\.wasm$/));
const clientName = await select(assets + '/chunks', /^studio-[\w-]+\.js$/);
const client = await readFile(join(assets, 'chunks', clientName), 'utf8');
assert.ok(
  client.includes(worker) && client.includes(wasm),
  'Unexpected Studio asset URLs',
);
const bytes = await readFile('dist/client' + wasm);
assert.ok(
  bytes.equals(await readFile('lib/specimen/wasm/specimen_wasm.wasm')),
  'Rebuild Studio after build:wasm',
);
const build = await Bun.build({
  entrypoints: ['tests/worker-probe.js'],
  target: 'browser',
  format: 'esm',
});
if (!build.success)
  throw new AggregateError(build.logs, 'browser probe bundle failed');
assert.equal(build.outputs.length, 1);
const files = new Map([
  [
    '/',
    ['text/html', '<!doctype html><title>Offline Studio worker test</title>'],
  ],
  ['/probe.js', ['application/javascript', await build.outputs[0].text()]],
  [worker, ['application/javascript', await readFile('dist/client' + worker)]],
  [wasm, ['application/wasm', bytes]],
]);
const unexpected = [];
const scratch = await mkdtemp(join(profile, 'studio-worker-'));
let context;
try {
  context = await chromium.launchPersistentContext(scratch, {
    channel: 'chrome',
    headless: true,
    offline: true,
    serviceWorkers: 'block',
  });
  await context.route('**/*', async (route) => {
    const url = new URL(route.request().url());
    const hit = url.origin === origin && files.get(url.pathname);
    if (!hit) {
      unexpected.push(url.pathname);
      await route.abort();
      return;
    }
    const [contentType, body] = hit;
    await route.fulfill({ contentType, body });
  });
  console.log(
    'Offline Chromium',
    context.browser().version(),
    clientName,
    worker,
    wasm,
  );
  async function replay(enabled, run) {
    const page = await context.newPage();
    const workers = [],
      errors = [];
    let timer;
    page.on('worker', (w) => workers.push(w.url()));
    page.on('pageerror', (e) => errors.push(e.message));
    try {
      await page.goto(origin);
      await page.evaluate(
        async (options) => (await import('/probe.js')).start(options),
        { worker, wasm, enabled },
      );
      const deadline = new Promise((_, reject) => {
        timer = setTimeout(
          () => reject(Error('Studio worker did not settle')),
          30000,
        );
      });
      const result = await Promise.race([run(page), deadline]);
      assert.deepEqual(errors, []);
      assert.ok(workers.every((url) => url === origin + worker));
      assert.equal(workers.length, enabled ? result.starts : 0);
      return result;
    } finally {
      clearTimeout(timer);
      await page.close();
    }
  }
  const race = await replay(true, (page) =>
    page.evaluate(async () => (await import('/probe.js')).overlap()),
  );
  console.log('overlap', JSON.stringify(race));
  assert.deepEqual(race, {
    outcomes: ['AbortError', 'AbortError'],
    starts: 2,
    answer: '4',
    jobs: ['cycle', 'review', 'cycle'],
  });
  const recovery = await replay(true, (page) =>
    page.evaluate(async () => (await import('/probe.js')).recover()),
  );
  console.log('recovery', JSON.stringify(recovery));
  assert.deepEqual(recovery, {
    starts: 1,
    jobs: ['review', 'cycle', 'review'],
    stopped: 'AbortError',
    invalid: 'DataCloneError',
    trap: 'Trap',
    answer: '4',
  });
  async function exercise(page) {
    const { chapters, s18 } = await page.evaluate(async () =>
      (await import('/probe.js')).prepare(),
    );
    const s37 = [];
    const schedule = await driveIdle(async (mode) => {
      const row = await page.evaluate(
        async (mode) => (await import('/probe.js')).idle(mode),
        mode,
      );
      s37.push(row);
    });
    const transport = await page.evaluate(async () =>
      (await import('/probe.js')).traffic(),
    );
    return { ...transport, observations: { chapters, s18, s37, schedule } };
  }
  const inline = await replay(false, exercise);
  const dispatched = await replay(true, exercise);
  assert.deepEqual(inline.jobs, []);
  assert.equal(inline.starts, 0);
  assert.equal(dispatched.starts, 1);
  assert.deepEqual(dispatched.jobs, [
    ...Array(9).fill('cycle'),
    ...Array(4).fill('review'),
  ]);
  assert.deepEqual(dispatched.observations, inline.observations);
  assert.deepEqual(dispatched.observations.s18, fixture.S18.expected);
  assert.deepEqual(dispatched.observations.s37, fixture.S37.expected);
  assert.deepEqual(dispatched.observations.schedule, fixture.S37.schedule);
  for (const enabled of [false, true]) {
    const wave = await replay(enabled, (page) =>
      page.evaluate(async () => {
        const probe = await import('/probe.js');
        const observed = await probe.activeScans();
        return { ...probe.traffic(), observed };
      }),
    );
    assert.deepEqual(wave, {
      starts: enabled ? 1 : 0,
      jobs: enabled ? ['cycle'] : [],
      observed: [[256, 512, 768, 1002], 1002, 0, 'n1001', 'Answer 1001'],
    });
    console.log('active-scans-v1', JSON.stringify(wave));
    const result = await replay(enabled, (page) =>
      page.evaluate(async () => {
        const probe = await import('/probe.js');
        const observations = await probe.supportCases();
        return { ...probe.traffic(), observations };
      }),
    );
    assert.equal(result.starts, enabled ? 1 : 0);
    assert.deepEqual(
      result.jobs,
      enabled ? Array(support.cases.length).fill('cycle') : [],
    );
    assert.deepEqual(result.observations, support.expected);
    console.log(
      enabled ? 'worker' : 'inline',
      'support-context-v1',
      JSON.stringify(result.observations),
    );
  }
  assert.deepEqual(unexpected, []);
  console.log('worker-transport-v1 inline', JSON.stringify(inline));
  console.log('worker-transport-v1 worker', JSON.stringify(dispatched));
} finally {
  try {
    await context?.close();
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}
