import { applyCommand } from '@/lib/specimen/kernel';
import { FormError, WButton } from '@/components/wdbx';
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from '@/components/ui/dialog';

import { AttachmentForm } from './attachment-form';
import { NodeForm } from './node-form';
import { ResourceForm } from './resource-form';
import type { StudioModel } from '../state/use-studio';

export function DialogHost({ m }: { m: StudioModel }) {
  const {
    state,
    commit,
    announce,
    dialog,
    closeDialog,
    editing,
    replacement,
    replacing,
    confirmLoad,
    prompt,
    nodePattern,
    pushUndo,
    save,
  } = m;
  const source = replacement?.source;
  const adapted = source?.type === 'adapted' ? source.data : null;
  const filename =
    source?.type === 'archive'
      ? source.file.name
      : source?.type === 'path'
        ? source.path.split(/[\\/]/).pop()
        : undefined;
  return (
    <Dialog
      open={dialog !== null}
      onOpenChange={(open) => {
        if (!open) closeDialog();
      }}
    >
      <DialogContent
        showCloseButton={!replacing}
        className="max-h-[90dvh] overflow-y-auto p-6 max-sm:p-5 sm:max-w-lg"
      >
        <DialogTitle className="mr-6 text-2xl leading-tight font-semibold tracking-tight">
          {dialog === 'node'
            ? editing
              ? 'Edit node'
              : 'Teach a pattern'
            : dialog === 'resource'
              ? editing
                ? 'Edit memory'
                : 'Add a memory'
              : dialog === 'load'
                ? !adapted || adapted.kind === 'specimen'
                  ? 'Load this specimen?'
                  : 'Create a specimen from this file?'
                : dialog === 'attach'
                  ? 'Attach two nodes'
                  : 'Start a fresh specimen?'}
        </DialogTitle>
        <DialogDescription className="text-sm leading-relaxed text-muted-foreground">
          {dialog === 'node'
            ? 'A pattern activates a node. Its vote defines the action.'
            : dialog === 'resource'
              ? 'Store supporting information in a scoped, indexed resource.'
              : dialog === 'load'
                ? adapted && adapted.kind !== 'specimen'
                  ? 'This creates a new specimen and replaces the current patterns and conversation history.'
                  : 'This replaces your active specimen and conversation history. An older file can bring back text you removed.'
                : dialog === 'attach'
                  ? 'Delegate unmatched input to a related node.'
                  : 'The starter replaces your patterns and conversation history. Your composition network stays on this device.'}
        </DialogDescription>
        {(dialog === 'load' || dialog === 'reset') && m.replacementError && (
          <FormError>
            {m.replacementError.message}
            {dialog === 'load' &&
              !m.replacementError.stale &&
              ' Choose Load specimen to retry.'}
          </FormError>
        )}
        {dialog === 'node' && (
          <NodeForm
            node={state.nodes.find((n) => n.ref === editing)}
            defaultPattern={!editing ? (nodePattern ?? prompt) : ''}
            onSubmit={(value) => {
              const applied = applyCommand(state, {
                command: 'addNode',
                input: value,
                nodeRef: editing,
              });
              pushUndo(applied.undo);
              commit(applied.state);
              closeDialog();
              announce(applied.message);
            }}
          />
        )}
        {dialog === 'resource' && (
          <ResourceForm
            resource={state.resources.find((r) => r.ref === editing)}
            state={state}
            onSubmit={(value) => {
              const applied = applyCommand(state, {
                command: 'saveResource',
                input: value,
                resourceRef: editing,
              });
              pushUndo(applied.undo);
              commit(applied.state);
              closeDialog();
              announce(applied.message);
            }}
          />
        )}
        {dialog === 'load' && adapted && (
          <div className="rounded-lg bg-surface-2 p-4">
            <strong className="text-ink">{adapted.specimen.name}</strong>
            <p className="m-0 mt-1 text-sm text-muted-foreground">
              {adapted.specimen.nodes.length}{' '}
              {adapted.specimen.nodes.length === 1 ? 'node' : 'nodes'} ·{' '}
              {adapted.specimen.resources.length}{' '}
              {adapted.specimen.resources.length === 1 ? 'memory' : 'memories'}{' '}
              · {adapted.specimen.history.length}{' '}
              {adapted.specimen.history.length === 1
                ? 'conversation'
                : 'conversations'}
            </p>
            {adapted.network && adapted.summary && (
              <p className="m-0 mt-2 text-sm text-muted-foreground">
                {adapted.summary}
              </p>
            )}
            <p className="m-0 mt-1 text-sm text-muted-foreground">
              {adapted.network ? (
                <>
                  Replaces the composition network with{' '}
                  {adapted.network.layers.length} layers.
                </>
              ) : (
                'The composition network already on this device is unchanged.'
              )}
            </p>
          </div>
        )}
        {dialog === 'load' && filename && (
          <div className="rounded-lg bg-surface-2 p-4">
            <strong className="break-all text-ink">{filename}</strong>
            {source?.type === 'path' && (
              <p className="m-0 mt-2 text-sm text-muted-foreground">
                Studio reads this file when you confirm. Changes made to it
                before then will be included.
              </p>
            )}
            <p className="m-0 mt-2 text-sm text-muted-foreground">
              {filename.toLowerCase().endsWith('.json')
                ? 'The desktop file picker loads plain JSON with a default network and no prior deletion records.'
                : 'The archive restores its saved network, asset references and deletion records.'}{' '}
              Studio will validate the file before replacing your workspace.
            </p>
          </div>
        )}
        {(dialog === 'load' || dialog === 'reset') && (
          <div className="flex flex-wrap justify-end gap-3">
            <WButton variant="ghost" disabled={replacing} onClick={closeDialog}>
              Cancel
            </WButton>
            <WButton variant="outline" disabled={replacing} onClick={save}>
              Save current specimen
            </WButton>
            <WButton
              variant="primary"
              disabled={replacing || m.replacementError?.stale}
              onClick={() => void confirmLoad()}
            >
              {replacing
                ? 'Saving…'
                : dialog === 'reset'
                  ? 'Create starter specimen'
                  : 'Load specimen'}
            </WButton>
          </div>
        )}
        {dialog === 'attach' && (
          <AttachmentForm
            state={state}
            onSave={(a) => {
              const applied = applyCommand(state, {
                command: 'connect',
                from: a.from,
                to: a.to,
                bidirectional: a.bidirectional,
                hard: a.hard,
                affinity: a.affinity,
              });
              pushUndo(applied.undo);
              commit(applied.state);
              closeDialog();
              announce(applied.message);
            }}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}
