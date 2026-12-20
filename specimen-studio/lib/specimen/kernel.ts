/**
 * The specimen engine for both editions: the Rust kernel compiled to WASM.
 * Edits are synchronous calls on the main thread after `initKernel`; cycles
 * and reviews run in a Web Worker (cancellable, streaming trace steps). On
 * desktop, cycles/reviews/maintenance go to the native process instead
 * (persisted network, GPU, threaded scan); edits still run here, so both
 * editions share one mutation path. Semantics are the kernel's (native).
 */
import {
  instantiateKernel,
  KernelError,
  formatKernelError,
  unwrap,
  type KernelInstance,
} from './kernel-core';

export { formatKernelError };
import { validateCollections } from './contracts';
import { createReadiness, type LoadStatus } from './readiness';
export type { LoadStatus };
import { isDesktop, nativeReview, runNative } from './native';
import type {
  Cycle,
  Entry,
  Resource,
  Settings,
  Specimen,
  SpecimenNode,
  TraceStep,
} from './types';

let kernel: KernelInstance | undefined;
let wasmBytes: ArrayBuffer | undefined;
let workerUrl: string | undefined;
let loadError: string | undefined;
let restarting: Promise<void> | undefined;
let worker: ReturnType<typeof spawnWorker> | undefined;
let workerAllowed = true;
let nextJob = 1;
const readiness = createReadiness();
/** Resolves once the kernel loads; rejects with the load error if it fails. */
export const kernelLoaded = readiness.ready;
/** Calls `onChange` when the kernel finishes loading or fails to. */
export const subscribeKernel = readiness.subscribe;
/** 'loading' | 'ready' | 'failed', for UI that must not wait forever. */
export const kernelStatus = readiness.status;
export const kernelLoadError = readiness.error;

/**
 * Loads the kernel once. `source` is the .wasm bytes or its URL; `worker` is
 * the built URL of kernel-worker (without it, long commands run inline).
 */
export async function initKernel(
  source: BufferSource | string | URL,
  options: { worker?: string } = {},
) {
  if (kernel) {
    if (options.worker) workerUrl = options.worker;
    return;
  }
  try {
    await load(source);
    workerUrl = options.worker;
    loadError = undefined;
    readiness.markReady();
  } catch (err) {
    loadError = err instanceof Error ? err.message : String(err);
    readiness.markFailed(err);
    throw new Error(`The specimen kernel failed to load: ${loadError}`);
  }
}

async function fetchBytes(url: string | URL): Promise<ArrayBuffer> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${res.status} ${res.statusText} for ${url}`);
  return res.arrayBuffer();
}

async function load(source: BufferSource | string | URL) {
  const bytes =
    typeof source === 'string' || source instanceof URL
      ? await fetchBytes(source)
      : source instanceof ArrayBuffer
        ? source
        : new Uint8Array(
            (source as ArrayBufferView).buffer,
            (source as ArrayBufferView).byteOffset,
            (source as ArrayBufferView).byteLength,
          ).slice().buffer;
  wasmBytes = bytes;
  kernel = await instantiateKernel(bytes);
}

export const kernelReady = () => kernel !== undefined;

/** Tests run long commands on the calling thread instead of a Worker. */
export function useKernelWorker(allowed: boolean) {
  workerAllowed = allowed;
}

function k(): KernelInstance {
  if (loadError)
    throw new Error(`The specimen kernel failed to load: ${loadError}`);
  if (!kernel) throw new Error('The specimen kernel is still loading.');
  if (kernel.poisoned) {
    // Replace a trapped instance in the background; calls resume once ready.
    restarting ??= instantiateKernel(wasmBytes!).then((fresh) => {
      kernel = fresh;
      restarting = undefined;
    });
    throw new KernelError('Trap', 'The specimen kernel is restarting.');
  }
  return kernel;
}

const call = <T>(request: object) => unwrap<T>(k().call(request));

/** An empty, valid placeholder until the kernel seeds or loads a specimen. */
export const PLACEHOLDER: Specimen = {
  schema: 'wdbx.studio.v1',
  name: 'Specimen 001',
  nodes: [],
  resources: [],
  attachments: [],
  history: [],
  events: [],
  mutations: [],
  proposals: [],
  atp: { valence: 0.2, intensity: 0.25, lastUpdate: 0 },
  settings: {
    voteThreshold: 62,
    jitter: 1.5,
    maxStrength: 10,
    initialStrength: 5,
    entryLimit: 20,
    scanLimit: 1000,
    fanoutLimit: 12,
    historyLimit: 100000,
    pinLimit: 100,
    maxNodes: 1000,
    maxRafts: 8,
    maxThreads: 1,
    chunkSize: 256,
    raftThreshold: 128,
    brainstorm: false,
    maintenance: false,
    adaptiveThreading: false,
    idleMin: 60,
    idleMax: 120,
    transientWidth: 32,
    seed: 104729,
  },
  updatedAt: '1970-01-01T00:00:00.000Z',
};

export const seedSpecimen = () => call<Specimen>({ op: 'seed' });

/** Graph-view policy from the compiled kernel. Does not change stored weights. */
export const graphView = (input: {
  camera: string;
  edges: string;
  edgeBudget: number;
  refs: string[];
  selected?: string;
  links: { from: string; to: string }[];
  advance?: boolean;
}) =>
  call<{ camera: string; edgeBudget: number; refs: string[] }>({
    op: 'graphView',
    ...input,
  });

export const addNode = (
  state: Specimen,
  input: {
    name: string;
    pattern: string;
    action: string;
    tone?: SpecimenNode['tone'];
    type?: SpecimenNode['type'];
    contextId?: string;
    entries?: Entry[];
  },
  ref?: string,
) => call<Specimen>({ op: 'addNode', state, input, ref });

export const addEntry = (
  state: Specimen,
  nodeRef: string,
  pattern: string,
  action: string,
) => call<Specimen>({ op: 'addEntry', state, nodeRef, pattern, action });

export const removeNode = (state: Specimen, ref: string) =>
  call<Specimen>({ op: 'removeNode', state, ref });

export const saveResource = (
  state: Specimen,
  input: Omit<Resource, 'ref' | 'patternId'>,
  ref?: string,
) => call<Specimen>({ op: 'saveResource', state, input, ref });

export const feedback = (
  state: Specimen,
  cycleId: string,
  right: boolean,
  color?: string,
) =>
  call<{ state: Specimen; message: string }>({
    op: 'feedback',
    state,
    cycleId,
    right,
    color,
  });

export const togglePin = (state: Specimen, id: string) =>
  call<Specimen>({ op: 'togglePin', state, id });

/** A composer command that opens a visible editor or file chooser. */
export type Directive =
  | { name: 'addPattern' }
  | { name: 'loadSpecimen' }
  | { name: 'saveSpecimen' }
  | { name: 'learn'; id?: string }
  | { name: 'showProvenance' };

/** Previous values of the keys one command changed. */
export type Undo = {
  restore: { key: string; value: unknown }[];
  dropEvent?: string;
  /** Top-level keys the command created. Revert removes them. */
  dropKeys?: string[];
  updatedAt: string;
  network?: Network;
};

/** An edit the kernel applies. `revert` is produced by `applyCommand`. */
export type SpecimenCommand =
  | {
      command: 'addNode';
      input: {
        name: string;
        pattern: string;
        action: string;
        tone?: SpecimenNode['tone'];
        type?: SpecimenNode['type'];
        contextId?: string;
        entries?: Entry[];
      };
      nodeRef?: string;
    }
  | {
      command: 'addEntry';
      nodeRef: string;
      pattern: string;
      action: string;
    }
  | { command: 'removeNode'; nodeRef: string }
  | {
      command: 'saveResource';
      input: Omit<Resource, 'ref' | 'patternId'>;
      resourceRef?: string;
    }
  | { command: 'removeResource'; resourceRef: string }
  | { command: 'feedback'; cycleId?: string; right: boolean; color?: string }
  | { command: 'togglePin'; cycleId: string }
  | { command: 'setSettings'; settings: Settings; name?: string }
  | {
      command: 'connect';
      from: string;
      to: string;
      bidirectional: boolean;
      hard: boolean;
      affinity: number;
    }
  | {
      command: 'updateAttachment';
      id: string;
      bidirectional: boolean;
      hard: boolean;
      affinity: number;
    }
  | { command: 'disconnect'; id: string }
  | { command: 'moveNode'; nodeRef: string; x: number; y: number; z: number }
  | { command: 'unpinNode'; nodeRef: string }
  | { command: 'editNetwork'; edit: NetworkCommand }
  | {
      command: 'createNote';
      title: string;
      body?: string;
      tags?: string[];
      id?: string;
    }
  | { command: 'editNote'; id: string; body: string }
  | { command: 'renameNote'; id: string; title: string }
  | { command: 'deleteNote'; id: string; force?: boolean }
  | { command: 'tagNote'; id: string; tags: string[] }
  | { command: 'dismissProposal'; id: string }
  | { command: 'reconsiderProposal'; id: string }
  | { command: 'dismissAllProposals' }
  | { command: 'reconsiderAllProposals' }
  | { command: 'revert'; undo: Undo };

export type SpecimenQuery =
  | { query: 'backlinks'; target: string }
  | { query: 'outgoing'; note: string }
  | { query: 'unresolved' }
  | { query: 'search'; text: string; regex?: boolean }
  | { query: 'graph'; focus?: string; depth?: number }
  | { query: 'render'; id: string };

export type WikiTarget =
  | { kind: 'note'; title: string }
  | { kind: 'node'; nodeRef: string }
  | { kind: 'pattern'; id: string }
  | { kind: 'memory'; resourceRef: string };

export type Wikilink = { target: WikiTarget; label: string };

export type NoteInline =
  | { type: 'text'; text: string }
  | { type: 'code'; text: string }
  | { type: 'em'; inlines: NoteInline[] }
  | { type: 'strong'; inlines: NoteInline[] }
  | { type: 'break' }
  | {
      type: 'link';
      label: string;
      href: string;
      kind: string;
      target: string;
      resolved: boolean;
    };

export type NoteBlock =
  | { type: 'heading'; level: number; inlines: NoteInline[] }
  | { type: 'paragraph'; inlines: NoteInline[] }
  | { type: 'list'; ordered: boolean; items: NoteInline[][] }
  | { type: 'code'; text: string }
  | { type: 'quote'; inlines: NoteInline[] }
  | { type: 'rule' };

export type NoteHit = { id: string; title: string };

export type QueryAnswer =
  | { kind: 'notes'; summary: string; notes: NoteHit[] }
  | { kind: 'links'; summary: string; links: Wikilink[] }
  | {
      kind: 'unresolved';
      summary: string;
      links: {
        noteId: string;
        noteTitle: string;
        title: string;
        target: string;
      }[];
    }
  | {
      kind: 'graph';
      summary: string;
      nodes: { id: string; title: string; x: number; y: number }[];
      edges: { from: string; to: string }[];
    }
  | { kind: 'document'; summary: string; blocks: NoteBlock[] };

export type Applied = {
  state: Specimen;
  network?: Network;
  message: string;
  undo: Undo;
};

export type Parsed =
  | { kind: 'prompt'; text: string }
  | { kind: 'help'; text: string }
  | { kind: 'undo' }
  | { kind: 'directive'; directive: Directive }
  | { kind: 'command'; command: SpecimenCommand }
  | { kind: 'query'; query: SpecimenQuery };

/** Parses one composer or console line. Unknown slash commands throw. */
export const parseLine = (line: string) => call<Parsed>({ op: 'parse', line });

/**
 * Applies one command. A failure throws and leaves `state` untouched.
 * `network` is required for `editNetwork` and returned only when it changed.
 */
export const applyCommand = (
  state: Specimen,
  command: SpecimenCommand,
  network?: Network,
) =>
  call<Applied>({
    op: 'apply',
    state,
    command,
    network,
  });

/** Reads notes, links, or the rendered body. Does not change the specimen. */
export const querySpecimen = (state: Specimen, query: SpecimenQuery) =>
  call<QueryAnswer>({ op: 'query', state, query });

/** Appends an event to `state` in place (newest first, 500 kept). */
export function log(
  state: Specimen,
  type: string,
  title: string,
  detail: string,
): void {
  const next = call<Specimen>({ op: 'log', state, type, title, detail });
  state.events = next.events;
  state.updatedAt = next.updatedAt;
}

export function validateSettings(settings: Settings): void {
  call({ op: 'validateSettings', settings });
}

export const migrateIds = (state: Specimen) =>
  call<Specimen>({ op: 'migrateIds', state });

/** A sparse layer in CSR form (`specimen_kernel::neural::Layer`). */
export interface NetworkLayer {
  inputs: number;
  outputs: number;
  offsets: number[];
  columns: number[];
  weights: number[];
  biases: number[];
}
export interface Network {
  version: number;
  layers: NetworkLayer[];
}
/** `specimen_kernel::network_edit::NetworkCommand`. */
export type NetworkCommand =
  | {
      command: 'addLayer';
      at: number;
      outputs: number;
      fanIn: number;
      seed: number;
    }
  | { command: 'removeLayer'; index: number }
  | { command: 'resizeLayer'; index: number; outputs: number; seed: number }
  | { command: 'setConnectivity'; index: number; fanIn: number; seed: number }
  | { command: 'initWeights'; seed: number };

export const networkDefault = () => call<Network>({ op: 'networkDefault' });
/** Throws `InvalidNetwork` unless `network` passes the kernel's checks. */
export function networkValidate(network: unknown): void {
  call({ op: 'networkValidate', network });
}
/** Applies one command; the result always validates, or this throws. */
export const networkEdit = (network: Network, command: NetworkCommand) =>
  call<Network>({ op: 'networkEdit', network, command });
/** Each layer's output for `text` (encoded as the engine encodes prompts). */
export const networkTrace = (network: Network, text: string, seed: number) =>
  call<number[][]>({ op: 'networkTrace', network, text, seed });

/** One checkpoint chunk of a raft scan and its disjoint raft ranges. */
export interface RaftChunk {
  start: number;
  end: number;
  rafts: [number, number][];
}

/** A raft scan's partition: totals plus the first `limit` chunks. */
export interface RaftPlan {
  chunkSize: number;
  checkpoints: number;
  maxRafts: number;
  chunks: RaftChunk[];
}

/** The kernel's partition of a raft scan over `len` candidates. */
export const raftPlan = (
  len: number,
  chunk: number,
  workers: number,
  limit: number,
) => call<RaftPlan>({ op: 'raftPlan', len, chunk, workers, limit });

/** Structural checks for untrusted files, then the kernel's native rules. */
export function validateSpecimen(value: unknown): Specimen {
  if (!value || typeof value !== 'object')
    throw new Error('Choose a WDBX Studio JSON file.');
  const s = value as Specimen;
  if (s.schema !== 'wdbx.studio.v1')
    throw new Error('This file is not a supported WDBX Studio specimen.');
  if (
    typeof s.name !== 'string' ||
    s.name.length > 100 ||
    !s.settings ||
    !s.atp
  )
    throw new Error('Specimen metadata is missing.');
  for (const key of [
    'nodes',
    'resources',
    'attachments',
    'history',
    'events',
    'mutations',
    'proposals',
  ] as const)
    if (!Array.isArray(s[key]))
      throw new Error(`The ${key} collection is missing.`);
  validateCollections(s);
  // Repair files from the retired TypeScript engine before native checks.
  const migrated = call<Specimen>({ op: 'migrateIds', state: s });
  call({ op: 'validate', state: migrated });
  return migrated;
}

/** A file turned into a specimen and an untrained composition network. */
export interface AdaptedImport {
  specimen: Specimen;
  /** Absent when a specimen file did not include a network. */
  network: Network | null;
  summary: string;
  kind: string;
}

/**
 * Interprets file text as a specimen, a pattern table, or prose. The
 * specimen is migrated through `validateSpecimen` before the UI sees it.
 */
export function adaptImport(text: string, name = ''): AdaptedImport {
  const adapted = call<AdaptedImport>({ op: 'adaptImport', text, name });
  return { ...adapted, specimen: validateSpecimen(adapted.specimen) };
}

/** Runs PHAGY or vote mutation (a coin flip when `mode` is omitted). */
export const maintenance = (
  state: Specimen,
  mode: 'phagy' | 'mutation' = Math.random() < 0.5 ? 'phagy' : 'mutation',
) => call<Specimen>({ op: 'maintain', state, mode });

function abortError() {
  return new DOMException('The operation was aborted.', 'AbortError');
}

/**
 * Cooperative checkpoint: yields to the event loop, then honors a pending
 * abort, before long work is dispatched.
 */
async function checkpoint(signal?: AbortSignal) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  if (signal?.aborted) throw abortError();
}

function spawnWorker() {
  const w = new Worker(workerUrl!, { type: 'module' });
  // A worker can have a cycle and a review in flight together. Terminating
  // it discards every reply, so settle all requests owned by this instance.
  const retired = new AbortController();
  const retire = (reason: Error) => {
    if (retired.signal.aborted) return;
    if (worker?.w === w) worker = undefined;
    w.terminate();
    retired.abort(reason);
  };
  const onError = (event: Event) => {
    const detail = (event as ErrorEvent).message || 'worker error';
    retire(new KernelError('Trap', `The specimen worker failed (${detail}).`));
  };
  w.addEventListener('error', onError);
  w.addEventListener('messageerror', onError);
  w.postMessage({ type: 'init', bytes: wasmBytes!.slice(0) });
  return { w, retired: retired.signal, retire };
}

async function runLong<T>(
  request: object,
  onStep: ((step: TraceStep) => void) | undefined,
  signal?: AbortSignal,
): Promise<T> {
  await checkpoint(signal);
  if (kernel?.poisoned) {
    // Long commands can wait for the fresh instance a trap requires.
    try {
      k();
    } catch {
      // k() started the restart; wait for it below.
    }
    await restarting;
    if (signal?.aborted) throw abortError();
  }
  k();
  if (!workerAllowed || !workerUrl || typeof Worker === 'undefined') {
    return unwrap<T>(k().call(request, (step) => onStep?.(step as TraceStep)));
  }
  worker ??= spawnWorker();
  const { w, retired, retire } = worker;
  const id = nextJob++;
  return new Promise<T>((resolve, reject) => {
    const cleanup = () => {
      w.removeEventListener('message', onMessage);
      retired.removeEventListener('abort', onRetired);
      signal?.removeEventListener('abort', onAbort);
    };
    const onRetired = () => {
      cleanup();
      reject(retired.reason);
    };
    const onAbort = () => retire(abortError());
    const onMessage = (event: MessageEvent) => {
      const data = event.data as {
        id: number;
        type: 'trace' | 'result';
        step?: TraceStep;
        reply?: Parameters<typeof unwrap>[0];
      };
      if (data.id !== id) return;
      if (data.type === 'trace') return onStep?.(data.step!);
      cleanup();
      try {
        resolve(unwrap<T>(data.reply!));
      } catch (e) {
        reject(e);
      }
    };
    w.addEventListener('message', onMessage);
    retired.addEventListener('abort', onRetired);
    signal?.addEventListener('abort', onAbort, { once: true });
    try {
      w.postMessage({ id, request });
    } catch (error) {
      cleanup();
      reject(error);
    }
  });
}

/**
 * Runs one cycle. In the browser, `network` is the network composition uses
 * (the default when omitted); desktop composes with its stored network.
 */
export async function runCycle(
  state: Specimen,
  input: string,
  onTrace?: (trace: TraceStep[]) => void,
  signal?: AbortSignal,
  network?: Network,
): Promise<{ state: Specimen; cycle: Cycle }> {
  if (isDesktop()) return runNative(state, input, onTrace, signal);
  if (!input.trim()) throw new Error('Enter a prompt first.');
  if (input.length > 8000)
    throw new Error('Keep prompts under 8,000 characters.');
  const trace: TraceStep[] = [];
  return runLong(
    { op: 'cycle', state, input, network },
    (step) => {
      trace.push(step);
      onTrace?.([...trace]);
    },
    signal,
  );
}

/** Type A and Type B review of recent history (native semantics). */
export async function observeContext(
  state: Specimen,
  signal?: AbortSignal,
  network?: Network,
): Promise<Specimen> {
  if (isDesktop()) return nativeReview(state, 'review', undefined, signal);
  return runLong({ op: 'review', state, network }, undefined, signal);
}

export { KernelError };
