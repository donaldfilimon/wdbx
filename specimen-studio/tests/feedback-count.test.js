import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import legacy from '../conformance/starter.json';
import {
  applyCommand,
  initKernel,
  parseLine,
  runCycle,
  useKernelWorker,
  validateSpecimen,
} from '../lib/specimen/kernel';

beforeAll(async () => {
  useKernelWorker(false);
  await initKernel(readFileSync('lib/specimen/wasm/specimen_wasm.wasm'));
});

test('feedback reports changed strengths, including a capped draw before another contributor', async () => {
  // These exact seed outcomes are the original unmarked specimen's replay.
  const specimen = structuredClone(legacy);
  const greeting = specimen.nodes.find((n) => n.name === 'Greeting');
  greeting.strength = specimen.settings.maxStrength;
  const { state, cycle } = await runCycle(specimen, 'hello; 2+2');
  const refs = [...new Set(cycle.segments.flatMap((s) => s.contributors))];
  const strengths = (s) =>
    refs.map((ref) => s.nodes.find((n) => n.ref === ref).strength);
  expect(refs[0]).toBe(greeting.ref);
  expect(strengths(state)).toEqual([10, 6]);
  for (const [line, seed, expected, nextSeed] of [
    ['/right', 1, [10, 7], 469849415],
    ['/right', 42, [10, 6], 2550967741],
    ['/wrong', 42, [9, 6], 2550967741],
  ]) {
    state.settings.seed = seed;
    validateSpecimen(state);
    const { command } = parseLine(line);
    const { state: next, message } = applyCommand(state, command);
    const before = strengths(state);
    const after = strengths(next);
    expect(after).toEqual(expected);
    expect(next.settings.seed).toBe(nextSeed);
    const count = after.filter((v, i) => v !== before[i]).length;
    expect(message).toBe(
      `${count} of 2 contributors changed strength after independent coin flips.`,
    );
    expect(next.events[0].detail).toBe(message);
    const other = parseLine(line === '/right' ? '/wrong' : '/right');
    expect(() => applyCommand(next, other.command)).toThrow(/already applied/);
    expect(next.settings.seed).toBe(nextSeed);
  }
});
