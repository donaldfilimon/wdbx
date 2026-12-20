import { adaptImport, seedSpecimen, type AdaptedImport } from './kernel';
import {
  importNativeBytes,
  importNativePath,
  pickNativeWorkspace,
} from './native';
import {
  captureDestination,
  replaceWorkspace,
  WorkspaceChanged,
  type Destination,
} from './storage';

type Source =
  | { type: 'reset' }
  | { type: 'adapted'; data: AdaptedImport }
  | { type: 'archive'; file: File }
  | { type: 'path'; path: string };

export interface Replacement {
  source: Source;
  destination: Destination;
}

/** No native import or storage write occurs while the user is deciding. */
export async function prepareReplacement(
  input: File | 'picker' | 'reset',
  check: () => void,
): Promise<Replacement | null> {
  const destination = await captureDestination(check);
  if (input === 'reset') return { source: { type: 'reset' }, destination };
  if (input === 'picker') {
    const path = await pickNativeWorkspace();
    return path ? { source: { type: 'path', path }, destination } : null;
  }
  if (input.size > 20 * 1024 * 1024)
    throw new Error('Choose a specimen file smaller than 20 MB.');
  if (input.name.toLowerCase().endsWith('.wdbxspecimen')) {
    if (destination.kind !== 'desktop')
      throw new Error('Open .wdbxspecimen files in the desktop app.');
    return { source: { type: 'archive', file: input }, destination };
  }
  const data = adaptImport(await input.text(), input.name);
  return { source: { type: 'adapted', data }, destination };
}

/** Both storage adapters recheck the destination at the write boundary. */
export async function applyReplacement({ source, destination }: Replacement) {
  destination.check();
  if (source.type === 'archive' || source.type === 'path') {
    if (destination.kind !== 'desktop') throw new WorkspaceChanged();
    const snapshot =
      source.type === 'archive'
        ? await importNativeBytes(
            new Uint8Array(await source.file.arrayBuffer()),
            destination,
          )
        : await importNativePath(source.path, destination);
    if (!snapshot.specimen) throw new Error('This file contains no specimen.');
    return {
      specimen: snapshot.specimen,
      message: 'Specimen loaded.',
      networkChanged: true,
    };
  }
  const { specimen, network, summary } =
    source.type === 'reset'
      ? {
          specimen: seedSpecimen(),
          network: null,
          summary: 'Starter specimen ready.',
        }
      : source.data;
  await replaceWorkspace(specimen, network, destination);
  return {
    specimen,
    message: summary || 'Specimen loaded.',
    networkChanged: !!network,
  };
}
