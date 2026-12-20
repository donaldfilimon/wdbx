import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';

const file = (name) => readFileSync(new URL('../' + name, import.meta.url));
const fixture = JSON.parse(file('conformance/cycle-parity-v1.json'));
const starter = JSON.parse(file('conformance/starter.json'));
const wasm = await WebAssembly.compile(
  file('lib/specimen/wasm/specimen_wasm.wasm'),
);

// Use the release call ABI with local imports equivalent to FixedHost.
// Four big-endian words per UUID, starting at 00000000-0000-4000-8000-000000000001.
async function fixedHost() {
  let word = 0;
  const instance = await WebAssembly.instantiate(wasm, {
    env: {
      now_ms: () => fixture.clock,
      random_u32: () => (++word % 4 === 0 ? word / 4 : 0),
      progress: () => {},
    },
  });
  const { alloc, call, free, memory } = instance.exports;
  const send = (request) => {
    const bytes = new TextEncoder().encode(JSON.stringify(request));
    const input = alloc(bytes.length);
    new Uint8Array(memory.buffer, input, bytes.length).set(bytes);
    // call takes ownership of input. Only the returned buffer is ours.
    const packed = call(input, bytes.length);
    const ptr = Number(packed >> 32n);
    const len = Number(packed & 0xffffffffn);
    try {
      return JSON.parse(
        new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len)),
      );
    } finally {
      free(ptr, len);
    }
  };
  const ok = (request) => {
    const reply = send(request);
    expect(reply).toHaveProperty('ok');
    return reply.ok;
  };
  const cycle = (state, input) => {
    ok({ op: 'validate', state });
    const result = ok({ op: 'cycle', state, input });
    expect(result.cycle.status).toBe('complete');
    return result;
  };
  return { send, ok, cycle };
}

async function s16({ input, sensor, resources, orders }) {
  expect(resources.a.patternId).toBe(resources.d.patternId);
  expect(resources.a.patternId).not.toBe(resources.v.patternId);
  const rows = [];
  for (const order of orders) {
    const host = await fixedHost();
    const state = {
      ...starter,
      nodes: [sensor],
      resources: [...order].map((key) => resources[key]),
    };
    const { cycle } = host.cycle(state, input);
    expect(cycle.votes).toHaveLength(1);
    expect(cycle.segments).toHaveLength(1);
    const answer = cycle.segments[0];
    expect(answer.text).not.toContain('unrelated');
    rows.push([
      order,
      cycle.votes[0].resources,
      answer.text,
      answer.contributors,
    ]);
  }
  return rows;
}

function jitter({ cycle }) {
  expect(cycle.votes.map((v) => v.nodeRef)).toEqual(['peer', 'sensor']);
  const n = cycle.votes[1].evidence.jitter;
  expect(Number.isFinite(n)).toBe(true);
  return n;
}

async function s28({ input, nodes, link, trials }) {
  const rows = [];
  for (const [hard, seed] of trials) {
    const host = await fixedHost();
    const state = {
      ...starter,
      nodes,
      resources: [],
      attachments: [{ ...link, hard }],
    };
    const first = host.cycle(state, input);
    expect(jitter(first)).toBe(0);
    first.state.settings.seed = seed;
    host.ok({ op: 'validate', state: first.state });
    const feedback = {
      op: 'feedback',
      state: first.state,
      cycleId: first.cycle.id,
      right: false,
    };
    const { state: next } = host.ok(feedback);
    expect(next.attachments).toEqual(state.attachments);
    expect(next.nodes[1].strength).toBe(4);
    const repeat = host.send({ ...feedback, state: next });
    expect(repeat.error.message).toBe(
      'Feedback was already applied to this answer or segment.',
    );
    const after = host.cycle(next, input);
    expect(after.state.attachments).toEqual(state.attachments);
    rows.push([
      next.attachments[0].hard,
      seed,
      next.nodes[0].strength,
      jitter(after) !== 0,
      repeat.error.code,
    ]);
  }
  return rows;
}

for (const [id, observe] of [
  ['S16', s16],
  ['S28', s28],
]) {
  test(id + ' cycle parity on the WASM command ABI', async () => {
    expect(fixture.version).toBe(1);
    expect(fixture.clock).toBe(1767225600000);
    const rows = await observe(fixture[id]);
    expect(rows).toEqual(fixture[id].expected);
    expect(await observe(fixture[id])).toEqual(rows);
    console.log('cycle-parity-v1 ' + id + ' ' + JSON.stringify(rows));
  });
}
