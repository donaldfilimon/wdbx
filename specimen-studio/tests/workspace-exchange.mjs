// Exercise real local downloads, the desktop adapter and fresh origins.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { abortConfirmation } from './interrupted-import.mjs';
import { readFile, writeFile } from 'node:fs/promises';
import { expect } from '@playwright/test';
import { storedWorkspace } from './stored-workspace.mjs';

async function download(page, control) {
  const waiting = page.waitForEvent('download');
  await control.click();
  const file = await waiting;
  return {
    name: file.suggestedFilename(),
    mimeType: 'application/json',
    buffer: await readFile(await file.path()),
  };
}

async function choose(page, file) {
  const pick = page.waitForEvent('filechooser');
  await page
    .getByRole('button', { name: 'Load specimen', exact: true })
    .click();
  await (await pick).setFiles(file);
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  return dialog;
}

async function accept(page, dialog) {
  await dialog
    .getByRole('button', { name: 'Load specimen', exact: true })
    .click();
  await expect(dialog).toHaveCount(0);
  await expect(
    page.getByText('Stored on this device', { exact: true }),
  ).toBeVisible();
  return storedWorkspace(page);
}

async function compose(page, run) {
  const prompt = 'imagine a red circle';
  await run(page, prompt);
  await expect
    .poll(
      async () => (await storedWorkspace(page)).active.history.at(-1)?.input,
    )
    .toBe(prompt);
  const cycle = (await storedWorkspace(page)).active.history.at(-1);
  assert.equal(cycle.status, 'complete');
  assert.equal(cycle.visual.brightnessArray.length, 32);
  const { text, contributors, sourceVotes } = cycle.segments[0];
  await expect(page.locator('.answer-text')).toHaveText(text);
  assert.deepEqual(sourceVotes, [cycle.votes[0].id]);
  assert.deepEqual(contributors, [cycle.votes[0].nodeRef]);
  return { text, contributors, brightness: cycle.visual.brightnessArray };
}

export async function verifyExchange({
  launch,
  button,
  field,
  panel,
  run,
  teach,
  root,
  screenshot,
}) {
  const original = await launch('source', 'edited source', async (page) => {
    await teach(page);
    await panel(page, 'network');
    await field(page, 'Neurons').fill('48');
    await button(page, 'Add layer').click();
    await expect(
      page.locator('output').filter({ hasText: 'Added a 48-neuron layer.' }),
    ).toBeVisible();
    const saved = await storedWorkspace(page);
    assert.equal(saved.network.layers.length, 3);
    const paired = await download(
      page,
      button(page, 'Save specimen with network'),
    );
    assert.equal(paired.name, 'harbor-notebook-with-network.json');
    assert.deepEqual(JSON.parse(paired.buffer), {
      schema: 'wdbx.native.v2',
      specimen: saved.active,
      network: saved.network,
    });
    await expect(
      page
        .locator('output')
        .filter({ hasText: 'Specimen and network download started.' }),
    ).toBeVisible();
    if (screenshot) {
      await expect(page.locator('.toast')).toHaveCSS('opacity', '0', {
        timeout: 10000,
      });
      await writeFile(screenshot, await page.screenshot(), { flag: 'wx' });
    }
    const legacy = await download(page, button(page, 'Save specimen'));
    assert.deepEqual(JSON.parse(legacy.buffer), saved.active);
    await expect(page.locator('.toast')).toContainText(
      'To include the network, save both from Neural layers.',
    );
    await panel(page, 'studio');
    return { saved, legacy, paired, answer: await compose(page, run) };
  });
  const legacy = await launch('plain', 'specimen only', async (page) => {
    const dialog = await choose(page, original.legacy);
    await expect(dialog).toContainText(
      'network already on this device is unchanged',
    );
    const restored = await accept(page, dialog);
    assert.deepEqual(restored.active, original.saved.active);
    assert.equal(restored.network, undefined);
    return compose(page, run);
  });
  assert.equal(legacy.text, original.answer.text);
  const changed = legacy.brightness.filter(
    (v, i) => v !== original.answer.brightness[i],
  ).length;
  console.log('specimen-only changed outputs', changed, 'of 32');
  assert(changed > 0, 'the control must distinguish these two networks');
  const file = original.paired;
  const native = Bun.spawn(
    [
      'sh',
      'scripts/pinned-cargo.sh',
      'run',
      '--offline',
      '--locked',
      '--quiet',
      '-p',
      'specimen-core',
      '--example',
      'workspace_exchange',
      '--',
      '--profile',
      root,
    ],
    {
      stdin: file.buffer,
      stdout: 'pipe',
      stderr: 'inherit',
      env: { ...process.env, CARGO_BUILD_JOBS: '1' },
    },
  );
  const reply = await new Response(native.stdout).text();
  assert.equal(await native.exited, 0, 'native handoff failed');
  const manifest = JSON.parse(reply);
  assert.equal(
    manifest.file,
    createHash('sha256').update(file.buffer).digest('hex'),
  );
  assert.equal(manifest.revision, 2);
  assert.equal(manifest.layers, 3);
  assert.deepEqual(manifest.answer, original.answer);
  console.log(
    'native-cold-v1',
    manifest.file,
    'revision',
    manifest.revision,
    'lost reply, stale retry refused',
  );
  const baseline = await launch(
    'target',
    'paired import interrupted',
    async (page) => {
      const before = await storedWorkspace(page);
      const dialog = await choose(page, file);
      await expect(dialog).toContainText('Kept the file');
      const { attempt } = await abortConfirmation(
        page,
        dialog,
        'network',
        before,
        { name: original.saved.active.name, layers: 3 },
      );
      assert.deepEqual(attempt.active, original.saved.active);
      assert.deepEqual(attempt.network, original.saved.network);
      return before;
    },
  );
  const accepted = await launch(
    'target',
    'aborted pair cold, retry',
    async (page) => {
      assert.deepEqual(await storedWorkspace(page), baseline);
      const restored = await accept(page, await choose(page, file));
      assert.deepEqual(restored, original.saved);
      return restored;
    },
  );
  const answer = await launch('target', 'paired import cold', async (page) => {
    assert.deepEqual(await storedWorkspace(page), accepted);
    await expect(page.locator('.answer-text')).toHaveText(
      accepted.active.history[0].segments[0].text,
    );
    return compose(page, run);
  });
  assert.deepEqual(answer, original.answer);
  console.log(
    'workspace-exchange-v1',
    manifest.file,
    'layers',
    manifest.layers,
    'matching values',
    answer.brightness.length,
    'same text and contributors',
  );
}
