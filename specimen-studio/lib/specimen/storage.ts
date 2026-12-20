import {
  isDesktop,
  loadNative,
  loadNativeNetwork,
  nativeDestination,
  type NativeDestination,
  persistNative,
  persistNativeNetwork,
  replaceNative,
} from './native';
import {
  kernelLoaded,
  networkDefault,
  networkValidate,
  validateSpecimen,
  type Network,
} from './kernel';
import type { Specimen } from './types';
const database = 'wdbx-specimen-studio';
function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(database, 1);
    req.onupgradeneeded = () => req.result.createObjectStore('workspace');
    req.onsuccess = () => resolve(req.result);
    req.onerror = () =>
      reject(
        new Error(
          'Device storage is unavailable. Use Save specimen to keep your work.',
        ),
      );
  });
}
export async function loadWorkspace(): Promise<Specimen | null> {
  if (isDesktop()) return loadNative();
  const db = await open();
  return new Promise((resolve, reject) => {
    const tx = db.transaction('workspace', 'readonly'),
      req = tx.objectStore('workspace').get('active');
    req.onsuccess = () => {
      try {
        resolve(req.result ? validateSpecimen(req.result) : null);
      } catch (e) {
        reject(e);
      } finally {
        db.close();
      }
    };
    req.onerror = () => {
      db.close();
      reject(req.error);
    };
  });
}
/**
 * The browser's stored record as saved, without validation or migration,
 * for the store explorer. Null when nothing is saved.
 */
export async function readStoredWorkspace(): Promise<Specimen | null> {
  const db = await open();
  return new Promise((resolve, reject) => {
    const req = db
      .transaction('workspace', 'readonly')
      .objectStore('workspace')
      .get('active');
    req.onsuccess = () => {
      db.close();
      resolve((req.result as Specimen | undefined) ?? null);
    };
    req.onerror = () => {
      db.close();
      reject(req.error);
    };
  });
}
export class WorkspaceChanged extends Error {
  readonly code = 'StaleRevision';
  constructor() {
    super('The destination workspace changed.');
  }
}
interface BrowserDestination {
  kind: 'browser';
  active?: string;
  network?: string;
  check: () => void;
}
export type Destination = NativeDestination | BrowserDestination;

/** IndexedDB has no revision column. Capture both stored records in one read. */
export async function captureDestination(
  check: () => void,
): Promise<Destination> {
  if (isDesktop()) return nativeDestination(check);
  const db = await open();
  try {
    return await new Promise<BrowserDestination>((resolve, reject) => {
      const tx = db.transaction('workspace');
      const store = tx.objectStore('workspace');
      const active = store.get('active');
      const network = store.get('network');
      tx.onabort = () => reject(tx.error);
      tx.oncomplete = () => {
        try {
          resolve({
            kind: 'browser',
            active: JSON.stringify(active.result),
            network: JSON.stringify(network.result),
            check,
          });
        } catch (error) {
          reject(error);
        }
      };
    });
  } finally {
    db.close();
  }
}
export async function replaceWorkspace(
  state: Specimen,
  network: Network | null,
  expected: Destination,
): Promise<void> {
  if (expected.kind === 'desktop')
    await replaceNative(state, network, expected);
  else await writeBrowserWorkspace(state, network, expected);
}
export async function persistWorkspace(state: Specimen): Promise<void> {
  if (isDesktop()) return persistNative(state);
  await writeBrowserWorkspace(state);
}
async function writeBrowserWorkspace(
  state?: Specimen,
  network?: Network | null,
  expected?: BrowserDestination,
): Promise<void> {
  const db = await open();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction('workspace', 'readwrite');
      const store = tx.objectStore('workspace');
      let failure: unknown;
      tx.oncomplete = () => resolve();
      // Quota failures can abort a transaction without a request error.
      tx.onabort = () =>
        reject(
          failure ??
            new Error(
              state
                ? 'Your changes could not be stored on this device. Download a specimen file to preserve them.'
                : 'The network could not be stored on this device.',
            ),
        );
      const write = (active?: unknown, decoder?: unknown) => {
        try {
          if (expected) {
            expected.check();
            if (
              JSON.stringify(active) !== expected.active ||
              JSON.stringify(decoder) !== expected.network
            )
              throw new WorkspaceChanged();
          }
          if (state) store.put(state, 'active');
          if (network) store.put(network, 'network');
        } catch (error) {
          // A synchronous clone error must also roll back the first put.
          failure = error;
          tx.abort();
        }
      };
      if (expected) {
        // Compare and replace in this same transaction, including on retry.
        const active = store.get('active');
        const decoder = store.get('network');
        decoder.onsuccess = () => write(active.result, decoder.result);
      } else {
        write();
      }
    });
  } finally {
    db.close();
  }
}
/**
 * The editable network: the desktop snapshot's, or the browser's own under
 * the `network` key. A missing or invalid browser network is the default.
 */
/** A network and, on desktop, the store revision it was read at. */
export interface StoredNetwork {
  network: Network;
  revision?: number;
}

export async function loadNetwork(): Promise<StoredNetwork> {
  if (isDesktop()) return (await loadNativeNetwork()) as StoredNetwork;
  // Validation and the default both come from the kernel.
  await kernelLoaded;
  const db = await open();
  const stored = await new Promise<unknown>((resolve, reject) => {
    const req = db
      .transaction('workspace', 'readonly')
      .objectStore('workspace')
      .get('network');
    req.onsuccess = () => {
      db.close();
      resolve(req.result);
    };
    req.onerror = () => {
      db.close();
      reject(req.error);
    };
  });
  if (!stored) return { network: networkDefault() };
  try {
    networkValidate(stored as Network);
    return { network: stored as Network };
  } catch {
    return { network: networkDefault() };
  }
}

/**
 * The network browser cycles compose with: the stored one (validated), or
 * undefined on desktop, whose native cycles read their own snapshot.
 */
export async function compositionNetwork(): Promise<Network | undefined> {
  if (isDesktop()) return undefined;
  try {
    return (await loadNetwork()).network;
  } catch {
    // Storage unavailable (private mode, blocked, quota): compose with the
    // kernel default rather than failing every cycle. The Neural layers view
    // reports the storage error when opened.
    return undefined;
  }
}

export async function persistNetwork(
  network: Network,
  revision?: number,
): Promise<StoredNetwork> {
  if (isDesktop())
    return (await persistNativeNetwork(
      network,
      revision ?? 0,
    )) as StoredNetwork;
  await writeBrowserWorkspace(undefined, network);
  return { network };
}

export function downloadText(
  filename: string,
  text: string,
  type = 'application/json',
): void {
  const blob = new Blob([text], { type });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
