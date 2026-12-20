import { beforeAll, expect, spyOn, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import starter from '../conformance/starter.json';
import previous from '../conformance/cycle-parity-v1.json';
import shared from '../conformance/trace-idle-v1.json';
import fixture from '../conformance/state-transitions-v1.json';
import clock from '../conformance/atp-clock-v1.json';
import {
  addEntry,
  addNode,
  initKernel,
  maintenance,
  removeNode,
  runCycle,
  useKernelWorker,
  validateSpecimen,
} from '../lib/specimen/kernel';

beforeAll(async () => {
  expect(fixture.version).toBe(1);
  useKernelWorker(false);
  await initKernel(
    readFileSync(
      new URL('../lib/specimen/wasm/specimen_wasm.wasm', import.meta.url),
    ),
  );
});
function restore(value) {
  return validateSpecimen(JSON.parse(JSON.stringify(value)));
}
function blank() {
  return { ...starter, nodes: [], resources: [] };
}
function report(id, seen) {
  expect(seen).toEqual(fixture[id].expected);
  console.log('state-transitions-v1', id, JSON.stringify(seen));
}

function atpStart() {
  const { start, charge } = fixture.S24;
  return restore({
    ...blank(),
    nodes: [
      {
        ...previous.S28.nodes[0],
        strength: 5,
        contextId: '',
        resolution: 'medium',
        createdAt: new Date(start).toISOString(),
      },
    ],
    resources: [charge],
    atp: { valence: 0, intensity: 0.5, lastUpdate: start, cooldownUntil: 0 },
  });
}

test('S24 WASM recharges only at the deadline after JSON restores', async () => {
  const { start, elapsed, input } = fixture.S24;
  let active = atpStart();
  let quiet = restore({
    ...active,
    nodes: [{ ...active.nodes[0], jitter: false }],
  });
  const seen = [];
  const now = spyOn(Date, 'now');
  try {
    for (const [i, delay] of elapsed.entries()) {
      now.mockReturnValue(start + delay);
      const prior = JSON.stringify(active);
      await expect(
        runCycle(active, input, undefined, AbortSignal.abort()),
      ).rejects.toMatchObject({ name: 'AbortError' });
      expect(JSON.stringify(active)).toBe(prior);
      const loud = await runCycle(active, input);
      const muted = await runCycle(quiet, input);
      expect(loud.cycle.votes[0].evidence.jitter).not.toBe(0);
      expect(muted.cycle.votes[0].evidence.jitter).toBe(0);
      active = restore(loud.state);
      quiet = restore(muted.state);
      const { lastUpdate, cooldownUntil, intensity, valence } = active.atp;
      expect(active.atp).toEqual(quiet.atp);
      expect(lastUpdate).toBe(start + delay);
      expect(cooldownUntil).toBe(i === 0 ? 0 : start + 30000);
      const decay = Math.exp(-delay / 180000);
      const increment = delay >= 30000 ? 0.2 : 0;
      expect(intensity).toBeCloseTo(
        i === 0 ? 0.7 : 0.45 * decay + increment,
        12,
      );
      expect(valence).toBeCloseTo(
        i === 0 ? 0.1 : 0.2 * decay + increment / 2,
        12,
      );
      seen.push([
        delay,
        Math.round(intensity * 1e9),
        Math.round(valence * 1e9),
        Math.max(0, cooldownUntil - start),
      ]);
    }
  } finally {
    now.mockRestore();
  }
  report('S24', seen);
});

test('S24 WASM never decays the same cooldown interval twice after a clock rollback', async () => {
  expect(clock.version).toBe(1);
  const { start, input } = fixture.S24;
  const now = spyOn(Date, 'now');
  const observations = [];
  try {
    for (const jitter of [true, false]) {
      let state = atpStart();
      state.nodes[0].jitter = jitter;
      let control = restore(state);
      let latest = start;
      const samples = [];
      for (const [delay, stimulus] of clock.steps) {
        const time = start + delay;
        now.mockReturnValue(time);
        const prompt = stimulus ? input : 'quiet';
        if (time >= latest) {
          latest = time;
          control = (await runCycle(control, prompt)).state;
        }
        const answer = await runCycle(state, prompt);
        if (stimulus)
          expect(answer.cycle.votes[0].evidence.jitter !== 0).toBe(jitter);
        state = restore(answer.state);
        expect(state.atp).toEqual(control.atp);
        const { atp } = state;
        samples.push([
          delay,
          atp.lastUpdate - start,
          Math.round(atp.intensity * 1e9),
          Math.round(atp.valence * 1e9),
          Math.max(0, atp.cooldownUntil - start),
        ]);
      }
      console.log(`atp-clock-v1 jitter=${jitter}`, JSON.stringify(samples));
      observations.push(samples);
    }
  } finally {
    now.mockRestore();
  }
  expect(observations[0]).toEqual(observations[1]);
});

test('S24 WASM rollback limit keeps wall-clock charges and lets distant saves decay', async () => {
  const { start, input } = fixture.S24;
  const now = spyOn(Date, 'now');
  const samples = [];
  try {
    for (const { gap, keep, seconds, blocked } of clock.bounds) {
      let state = atpStart();
      const future = start + gap;
      const deadline = blocked ? future + 30000 : 0;
      state.atp.lastUpdate = future;
      state.atp.cooldownUntil = deadline;
      if (seconds !== undefined) state.settings.atpCooldownSeconds = seconds;
      state = restore(state);
      for (const offset of [0, 1000]) {
        const prompt = offset === 0 ? input : 'quiet';
        now.mockReturnValue(start + offset);
        state = restore((await runCycle(state, prompt)).state);
        expect(state.atp.lastUpdate).toBe(keep ? future : start + offset);
        expect(state.atp.cooldownUntil).toBe(deadline);
        const decay = keep ? 1 : Math.exp(-offset / 180000);
        expect(state.atp.intensity).toBeCloseTo(
          (blocked ? 0.5 : 0.7) * decay,
          12,
        );
      }
      samples.push(state.atp.lastUpdate - start);
    }
  } finally {
    now.mockRestore();
  }
  console.log('atp-clock-v1 bounds', JSON.stringify(samples));
});

function outcome(run) {
  try {
    run();
    return 'accepted';
  } catch (error) {
    if (error.code === 'Invalid') expect(error.message).toContain('inhibit');
    return error.code;
  }
}

test('S32 WASM conserves unmatched and remixed tails and checks edited lineage', () => {
  const seen = [];
  for (const mode of ['shuffled', 'reversed', 'remixed-tail', 'unmatched']) {
    const nodes = structuredClone(shared.S37.nodes);
    if (mode === 'reversed')
      for (const n of nodes) n.entries[0].alternatives.reverse();
    const prior = nodes[0].entries[0].alternatives;
    if (mode === 'remixed-tail') prior[0].remixed = true;
    if (mode === 'unmatched')
      prior[1].action = 'completely different candidate';
    const before = restore({ ...blank(), nodes });
    const next = restore(maintenance(before, 'mutation'));
    const restored = restore(maintenance(next, 'phagy'));
    expect(restored.nodes).toEqual(next.nodes);
    expect(restored.mutations).toEqual(next.mutations);
    const pool = restored.nodes[0].entries[0].alternatives;
    if (mode === 'remixed-tail' || mode === 'unmatched') {
      expect(restored.nodes).toEqual(before.nodes);
      expect(restored.mutations).toEqual([]);
      seen.push([mode, pool.length, null, []]);
      continue;
    }
    const event = restored.mutations[0];
    expect(event.mapping).toEqual(fixture.S32.mapping);
    expect(restored.nodes[1]).toEqual(before.nodes[1]);
    for (const original of prior) {
      const current = pool.find((a) => a.id === original.id);
      if (original.id === 'w4') expect(current).toBeUndefined();
      else if (original.id === 'w0') {
        expect(current.remixed).toBe(true);
        expect(current.action).not.toBe(original.action);
      } else expect(current).toEqual(original);
    }
    const invalid = structuredClone(restored);
    invalid.mutations[0].mapping[0].donor = 'd1';
    expect(outcome(() => restore(invalid))).toBe('MalformedSave');
    expect(restore(restored)).toEqual(restored);
    seen.push([mode, pool.length, event.slot, event.retiredSlots]);
  }
  report('S32', seen);
});

test('S36 WASM retains pair inhibition after cleanup and validates later rules', () => {
  const { pairs, inhibition } = fixture.S36;
  const propose = (pattern, action) => ({ name: 'Math', pattern, action });
  const initial = restore({ ...blank(), mutations: [inhibition] });
  const seeded = addNode(initial, propose('two plus three', 'alternate'));
  const removed = removeNode(seeded, seeded.nodes[0].ref);
  const state = restore(maintenance(removed, 'phagy'));
  expect(state.nodes).toEqual([]);
  expect(state.mutations).toEqual(initial.mutations);
  const seen = pairs.map(([p, a]) =>
    outcome(() => addNode(state, propose(p, a))),
  );
  const existing = addNode(state, propose('2 + 2', '4'));
  for (const a of ['5', 'alternate'])
    seen.push(
      outcome(() => addEntry(existing, existing.nodes[0].ref, '2 + 3', a)),
    );
  const edited = propose('two plus three', 'alternate');
  edited.entries = [
    {
      id: 'e',
      pattern: edited.pattern,
      alternatives: [
        {
          id: 'a',
          action: 'alternate',
          weight: 1,
          inhibition: '',
          remixed: false,
        },
        {
          id: 'b',
          action: 'five',
          weight: 1,
          inhibition: 'changed policy',
          remixed: false,
        },
      ],
    },
  ];
  seen.push(outcome(() => addNode(state, edited)));
  const unknown = {
    ...inhibition,
    id: 'unknown-rule',
    equivalenceVersion: 'unknown',
  };
  const unresolved = { ...state, mutations: [inhibition, unknown] };
  seen.push(
    outcome(() => addNode(unresolved, propose('two plus three', 'five'))),
  );
  expect(restore(state)).toEqual(state);
  report('S36', seen);
});
