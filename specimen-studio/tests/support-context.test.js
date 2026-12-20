import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import fixture from '../conformance/support-context-v1.json';
import { initKernel, useKernelWorker } from '../lib/specimen/kernel';
import { supportCases } from './support-context';

test('S16 linked vote support, exact lookup and dictionary recall are distinct', async () => {
  useKernelWorker(false);
  await initKernel(
    readFileSync(
      new URL('../lib/specimen/wasm/specimen_wasm.wasm', import.meta.url),
    ),
  );
  const rows = await supportCases();
  expect(rows).toEqual(fixture.expected);
  console.log('support-context-v1', JSON.stringify(rows));
});
