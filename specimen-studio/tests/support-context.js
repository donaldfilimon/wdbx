// Shared by the in-process Bun and real Chromium worker checks.
import fixture from '../conformance/support-context-v1.json';
import {
  addNode,
  runCycle,
  saveResource,
  seedSpecimen,
  validateSpecimen,
} from '../lib/specimen/kernel';

async function observe(scenario) {
  const {
    id,
    order,
    action,
    peer,
    unlink,
    input = fixture.sensor.pattern,
  } = scenario;
  const check = (ok, detail) => {
    if (!ok) throw new Error(id + ': ' + detail);
  };
  let state = addNode(
    { ...seedSpecimen(), nodes: [], resources: [], attachments: [] },
    { ...fixture.sensor, action: fixture.actions[action] },
  );
  if (peer) state = addNode(state, fixture.peer);
  const address = state.nodes[0].patternId;
  const names = new Map(state.nodes.map((n) => [n.ref, n.name]));
  check(
    names.size === (peer ? 2 : 1) &&
      address &&
      state.nodes.every((n) => n.patternId === address),
    'expected distinct nodes at one address',
  );
  const refs = new Map();
  for (const key of order) {
    const resourceId = key === 'w' && !unlink ? address : '';
    state = saveResource(state, {
      ...fixture.dictionary[key],
      subsystem: 'dictionary',
      resourceId,
      valence: 0,
      intensity: 0,
    });
    const row = state.resources.at(-1);
    check(
      row.resourceId === resourceId &&
        (row.patternId === address) === 'ad'.includes(key),
      'unexpected structural or linked key',
    );
    check(!refs.has(row.ref), 'resource reference reused');
    refs.set(row.ref, key);
  }
  // The wrong-order d and activating a share an address. The vote key
  // and unrelated linked resource must each have their own address.
  check(
    new Set(state.resources.map((r) => r.patternId)).size ===
      (order.includes('v') ? 3 : 2),
    'unexpected structural collision',
  );
  let refusal;
  try {
    saveResource(state, { ...state.resources[0], resourceId: 'missing' });
  } catch (error) {
    refusal = error;
  }
  check(
    refusal?.code === 'Invalid' &&
      refusal.message === 'The linked ID must belong to a stored node.',
    'dangling link was not refused',
  );
  const live = [];
  const result = await runCycle(validateSpecimen(state), input, (steps) =>
    live.push(steps.at(-1)),
  );
  const compose = live.filter((step) => step.phase === 'Compose');
  check(compose.length === 1, 'expected one live Compose report');
  const { cycle } = result;
  const restored = validateSpecimen(JSON.parse(JSON.stringify(result.state)));
  check(
    JSON.stringify(restored.history.at(-1)) === JSON.stringify(cycle) &&
      JSON.stringify(restored.resources) === JSON.stringify(state.resources),
    'round trip changed resources or cycle',
  );
  const { votes, segments } = cycle;
  for (const phase of ['Retrieve', 'Deep scan', 'Vote']) {
    check(
      live.find((step) => step.phase === phase)?.count === votes.length,
      'unexpected ' + phase + ' count',
    );
  }
  check(segments.length === Math.max(1, votes.length), 'segment count');
  if (!votes.length) {
    check(
      segments[0].text === 'That action is inhibited.' &&
        !segments[0].sourceVotes.length &&
        !segments[0].contributors.length,
      'inhibited output has a source',
    );
  }
  const observed = votes.map((vote) => {
    check(
      vote.input === input && vote.resources.every((ref) => refs.has(ref)),
      'unknown input or resource',
    );
    const selected = vote.resources.map((ref) => refs.get(ref)).join('');
    const segment = segments.find(
      (s) => s.sourceVotes.length === 1 && s.sourceVotes[0] === vote.id,
    );
    check(
      segment?.contributors.length === 1 &&
        segment.contributors[0] === vote.nodeRef,
      'segment lost vote or contributor',
    );
    return [names.get(vote.nodeRef), selected, segment.text];
  });
  observed.sort(([a], [b]) => a.localeCompare(b));
  return [id, cycle.status, compose[0].resourceCandidates, observed];
}

export async function supportCases() {
  if (fixture.version !== 1) throw new Error('Unsupported resource fixture');
  const observations = [];
  for (const scenario of fixture.cases)
    observations.push(await observe(scenario));
  return observations;
}
