// Invoked by persistence.e2e.mjs --interrupt with its disposable profile.
// Abort real IndexedDB transactions at controlled request-success boundaries.
import assert from 'node:assert/strict';
import { expect } from '@playwright/test';
import { storedWorkspace } from './stored-workspace.mjs';

const original = { name: 'Garden', words: ['cedar'], layers: 2 };
const replacement = {
  name: 'Coast',
  words: [
    'beacon',
    'buoy',
    'jetty',
    'tide',
    'reef',
    'gull',
    'dune',
    'skiff',
    'sail',
  ],
  layers: 3,
};
const loadButton = (scope) =>
  scope.getByRole('button', { name: 'Load specimen', exact: true });

async function choose(page, { name, words, layers }) {
  const file = page.waitForEvent('filechooser');
  await loadButton(page).click();
  await (
    await file
  ).setFiles({
    name: name + '.json',
    mimeType: 'application/json',
    buffer: Buffer.from(
      JSON.stringify(
        words.map((word) => ({
          name: word,
          pattern: word,
          action: 'Record ' + word,
        })),
      ),
    ),
  });
  const dialog = page.getByRole('dialog');
  await expect(dialog.locator('strong')).toHaveText(name);
  await expect(dialog).toContainText(layers + ' layers');
  return dialog;
}

async function saved(page, expected) {
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.locator('.specimen-name')).toContainText(expected.name);
  await expect(
    page.getByText('Stored on this device', { exact: true }),
  ).toBeVisible();
  const pair = await storedWorkspace(page);
  assert.equal(pair.active.name, expected.name);
  assert.deepEqual(
    pair.active.nodes.map((n) => n.name),
    expected.words,
  );
  assert.equal(pair.network.layers.length, expected.layers);
  return pair;
}

async function abortAt(page, boundary, baseline) {
  const dialog = await choose(page, replacement);
  return abortConfirmation(page, dialog, boundary, baseline, replacement);
}

export async function abortConfirmation(
  page,
  dialog,
  boundary,
  baseline,
  expected,
) {
  await page.evaluate(
    ({ boundary, name }) => {
      const native = Object.getOwnPropertyDescriptor(
        IDBObjectStore.prototype,
        'put',
      );
      const record = { queued: [], successful: [], aborted: false };
      window.importProbe = record;
      let target;
      IDBObjectStore.prototype.put = function (value, key) {
        const req = native.value.call(this, value, key);
        if (
          this.name !== 'workspace' ||
          this.transaction.db.name !== 'wdbx-specimen-studio'
        )
          return req;
        if (key === 'active' && value.name === name) {
          target = this.transaction;
          target.addEventListener('abort', () => {
            record.aborted = true;
          });
        }
        if (this.transaction !== target) return req;
        record.queued.push(key);
        record[key] = structuredClone(value);
        req.addEventListener('success', () => {
          record.successful.push(key);
          if (key === boundary) target.abort();
        });
        if (key === 'network')
          Object.defineProperty(IDBObjectStore.prototype, 'put', native);
        return req;
      };
    },
    { boundary, name: expected.name },
  );
  const confirm = loadButton(dialog);
  await confirm.click();
  const alert = dialog.getByRole('alert');
  await expect(alert).toBeVisible();
  await expect(alert).toContainText('could not be stored on this device');
  await expect(alert).toContainText('Choose Load specimen to retry.');
  await expect(confirm).toBeVisible();
  await expect(confirm).toBeEnabled();
  const attempt = await page.evaluate(() => window.importProbe);
  assert.deepEqual(attempt.queued, ['active', 'network']);
  assert.deepEqual(
    attempt.successful,
    boundary === 'network' ? ['active', 'network'] : ['active'],
  );
  assert.equal(attempt.aborted, true);
  assert.equal(attempt.active.name, expected.name);
  assert.equal(attempt.network.layers.length, expected.layers);
  assert.notDeepEqual(attempt.network, baseline.network);
  assert.deepEqual(await storedWorkspace(page), baseline);
  console.log(
    'aborted',
    boundary,
    'successes',
    attempt.successful.join(','),
    'both records unchanged, retry available',
  );
  return { confirm, attempt };
}

export async function verifyInterruptedImport(launch, capture) {
  const profile = 'transaction';
  const { baseline, firstNetwork, image } = await launch(
    profile,
    'abort after both successes',
    async (page) => {
      const dialog = await choose(page, original);
      await loadButton(dialog).click();
      const baseline = await saved(page, original);
      const { attempt } = await abortAt(page, 'network', baseline);
      return {
        baseline,
        firstNetwork: attempt.network,
        image: capture
          ? await page.screenshot({ animations: 'disabled' })
          : undefined,
      };
    },
  );
  const committed = await launch(
    profile,
    'cold rollback and explicit retry',
    async (page) => {
      assert.deepEqual(await saved(page, original), baseline);
      const { confirm, attempt } = await abortAt(page, 'active', baseline);
      assert.deepEqual(attempt.network, firstNetwork);
      await confirm.click();
      const committed = await saved(page, replacement);
      assert.deepEqual(committed, {
        active: attempt.active,
        network: attempt.network,
      });
      return committed;
    },
  );
  await launch(profile, 'cold committed pair', async (page) => {
    assert.deepEqual(await saved(page, replacement), committed);
    console.log(
      'verified cold pairs',
      baseline.active.name,
      baseline.network.layers.length,
      committed.active.name,
      committed.network.layers.length,
    );
  });
  return image;
}
