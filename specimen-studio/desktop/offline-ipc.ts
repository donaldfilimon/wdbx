// Loaded only by the private macOS E2E host. No mocked transport, model,
// file picker, WebDriver or user document is needed for this check.
import {
  applyCommand,
  initKernel,
  parseLine,
  seedSpecimen,
} from '../lib/specimen/kernel';
import { kernelUrls } from '../lib/specimen/kernel-url';
import {
  analyzeImage,
  assetBytes,
  capabilities,
  learnVisual,
  loadSnapshot,
  runVisual,
} from '../lib/specimen/lab-api';
import {
  acceptSnapshot,
  callNative,
  NativeError,
  persistNative,
  replaceNative,
  runNative,
} from '../lib/specimen/native';
import type { Cycle, Specimen } from '../lib/specimen/types';

function check(condition: unknown, note: string): asserts condition {
  if (!condition) throw new Error(note);
}

const focus = { x: 0, y: 0, width: 1, height: 1 };

function redPixel() {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 1;
  const drawing = canvas.getContext('2d');
  check(drawing, 'no drawing context');
  drawing.fillStyle = 'rgb(255,0,0)';
  drawing.fillRect(0, 0, 1, 1);
  return Array.from(atob(canvas.toDataURL().split(',')[1]), (c) =>
    c.charCodeAt(0),
  );
}

function singleVote(cycle: Cycle, ref: string) {
  check(
    cycle.votes.length === 1 && cycle.votes[0].nodeRef === ref,
    'voting node',
  );
  const [part] = cycle.segments;
  check(
    cycle.segments.length === 1 && part.color === 'green',
    'green selection',
  );
  check(
    part.sourceVotes.length === 1 && part.sourceVotes[0] === cycle.votes[0].id,
    'source vote',
  );
  check(
    part.contributors.length === 1 && part.contributors[0] === ref,
    'unexpected credit',
  );
}

function credit(state: Specimen) {
  const parsed = parseLine('/right green');
  check(parsed.kind === 'command', 'feedback parse');
  const before = { ...state, settings: { ...state.settings, seed: 1 } };
  return applyCommand(before, parsed.command).state;
}

function strength(state: Specimen, name: string) {
  const rows = state.nodes.filter((node) => node.name === name);
  check(rows.length === 1, 'fixture node');
  return rows[0].strength;
}

async function fingerprint(value: unknown) {
  const bytes = new TextEncoder().encode(JSON.stringify(value));
  const result = await crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(result), (b) =>
    b.toString(16).padStart(2, '0'),
  ).join('');
}

function verifyHistory(
  state: Specimen,
  imageRef: string,
  asset: string,
  count: number,
) {
  check(state.history.length === count, 'stored history');
  const [text, visual] = state.history;
  const greeting = state.nodes.find((node) => node.name === 'Greeting');
  const resource = state.resources.find(
    (item) => item.subsystem === 'imaginarium',
  );
  check(
    greeting &&
      resource &&
      'asset' in resource &&
      resource.asset === asset &&
      'nodeRef' in resource &&
      resource.nodeRef === imageRef,
    'stored association',
  );
  singleVote(text, greeting.ref);
  check(
    text.votes[0].resources.includes(resource.ref),
    'stored supporting resource',
  );
  if (count === 2) {
    singleVote(visual, imageRef);
    const evidence = 'imageEvidence' in visual ? visual.imageEvidence : null;
    check(
      evidence &&
        typeof evidence === 'object' &&
        'asset' in evidence &&
        evidence.asset === asset,
      'stored image provenance',
    );
  }
  for (const cycle of state.history) {
    check(
      cycle.feedback.length === 1 && cycle.feedback[0] === 'green',
      'stored feedback',
    );
  }
  let duplicate = false;
  try {
    credit(state);
  } catch (error) {
    duplicate =
      error instanceof Error &&
      'code' in error &&
      error.code === 'Invalid' &&
      error.message.includes('already applied');
  }
  check(duplicate, 'duplicate feedback');
}

async function exercise(stage: string) {
  check((await capabilities()).runtime === 'desktop', 'native runtime');
  const before = acceptSnapshot(await loadSnapshot());
  const opened = await fingerprint(before);
  let progress = 0;
  if (stage === 'blank' || stage === 'text') {
    check(
      before.revision === 0 &&
        before.specimen === null &&
        !before.visuals.length,
      'fresh store',
    );
    if (stage === 'blank') return { revision: 0, empty: true };
  }
  await initKernel(kernelUrls.wasm);
  if (stage === 'text') {
    const starter = (await replaceNative(seedSpecimen())).specimen;
    check(starter?.feedbackRule === 'coin-v2', 'current starter');
    const pixel = await analyzeImage(redPixel(), focus, crypto.randomUUID());
    check(pixel.analysis.features.length === 80, 'native image analysis');
    const learned = await learnVisual(
      starter,
      pixel.asset,
      pixel.analysis,
      'hello',
      '',
    );
    check(learned.specimen && learned.visuals.length === 1, 'learned image');
    const text = await runNative(learned.specimen, 'hello', (trace) => {
      progress = trace.length;
    });
    const greeting = text.state.nodes.find((n) => n.name === 'Greeting');
    const support = text.state.resources.find(
      (r) => r.subsystem === 'imaginarium',
    );
    check(greeting && support, 'image and text nodes');
    singleVote(text.cycle, greeting.ref);
    check(
      text.cycle.votes[0].resources.includes(support.ref),
      'missing visual support',
    );
    await persistNative(credit(text.state));
    check(progress > 0, 'no progress over native channel');
  } else if (stage === 'image') {
    const state = before.specimen;
    const { asset, nodeRef } = before.visuals[0];
    check(
      state &&
        strength(state, 'hello') === 5 &&
        strength(state, 'Greeting') === 6,
      'cold text result',
    );
    check(
      typeof asset === 'string' && typeof nodeRef === 'string',
      'stored visual',
    );
    const { snapshot } = await runVisual(
      state,
      asset,
      focus,
      crypto.randomUUID(),
    );
    check(snapshot.specimen, 'visual cycle');
    const last = snapshot.specimen.history.at(-1);
    check(last, 'visual history');
    singleVote(last, nodeRef);
    await persistNative(credit(snapshot.specimen));
  } else {
    check(stage === 'cold', 'unknown stage');
  }
  const saved = await loadSnapshot();
  const state = saved.specimen;
  check(state && state.settings.seed === 1082269761, 'one draw');
  check(
    state.feedbackRule === 'coin-v2' && saved.visuals.length === 1,
    'current image',
  );
  const image = strength(state, 'hello');
  const greeting = strength(state, 'Greeting');
  check(
    image === (stage === 'text' ? 5 : 6) && greeting === 6,
    'stored strength',
  );
  check(saved.revision === (stage === 'text' ? 4 : 6), 'commit count');
  const { asset, nodeRef } = saved.visuals[0];
  check(
    typeof asset === 'string' && typeof nodeRef === 'string',
    'image reference',
  );
  const bytes = await assetBytes(asset);
  check(bytes.length > 8 && bytes[0] === 137 && bytes[1] === 80, 'saved png');
  const closed = await fingerprint(saved);
  verifyHistory(state, nodeRef, asset, stage === 'text' ? 1 : 2);
  let stale = false;
  try {
    await callNative({
      op: 'edit',
      revision: saved.revision - 1,
      specimen: { ...state, name: 'Refused edit' },
    });
  } catch (error) {
    stale = error instanceof NativeError && error.code === 'StaleRevision';
  }
  check(stale, 'stale reply');
  check(
    (await fingerprint(await loadSnapshot())) === closed,
    'stale edit changed store',
  );
  return {
    revision: saved.revision,
    image,
    greeting,
    progress,
    stale,
    duplicate: true,
    opened,
    closed,
    asset: await fingerprint(bytes),
  };
}

export async function verifyDesktop(stage: string) {
  try {
    const result = await exercise(stage);
    document.title =
      'wdbx-ipc-check:' + JSON.stringify({ stage, ok: true, ...result });
  } catch (error) {
    // Keep the receipt free of paths, requests and document contents.
    const step =
      error instanceof NativeError
        ? error.code
        : error instanceof Error && /^[a-z ]{1,40}$/.test(error.message)
          ? error.message
          : 'runtime';
    document.title =
      'wdbx-ipc-check:' + JSON.stringify({ stage, ok: false, step });
  }
}
