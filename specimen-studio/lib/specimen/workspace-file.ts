import { networkValidate, validateSpecimen, type Network } from './kernel';
import type { Specimen } from './types';

// The JSON Load dialog already accepts this projection of a native snapshot.
// Keep browser preferences, agent state and native-only assets outside it.
export function workspaceFile(
  source: Specimen & { correlations?: Record<string, number> },
  decoder: Network,
): string {
  const specimen: typeof source = {
    schema: source.schema,
    feedbackRule: source.feedbackRule,
    name: source.name,
    nodes: source.nodes,
    resources: source.resources,
    attachments: source.attachments,
    history: source.history,
    events: source.events,
    mutations: source.mutations,
    proposals: source.proposals,
    atp: source.atp,
    settings: source.settings,
    updatedAt: source.updatedAt,
    notes: source.notes,
    correlations: source.correlations,
  };
  const network: Network = {
    version: decoder.version,
    layers: decoder.layers.map(
      ({ inputs, outputs, offsets, columns, weights, biases }) => ({
        inputs,
        outputs,
        offsets,
        columns,
        weights,
        biases,
      }),
    ),
  };
  const text = JSON.stringify(
    { schema: 'wdbx.native.v2', specimen, network },
    (key, value) => {
      // Imported extensions must never smuggle credentials into a handoff.
      if (
        /^(api[_-]?key|authorization|credentials?|cookies?|password|private[_-]?key|secret|(?:access|refresh|session)?[_-]?token)$/i.test(
          key,
        )
      ) {
        throw new Error(
          'This specimen contains private connection fields. Remove them before exporting.',
        );
      }
      return value;
    },
  );
  // Use the same byte limit as the file chooser and Rust import adapter.
  if (new TextEncoder().encode(text).byteLength > 20 * 1024 * 1024)
    throw new Error(
      'The paired file exceeds the 20 MB Load limit. Reduce its size before exporting.',
    );
  validateSpecimen(specimen);
  // A malformed decoder must never silently turn into a generated replacement.
  networkValidate(network);
  return text;
}
