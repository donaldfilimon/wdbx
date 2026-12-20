import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import starter from '../conformance/starter.json';
import fixture from '../conformance/trace-idle-v1.json';
import {
  initKernel,
  maintenance,
  runCycle,
  useKernelWorker,
  validateSpecimen,
} from '../lib/specimen/kernel';
import { driveIdle } from './idle-driver';

beforeAll(async () => {
  expect(fixture.version).toBe(1);
  useKernelWorker(false);
  await initKernel(
    readFileSync(
      new URL('../lib/specimen/wasm/specimen_wasm.wasm', import.meta.url),
    ),
  );
});

function sideResources(size) {
  const { base, decoy } = fixture.S18;
  const rows = base.slice(0, size);
  for (let i = rows.length; i < size; i++) {
    rows.push({
      ...decoy,
      ref: 'd' + i,
      subsystem: i % 2 ? 'thesaurus' : 'chargebook',
    });
  }
  return rows;
}

test('S18 WASM traces matched candidates only and keeps counters out of saved history', async () => {
  const { input, nodes, sizes, expected } = fixture.S18;
  const observed = [];
  for (const size of sizes) {
    const state = validateSpecimen({
      ...starter,
      nodes,
      resources: sideResources(size),
      atp: { valence: 0, intensity: 0, lastUpdate: 0, cooldownUntil: 0 },
    });
    let live = [];
    const { state: next, cycle } = await runCycle(state, input, (trace) => {
      live = trace;
    });
    const steps = live.filter((step) =>
      Object.hasOwn(step, 'resourceCandidates'),
    );
    expect(steps.map((step) => step.phase)).toEqual(['Compose']);
    expect(cycle.status).toBe('complete');
    expect(cycle.votes).toHaveLength(1);
    expect(cycle.segments[0].text).not.toContain('wrong order');
    expect(cycle.segments[0].text).not.toContain('not a hit');
    const saved = validateSpecimen(JSON.parse(JSON.stringify(next)));
    expect(saved.history.at(-1).trace).toEqual(cycle.trace);
    expect(JSON.stringify(saved.history)).not.toContain('resourceCandidates');
    const scans = cycle.trace.filter((step) => step.phase === 'Deep scan');
    expect(scans).toHaveLength(1);
    observed.push([
      size,
      steps[0].resourceCandidates,
      scans[0].count,
      cycle.votes[0].resources,
      next.atp.valence,
    ]);
  }
  expect(observed).toEqual(expected);
  console.log('trace-idle-v1 S18 ' + JSON.stringify(observed));
});

test('S37 one-shot idle scheduler runs PHAGY and actual WASM mutation with preserved history', async () => {
  const { nodes, min, max, expected } = fixture.S37;
  let state = validateSpecimen({
    ...starter,
    nodes,
    resources: [],
    settings: {
      ...starter.settings,
      maintenance: true,
      idleMin: min,
      idleMax: max,
    },
  });
  const observed = [];
  let lineage;
  const schedule = await driveIdle(async (mode) => {
    const before = state;
    state = validateSpecimen(
      JSON.parse(JSON.stringify(maintenance(state, mode))),
    );
    const count = state.nodes[0].entries[0].alternatives.length;
    if (mode === 'phagy') expect(state.nodes).toEqual(before.nodes);
    if (lineage) expect(state.mutations).toEqual(lineage);
    if (state.mutations.length > 0) {
      lineage = structuredClone(state.mutations);
      expect(lineage[0].slot).toBe('w0');
      expect(lineage[0].retiredSlots).toEqual(['w4']);
    }
    observed.push([state.events[0].title, count, state.mutations.length]);
  });
  expect(observed).toEqual(expected);
  console.log('trace-idle-v1 S37 ' + JSON.stringify([schedule, observed]));
});
