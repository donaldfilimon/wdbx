'use client';
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  adaptImport,
  applyCommand,
  formatKernelError,
  maintenance,
  observeContext,
  parseLine,
  querySpecimen,
  runCycle,
  seedSpecimen,
  initKernel,
  migrateIds,
  PLACEHOLDER,
  type Network,
  type Undo,
} from '@/lib/specimen/kernel';
import { kernelUrls } from '@/lib/specimen/kernel-url';
import {
  compositionNetwork,
  downloadText,
  loadWorkspace,
  persistWorkspace,
  replaceWorkspace,
} from '@/lib/specimen/storage';
import { type Specimen, type TraceStep } from '@/lib/specimen/types';

import {
  isDesktop,
  nativeReview,
  exportNative,
  importNative,
  importNativeBytes,
} from '@/lib/specimen/native';
import { recordAgentAudit, type AgentAudit } from '@/lib/specimen/agent-policy';
import { useStudioTools } from '@/lib/webmcp';
import type { View } from './navigation';

/** Specimen state and every handler the panels use; layout lives in Studio. */
export function useStudio(
  nav: (v: View, section?: number) => void,
  revealDock?: () => void,
) {
  const [state, setState] = useState<Specimen>(PLACEHOLDER);
  const current = useRef(state);
  const [storageEnabled, setStorageEnabled] = useState(false);
  const [hydrated, setHydrated] = useState(false),
    [saveStatus, setSaveStatus] = useState('Opening workspace…'),
    [selected, setSelected] = useState(''),
    [prompt, setPrompt] = useState(''),
    [busy, setBusy] = useState(false),
    [agentAsk, setAgentAsk] = useState<string | null>(null),
    [agentLog, setAgentLog] = useState<AgentAudit[]>([]),
    [trace, setTrace] = useState<TraceStep[]>([]),
    [runOutcome, setRunOutcome] = useState<
      'idle' | 'running' | 'complete' | 'cancelled' | 'failed'
    >('idle'),
    [runInput, setRunInput] = useState(''),
    [networkMode, setNetworkMode] = useState('network'),
    [topologyZoom, setTopologyZoom] = useState(1),
    [notice, setNotice] = useState(''),
    [error, setError] = useState(''),
    [showProvenance, setShowProvenance] = useState(false),
    [dialog, setDialog] = useState<
      'node' | 'resource' | 'load' | 'reset' | 'attach' | null
    >(null),
    [nodePattern, setNodePattern] = useState<string | undefined>(),
    [editing, setEditing] = useState<string | undefined>(),
    [pendingLoad, setPendingLoad] = useState<Specimen | null>(null),
    [pendingNetwork, setPendingNetwork] = useState<Network | null>(null),
    [pendingSummary, setPendingSummary] = useState(''),
    [pendingKind, setPendingKind] = useState('specimen'),
    [replacementError, setReplacementError] = useState(''),
    [networkEpoch, setNetworkEpoch] = useState(0),
    [replies, setReplies] = useState<{ id: number; text: string }[]>([]);
  const fileRef = useRef<HTMLInputElement>(null),
    promptRef = useRef<HTMLInputElement>(null),
    dialogReturnRef = useRef<HTMLElement | null>(null),
    abortRef = useRef<AbortController | null>(null),
    maintenanceRef = useRef<AbortController | null>(null),
    lastInteraction = useRef(0),
    prevPendingRef = useRef(0),
    noticeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined),
    undoStack = useRef<Undo[]>([]),
    replySeq = useRef(0),
    agentDecision = useRef<((ok: boolean) => void) | null>(null),
    confirmingLoad = useRef(false);
  const selectedNode =
    state.nodes.find((n) => n.ref === selected) ?? state.nodes[0];
  const cycle = state.history.at(-1);
  const activeTrace = runOutcome === 'idle' ? (cycle?.trace ?? []) : trace;
  const ratedContributors = new Set(
    cycle?.segments
      .filter(
        (segment) =>
          cycle.feedback.includes('all') ||
          cycle.feedback.includes(segment.color),
      )
      .flatMap((segment) => segment.contributors) ?? [],
  );
  const feedbackUnavailable = (refs: string[]) =>
    busy || refs.length === 0 || refs.some((ref) => ratedContributors.has(ref));
  const maxConfidence = cycle?.votes.length
    ? Math.max(...cycle.votes.map((vote) => vote.confidence))
    : null;
  const announce = useCallback((message: string) => {
    setNotice(message);
    clearTimeout(noticeTimer.current);
    noticeTimer.current = setTimeout(() => setNotice(''), 6000);
  }, []);
  const commit = useCallback((s: Specimen) => {
    // Idle maintenance works on the specimen this change just superseded.
    maintenanceRef.current?.abort();
    current.current = s;
    setState(s);
    lastInteraction.current = Date.now();
  }, []);
  const act = useCallback((fn: () => void) => {
    try {
      setError('');
      fn();
    } catch (e) {
      setError(formatKernelError(e));
    }
  }, []);
  const openDialog = useCallback(
    (
      next: 'node' | 'resource' | 'load' | 'reset' | 'attach',
      preserveReturn = false,
      pattern?: string,
    ) => {
      if (!preserveReturn && document.activeElement instanceof HTMLElement)
        dialogReturnRef.current = document.activeElement;
      setNodePattern(next === 'node' ? pattern : undefined);
      setReplacementError('');
      setDialog(next);
    },
    [],
  );
  useEffect(() => {
    if (dialog !== null || !dialogReturnRef.current) return;
    const target = dialogReturnRef.current;
    dialogReturnRef.current = null;
    const frame = requestAnimationFrame(() => {
      if (target.isConnected) target.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [dialog]);
  useEffect(() => {
    lastInteraction.current = Date.now();
    initKernel(kernelUrls.wasm, { worker: kernelUrls.worker })
      .then(loadWorkspace)
      .then((saved) => {
        commit(saved ? migrateIds(saved) : seedSpecimen());
        setStorageEnabled(true);
        setSaveStatus('Stored on this device');
      })
      .catch((e) => {
        setError(
          `${e.message} Automatic saving is paused to preserve existing data. You can download this session or explicitly load a valid specimen.`,
        );
        setSaveStatus('Automatic saving paused');
      })
      .finally(() => setHydrated(true));
    return () => clearTimeout(noticeTimer.current);
  }, [commit]);
  useEffect(() => {
    if (!hydrated || !storageEnabled) return;
    queueMicrotask(() => setSaveStatus('Saving…'));
    let live = true;
    const t = setTimeout(() => {
      persistWorkspace(state)
        .then(() => {
          if (live) setSaveStatus('Stored on this device');
        })
        .catch((e) => {
          if (live) {
            setSaveStatus('Not saved');
            setError(e.message);
          }
        });
    }, 250);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [state, hydrated, storageEnabled]);
  useEffect(() => {
    const before = (e: BeforeUnloadEvent) => {
      if (
        saveStatus === 'Saving…' ||
        saveStatus === 'Not saved' ||
        saveStatus === 'Automatic saving paused'
      ) {
        e.preventDefault();
      }
    };
    window.addEventListener('beforeunload', before);
    return () => window.removeEventListener('beforeunload', before);
  }, [saveStatus]);
  useEffect(() => {
    if (!hydrated || !state.settings.maintenance || busy) return;
    const interval =
      (state.settings.idleMin +
        Math.random() * (state.settings.idleMax - state.settings.idleMin)) *
      1000;
    const timer = setInterval(() => {
      if (
        Date.now() - lastInteraction.current >= state.settings.idleMin * 1000 &&
        !abortRef.current
      ) {
        if (isDesktop()) {
          const controller = new AbortController();
          abortRef.current = controller;
          maintenanceRef.current = controller;
          const before = current.current;
          void nativeReview(
            before,
            'maintenance',
            Math.random() < 0.5 ? 'phagy' : 'mutation',
            controller.signal,
          )
            .then((maintained) => {
              const overtaken = current.current !== before;
              maintenanceRef.current = null;
              commit(maintained);
              // The store had already committed when the cancel arrived, so
              // its version is the one later saves have to build on.
              if (overtaken)
                setError(
                  'Idle maintenance finished as you made a change. Repeat your last change.',
                );
            })
            .catch((e) => {
              if (!controller.signal.aborted) setError(e.message);
            })
            .finally(() => {
              if (maintenanceRef.current === controller)
                maintenanceRef.current = null;
              if (abortRef.current === controller) abortRef.current = null;
            });
          return;
        }
        const snapshot = current.current,
          next = maintenance(snapshot);
        if (next.nodes.some((n) => n.type !== 'pattern'))
          void compositionNetwork()
            .then((network) => observeContext(next, undefined, network))
            .then((reviewed) => {
              if (current.current === snapshot && !abortRef.current)
                commit(reviewed);
            })
            .catch((e) => setError(e.message));
        else commit(next);
      }
    }, interval);
    return () => clearInterval(timer);
  }, [state, hydrated, busy, commit]);
  const reviewContext = useCallback(async () => {
    if (busy || abortRef.current) return;
    const controller = new AbortController();
    abortRef.current = controller;
    const snapshot = current.current;
    setBusy(true);
    try {
      const next = isDesktop()
        ? await nativeReview(snapshot, 'review', undefined, controller.signal)
        : await observeContext(
            snapshot,
            controller.signal,
            await compositionNetwork(),
          );
      if (current.current !== snapshot)
        throw new Error(
          'The workspace changed during review. Run context review again.',
        );
      commit(next);
      const newPending = next.proposals.filter(
        (p) => p.status === 'pending',
      ).length;
      const prevPending = prevPendingRef.current;
      if (newPending > prevPending) {
        const created = newPending - prevPending;
        announce(
          `${created} new learning proposal${created > 1 ? 's' : ''} added. Open Activity to review.`,
        );
      }
      prevPendingRef.current = newPending;
      announce('Context review completed.');
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Review could not complete.');
    } finally {
      setBusy(false);
      abortRef.current = null;
    }
  }, [busy, commit, announce]);
  const reply = useCallback((text: string) => {
    const id = ++replySeq.current;
    setReplies((lines) => [{ id, text }, ...lines].slice(0, 40));
  }, []);
  const pushUndo = useCallback((undo: Undo) => {
    undoStack.current.push(undo);
    if (undoStack.current.length > 32) undoStack.current.shift();
  }, []);
  const popUndo = useCallback(() => {
    const undo = undoStack.current.pop();
    if (!undo) return null;
    try {
      return applyCommand(current.current, { command: 'revert', undo }).state;
    } catch (e) {
      // Something that cannot be undone came after it, so neither this nor
      // any older step applies to the specimen any more.
      undoStack.current = [];
      setError(formatKernelError(e));
      return null;
    }
  }, []);
  /** Show a specimen only after the store has committed its replacement. */
  const swapIn = useCallback(
    (specimen: Specimen, message: string, networkChanged = false) => {
      undoStack.current = [];
      setRunOutcome('idle');
      setTrace([]);
      commit(specimen);
      if (networkChanged) setNetworkEpoch((epoch) => epoch + 1);
      setStorageEnabled(true);
      setDialog(null);
      setPendingLoad(null);
      setPendingNetwork(null);
      setSelected('');
      setError('');
      announce(message);
    },
    [commit, announce],
  );
  const run = useCallback(
    async (raw: string) => {
      if (!hydrated || busy) return;
      if (abortRef.current) {
        abortRef.current.abort();
        abortRef.current = null;
      }
      const input = raw.trim();
      if (!input) return;
      setError('');
      lastInteraction.current = Date.now();
      let parsed;
      try {
        parsed = parseLine(input);
      } catch (e) {
        const message = formatKernelError(e);
        setError(message);
        reply(message);
        revealDock?.();
        return;
      }
      if (parsed.kind === 'help') {
        reply(parsed.text);
        revealDock?.();
        setPrompt('');
        return;
      }
      if (parsed.kind === 'undo') {
        const previous = popUndo();
        if (!previous) {
          const message = 'Nothing to undo.';
          setError(message);
          reply(message);
        } else {
          commit(previous);
          announce('Restored.');
          reply('Restored.');
        }
        setPrompt('');
        return;
      }
      if (parsed.kind === 'directive') {
        const directive = parsed.directive;
        if (directive.name === 'showProvenance') {
          setShowProvenance(true);
          setPrompt('');
          return;
        }
        if (directive.name === 'saveSpecimen') {
          if (isDesktop()) {
            void persistWorkspace(current.current)
              .then(exportNative)
              .then((saved) => saved && announce('Portable specimen saved.'))
              .catch((e) => setError(formatKernelError(e)));
            setPrompt('');
            return;
          }
          downloadText(
            'specimen.json',
            JSON.stringify(current.current, null, 2),
          );
          announce('Specimen downloaded.');
          setPrompt('');
          return;
        }
        if (directive.name === 'loadSpecimen') {
          if (isDesktop()) {
            void importNative()
              .then((snapshot) => {
                if (snapshot?.specimen)
                  swapIn(snapshot.specimen, 'Specimen loaded.', true);
              })
              .catch((e) => setError(formatKernelError(e)));
          } else fileRef.current?.click();
          setPrompt('');
          return;
        }
        if (directive.name === 'learn') {
          const id = directive.id ?? '';
          const p =
            current.current.proposals.find(
              (p) => p.id === id || p.pattern === id,
            ) ?? current.current.proposals.find((p) => p.status === 'pending');
          if (!p) {
            setError(
              'No pending learning proposal. Open Activity to run a context review.',
            );
            return;
          }
          setPrompt(p.pattern);
          setEditing(undefined);
          openDialog('node');
          return;
        }
        setEditing(undefined);
        openDialog('node');
        setPrompt('');
        return;
      }
      if (parsed.kind === 'query') {
        try {
          const answer = querySpecimen(current.current, parsed.query);
          reply(answer.summary);
          revealDock?.();
        } catch (e) {
          const message = formatKernelError(e);
          setError(message);
          reply(message);
          revealDock?.();
        }
        setPrompt('');
        return;
      }
      if (parsed.kind === 'command') {
        const command = parsed.command;
        act(() => {
          const applied = applyCommand(current.current, command);
          pushUndo(applied.undo);
          commit(applied.state);
          announce(applied.message);
          reply(applied.message);
        });
        setPrompt('');
        return;
      }
      if (!parsed.text.trim()) return;
      const promptText = parsed.text;
      const controller = new AbortController();
      abortRef.current = controller;
      setBusy(true);
      setTrace([]);
      setRunOutcome('running');
      setRunInput(promptText);
      try {
        const snapshot = current.current;
        const network = await compositionNetwork();
        const result = await runCycle(
          snapshot,
          promptText,
          setTrace,
          controller.signal,
          network,
        );
        if (current.current !== snapshot)
          throw new Error(
            'The workspace changed during this cycle. Run the prompt again.',
          );
        const finalState = result.state.nodes.some((n) => n.type === 'A')
          ? await observeContext(result.state, controller.signal, network)
          : result.state;
        if (current.current !== snapshot)
          throw new Error(
            'Workspace changed during residual review. Retry the prompt.',
          );
        commit(finalState);
        setRunOutcome('complete');
        setPrompt('');
        setSelected(result.cycle.votes[0]?.nodeRef ?? '');
      } catch (e) {
        setRunOutcome(
          e instanceof Error && e.name === 'AbortError'
            ? 'cancelled'
            : 'failed',
        );
        if (e instanceof Error && e.name !== 'AbortError')
          setError(formatKernelError(e));
        else announce('Cycle cancelled. No partial changes were saved.');
      } finally {
        setBusy(false);
        abortRef.current = null;
      }
    },
    [
      act,
      announce,
      busy,
      commit,
      hydrated,
      openDialog,
      popUndo,
      pushUndo,
      reply,
      revealDock,
      swapIn,
    ],
  );
  const auditAgent = useCallback(
    (tool: string, outcome: AgentAudit['outcome'], detail: string) => {
      setAgentLog((log) => recordAgentAudit(log, { tool, outcome, detail }));
    },
    [],
  );
  const decideAgentRun = useCallback(
    (ok: boolean) => {
      const resolve = agentDecision.current;
      if (!resolve) return;
      agentDecision.current = null;
      setAgentAsk(null);
      resolve(ok);
      auditAgent(
        'run_specimen_prompt',
        ok ? 'approved' : 'declined',
        'visible approval',
      );
    },
    [auditAgent],
  );
  useEffect(() => {
    if (!agentAsk) return;
    const timer = setTimeout(() => decideAgentRun(false), 120000);
    return () => clearTimeout(timer);
  }, [agentAsk, decideAgentRun]);
  useStudioTools({
    read: () => current.current,
    openChapter: (n) => nav('specification', n),
    audit: auditAgent,
    run: async (input) => {
      if (!hydrated || busy || abortRef.current)
        throw new Error('Wait for the current workspace action to finish.');
      const allowed = await new Promise<boolean>((resolve) => {
        agentDecision.current = resolve;
        setAgentAsk(input);
      });
      if (!allowed)
        throw new Error('Visible approval was declined. No cycle was run.');
      const snapshot = current.current,
        controller = new AbortController();
      abortRef.current = controller;
      setBusy(true);
      setTrace([]);
      setRunOutcome('running');
      setRunInput(input);
      try {
        const result = await runCycle(
          snapshot,
          input,
          setTrace,
          controller.signal,
          await compositionNetwork(),
        );
        if (current.current !== snapshot)
          throw new Error(
            'Workspace changed during the cycle. Retry the prompt.',
          );
        commit(result.state);
        nav('studio');
        setRunOutcome('complete');
        return result.cycle;
      } catch (e) {
        setRunOutcome(
          e instanceof Error && e.name === 'AbortError'
            ? 'cancelled'
            : 'failed',
        );
        throw e;
      } finally {
        setBusy(false);
        abortRef.current = null;
      }
    },
  });
  const giveFeedback = (right: boolean, color?: string) =>
    act(() => {
      if (!cycle) return;
      const applied = applyCommand(state, {
        command: 'feedback',
        cycleId: cycle.id,
        right,
        color,
      });
      pushUndo(applied.undo);
      commit(applied.state);
      announce(applied.message);
    });
  const save = () => {
    if (isDesktop()) {
      void persistWorkspace(current.current)
        .then(exportNative)
        .then((saved) => saved && announce('Portable specimen saved.'))
        .catch((e) => setError(e.message));
      return;
    }
    downloadText(
      `${state.name.replace(/[^a-z0-9]/gi, '-').toLowerCase()}.json`,
      JSON.stringify(state, null, 2),
    );
    announce('Complete specimen downloaded.');
  };
  const startOver = async () => {
    if (confirmingLoad.current) return;
    confirmingLoad.current = true;
    setReplacementError('');
    try {
      const starter = seedSpecimen();
      await replaceWorkspace(starter);
      swapIn(starter, 'Starter specimen ready.');
    } catch (e) {
      setReplacementError(
        e instanceof Error ? e.message : 'Could not start over.',
      );
    } finally {
      confirmingLoad.current = false;
    }
  };
  const load = async (file?: File) => {
    if (!file) return;
    try {
      if (file.size > 20 * 1024 * 1024)
        throw new Error('Choose a specimen file smaller than 20 MB.');
      if (file.name.toLowerCase().endsWith('.wdbxspecimen')) {
        if (!isDesktop())
          throw new Error('Open .wdbxspecimen files in the desktop app.');
        const snapshot = await importNativeBytes(
          new Uint8Array(await file.arrayBuffer()),
        );
        if (snapshot.specimen)
          swapIn(snapshot.specimen, 'Specimen loaded.', true);
        return;
      }
      const adapted = adaptImport(await file.text(), file.name);
      setPendingLoad(adapted.specimen);
      setPendingNetwork(adapted.network);
      setPendingSummary(adapted.summary);
      setPendingKind(adapted.kind);
      openDialog('load', true);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not read the specimen.');
    } finally {
      if (fileRef.current) fileRef.current.value = '';
    }
  };
  const confirmLoad = async () => {
    if (!pendingLoad || confirmingLoad.current) return;
    confirmingLoad.current = true;
    setReplacementError('');
    try {
      await replaceWorkspace(pendingLoad, pendingNetwork);
      swapIn(
        pendingLoad,
        pendingSummary || 'Specimen loaded.',
        !!pendingNetwork,
      );
    } catch (e) {
      setReplacementError(
        e instanceof Error ? e.message : 'Could not load the specimen.',
      );
    } finally {
      confirmingLoad.current = false;
    }
  };
  const setDialogReturn = (target: HTMLElement | null) => {
    dialogReturnRef.current = target;
  };
  return {
    state,
    commit,
    act,
    announce,
    openDialog,
    nodePattern,
    dialog,
    setDialog,
    editing,
    setEditing,
    pendingLoad,
    setPendingLoad,
    pendingNetwork,
    pendingSummary,
    pendingKind,
    replacementError,
    networkEpoch,
    confirmLoad,
    startOver,
    saveStatus,
    storageEnabled,
    setStorageEnabled,
    hydrated,
    selected,
    setSelected,
    selectedNode,
    prompt,
    setPrompt,
    promptRef,
    busy,
    trace,
    activeTrace,
    runOutcome,
    runInput,
    networkMode,
    setNetworkMode,
    topologyZoom,
    setTopologyZoom,
    agentAsk,
    agentLog,
    decideAgentRun,
    notice,
    setNotice,
    error,
    setError,
    showProvenance,
    setShowProvenance,
    cycle,
    ratedContributors,
    feedbackUnavailable,
    maxConfidence,
    run,
    reviewContext,
    giveFeedback,
    save,
    load,
    fileRef,
    abortRef,
    current,
    setDialogReturn,
    pushUndo,
    popUndo,
    replies,
    setRunOutcome,
    setTrace,
  };
}

export type StudioModel = ReturnType<typeof useStudio>;
