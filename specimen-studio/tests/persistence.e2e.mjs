// Exercise the real Studio page and its IndexedDB through cold Chrome launches.
// Route the built application in process. No preview port or external service.
import { chromium, expect } from '@playwright/test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { origin, routeOfflineStudio } from './offline-studio.mjs';
import { storedWorkspace } from './stored-workspace.mjs';

const {
  values: {
    profile,
    screenshot,
    interrupt,
    idle,
    history,
    exchange,
    replacement,
  },
} = parseArgs({
  options: {
    profile: { type: 'string' },
    screenshot: { type: 'string' },
    interrupt: { type: 'boolean' },
    idle: { type: 'boolean' },
    history: { type: 'boolean' },
    exchange: { type: 'boolean' },
    replacement: { type: 'boolean' },
  },
});
assert(
  profile,
  'Pass --profile <scratch directory> for disposable child profiles',
);
const root = await mkdtemp(join(profile, 'cold-studio-'));
const savedName = 'Harbor notebook';
const prompt = 'harbor beacon';
const answer = 'Two amber lights above the west jetty.';
const nodeName = 'West jetty';
const button = (page, name) => page.getByRole('button', { name, exact: true });
const field = (page, name) => page.getByLabel(name, { exact: true });
const stored = (page) =>
  page.getByText('Stored on this device', { exact: true });
const panel = (page, view) =>
  page
    .locator('nav[aria-label="Main navigation"] a[href="?view=' + view + '"]')
    .click();
const settings = (page) => page.locator('a[href="?view=settings"]').click();

async function launch(name, phase, exercise, prepare) {
  const context = await chromium.launchPersistentContext(join(root, name), {
    channel: 'chrome',
    headless: true,
    offline: true,
    serviceWorkers: 'block',
    viewport: { width: 1728, height: 1200 },
    reducedMotion: 'reduce',
  });
  const errors = [];
  try {
    const { modules, unexpected } = await routeOfflineStudio(context);
    const page = context.pages()[0] ?? (await context.newPage());
    page.setDefaultTimeout(10000);
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('console', (msg) => {
      if (msg.type() === 'error') errors.push(msg.text().slice(0, 180));
    });
    await prepare?.(page);
    await page.goto(origin);
    await expect(stored(page)).toBeVisible({ timeout: 15000 });
    const result = await exercise(page);
    const wasm = [...modules].filter((path) =>
      /\/specimen_wasm\.[\w-]+\.wasm$/.test(path),
    );
    assert.equal(wasm.length, 1, 'Expected the built Studio WASM module');
    const built = await readFile('dist/client' + wasm[0]);
    const current = await readFile('lib/specimen/wasm/specimen_wasm.wasm');
    assert.ok(built.equals(current), 'Rebuild Studio after changing WASM');
    assert.deepEqual(errors, []);
    assert.deepEqual(unexpected, []);
    console.log('cold-studio-v1', phase, context.browser().version());
    return result;
  } catch (e) {
    console.error('Studio phase', phase, { errors });
    throw e;
  } finally {
    await context.close();
  }
}

async function fresh(page) {
  await expect(page.locator('.specimen-name')).toContainText('Specimen 001');
  await expect
    .poll(async () => (await storedWorkspace(page)).active?.name)
    .toBe('Specimen 001');
  const state = await storedWorkspace(page);
  assert.equal(state.active.history.length, 0);
  assert(!state.active.nodes.some((n) => n.name === nodeName));
  return state;
}
async function run(page, input = prompt) {
  await field(page, 'Prompt your specimen').fill(input);
  await button(page, 'Run cycle').click();
  await expect
    .poll(() =>
      page
        .workers()
        .some((w) =>
          /^\/_next\/static\/kernel-worker-[\w-]+\.js$/.test(
            new URL(w.url()).pathname,
          ),
        ),
    )
    .toBe(true);
}
async function teach(page) {
  const initial = await fresh(page);
  await settings(page);
  await field(page, 'Specimen name').fill(savedName);
  await field(page, 'Vote threshold').fill('70');
  await button(page, 'Save settings').click();
  await expect(page.locator('.toast')).toContainText('Settings saved');
  await panel(page, 'nodes');
  await button(page, 'Add pattern').click();
  await field(page, 'Node name').fill(nodeName);
  await field(page, 'Original pattern').fill(prompt);
  await field(page, 'Response or action').fill(answer);
  await button(page, 'Teach pattern').click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await panel(page, 'studio');
  await expect(page.locator('.specimen-name')).toContainText(savedName);
  await run(page);
  await expect(page.locator('.answer-text')).toHaveText(answer);
  await expect
    .poll(async () => (await storedWorkspace(page)).active.history.length)
    .toBe(1);
  await expect(stored(page)).toBeVisible();
  const saved = await storedWorkspace(page);
  const active = saved.active;
  assert.equal(active.name, savedName);
  assert.equal(active.settings.voteThreshold, 70);
  assert.equal(active.nodes.length, initial.active.nodes.length + 1);
  const learned = active.nodes.find((n) => n.name === nodeName);
  assert.equal(learned.entries[0].pattern, prompt);
  assert.equal(learned.entries[0].alternatives[0].action, answer);
  assert.equal(active.history[0].input, prompt);
  assert.equal(active.history[0].segments[0].text, answer);
  assert.deepEqual(active.history[0].segments[0].contributors, [learned.ref]);
  assert.deepEqual(saved.network, initial.network);
  console.log(
    'saved',
    active.name,
    initial.active.nodes.length,
    active.nodes.length,
    active.history.length,
  );
  return saved;
}

async function verifySaved(page, expected) {
  await expect(page.locator('.specimen-name')).toContainText(savedName);
  await expect(page.locator('.answer-text')).toHaveText(answer);
  await expect(stored(page)).toBeVisible();
  assert.deepEqual(await storedWorkspace(page), expected);
}

async function checkTopology(page) {
  const result = await page.locator('.topology').evaluate((canvas) => {
    const bounds = canvas.getBoundingClientRect();
    const items = [...canvas.querySelectorAll('.graph-node,.orchestrator')];
    const issues = [];
    for (const [i, item] of items.entries()) {
      const a = item.getBoundingClientRect();
      const name = item.textContent.trim();
      const label = item.querySelector('.node-label');
      if (label && label.scrollWidth > label.clientWidth + 1)
        issues.push(name + ' truncated');
      if (
        a.left < bounds.left - 1 ||
        a.right > bounds.right + 1 ||
        a.top < bounds.top - 1 ||
        a.bottom > bounds.bottom + 1
      )
        issues.push(name + ' outside');
      for (const other of items.slice(i + 1)) {
        const b = other.getBoundingClientRect();
        if (
          a.left < b.right &&
          a.right > b.left &&
          a.top < b.bottom &&
          a.bottom > b.top
        )
          issues.push(name + ' overlaps ' + other.textContent.trim());
      }
    }
    return {
      width: bounds.width,
      height: bounds.height,
      items: items.length,
      issues,
    };
  });
  console.log('restored topology', JSON.stringify(result));
  assert.equal(result.items, 17);
  assert.deepEqual(result.issues, []);
}

async function rejectAndDiscard(page, saved) {
  await verifySaved(page, saved);
  await button(page, 'Inspect ' + nodeName).click();
  const inspector = page.locator('.inspector');
  await expect(
    inspector.getByRole('heading', { name: nodeName, exact: true }),
  ).toBeVisible();
  await expect(inspector).toContainText(prompt);
  await expect(inspector).toContainText(answer);
  const viewport = page.viewportSize();
  for (const width of [1440, 1568, viewport.width]) {
    await page.setViewportSize({ ...viewport, width });
    await expect
      .poll(() =>
        page
          .locator('.topology')
          .evaluate((el) =>
            Math.abs(el.clientWidth - el.firstElementChild.clientWidth),
          ),
      )
      .toBeLessThan(2);
    await checkTopology(page);
  }
  const image = screenshot
    ? await page.screenshot({ animations: 'disabled' })
    : undefined;
  await settings(page);
  const name = field(page, 'Specimen name');
  const initial = field(page, 'Initial strength');
  const maximum = field(page, 'Maximum strength');
  await expect(name).toHaveValue(savedName);
  await expect(field(page, 'Vote threshold')).toHaveValue('70');
  await name.fill('Draft lighthouse');
  await initial.fill('91');
  await maximum.fill('12');
  await button(page, 'Save settings').click();
  await expect(page.getByRole('alert')).toContainText(
    'Initial strength cannot exceed maximum strength.',
  );
  await expect(name).toHaveValue('Draft lighthouse');
  assert.deepEqual(await storedWorkspace(page), saved);
  await button(page, 'Dismiss error').click();
  await button(page, 'Discard changes').click();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await expect(name).toHaveValue(savedName);
  await expect(initial).toHaveValue(
    String(saved.active.settings.initialStrength),
  );
  await expect(maximum).toHaveValue(String(saved.active.settings.maxStrength));
  await panel(page, 'studio');
  await verifySaved(page, saved);
  return image;
}

async function independent(page, saved) {
  const clean = await fresh(page);
  assert.equal(clean.active.nodes.length, saved.active.nodes.length - 1);
  assert.notEqual(clean.active.settings.voteThreshold, 70);
  await expect(page.locator('.answer-text')).toHaveCount(0);
  await run(page);
  await expect(page.locator('.unmatched-help')).toBeVisible();
  await expect
    .poll(async () => (await storedWorkspace(page)).active.history.length)
    .toBe(1);
  const other = await storedWorkspace(page);
  assert.equal(other.active.history[0].status, 'unmatched');
  assert.equal(other.active.history[0].input, prompt);
  assert.deepEqual(other.active.history[0].votes, []);
  assert.ok(!JSON.stringify(other).includes(answer));
  console.log(
    'independent',
    clean.active.name,
    clean.active.nodes.length,
    clean.active.history.length,
    'same prompt unmatched',
  );
}

async function repeat(page, saved) {
  await verifySaved(page, saved);
  await run(page);
  await expect
    .poll(async () => (await storedWorkspace(page)).active.history.length)
    .toBe(2);
  await expect(page.locator('.answer-text')).toHaveText(answer);
  const current = await storedWorkspace(page);
  const [first, second] = current.active.history;
  assert.deepEqual(first, saved.active.history[0]);
  assert.notEqual(first.id, second.id);
  assert.equal(second.input, prompt);
  assert.equal(second.segments[0].text, answer);
  assert.deepEqual(
    second.segments[0].contributors,
    first.segments[0].contributors,
  );
  assert.deepEqual(current.network, saved.network);
  console.log(
    'reopened',
    current.active.name,
    current.active.nodes.length,
    current.active.history.length,
    second.segments[0].text,
  );
}

async function persistence() {
  const saved = await launch('saved', 'teach', teach);
  const image = await launch('saved', 'restored and refused', (page) =>
    rejectAndDiscard(page, saved),
  );
  await launch('independent', 'independent', (page) =>
    independent(page, saved),
  );
  await launch('saved', 'reopened after discard', (page) =>
    repeat(page, saved),
  );
  return image;
}

try {
  if (replacement) {
    assert(
      !idle && !history && !interrupt && !exchange,
      'Run --replacement separately',
    );
    const { verifyReplacement } = await import('./replacement.mjs');
    await verifyReplacement({
      launch,
      button,
      field,
      run,
      teach,
      answer,
      screenshot,
    });
  } else if (exchange) {
    assert(!idle && !history && !interrupt, 'Run --exchange separately');
    const { verifyExchange } = await import('./workspace-exchange.mjs');
    await verifyExchange({
      launch,
      button,
      field,
      panel,
      run,
      teach,
      root,
      screenshot,
    });
  } else if (history) {
    assert(!idle && !interrupt && !screenshot, 'Run --history separately');
    const { verifyHistory } = await import('./history-window.mjs');
    await verifyHistory({ launch, button, field, panel, run, settings });
  } else if (idle) {
    assert(
      !interrupt && !screenshot,
      'Run --idle separately from the snapshot and interruption cases',
    );
    const { verifyIdleSampling } = await import('./idle-sample.mjs');
    await verifyIdleSampling(launch);
  } else {
    const image = interrupt
      ? await (
          await import('./interrupted-import.mjs')
        ).verifyInterruptedImport(launch, Boolean(screenshot))
      : await persistence();
    if (image) await writeFile(screenshot, image, { flag: 'wx' });
  }
} finally {
  await rm(root, { recursive: true, force: true });
}
