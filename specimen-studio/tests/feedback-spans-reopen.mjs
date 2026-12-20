// Read-only child of feedback-spans.test.js. Reopen every paired save through
// the actual import adapter and reject all duplicate or overlapping selections.
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import fixture from '../conformance/feedback-spans-v1.json';
import {
  adaptImport,
  applyCommand,
  initKernel,
  parseLine,
  useKernelWorker as configureWorker,
} from '../lib/specimen/kernel';
import { workspaceFile } from '../lib/specimen/workspace-file';

const {
  values: { profile },
} = parseArgs({ options: { profile: { type: 'string' } } });
assert(profile);
const count = 2 * fixture.layouts.length * fixture.seeds.length;
assert.equal(readdirSync(profile).length, count);
configureWorker(false);
await initKernel(readFileSync('lib/specimen/wasm/specimen_wasm.wasm'));
const rows = [];
for (let i = 0; i < count; i++) {
  const file = join(profile, `${i}.json`);
  const bytes = readFileSync(file, 'utf8');
  const { specimen, network } = adaptImport(bytes, 'saved.json');
  const saved = JSON.parse(bytes);
  assert.deepEqual(specimen, saved.specimen);
  assert.deepEqual(network, saved.network);
  const codes = [];
  for (const [j, line] of fixture.retries.entries()) {
    const { command } = parseLine(line);
    assert.throws(
      () => applyCommand(specimen, command),
      (error) => {
        assert.equal(error.code, 'Invalid');
        assert.match(
          error.message,
          j === 0 ? /already applied/ : /already received/,
        );
        codes.push(error.code);
        return true;
      },
    );
    assert.deepEqual(specimen, saved.specimen);
  }
  assert.equal(workspaceFile(specimen, network), bytes);
  assert.equal(readFileSync(file, 'utf8'), bytes);
  rows.push(codes);
}
process.stdout.write(JSON.stringify(rows));
