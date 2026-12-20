import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import {
  addNode,
  initKernel,
  runCycle,
  saveResource,
  seedSpecimen,
  useKernelWorker,
  validateSpecimen,
} from '../lib/specimen/kernel';

beforeAll(async () => {
  useKernelWorker(false);
  await initKernel(
    readFileSync(
      new URL('../lib/specimen/wasm/specimen_wasm.wasm', import.meta.url),
    ),
  );
});

test('S18 WASM streams post-index candidate visits without changing the saved v1 trace', async () => {
  const input = 'shore report';
  let state = addNode(
    { ...seedSpecimen(), nodes: [], attachments: [], resources: [] },
    { name: 'Shore', pattern: input, action: '&recall(&current_input)' },
  );
  for (const [text, value] of [
    [input, 'calm waves'],
    ['report shore', 'wrong order'],
  ]) {
    state = saveResource(state, {
      subsystem: 'dictionary',
      text,
      value,
      resourceId: '',
      valence: 0,
      intensity: 0,
    });
  }
  let live = [];
  const result = await runCycle(state, input, (trace) => {
    live = trace;
  });
  expect(live.find((step) => step.phase === 'Compose').resourceCandidates).toBe(
    4,
  );
  expect(live.find((step) => step.phase === 'Deep scan').count).toBe(1);
  expect(result.cycle.votes[0].resources).toHaveLength(1);
  expect(result.cycle.segments[0].text).toContain('calm waves');
  const restored = validateSpecimen(JSON.parse(JSON.stringify(result.state)));
  const trace = restored.history.at(-1).trace;
  expect(trace).toEqual(result.cycle.trace);
  expect(trace.some((step) => 'resourceCandidates' in step)).toBe(false);
});
