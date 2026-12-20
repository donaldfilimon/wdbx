import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { phaseTimeline, traceDetail } from '../lib/specimen/insights';
import starter from '../conformance/starter.json';
import fixture from '../conformance/score-work-v1.json';
import side from '../conformance/trace-idle-v1.json';
import {
  addNode,
  initKernel,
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

function specimen({ threshold = 62, patterns, link, size }) {
  let state = {
    ...starter,
    nodes: [],
    resources: [],
    attachments: [],
    settings: {
      ...starter.settings,
      voteThreshold: threshold,
      jitter: 0,
      chunkSize: 2,
    },
    atp: { valence: 0, intensity: 0, lastUpdate: 0, cooldownUntil: 0 },
  };
  for (const [i, pattern] of patterns.entries()) {
    state = addNode(state, {
      name: 'Reading ' + i,
      pattern,
      action: size === undefined ? 'Answer ' + i : '&recall(&current_input)',
    });
  }
  if (link) {
    state.attachments = [
      {
        id: 'edge',
        from: state.nodes[0].ref,
        to: state.nodes[1].ref,
        hard: true,
        bidirectional: false,
        affinity: 1,
        origin: 'manual',
        evidence: 0,
      },
    ];
  }
  if (size) {
    const { base, decoy } = side.S18;
    state.resources = base.slice(0, size);
    for (let i = state.resources.length; i < size; i++)
      state.resources.push({
        ...decoy,
        ref: 'd' + i,
        subsystem: i % 2 ? 'thesaurus' : 'chargebook',
      });
  }
  return validateSpecimen(state);
}

test('S18 WASM separates actual text scores from saved voting jobs', async () => {
  const seen = [];
  for (const row of fixture.cases) {
    let live = [];
    const { state, cycle } = await runCycle(specimen(row), row.input, (t) => {
      live = t;
    });
    const saved = validateSpecimen(
      JSON.parse(JSON.stringify(state)),
    ).history.at(-1).trace;
    expect(saved).toEqual(cycle.trace);
    expect(
      saved.some((s) => 'scoringV1' in s || 'resourceCandidates' in s),
    ).toBe(false);
    expect(live.filter((s) => 'scoringV1' in s)).toHaveLength(1);
    const scan = live.find((s) => s.phase === 'Deep scan');
    const work = scan.scoringV1;
    expect(saved.find((s) => s.phase === 'Deep scan').count).toBe(scan.count);
    const old = saved.find((s) => s.phase === 'Deep scan');
    const stored = JSON.stringify(old);
    expect(traceDetail(old)).toBe(
      'Voting jobs visited ' +
        scan.count +
        '. This saved trace omits score counts.',
    );
    expect(phaseTimeline([old])[0].detail).toBe(traceDetail(old));
    expect(JSON.stringify(old)).toBe(stored);
    expect(traceDetail(scan)).toContain(
      'Text score calls in search ' + work.searchText,
    );
    expect(phaseTimeline([scan])[0].detail).toBe(scan.detail);
    expect(traceDetail({ ...old, detail: 'custom trace' })).toBe(
      'custom trace',
    );
    expect(traceDetail({ ...old, phase: 'Other' })).toBe(old.detail);
    const result = [
      live.find((s) => s.phase === 'Retrieve').count,
      work.searchText,
      work.votingText,
      work.suppliedVisual,
      work.survivors,
      work.attachedJobs,
      work.negationSkips,
      scan.count,
      live.find((s) => s.phase === 'Compose').resourceCandidates,
      cycle.votes.length,
    ];
    console.log('score-work-v1', row.name, JSON.stringify(result));
    seen.push(result);
  }
  expect(seen).toEqual(fixture.cases.map((row) => row.expected));
});

test('S18 cancelled WASM dispatch has no completed trace or mutation', async () => {
  const row = fixture.cases[0];
  const state = specimen(row);
  const original = structuredClone(state);
  const live = [];
  await expect(
    runCycle(
      state,
      row.input,
      (steps) => live.push(steps),
      AbortSignal.abort(),
    ),
  ).rejects.toMatchObject({ name: 'AbortError' });
  expect(live).toEqual([]);
  expect(state).toEqual(original);
});
