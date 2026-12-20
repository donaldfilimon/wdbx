// Private Chrome contexts and a separate, explicitly simulated native bridge.
import { expect } from '@playwright/test';
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { initKernel, networkDefault } from '../lib/specimen/kernel';
import { storedWorkspace } from './stored-workspace.mjs';

async function choose(page, name, buffer) {
  await page.getByLabel('Load specimen file').setInputFiles({
    name,
    mimeType: 'application/octet-stream',
    buffer,
  });
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('bring back text you removed');
  return dialog;
}

// Model a concurrent writer in this isolated origin only.
async function changeStored(page, key, value) {
  await page.evaluate(
    ({ key, value }) =>
      new Promise((resolve, reject) => {
        const request = indexedDB.open('wdbx-specimen-studio');
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
          const db = request.result;
          const tx = db.transaction('workspace', 'readwrite');
          tx.objectStore('workspace').put(value, key);
          tx.oncomplete = () => resolve();
          tx.onabort = () => reject(tx.error);
          db.close();
        };
      }),
    { key, value },
  );
}

export async function verifyReplacement({
  launch,
  button,
  field,
  run,
  teach,
  answer,
  screenshot,
}) {
  await initKernel(await readFile('lib/specimen/wasm/specimen_wasm.wasm'));
  const network = networkDefault();
  const profile = 'replace';
  const { file, saved, changed } = await launch(
    profile,
    'cancel and refuse changed document',
    async (page) => {
      const saved = await teach(page);
      const download = page.waitForEvent('download');
      await button(page, 'Save specimen').click();
      const file = await readFile(await (await download).path());
      const dialog = page.getByRole('dialog');
      await button(page, 'Reset to starter specimen').click();
      await button(dialog, 'Cancel').click();
      await expect(dialog).toHaveCount(0);
      assert.deepEqual(await storedWorkspace(page), saved);
      await button(page, 'Reset to starter specimen').click();
      await button(dialog, 'Create starter specimen').click();
      await expect(dialog).toHaveCount(0);
      const starter = await storedWorkspace(page);
      assert.equal(starter.active.name, 'Specimen 001');
      assert.equal(starter.active.history.length, 0);
      await page.getByLabel('Load specimen file').setInputFiles({
        name: 'broken.json',
        mimeType: 'application/json',
        buffer: Buffer.from('{'),
      });
      await expect(page.getByText(/not valid JSON/).first()).toBeVisible();
      await expect(dialog).toHaveCount(0);
      assert.deepEqual(await storedWorkspace(page), starter);
      await choose(page, 'earlier.json', file);
      await expect(dialog).toContainText('network already on this device');
      if (screenshot)
        await writeFile(screenshot, await dialog.screenshot(), { flag: 'wx' });
      await button(dialog, 'Cancel').click();
      await expect(dialog).toHaveCount(0);
      assert.deepEqual(await storedWorkspace(page), starter);
      await choose(page, 'earlier.json', file);
      const changed = { ...starter.active, name: 'Edited elsewhere' };
      await changeStored(page, 'active', changed);
      await button(dialog, 'Load specimen').click();
      await expect(dialog.getByRole('alert')).toContainText(
        'workspace changed',
      );
      await expect(button(dialog, 'Load specimen')).toBeDisabled();
      await button(dialog, 'Cancel').click();
      assert.deepEqual(await storedWorkspace(page), {
        ...starter,
        active: changed,
      });
      return { file, saved, changed };
    },
  );
  await launch(profile, 'refuse network-only change', async (page) => {
    await expect(page.locator('.specimen-name')).toContainText(changed.name);
    const dialog = await choose(page, 'earlier.json', file);
    await changeStored(page, 'network', network);
    await button(dialog, 'Load specimen').click();
    await expect(dialog.getByRole('alert')).toContainText('workspace changed');
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    assert.deepEqual(await storedWorkspace(page), { active: changed, network });
  });
  await launch(profile, 'deliberate earlier specimen', async (page) => {
    const dialog = await choose(page, 'earlier.json', file);
    await button(dialog, 'Load specimen').click();
    await expect(dialog).toHaveCount(0);
    await expect(page.locator('.answer-text')).toHaveText(answer);
    assert.deepEqual(await storedWorkspace(page), {
      active: saved.active,
      network,
    });
  });
  await launch(
    profile,
    'cold restored history and fresh answer',
    async (page) => {
      assert.deepEqual(await storedWorkspace(page), {
        active: saved.active,
        network,
      });
      await run(page);
      await expect
        .poll(async () => (await storedWorkspace(page)).active.history.length)
        .toBe(2);
      await expect(page.locator('.answer-text')).toHaveText(answer);
    },
  );
  await verifyBridge({ launch, button, field, saved });
}

async function verifyBridge({ launch, button, field, saved }) {
  await launch(
    'bridge',
    'simulated native archive and path review',
    async (page) => {
      const archive = Buffer.from('synthetic bridge bytes');
      const calls = () => page.evaluate(() => window.fixture.calls);
      const dialog = await choose(page, 'sample.wdbxspecimen', archive);
      await expect(dialog).toContainText('deletion records');
      await button(dialog, 'Cancel').click();
      await expect(dialog).toHaveCount(0);
      assert.deepEqual(await calls(), []);
      await choose(page, 'broken.wdbxspecimen', Buffer.from([0]));
      await button(dialog, 'Load specimen').click();
      await expect(dialog.getByRole('alert')).toContainText('Invalid archive');
      await button(dialog, 'Cancel').click();
      assert.deepEqual(await calls(), [{ op: 'importBytes', revision: 7 }]);
      await field(page, 'Prompt your specimen').fill('/loadSpecimen');
      await button(page, 'Run cycle').click();
      await expect(dialog).toContainText('prior deletion records');
      await expect(dialog).toContainText('sample.json');
      await expect(dialog).toContainText('reads this file when you confirm');
      await button(dialog, 'Cancel').click();
      assert.deepEqual(await calls(), [{ op: 'importBytes', revision: 7 }]);
      await field(page, 'Prompt your specimen').fill('/loadSpecimen');
      await button(page, 'Run cycle').click();
      await button(dialog, 'Load specimen').click();
      await expect(dialog).toHaveCount(0);
      const committed = [
        { op: 'importBytes', revision: 7 },
        { op: 'import', revision: 7 },
      ];
      assert.deepEqual(await calls(), committed);
      await choose(page, 'sample.wdbxspecimen', archive);
      await page.evaluate(() => {
        window.fixture.revision++;
      });
      await button(dialog, 'Load specimen').click();
      await expect(dialog.getByRole('alert')).toContainText(
        'workspace changed',
      );
      await button(dialog, 'Cancel').click();
      assert.deepEqual(await calls(), [
        ...committed,
        { op: 'importBytes', revision: 8 },
      ]);
    },
    (page) =>
      page.addInitScript((initial) => {
        const state = (window.fixture = { revision: 7, calls: [] });
        window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
          unregisterListener: () => {},
        };
        window.__TAURI_INTERNALS__ = {
          transformCallback: () => 1,
          unregisterCallback: () => {},
          invoke: async (name, args) => {
            if (name === 'plugin:dialog|open') return '/fixture/sample.json';
            if (name !== 'native_call') return 1;
            const { op, revision } = args.request;
            if (['import', 'importBytes', 'replace'].includes(op)) {
              state.calls.push({ op, revision });
              if (revision !== state.revision)
                throw { code: 'StaleRevision', message: 'Changed' };
              if (op === 'importBytes' && args.request.bytes[0] === 0)
                throw { code: 'MalformedSave', message: 'Invalid archive' };
              state.revision++;
            }
            return {
              schema: 'wdbx.native.v2',
              revision: state.revision,
              specimen: initial,
            };
          },
        };
      }, saved.active),
  );
}
