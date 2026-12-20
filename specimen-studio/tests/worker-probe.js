import boundary from '../conformance/node-boundary.json';
import fixture from '../conformance/trace-idle-v1.json';
import starter from '../conformance/starter.json';
export { supportCases } from './support-context';
import {
  addEntry,
  addNode,
  feedback,
  initKernel,
  maintenance,
  observeContext,
  runCycle,
  seedSpecimen,
  useKernelWorker as configureWorker,
  validateSpecimen,
} from '../lib/specimen/kernel';

// Observe genuine browser Worker traffic. Forward all payloads unchanged.
let starts = 0;
const jobs = [],
  posted = [],
  completed = [],
  streamed = [];
export async function start({ worker, wasm, enabled }) {
  const post = Reflect.get(Worker.prototype, 'postMessage');
  Worker.prototype.postMessage = function (...args) {
    const [data] = args;
    const value = Reflect.apply(post, this, args);
    if (data.type === 'init') {
      starts++;
      this.addEventListener('message', ({ data }) => {
        if (data.type === 'result') completed.push(data.id);
        if (data.type === 'trace' && data.step.phase === 'Compose')
          streamed.push(data.id);
      });
    } else {
      jobs.push(data.request.op);
      posted.push(data.id);
    }
    return value;
  };
  if (!enabled) configureWorker(false);
  await initKernel(wasm, { worker });
}

const outcome = (p) =>
  p.then(
    () => 'fulfilled',
    (e) => (e.name === 'KernelError' ? e.code : e.name),
  );

export async function overlap() {
  const state = seedSpecimen();
  const original = structuredClone(state);
  let steps = 0;
  const cancel = new AbortController();
  const pending = [
    outcome(
      runCycle(
        state,
        'What is 2 + 2?',
        () => {
          steps++;
          cancel.abort();
        },
        cancel.signal,
      ),
    ),
    outcome(observeContext(state)),
  ];
  let timer;
  const deadline = new Promise((resolve) => {
    timer = setTimeout(() => resolve('pending'), 2000);
  });
  const outcomes = await Promise.all(
    pending.map((p) => Promise.race([p, deadline])),
  );
  clearTimeout(timer);
  const result = await runCycle(state, 'What is 2 + 2?');
  check(
    steps === 1 && same(state, original),
    'cancelled work leaked progress or changed input',
  );
  return { outcomes, starts, answer: result.cycle.segments[0].text, jobs };
}

function check(predicate, message) {
  if (!predicate) throw new Error(message);
}
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const restored = (state) => validateSpecimen(JSON.parse(JSON.stringify(state)));

function refusal(run, pattern) {
  try {
    run();
  } catch (error) {
    if (pattern.test(error.message)) return;
    throw error;
  }
  throw new Error('Unexpected acceptance for ' + pattern);
}

async function boundaryCycles() {
  const {
    input,
    missing,
    lastStation,
    alias,
    aliasAction,
    primaryAction,
    entryCapacity,
    expectedCandidates,
    expectedNodes,
    checkpoints,
  } = boundary;
  const blank = {
    ...seedSpecimen(),
    nodes: [],
    attachments: [],
    resources: [],
  };
  check(blank.settings.entryLimit === entryCapacity, 'entry capacity drift');
  blank.settings.voteThreshold = boundary.threshold;
  blank.settings.chunkSize = boundary.chunkSize;
  const add = (state, pattern, action) =>
    addNode(state, { name: 'Reading', pattern, action });
  let state = add(blank, 'station 0', 'Reading 0');
  const primary = state.nodes[0].ref;
  for (let i = 1; i < entryCapacity; i++)
    state = addEntry(state, primary, 'station ' + i, 'Reading ' + i);
  const originals = structuredClone(state.nodes[0].entries);
  refusal(() => addEntry(state, primary, 'station 20', 'Reading 20'), /full/);
  refusal(() => add(state, input, 'wrong original'), /already stored/);
  for (let i = entryCapacity; i <= lastStation; i++)
    state = add(state, 'station ' + i, 'Reading ' + i);
  state = add(state, alias, aliasAction);
  const target = state.nodes.at(-1);
  target.strength = 1;
  const addresses = new Set(state.nodes.map((n) => n.patternId)).size;
  check(
    addresses === 1 &&
      state.nodes.length === expectedNodes &&
      primary !== target.ref,
    'shared address construction',
  );
  async function cycle(prompt) {
    let progress = [];
    const result = await runCycle(state, prompt, (trace) => {
      progress = trace;
    });
    const covered = progress
      .filter((t) => t.covered !== undefined)
      .map((t) => t.covered);
    check(same(covered, checkpoints), 'incorrect checkpoint sequence');
    for (const phase of ['Retrieve', 'Index Rafts']) {
      check(
        result.cycle.trace.find((t) => t.phase === phase).count ===
          expectedCandidates,
        'incorrect candidate count',
      );
    }
    return { result, covered };
  }
  const absent = await cycle(missing);
  const miss = absent.result.cycle;
  check(
    miss.status === 'unmatched' &&
      !miss.votes.length &&
      !miss.segments[0].contributors.length,
    'shared address granted an unmatched vote',
  );
  const { result, covered } = await cycle(input);
  const { votes, segments, id } = result.cycle;
  check(
    votes.length === 2 && segments.length === 2,
    'unexpected number of contributors',
  );
  const paired = [];
  for (const [ref, text] of [
    [primary, primaryAction],
    [target.ref, aliasAction],
  ]) {
    const v = votes.find((v) => v.nodeRef === ref),
      part = segments.find((s) => s.text === text);
    check(
      v.confidence === 100 &&
        v.evidence.jitter === 0 &&
        same(part.contributors, [ref]) &&
        same(part.sourceVotes, [v.id]),
      'wrong attribution',
    );
    paired.push([part.text, v.confidence]);
  }
  const color = segments.find((s) => s.text === aliasAction).color;
  result.state.settings.seed = 1;
  const changed = feedback(result.state, id, false, color).state;
  refusal(() => feedback(changed, id, false, color), /already/);
  const saved = restored(changed);
  check(
    same(saved.nodes, state.nodes.slice(0, -1)) &&
      same(saved.nodes[0].entries, originals) &&
      same(saved.history, changed.history),
    'feedback touched unrelated data',
  );
  return {
    addresses,
    nodes: state.nodes.length,
    miss: miss.status,
    covered,
    paired,
    surviving: saved.nodes.length,
  };
}

// Same generated originals as the native permit test. On the browser's
// cooperative lane the observation is complete coverage, not parallelism.
export async function activeScans() {
  const state = addNode(
    { ...seedSpecimen(), nodes: [], resources: [], attachments: [] },
    { name: 'Target 0', pattern: 'station 0', action: 'Answer 0' },
  );
  Object.assign(state.settings, {
    maxNodes: 2000,
    voteThreshold: 100,
    chunkSize: 256,
    scanLimit: 2,
  });
  state.nodes = Array.from({ length: 1002 }, (_, i) => {
    const node = structuredClone(state.nodes[0]);
    node.ref = 'n' + i;
    const entry = node.entries[0];
    entry.id = 'e' + i;
    entry.pattern = 'station ' + i;
    entry.alternatives[0].id = 'a' + i;
    entry.alternatives[0].action = 'Answer ' + i;
    return node;
  });
  let trace;
  const { cycle } = await runCycle(restored(state), 'station 1001', (steps) => {
    trace = steps;
  });
  const checkpoints = trace
    .filter((t) => t.covered !== undefined)
    .map((t) => t.covered);
  const scores = trace.find((t) => t.phase === 'Deep scan').scoringV1;
  check(
    cycle.votes.length === 1 && cycle.segments.length === 1,
    'last entry must be the only winner',
  );
  return [
    checkpoints,
    scores.searchText,
    scores.votingText,
    cycle.votes[0].nodeRef,
    cycle.segments[0].text,
  ];
}

async function retrieval() {
  const { input, nodes, sizes, base, decoy } = fixture.S18;
  const rows = [];
  for (const size of sizes) {
    const resources = base.slice(0, size);
    for (let i = resources.length; i < size; i++)
      resources.push({
        ...decoy,
        ref: 'd' + i,
        subsystem: i % 2 ? 'thesaurus' : 'chargebook',
      });
    const before = validateSpecimen({
      ...starter,
      nodes,
      resources,
      atp: { valence: 0, intensity: 0, lastUpdate: 0, cooldownUntil: 0 },
    });
    let live = [];
    const { state, cycle } = await runCycle(before, input, (steps) => {
      live = steps;
    });
    const visits = live.filter((t) => Object.hasOwn(t, 'resourceCandidates'));
    const scan = cycle.trace.filter((t) => t.phase === 'Deep scan');
    check(
      cycle.status === 'complete' &&
        cycle.votes.length === 1 &&
        scan.length === 1 &&
        visits.length === 1 &&
        visits[0].phase === 'Compose',
      'missing live retrieval trace',
    );
    check(
      !/wrong order|not a hit/.test(cycle.segments[0].text),
      'unrelated resource consumed',
    );
    const saved = restored(state);
    check(
      same(saved.history.at(-1).trace, cycle.trace) &&
        !JSON.stringify(saved.history).includes('resourceCandidates'),
      'live counters leaked into history',
    );
    rows.push([
      size,
      visits[0].resourceCandidates,
      scan[0].count,
      cycle.votes[0].resources,
      state.atp.valence,
    ]);
  }
  return rows;
}

let plain, observed;
const unmet = 'rep unmatched foo';
export async function prepare() {
  const chapters = await boundaryCycles();
  const s18 = await retrieval();
  const { nodes, min, max } = fixture.S37;
  plain = validateSpecimen({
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
  observed = addNode(plain, {
    name: 'Repeat Observer',
    pattern: 'observer context',
    action: 'note repeats',
    type: 'B',
  });
  for (let i = 0; i < 2; i++) {
    const { state, cycle } = await runCycle(observed, unmet);
    check(cycle.status === 'unmatched', 'observer needs two unmatched inputs');
    observed = state;
  }
  return { chapters, s18 };
}

export async function idle(mode) {
  const before = plain;
  plain = restored(maintenance(before, mode));
  const count = plain.nodes[0].entries[0].alternatives.length;
  if (mode === 'phagy')
    check(same(before.nodes, plain.nodes), 'cleanup altered originals');
  if (before.mutations.length)
    check(same(before.mutations, plain.mutations), 'lost mutation history');
  const record = plain.mutations[0];
  if (record)
    check(
      record.slot === 'w0' && same(record.retiredSlots, ['w4']),
      'incorrect retirement',
    );
  // Studio performs maintenance inline. Context nodes trigger a second,
  // asynchronous review. Check that path separately from the pattern-only pair.
  const next = maintenance(observed, mode);
  observed = restored(await observeContext(next));
  const matching = observed.proposals.filter((p) => p.pattern === unmet);
  check(
    matching.length === 1 &&
      matching[0].status === 'pending' &&
      matching[0].evidence === 2,
    'missing or duplicate observer proposal',
  );
  check(
    same(observed.mutations, next.mutations) &&
      observed.nodes[0].entries[0].alternatives.length === count,
    'review changed lineage or count',
  );
  return [plain.events[0].title, count, plain.mutations.length];
}

export function traffic() {
  check(
    new Set(posted).size === posted.length && same(completed, posted),
    'missing or misdirected result',
  );
  check(
    same(
      streamed,
      posted.filter((_, i) => jobs[i] === 'cycle'),
    ),
    'missing worker Compose trace',
  );
  return { starts, jobs };
}

export async function recover() {
  const state = seedSpecimen();
  const original = structuredClone(state);
  const stopped = await outcome(
    runCycle(state, 'What is 2 + 2?', undefined, AbortSignal.abort()),
  );
  check(starts === 0 && !jobs.length, 'pre-cancelled request reached a worker');
  const unsent = new AbortController();
  const invalid = await outcome(
    observeContext({ ...state, nonCloneable: () => {} }, unsent.signal),
  );
  // This controller belongs to the request that never left the page.
  // Its later cancellation must have no effect on this worker.
  unsent.abort();
  const trap = await outcome(
    observeContext({ ...state, events: null, history: null }),
  );
  const [retry, review] = await Promise.all([
    runCycle(state, 'What is 2 + 2?'),
    observeContext(state),
  ]);
  check(
    same(state, original) && same(review.nodes, state.nodes),
    'retry changed input or review crossed jobs',
  );
  return {
    ...traffic(),
    stopped,
    invalid,
    trap,
    answer: retry.cycle.segments[0].text,
  };
}
