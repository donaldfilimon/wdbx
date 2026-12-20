// Opt-in synthetic S41 conformance. Build the test-only module directly
// and leave the browser's production WASM binary and public API alone.
import { strict as assert } from 'node:assert';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
function cargo(command, ...args) {
  return execFileSync(
    'sh',
    ['scripts/pinned-cargo.sh', command, '--locked', '--offline', ...args],
    {
      cwd: root,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      env: { ...process.env, CARGO_BUILD_JOBS: '1', CARGO_NET_OFFLINE: 'true' },
    },
  );
}

// Each tuple gives the decision code, first-key hit count, trial dispatches,
// and dispatches while retrieving all three keys with the selected method.
const loop = 1,
  index = 2,
  rafts = 3,
  budget = 4,
  cancelled = 5;
const cases = [
  ['64 rows', [loop, 43, 0, 0]],
  ['65 rows, loop within 4%', [loop, 44, 9, 0]],
  ['exact 5% boundary', [index, 44, 9, 0]],
  ['correct faster rafts', [rafts, 44, 9, 3]],
  ['one out-of-order result', [loop, 44, 9, 0]],
  ['32 queries', [loop, 44, 96, 0]],
  ['33 queries', [budget, 0, 0, 0]],
  ['no queries', [budget, 0, 0, 0]],
  ['zero chunk', [budget, 0, 0, 0]],
  ['too many workers', [budget, 0, 0, 0]],
  ['pre-cancelled', [cancelled, 0, 0, 0]],
  ['cancelled on last trial', [cancelled, 0, 9, 0]],
];
const example = ['-p', 'specimen-kernel', '--example', 'lookup_parity'];
const native = JSON.parse(cargo('run', ...example));
const target = 'wasm32-unknown-unknown';
cargo('build', ...example, '--target', target, '--release');
const metadata = JSON.parse(
  cargo('metadata', '--no-deps', '--format-version', '1'),
);
const wasmPath = join(
  metadata.target_directory,
  target,
  'release',
  'examples',
  'lookup_parity.wasm',
);
const sample = new WebAssembly.Module(readFileSync(wasmPath));
assert.deepEqual(WebAssembly.Module.imports(sample), []);
const { studio_lookup_observation_v1: observe } = new WebAssembly.Instance(
  sample,
).exports;
assert.equal(typeof observe, 'function');
const wasm = cases.map((_, i) => {
  const word = observe(i);
  return [0, 8, 16, 24].map((shift) => (word >>> shift) & 255);
});
assert.equal(native.length, cases.length);
for (const [i, [name, expected]] of cases.entries()) {
  assert.deepEqual(native[i], expected, 'native ' + name);
  assert.deepEqual(wasm[i], expected, 'WASM ' + name);
}
assert.deepEqual(native, wasm);
console.log('lookup-parity-v1 S41 native', JSON.stringify(native));
console.log('lookup-parity-v1 S41 wasm', JSON.stringify(wasm));
