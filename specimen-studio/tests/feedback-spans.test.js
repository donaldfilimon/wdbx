import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import fixture from '../conformance/feedback-spans-v1.json';
import draws from '../conformance/feedback-draw-v2.json';
import starter from '../conformance/starter.json';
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

const node = (state, name) => state.nodes.find((n) => n.name === name);
const strengths = (state) =>
  ['Calculate', 'Greeting', 'Repeat'].map((name) => node(state, name).strength);

function provenance(state, layout) {
  const { segments } = state.history[0];
  const colors = ['green', 'violet', 'amber', 'blue', 'rose', 'cyan'];
  assert.equal(segments.length, 1 + (layout.length - 1) * colors.length);
  const voters = new Map([
    [node(state, 'Calculate').ref, 'C'],
    [node(state, 'Greeting').ref, 'G'],
  ]);
  const repeat = node(state, 'Repeat').ref;
  assert.equal(voters.size, 2);
  assert(!voters.has(repeat));
  const refs = [];
  for (const [index, segment] of segments.entries()) {
    assert.equal(segment.color, colors[index % colors.length]);
    assert.equal(segment.contributors.length, 1);
    const [ref] = segment.contributors;
    assert(ref);
    if (segment.color === 'green') {
      assert(voters.has(ref));
      refs.push(ref);
    } else if (segment.color === 'violet') {
      assert.equal(ref, repeat);
    } else {
      assert.equal(ref, node(state, 'Calculate').ref);
    }
  }
  const symbols = (ids) => ids.map((id) => voters.get(id)).join('');
  const green = symbols(refs);
  assert.equal(green, layout);
  return { green, order: symbols([...new Set(refs)]), spans: segments.length };
}

function trial(version, layout, state, draw, file) {
  const { spans, green, order } = provenance(state, layout);
  const before = structuredClone(state);
  before.settings.seed = draw.seed;
  validateSpecimen(before);
  const expected = structuredClone(before);
  const { state: next, message } = applyCommand(
    before,
    parseLine('/right green').command,
  );
  let hits = 0;
  for (const [i, letter] of [...order].entries()) {
    const voter = node(expected, letter === 'C' ? 'Calculate' : 'Greeting');
    voter.strength += draw[version][i];
    hits += draw[version][i];
  }
  assert.equal(JSON.stringify(next.nodes), JSON.stringify(expected.nodes));
  assert.equal(
    message,
    `${hits} of ${order.length} contributors changed strength after independent coin flips.`,
  );
  const [event] = next.events;
  assert(event.id);
  assert.equal(event.type, 'feedback');
  assert.equal(event.title, 'Positive feedback');
  assert.equal(event.detail, message);
  expected.events.unshift(event);
  expected.updatedAt = next.updatedAt;
  expected.history[0].feedback = ['green'];
  expected.settings.seed = order.length === 1 ? draw.once : draw.twice;
  assert.deepEqual(next, expected);
  const network = networkDefault();
  const saved = workspaceFile(next, network);
  assert.deepEqual(JSON.parse(saved), {
    schema: 'wdbx.native.v2',
    specimen: next,
    network,
  });
  writeFileSync(file, saved, { flag: 'wx' });
  return {
    version,
    layout,
    seed: before.settings.seed,
    spans,
    green,
    order,
    from: strengths(before),
    to: strengths(next),
    next: next.settings.seed,
    message,
    event: event.type,
    feedback: next.history[0].feedback,
  };
}

test('S27 green repetitions select each voter once through WASM and cold paired reopen', async () => {
  useKernelWorker(false);
  await initKernel(readFileSync('lib/specimen/wasm/specimen_wasm.wasm'));
  const legacy = adaptImport(JSON.stringify(starter), 'starter.json').specimen;
  assert(!Object.hasOwn(legacy, 'feedbackRule'));
  const current = seedSpecimen();
  assert.equal(current.feedbackRule, draws.rule);
  const profile = mkdtempSync(join(tmpdir(), 's27-'));
  try {
    const results = [];
    for (const [version, source] of [
      ['legacy', legacy],
      ['current', current],
    ]) {
      source.settings.fanoutLimit = fixture.fanoutLimit;
      validateSpecimen(source);
      for (const layout of fixture.layouts) {
        const input = Array.from(layout, (c) => fixture.phrases[c]).join(
          fixture.join,
        );
        const { state, cycle } = await runCycle(source, input);
        assert.deepEqual(state.history, [cycle]);
        assert.deepEqual(cycle.feedback, []);
        for (const seed of fixture.seeds) {
          const draw = draws.cases.find((row) => row.seed === seed);
          const file = join(profile, `${results.length}.json`);
          results.push(trial(version, layout, state, draw, file));
        }
      }
    }
    assert.equal(results.length, 80);
    // A new process has a fresh module instance and receives only the saved pairs.
    const child = Bun.spawnSync({
      cmd: [
        process.execPath,
        'tests/feedback-spans-reopen.mjs',
        '--profile',
        profile,
      ],
      stdin: 'ignore',
      timeout: 30000,
    });
    assert.equal(child.exitCode, 0, child.stderr.toString());
    const refusals = JSON.parse(child.stdout.toString());
    assert.equal(refusals.length, results.length);
    for (const [i, row] of results.entries()) row.retries = refusals[i];
    process.stdout.write(
      's27-host wasm\ns27-v1 ' + JSON.stringify(results) + '\n',
    );
  } finally {
    rmSync(profile, { recursive: true });
  }
}, 45000);
