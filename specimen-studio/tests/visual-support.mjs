// Desktop test driver. The desktop composes natively and applies slash
// commands through this same WASM client. Only synthetic JSON crosses stdin.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { crc32, deflateSync } from 'node:zlib';
import {
  applyCommand,
  initKernel,
  parseLine,
  runCycle,
  seedSpecimen,
  useKernelWorker as configureWorker,
} from '../lib/specimen/kernel';

function word(n) {
  const value = Buffer.alloc(4);
  value.writeUInt32BE(n);
  return value;
}

function chunk(name, data) {
  const body = Buffer.concat([Buffer.from(name), data]);
  return Buffer.concat([word(data.length), body, word(crc32(body))]);
}

// Single-pixel RGB PNGs go through the full desktop image analyzer.
function pixel(r, g, b) {
  const header = Buffer.concat([
    word(1),
    word(1),
    Buffer.from([8, 2, 0, 0, 0]),
  ]);
  return Array.from(
    Buffer.concat([
      Buffer.from('89504e470d0a1a0a', 'hex'),
      chunk('IHDR', header),
      chunk('IDAT', deflateSync(Buffer.from([0, r, g, b]))),
      chunk('IEND', Buffer.alloc(0)),
    ]),
  );
}

const {
  values: { profile },
} = parseArgs({ options: { profile: { type: 'string' } } });
assert(profile);
configureWorker(false);
await initKernel(readFileSync('lib/specimen/wasm/specimen_wasm.wasm'));
const request = JSON.parse(readFileSync(0, 'utf8'));
let result;
if (request.start) {
  result = {
    starter: seedSpecimen(),
    red: pixel(255, 0, 0),
    blue: pixel(0, 0, 255),
  };
} else if (request.input) {
  // Exercise the same native snapshot in the raw WASM cycle client. This
  // does not pass through the browser file importer's subsystem allowlist.
  const { specimen, input, network } = request;
  const { state, cycle } = await runCycle(
    specimen,
    input,
    undefined,
    undefined,
    network,
  );
  assert.deepEqual(state.nodes, specimen.nodes);
  assert.deepEqual(state.resources, specimen.resources);
  assert.deepEqual(state.attachments, specimen.attachments);
  result = cycle;
} else {
  result = applyCommand(request.specimen, parseLine('/right green').command);
}
process.stdout.write(JSON.stringify(result));
