import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import {
  initKernel,
  observeContext,
  runCycle,
  seedSpecimen,
  useKernelWorker,
} from '../lib/specimen/kernel';

beforeAll(async () => {
  useKernelWorker(true);
  await initKernel(
    readFileSync(
      new URL('../lib/specimen/wasm/specimen_wasm.wasm', import.meta.url),
    ),
    {
      worker: new URL('../lib/specimen/kernel-worker.ts', import.meta.url).href,
    },
  );
});

test('retiring a shared worker settles its pending cycle and review before retry', async () => {
  const state = seedSpecimen();
  const before = structuredClone(state);
  const stop = new AbortController();
  const first = runCycle(
    state,
    'What is 2 + 2?',
    () => stop.abort(),
    stop.signal,
  );
  const waiting = observeContext(state);
  const results = await Promise.allSettled([first, waiting]);
  expect(results.map((r) => r.reason?.name)).toEqual([
    'AbortError',
    'AbortError',
  ]);
  expect(state).toEqual(before);
  const [second, review] = await Promise.all([
    runCycle(state, 'What is 2 + 2?'),
    observeContext(state),
  ]);
  expect(second.cycle.segments[0].text).toBe('4');
  expect(review.nodes).toEqual(state.nodes);
});
