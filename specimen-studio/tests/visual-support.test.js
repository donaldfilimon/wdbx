import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import starter from '../conformance/starter.json';
import {
  adaptImport,
  applyCommand,
  initKernel,
  networkDefault,
  parseLine,
  runCycle,
  saveResource,
  seedSpecimen,
  useKernelWorker,
} from '../lib/specimen/kernel';
import { workspaceFile } from '../lib/specimen/workspace-file';

beforeAll(async () => {
  useKernelWorker(false);
  await initKernel(readFileSync('lib/specimen/wasm/specimen_wasm.wasm'));
});

const paired = (state) =>
  adaptImport(workspaceFile(state, networkDefault()), 'paired.json').specimen;

test('a retained resource nodeRef never adds a vote on a fresh answer', async () => {
  const legacy = adaptImport(JSON.stringify(starter), 'starter.json').specimen;
  for (const source of [legacy, seedSpecimen()]) {
    const repeat = source.nodes.find((node) => node.name === 'Repeat');
    const greeting = source.nodes.find((node) => node.name === 'Greeting');
    const input = saveResource(source, {
      subsystem: 'dictionary',
      text: 'hello',
      value: 'An imported definition',
      resourceId: '',
      valence: 0,
      intensity: 0,
    });
    // The registered memory editor does not emit nodeRef. A full imported
    // specimen can retain this additional source field on a dictionary row.
    const support = input.resources.at(-1);
    expect(support.nodeRef).toBeUndefined();
    support.nodeRef = repeat.ref;
    const opened = paired(input);
    expect(opened.resources.at(-1)).toEqual(support);
    const { state, cycle } = await runCycle(opened, 'hello');
    expect(cycle.votes).toHaveLength(1);
    const [vote] = cycle.votes;
    expect(vote.nodeRef).toBe(greeting.ref);
    expect(vote.resources).toContain(support.ref);
    const [part] = cycle.segments;
    expect(part.sourceVotes).toEqual([vote.id]);
    state.settings.seed = 1;
    const { state: next, message } = applyCommand(
      state,
      parseLine('/right green').command,
    );
    const cold = paired(next);
    expect(cold).toEqual(next);
    expect(part.contributors).toEqual([greeting.ref]);
    expect(cold.nodes.find((n) => n.ref === repeat.ref)).toEqual(repeat);
    expect(cold.nodes.find((n) => n.ref === greeting.ref).strength).toBe(
      greeting.strength + 1,
    );
    expect(cold.settings.seed).toBe(1082269761);
    expect(cold.resources).toEqual(opened.resources);
    expect(message).toStartWith('1 of 1 ');
    expect(() => applyCommand(cold, parseLine('/wrong green').command)).toThrow(
      /already applied/,
    );

    // Model a pre-fix saved segment. Loading it and answering again must
    // preserve its recorded provenance without copying it to the new answer.
    const prior = structuredClone(state);
    prior.history[0].segments[0].contributors = [greeting.ref, repeat.ref];
    const historical = paired(prior);
    expect(historical.history).toEqual(prior.history);
    const replay = await runCycle(historical, 'hello');
    expect(replay.state.history[0]).toEqual(prior.history[0]);
    expect(replay.cycle.segments[0].contributors).toEqual([greeting.ref]);
  }
});
