import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import fixture from '../conformance/feedback-draw-v2.json';
import legacy from '../conformance/starter.json';
import {
  adaptImport,
  applyCommand,
  initKernel,
  networkDefault,
  parseLine,
  runCycle,
  seedSpecimen,
  useKernelWorker,
  validateSpecimen,
} from '../lib/specimen/kernel';
import { workspaceFile } from '../lib/specimen/workspace-file';

beforeAll(async () => {
  useKernelWorker(false);
  await initKernel(readFileSync('lib/specimen/wasm/specimen_wasm.wasm'));
});

const apply = (state, line) => applyCommand(state, parseLine(line).command);
const paired = (state) =>
  adaptImport(workspaceFile(state, networkDefault()), 'paired.json').specimen;
// The archived fixture predates native pattern IDs. Use its ordinary import
// once before comparing all fields of subsequent saves.
function openLegacy() {
  const state = adaptImport(JSON.stringify(legacy), 'starter.json').specimen;
  expect(state.feedbackRule).toBeUndefined();
  return state;
}

test('legacy and current coins replay by concrete contributor in either order', async () => {
  const pairs = new Set();
  for (const [version, original] of [
    ['legacy', openLegacy()],
    ['current', seedSpecimen()],
  ]) {
    const specimen = paired(original);
    expect(specimen).toEqual(original);
    expect(specimen.feedbackRule).toBe(
      version === 'current' ? fixture.rule : undefined,
    );
    for (const input of ['2+2', 'hello; 2+2', '2+2; hello']) {
      const { state, cycle } = await runCycle(specimen, input);
      const refs = cycle.segments.map((segment) => segment.contributors[0]);
      expect(refs).toHaveLength(input.split(';').length);
      expect(new Set(refs).size).toBe(refs.length);
      for (const row of fixture.cases) {
        state.settings.seed = row.seed;
        validateSpecimen(state);
        for (const [line, sign] of [
          ['/right', 1],
          ['/wrong', -1],
        ]) {
          const { state: next } = apply(state, line);
          const observed = [];
          for (const node of state.nodes) {
            const index = refs.indexOf(node.ref);
            const after = next.nodes.find((n) => n.ref === node.ref);
            if (index < 0) {
              expect(after).toEqual(node);
            } else {
              expect(after.strength).toBe(
                node.strength + sign * row[version][index],
              );
              observed[index] = Number(after.strength !== node.strength);
            }
          }
          expect(next.settings.seed).toBe(
            refs.length === 1 ? row.once : row.twice,
          );
          if (version === 'current' && refs.length === 2)
            pairs.add(observed.join(''));
        }
      }
    }
  }
  expect([...pairs].sort((a, b) => a.localeCompare(b))).toEqual([
    '00',
    '01',
    '10',
    '11',
  ]);
});

test('two green spans share a single trial across plain and paired saves', async () => {
  for (const source of [openLegacy(), seedSpecimen()]) {
    const { state, cycle } = await runCycle(source, fixture.repeatedGreen);
    const green = cycle.segments.filter((s) => s.color === 'green');
    expect(green).toHaveLength(2);
    const calc = state.nodes.find((node) => node.name === 'Calculate');
    for (const part of green) expect(part.contributors).toEqual([calc.ref]);
    for (const row of fixture.cases.slice(0, 2)) {
      state.settings.seed = row.seed;
      const plain = adaptImport(JSON.stringify(state), 'saved.json').specimen;
      const restored = paired(plain);
      expect(restored).toEqual(state);
      const result = apply(restored, '/right green');
      const next = result.state;
      const hit = row[source.feedbackRule ? 'current' : 'legacy'][0];
      expect(next.settings.seed).toBe(row.once);
      expect(next.nodes.find((n) => n.ref === calc.ref).strength).toBe(
        calc.strength + hit,
      );
      expect(next.nodes.filter((n) => n.ref !== calc.ref)).toEqual(
        state.nodes.filter((n) => n.ref !== calc.ref),
      );
      expect(result.message).toStartWith(`${hit} of 1 `);
      expect(next.history.at(-1).feedback).toEqual(['green']);
      const saved = paired(next);
      expect(saved).toEqual(next);
      for (const retry of ['/right green', '/wrong', '/wrong amber'])
        expect(() => apply(saved, retry)).toThrow(/already/);
      expect(saved.settings.seed).toBe(row.once);
    }
  }
});

test('only fresh starters, prose and pattern tables get the new rule by default', () => {
  for (const text of [
    '# Color\n\nTeal.',
    '[{"pattern":"hello","action":"Hi"}]',
  ]) {
    const created = adaptImport(text, 'source.txt');
    expect(created.specimen.feedbackRule).toBe(fixture.rule);
    expect(paired(created.specimen)).toEqual(created.specimen);
  }
  for (const source of [legacy, seedSpecimen()]) {
    const loose = { ...source };
    delete loose.schema;
    const restored = adaptImport(JSON.stringify(loose), 'old.json');
    expect(restored.kind).toBe('specimen');
    expect(restored.specimen.feedbackRule).toBe(source.feedbackRule);
  }
});

test('unknown feedback rules cannot be run, re-exported or reinterpreted on load', async () => {
  const { state } = await runCycle(seedSpecimen(), '2+2');
  const document = JSON.parse(workspaceFile(state, networkDefault()));
  for (const value of ['coin-v3', '', 2, null, false, {}]) {
    const specimen = { ...state, feedbackRule: value };
    const before = structuredClone(specimen);
    expect(() => apply(specimen, '/right')).toThrow(
      /Unsupported specimen feedback rule/,
    );
    expect(() => workspaceFile(specimen, document.network)).toThrow(
      /Unsupported specimen feedback rule/,
    );
    for (const input of [
      specimen,
      { ...document, specimen },
      { ...specimen, schema: undefined },
    ])
      expect(() => adaptImport(JSON.stringify(input), 'saved.json')).toThrow(
        /Unsupported specimen feedback rule/,
      );
    expect(specimen).toEqual(before);
  }
});
