import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import sample from '../conformance/idle-sample-v1.json';
import { sampleSpecimen, observe } from './idle-sample.mjs';
import {
  initKernel,
  maintenance,
  validateSpecimen,
} from '../lib/specimen/kernel';
import { driveIdle } from './idle-driver';

beforeAll(async () => {
  expect(sample.version).toBe(1);
  await initKernel(
    readFileSync(
      new URL('../lib/specimen/wasm/specimen_wasm.wasm', import.meta.url),
    ),
  );
});
function specimen() {
  return validateSpecimen(sampleSpecimen());
}
test('S37 repeated idle draws continue after a JSON restore and keep one lineage record', async () => {
  let state = specimen();
  const seen = [];
  for (let i = 0; i < 2; i++) {
    await driveIdle(async (mode) => {
      const prior = state;
      state = validateSpecimen(
        JSON.parse(JSON.stringify(maintenance(state, mode))),
      );
      if (mode === 'phagy') {
        expect(state.settings.seed).toBe(prior.settings.seed);
        expect(state.nodes).toEqual(prior.nodes);
      } else seen.push(observe(state));
      if (prior.mutations.length)
        expect(state.mutations).toEqual(prior.mutations);
    });
  }
  console.log('s37-replay-v1', JSON.stringify(seen));
  expect(seen).toEqual(sample.expected);
  expect(state.mutations[0]).toMatchObject({
    recipient: 'w',
    donor: 'd',
    slot: 'w0',
  });
});
test('S37 explicit seed and original snapshot repeat the first eligible mutation', () => {
  const state = specimen();
  const before = structuredClone(state);
  const tick = (s) => maintenance(s, 'mutation');
  expect(observe(tick(state))).toEqual(observe(tick(state)));
  const advanced = {
    ...state,
    settings: { ...state.settings, seed: sample.expected[0][0] },
  };
  expect(observe(tick(advanced))).toEqual(sample.expected[1]);
  expect(tick(advanced).nodes).toEqual(tick(tick(state)).nodes);
  expect(state).toEqual(before);
});
