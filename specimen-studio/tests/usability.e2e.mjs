import { chromium, expect, firefox, webkit } from '@playwright/test';
import { mkdir, readFile } from 'node:fs/promises';
import { storedWorkspace } from './stored-workspace.mjs';

import { base, offline, out, routeOfflineStudio } from './offline-studio.mjs';
const engine = process.env.STUDIO_BROWSER ?? 'chrome';
const launchers = { chrome: chromium, firefox, webkit };
if (!(engine in launchers))
  throw Error(`Unsupported STUDIO_BROWSER: ${engine}`);
const browser = await launchers[engine].launch(
  engine === 'chrome'
    ? { channel: 'chrome', headless: true }
    : { headless: true },
);
const failures = [];
const theme = process.env.STUDIO_THEME ?? 'dark';

async function scenario(name, exercise) {
  // Every scenario gets disposable browser storage, never the user's workspace.
  const context = await browser.newContext({
    serviceWorkers: offline ? 'block' : undefined,
    viewport: { width: 390, height: 844 },
    reducedMotion: 'reduce',
  });
  await context.addInitScript((value) => {
    localStorage.setItem('wdbx-studio-theme', value);
    window.__wdbxTools = {};
    document.modelContext = {
      registerTool(tool) {
        window.__wdbxTools[tool.name] = tool;
      },
    };
  }, theme);
  if (offline) await routeOfflineStudio(context);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  try {
    await page.goto(base);
    await expect(
      page.getByText('Stored on this device', { exact: true }),
    ).toBeVisible({ timeout: 15000 });
    // Ensure post-hydration stability before testing interactive state.
    await page.waitForTimeout(100);
    await exercise(page);
    expect(errors).toEqual([]);
    console.log(`PASS: ${name}`);
  } catch (error) {
    failures.push(`${name}: ${error.message}`);
  } finally {
    await context.close();
  }
}

try {
  await scenario(
    'an aborted import preserves both records and can be retried in place',
    async (page) => {
      await page.setViewportSize({ width: 1280, height: 900 });
      await expect
        .poll(async () => (await storedWorkspace(page)).active?.name)
        .toBe('Specimen 001');
      const before = await storedWorkspace(page);
      const chooser = page.waitForEvent('filechooser');
      await page
        .getByRole('button', { name: 'Load specimen', exact: true })
        .click();
      await (
        await chooser
      ).setFiles({
        name: 'blue.md',
        mimeType: 'text/markdown',
        buffer: Buffer.from('# Ocean\n\nSky and sea.'),
      });
      const dialog = page.getByRole('dialog');
      await expect(dialog).toContainText('layers');
      const nextName = await dialog.locator('strong').innerText();
      // Model a quota abort after the put succeeds. No request errors fire.
      await page.evaluate(() => {
        const original = Object.getOwnPropertyDescriptor(
          IDBObjectStore.prototype,
          'put',
        );
        IDBObjectStore.prototype.put = function (value, key) {
          const request = original.value.call(this, value, key);
          if (key === 'active') {
            Object.defineProperty(IDBObjectStore.prototype, 'put', original);
            request.addEventListener('success', () => this.transaction.abort());
          }
          return request;
        };
      });
      const confirm = dialog.getByRole('button', {
        name: 'Load specimen',
        exact: true,
      });
      await confirm.click();
      await expect(dialog.getByRole('alert')).toContainText(
        'could not be stored',
      );
      expect(await storedWorkspace(page)).toEqual(before);
      await confirm.click();
      await expect(dialog).toHaveCount(0);
      await expect(page.locator('.specimen-name')).toContainText(nextName);
      await expect(
        page.getByText('Stored on this device', { exact: true }),
      ).toBeVisible();
      await page.reload();
      await expect(page.locator('.specimen-name')).toContainText(nextName);
      const loaded = await storedWorkspace(page);
      expect(loaded.active.name).toBe(nextName);
      expect(loaded.network.layers).toHaveLength(2);
    },
  );

  await scenario(
    'undo works before Load and cannot revert into the previous workspace',
    async (page) => {
      await page.setViewportSize({ width: 1280, height: 900 });
      const rename = async (name) => {
        await page.locator('a[href="?view=settings"]').click();
        await page.getByLabel('Specimen name', { exact: true }).fill(name);
        await page
          .getByRole('button', { name: 'Save settings', exact: true })
          .click();
        await page
          .locator('nav[aria-label="Main navigation"] a[href="?view=studio"]')
          .click();
        await expect(page.locator('.specimen-name')).toContainText(name);
      };
      const undo = async () => {
        const prompt = page.getByLabel('Prompt your specimen', { exact: true });
        await prompt.fill('/undo');
        await prompt.press('Enter');
        await expect(prompt).toHaveValue('');
      };
      await rename('Exported specimen');
      const download = page.waitForEvent('download');
      await page
        .getByRole('button', { name: 'Save specimen', exact: true })
        .click();
      const saved = await download;
      await undo();
      await expect(page.locator('.specimen-name')).toContainText(
        'Specimen 001',
      );
      await rename('Temporary workspace');
      const picker = page.getByLabel('Load specimen file');
      await picker.setInputFiles(
        'native/specimen-core/tests/fixtures/portable-archive/legacy-zip4.wdbxspecimen',
      );
      await expect(page.getByRole('alert')).toContainText('desktop app');
      await expect(page.locator('.specimen-name')).toContainText(
        'Temporary workspace',
      );
      await picker.setInputFiles({
        name: saved.suggestedFilename(),
        mimeType: 'application/json',
        buffer: await readFile(await saved.path()),
      });
      const dialog = page.getByRole('dialog');
      await dialog
        .getByRole('button', { name: 'Load specimen', exact: true })
        .click();
      await expect(dialog).toHaveCount(0);
      await expect(page.getByRole('alert')).toHaveCount(0);
      await undo();
      await expect(page.getByRole('alert')).toContainText('Nothing to undo');
      await expect(
        page.getByText('Stored on this device', { exact: true }),
      ).toBeVisible();
      await page.reload();
      await expect(page.locator('.specimen-name')).toContainText(
        'Exported specimen',
      );
    },
  );

  await scenario('empty prompts cannot be submitted', async (page) => {
    const run = page.getByRole('button', { name: 'Run cycle', exact: true });
    const prompt = page.getByLabel('Prompt your specimen', { exact: true });
    await expect(run).toBeDisabled({ timeout: 10000 });
    await prompt.fill('   ');
    await expect(run).toBeDisabled({ timeout: 1000 });
    await prompt.fill('hello');
    await expect(prompt).toHaveValue('hello');
    await expect(run).toBeEnabled({ timeout: 10000 });
    await prompt.press('Enter');
    await expect(page.locator('.answer-text')).not.toBeEmpty({
      timeout: 10000,
    });
    await expect(prompt).toHaveValue('');
    await expect(run).toBeDisabled({ timeout: 1000 });
  });

  await scenario(
    'mobile prompts stay reachable after running and reloading',
    async (page) => {
      await page
        .getByRole('button', { name: 'What is 2 + 2?', exact: true })
        .click();
      await expect(page.locator('.answer-text')).toHaveText('4');
      await expect(
        page.getByText('Stored on this device', { exact: true }),
      ).toBeVisible();
      await page.reload();
      await expect(page.locator('.answer-text')).toHaveText('4');
      for (const width of [390, 768]) {
        await page.setViewportSize({ width, height: 844 });
        await page.evaluate(() => window.scrollTo(0, 0));
        const reachable = await page
          .locator('.composer')
          .evaluate((element) => {
            const box = element.getBoundingClientRect();
            return box.top >= 0 && box.bottom <= innerHeight;
          });
        expect(
          reachable,
          `Composer must fit the first screen at ${width}px`,
        ).toBe(true);
      }
      await page.setViewportSize({ width: 390, height: 844 });
      await mkdir(out, { recursive: true });
      await page.screenshot({
        path: `${out}usability-mobile-${engine}-${theme}.png`,
        fullPage: true,
      });
    },
  );

  await scenario(
    'teach an unmatched prompt without replacing a composer draft',
    async (page) => {
      await page.setViewportSize({ width: 1280, height: 900 });
      const prompt = page.getByLabel('Prompt your specimen', { exact: true });
      const input = 'cobalt orchard lantern';
      await prompt.fill(input);
      const runBtn = page.getByRole('button', {
        name: 'Run cycle',
        exact: true,
      });
      await expect(runBtn).toBeEnabled({ timeout: 5000 });
      await runBtn.click();
      const teach = page.getByRole('button', {
        name: 'Teach this prompt',
        exact: true,
      });
      await expect(teach).toBeVisible();
      await prompt.fill('unfinished next question');
      await teach.click();
      const dialog = page.getByRole('dialog');
      await expect(
        dialog.getByLabel('Original pattern', { exact: true }),
      ).toHaveValue(input);
      // Closing without teaching preserves the original draft and return focus.
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
      await expect(prompt).toHaveValue('unfinished next question');
      await expect(teach).toBeFocused();
      // A later ordinary editor must not reuse the unmatched prompt override.
      await page
        .getByRole('navigation', { name: 'Specimen workflow' })
        .getByRole('button')
        .filter({ hasText: 'Teach pattern' })
        .click();
      await expect(
        dialog.getByLabel('Original pattern', { exact: true }),
      ).toHaveValue('unfinished next question');
      await page.keyboard.press('Escape');
      await teach.click();
      await dialog
        .getByLabel('Node name', { exact: true })
        .fill('Orchard response');
      await dialog
        .getByLabel('Response or action', { exact: true })
        .fill('A small lesson remembered.');
      await dialog
        .getByRole('button', { name: 'Teach pattern', exact: true })
        .click();
      await expect(dialog).toHaveCount(0);
      await expect(prompt).toHaveValue('unfinished next question');
      await prompt.fill(input);
      const runBtn2 = page.getByRole('button', {
        name: 'Run cycle',
        exact: true,
      });
      await expect(runBtn2).toBeEnabled({ timeout: 5000 });
      await runBtn2.click();
      await expect(page.locator('.answer-text')).toHaveText(
        'A small lesson remembered.',
      );
      await expect(teach).toHaveCount(0);
      await expect(
        page.getByText('Stored on this device', { exact: true }),
      ).toBeVisible();
      await page.reload();
      await expect(page.locator('.answer-text')).toHaveText(
        'A small lesson remembered.',
      );
    },
  );

  await scenario(
    'creates proposals via review (multiple unmatched + Review context), dismisses and reconsiders them',
    async (page) => {
      await page.setViewportSize({ width: 1280, height: 900 });
      // Teach a Type B node via the workflow to enable Type B proposal synthesis in review
      await page
        .getByRole('navigation', { name: 'Specimen workflow' })
        .getByRole('button')
        .filter({ hasText: 'Teach pattern' })
        .click();
      const dialog = page.getByRole('dialog');
      await expect(dialog).toBeVisible();
      await dialog
        .getByLabel('Node name', { exact: true })
        .fill('Repeat Observer');
      await dialog.locator('#node-type').selectOption('B');
      await dialog
        .getByLabel('Original pattern', { exact: true })
        .fill('observer seed');
      await dialog
        .getByLabel('Response or action', { exact: true })
        .fill('Tracks repeated unmatched inputs for proposals.');
      await dialog
        .getByRole('button', { name: 'Teach pattern', exact: true })
        .click();
      await expect(dialog).toHaveCount(0);

      // Produce multiple unmatched prompts (distinct inputs repeated to trigger Type B >=2 counts)
      const prompt = page.getByLabel('Prompt your specimen', { exact: true });
      const probes = ['zephyr probe alpha', 'zephyr probe beta'];
      for (const probe of probes) {
        for (let k = 0; k < 2; k += 1) {
          await prompt.fill(probe);
          await expect(prompt).toHaveValue(probe, { timeout: 2000 });
          await prompt.press('Enter');
          await expect(page.locator('.answer-text').last()).toBeVisible({
            timeout: 10000,
          });
          await expect(prompt).toHaveValue('', { timeout: 5000 });
          await expect(
            page.getByText('Stored on this device', { exact: true }),
          ).toBeVisible();
        }
      }

      // Explicit view navigation to Activity, then explicit review trigger
      await page
        .locator('nav[aria-label="Main navigation"] a[href="?view=activity"]')
        .click();
      const reviewBtn = page.getByRole('button', {
        name: 'Review context',
        exact: true,
      });
      await expect(reviewBtn).toBeVisible();
      await reviewBtn.click();

      // Non-flaky waits for proposals created by review
      await page.waitForTimeout(500);
      await expect(
        page.getByText('Learning proposals', { exact: false }),
      ).toBeVisible({ timeout: 10000 });
      // Confirm count via summary (robust to render order)
      await expect(
        page.getByText('2 pending · 0 learned · 0 dismissed', { exact: false }),
      ).toBeVisible({ timeout: 10000 });
      for (const probe of probes) {
        await expect(page.locator('strong', { hasText: probe })).toBeVisible({
          timeout: 10000,
        });
      }

      // Dismiss first proposal
      const p1 = page.locator('li', { hasText: probes[0] });
      await p1.getByRole('button', { name: 'Dismiss', exact: true }).click();
      await expect(p1.locator('span', { hasText: 'dismissed' })).toBeVisible({
        timeout: 5000,
      });

      // Reconsider it back to pending
      await p1.getByRole('button', { name: 'Reconsider', exact: true }).click();
      await expect(p1.locator('span', { hasText: 'pending' })).toBeVisible({
        timeout: 5000,
      });

      // Second proposal remains pending
      const p2 = page.locator('li', { hasText: probes[1] });
      await expect(p2.locator('span', { hasText: 'pending' })).toBeVisible({
        timeout: 5000,
      });

      // Bulk: dismiss all via new button (after re-creating pending state if needed)
      // (reconsider already done; for coverage we trigger bulk path)
      const bulkBtn = page.getByRole('button', {
        name: /dismiss all/i,
        exact: false,
      });
      if (await bulkBtn.isVisible()) {
        await bulkBtn.click();
      }
    },
  );

  await scenario(
    'an agent run waits for visible decline and records it',
    async (page) => {
      await page.setViewportSize({ width: 1280, height: 900 });
      const declined = page.evaluate(async () => {
        const tool = window.__wdbxTools?.run_specimen_prompt;
        if (!tool) throw new Error('agent tool did not register');
        try {
          await tool.execute({ input: 'agent approval probe' });
          return 'ran';
        } catch (error) {
          return error instanceof Error ? error.message : String(error);
        }
      });
      const approval = page.getByRole('region', { name: 'Agent approval' });
      await expect(approval).toBeVisible({ timeout: 10000 });
      await approval
        .getByRole('button', { name: 'Decline agent run', exact: true })
        .click();
      expect(await declined).toMatch(/declined/i);
      await expect(approval).toHaveCount(0);
      await page
        .locator('nav[aria-label="Main navigation"] a[href="?view=activity"]')
        .click();
      await expect(page.getByLabel('Agent audit')).toContainText(
        'not an ABI, Abbey, or specimen receipt',
      );
      await expect(page.getByLabel('Agent audit')).toContainText('declined');
    },
  );

  if (failures.length) throw Error(failures.join('\n\n'));
  console.log(`Usability regressions passed in ${engine} (${theme})`);
} finally {
  await browser.close();
}
