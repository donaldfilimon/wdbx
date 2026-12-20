// CH01 / CH02 / CH04 / CH26. Production WASM uses the same synthetic
// workload and assertions as native/specimen-core/tests/node_boundary.rs.
import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import fixture from '../conformance/node-boundary.json';
import {
  addEntry,
  addNode,
  feedback,
  initKernel,
  runCycle,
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

const add = (state, pattern, action) =>
  addNode(state, { name: 'Reading', pattern, action });

async function cycle(state, input) {
  let progress = [];
  const result = await runCycle(state, input, (steps) => {
    progress = steps;
  });
  expect(
    progress
      .filter((step) => step.covered !== undefined)
      .map((step) => step.covered),
  ).toEqual(fixture.checkpoints);
  for (const phase of ['Retrieve', 'Index Rafts']) {
    expect(
      result.cycle.trace.find((step) => step.phase === phase).count,
    ).toEqual(fixture.expectedCandidates);
  }
  return result;
}

test('CH01 CH02 CH04 CH26 shared addresses never grant a vote or feedback in WASM', async () => {
  const blank = {
    ...seedSpecimen(),
    nodes: [],
    attachments: [],
    resources: [],
  };
  const { entryCapacity, lastStation, input, alias, aliasAction } = fixture;
  expect(blank.settings.entryLimit).toBe(entryCapacity);
  blank.settings.voteThreshold = fixture.threshold;
  blank.settings.chunkSize = fixture.chunkSize;
  let state = add(blank, 'station 0', 'Reading 0');
  const primary = state.nodes[0].ref;
  for (let i = 1; i < entryCapacity; i++) {
    state = addEntry(state, primary, 'station ' + i, 'Reading ' + i);
  }
  const originals = structuredClone(state.nodes[0].entries);
  expect(() => addEntry(state, primary, 'station 20', 'Reading 20')).toThrow(
    /full/,
  );
  expect(() => add(state, input, 'wrong original')).toThrow(/already stored/);
  for (let i = entryCapacity; i <= lastStation; i++) {
    state = add(state, 'station ' + i, 'Reading ' + i);
  }
  state = add(state, alias, aliasAction);
  const target = state.nodes.at(-1);
  target.strength = 1;
  expect(target.ref).not.toBe(primary);
  expect(state.nodes).toHaveLength(fixture.expectedNodes);
  expect(new Set(state.nodes.map((node) => node.patternId)).size).toBe(1);
  expect(state.nodes[0].entries).toEqual(originals);

  const absent = await cycle(state, fixture.missing);
  expect(absent.cycle.status).toBe('unmatched');
  expect(absent.cycle.votes).toEqual([]);
  expect(absent.cycle.segments[0].contributors).toEqual([]);

  const result = await cycle(state, input);
  const { votes, segments, id } = result.cycle;
  expect(votes).toHaveLength(2);
  expect(segments).toHaveLength(2);
  for (const [ref, expected] of [
    [primary, fixture.primaryAction],
    [target.ref, aliasAction],
  ]) {
    const vote = votes.find((v) => v.nodeRef === ref);
    const segment = segments.find((s) => s.text === expected);
    expect(vote.confidence).toBe(100);
    expect(vote.evidence.jitter).toBe(0);
    expect(segment.contributors).toEqual([ref]);
    expect(segment.sourceVotes).toEqual([vote.id]);
  }
  const color = segments.find((s) => s.text === aliasAction).color;
  result.state.settings.seed = 1;
  const changed = feedback(result.state, id, false, color).state;
  expect(changed.nodes).toEqual(state.nodes.slice(0, -1));
  expect(() => feedback(changed, id, false, color)).toThrow();
  const restored = validateSpecimen(JSON.parse(JSON.stringify(changed)));
  expect(restored.nodes[0].entries).toEqual(originals);
  expect(restored.nodes).toEqual(changed.nodes);
  expect(restored.history).toEqual(changed.history);
});
