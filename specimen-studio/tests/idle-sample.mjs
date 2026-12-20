import starter from '../conformance/starter.json';
import prior from '../conformance/trace-idle-v1.json';
import sample from '../conformance/idle-sample-v1.json';
export function sampleSpecimen() {
  const {
    nodes: [weak, strong],
    min,
    max,
  } = prior.S37;
  const nodes = [weak, ...starter.nodes.slice(0, 7), strong, starter.nodes[7]];
  return {
    ...starter,
    nodes,
    resources: [],
    settings: {
      ...starter.settings,
      maintenance: true,
      idleMin: min,
      idleMax: max,
      seed: sample.seed,
    },
  };
}
export function observe(state) {
  const { seed } = state.settings;
  const remix =
    state.nodes[0].entries[0].alternatives.find((s) => s.remixed)?.action ??
    null;
  return [seed, state.mutations.length, remix];
}

// The page's real maintenance scheduler draws its mode in JavaScript.
// The WASM shuffle, remix and inheritance use the specimen's own seed.
export async function verifyIdleSampling(launch) {
  const { expect } = await import('@playwright/test');
  const { storedWorkspace } = await import('./stored-workspace.mjs');
  const seen = [];
  let snapshot;
  for (let i = 0; i <= sample.expected.length; i++) {
    await launch(
      'sampling',
      'seeded maintenance ' + i,
      async (page) => {
        if (i === 0) {
          const state = sampleSpecimen();
          state.name = 'Tag sample';
          state.settings.idleMin = state.settings.idleMax = 60;
          const chooser = page.waitForEvent('filechooser');
          await page
            .getByRole('button', { name: 'Load specimen', exact: true })
            .click();
          await (
            await chooser
          ).setFiles({
            name: 'sample.json',
            mimeType: 'application/json',
            buffer: Buffer.from(JSON.stringify(state)),
          });
          await page
            .getByRole('dialog')
            .getByRole('button', { name: 'Load specimen', exact: true })
            .click();
          await expect(page.locator('.specimen-name')).toContainText(
            state.name,
          );
          snapshot = await storedWorkspace(page);
          expect(observe(snapshot.active)).toEqual([sample.seed, 0, null]);
        } else {
          await expect(page.locator('.specimen-name')).toContainText(
            'Tag sample',
          );
          expect(await storedWorkspace(page)).toEqual(snapshot);
        }
        if (i === sample.expected.length) return;
        // The lower half of the scheduler's coin runs PHAGY. Only the
        // upper half draws a mutation group from the persisted WASM seed.
        await page.evaluate(() => {
          Math.random = () => 0.25;
        });
        await page.clock.fastForward(60000);
        await expect
          .poll(
            async () => (await storedWorkspace(page)).active.events[0]?.title,
          )
          .toBe('PHAGY completed');
        const swept = await storedWorkspace(page);
        expect(swept.active.settings.seed).toBe(snapshot.active.settings.seed);
        expect(swept.active.nodes).toEqual(snapshot.active.nodes);
        await page.evaluate(() => {
          Math.random = () => 0.75;
        });
        await page.clock.fastForward(60000);
        const row = sample.expected[i];
        await expect
          .poll(async () => observe((await storedWorkspace(page)).active))
          .toEqual(row);
        const next = await storedWorkspace(page);
        if (snapshot.active.mutations.length)
          expect(next.active.mutations).toEqual(snapshot.active.mutations);
        expect(next.network).toEqual(snapshot.network);
        snapshot = next;
        seen.push(observe(next.active));
      },
      (page) => page.clock.install(),
    );
  }
  expect(seen).toEqual(sample.expected);
  console.log('s37-replay-v1', JSON.stringify(seen));
}
