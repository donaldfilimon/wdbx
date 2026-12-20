import { expect, test } from 'bun:test';
import {
  importNativeBytes,
  importNativePath,
  nativeDestination,
  replaceNative,
} from '../lib/specimen/native';
import { applyReplacement } from '../lib/specimen/replacement';
import { WorkspaceChanged } from '../lib/specimen/storage';

test('a local edit invalidates all three queued replacement routes before dispatch', async () => {
  let current = true;
  const expected = nativeDestination(() => {
    if (!current) throw new WorkspaceChanged();
  });
  const pending = [
    importNativeBytes(new Uint8Array([1]), expected),
    importNativePath('synthetic.wdbxspecimen', expected),
    replaceNative({ name: 'Earlier' }, null, expected),
  ];
  current = false;
  for (const result of await Promise.allSettled(pending)) {
    expect(result.status).toBe('rejected');
    expect(result.reason).toBeInstanceOf(WorkspaceChanged);
  }
});

test('a revision mismatch cannot be replaced by the current revision at dispatch', async () => {
  const expected = nativeDestination(() => {});
  const mismatch = { ...expected, revision: expected.revision + 1 };
  await expect(
    importNativePath('synthetic.json', mismatch),
  ).rejects.toMatchObject({
    code: 'StaleRevision',
  });
});

test('an edit while reading an archive invalidates the confirmed destination', async () => {
  let current = true;
  const destination = nativeDestination(() => {
    if (!current) throw new WorkspaceChanged();
  });
  const file = {
    async arrayBuffer() {
      current = false;
      return new ArrayBuffer(1);
    },
  };
  await expect(
    applyReplacement({ source: { type: 'archive', file }, destination }),
  ).rejects.toBeInstanceOf(WorkspaceChanged);
  expect(current).toBe(false);
});
