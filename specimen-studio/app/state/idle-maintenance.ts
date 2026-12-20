type Maintenance = {
  idleMin: number;
  idleMax: number;
  eligible: () => boolean;
  run: (mode: 'phagy' | 'mutation') => Promise<void>;
  onError: (error: unknown) => void;
};

type Clock = {
  now: () => number;
  random: () => number;
  setTimeout: (fire: () => Promise<void>, delay: number) => number;
  clearTimeout: (id: number) => void;
};

const browserClock: Clock = {
  now: () => performance.now(),
  random: () => Math.random(),
  setTimeout: (fire, delay) => window.setTimeout(fire, delay),
  clearTimeout: (id) => window.clearTimeout(id),
};

/** A successful native operation already advanced the store revision.
 * Browser results are proposals and can simply be discarded if stale. */
export function applyIdleReview(
  {
    desktop,
    overtaken,
    aborted,
  }: { desktop: boolean; overtaken: boolean; aborted: boolean },
  commit: () => void,
  report: (message: string) => void,
) {
  if (!desktop && (overtaken || aborted)) return;
  commit();
  if (overtaken)
    report(
      'Idle maintenance finished as you made a change. Repeat your last change.',
    );
}

/** One timer or one running job. Foreground time never consumes idle time. */
export function scheduleIdleMaintenance(
  { idleMin, idleMax, eligible, run, onError }: Maintenance,
  clock = browserClock,
) {
  let timer: number | undefined;
  let stopped = false,
    paused = false,
    running = false;
  let deadline = 0;
  const draw = () =>
    Math.ceil((idleMin + clock.random() * (idleMax - idleMin)) * 1000);
  let remaining = draw();
  function schedule() {
    if (stopped || paused || running || timer !== undefined) return;
    deadline = clock.now() + remaining;
    const id = clock.setTimeout(async () => {
      if (timer !== id || stopped || paused) return;
      timer = undefined;
      running = true;
      try {
        if (eligible()) await run(clock.random() < 0.5 ? 'phagy' : 'mutation');
      } catch (error) {
        if (!stopped) onError(error);
      } finally {
        running = false;
        if (!stopped) {
          remaining = draw();
          schedule();
        }
      }
    }, remaining);
    timer = id;
  }
  schedule();
  return {
    pause() {
      paused = true;
      if (timer !== undefined) {
        remaining = Math.max(0, deadline - clock.now());
        clock.clearTimeout(timer);
        timer = undefined;
      }
    },
    resume() {
      paused = false;
      schedule();
    },
    stop() {
      stopped = true;
      if (timer !== undefined) clock.clearTimeout(timer);
    },
  };
}
