import {
  isDesktop,
  loadNative,
  loadNativeNetwork,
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
/** Replace both records in one transaction when an import supplies a network. */
export async function replaceWorkspace(
  state: Specimen,
  network?: Network | null,
): Promise<void> {
  if (isDesktop()) await replaceNative(state, network);
  else await writeBrowserWorkspace(state, network);
}
export async function persistWorkspace(state: Specimen): Promise<void> {
  if (isDesktop()) return persistNative(state);
  await writeBrowserWorkspace(state);
}
async function writeBrowserWorkspace(
  state?: Specimen,
  network?: Network | null,
): Promise<void> {
  const db = await open();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction('workspace', 'readwrite');
      const store = tx.objectStore('workspace');
      tx.oncomplete = () => resolve();
      // Quota failures can abort a transaction without a request error.
      tx.onabort = () =>
        reject(
          new Error(
            state
              ? 'Your changes could not be stored on this device. Download a specimen file to preserve them.'
              : 'The network could not be stored on this device.',
          ),
        );
      try {
        if (state) store.put(state, 'active');
        if (network) store.put(network, 'network');
      } catch (error) {
        // A synchronous clone error must also roll back the first put.
        tx.abort();
        reject(error);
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
