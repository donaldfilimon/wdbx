import { beforeAll, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import {
  adaptImport,
  initKernel,
  networkDefault,
  networkEdit,
  seedSpecimen,
  useKernelWorker,
} from '../lib/specimen/kernel';
import { workspaceFile } from '../lib/specimen/workspace-file';

beforeAll(async () => {
  useKernelWorker(false);
  await initKernel(
    readFileSync(
      new URL('../lib/specimen/wasm/specimen_wasm.wasm', import.meta.url),
    ),
  );
});

test('paired JSON contains the active specimen and edited decoder without host state or preferences', () => {
  const state = seedSpecimen();
  const network = networkEdit(networkDefault(), {
    command: 'initWeights',
    seed: 99,
  });
  const source = {
    ...state,
    revision: 31,
    tombstones: [{}],
    visuals: [{}],
    agent: { enabled: true },
    artifacts: [{ name: 'fixture' }],
    apiKey: 'synthetic',
    network: networkDefault(),
  };
  const edited = structuredClone(network);
  edited.layers[0].cache = 'unrelated';
  edited.settings = { theme: 'light' };
  const raw = workspaceFile(source, edited);
  expect(JSON.parse(raw)).toEqual({
    schema: 'wdbx.native.v2',
    specimen: state,
    network,
  });
  const imported = adaptImport(raw, 'transfer.json');
  expect(imported.specimen).toEqual(state);
  expect(imported.network).toEqual(network);
  expect(adaptImport(JSON.stringify(state), 'plain.json').network).toBeNull();
});

test('invalid network and private connection fields stop a paired download', () => {
  const state = seedSpecimen();
  const bad = networkDefault();
  bad.layers[0].columns[0] = 10000;
  expect(() => workspaceFile(state, bad)).toThrow(/invalid/i);
  state.settings.accessToken = 'synthetic';
  expect(() => workspaceFile(state, networkDefault())).toThrow(
    /private connection/,
  );
});

test('paired JSON uses the import byte limit, including multi-byte text', () => {
  const state = seedSpecimen();
  state.notes = [{ body: '界'.repeat(7 * 1024 * 1024) }];
  expect(() => workspaceFile(state, networkDefault())).toThrow(/20 MB/);
});
