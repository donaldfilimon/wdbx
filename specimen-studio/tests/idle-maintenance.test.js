import { expect, test } from 'bun:test';
import {
  applyIdleReview,
  scheduleIdleMaintenance,
} from '../app/state/idle-maintenance';

function fixture(draws, options = {}) {
  const timers = new Map();
  const modes = [];
  const errors = [];
  let next = 0;
  let now = 0;
  const clock = {
    now: () => now,
    random() {
      if (draws.length === 0) throw new Error('Unexpected random draw');
      return draws.shift();
    },
    setTimeout(fire, delay) {
      timers.set(++next, { fire, delay });
      return next;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
  };
  const idle = scheduleIdleMaintenance(
    {
      idleMin: 60,
      idleMax: 120,
      eligible: () => true,
      run: async (mode) => modes.push(mode),
      onError: (error) => errors.push(error.message),
      ...options,
    },
    clock,
  );
  return {
    modes,
    errors,
    ...idle,
    advance(duration) {
      now += duration;
    },
    timers,
    tick(expectedDelay) {
      expect(timers.size).toBe(1);
      const [[id, { fire, delay }]] = timers;
      expect(delay).toBe(expectedDelay);
      timers.delete(id);
      return fire();
    },
  };
}

test('S37 samples a new interval and one independent coin each time', async () => {
  const f = fixture([0, 0.49, 0.25, 0.5, 0.75, 0.2, 0]);
  await f.tick(60000);
  await f.tick(75000);
  await f.tick(105000);
  expect(f.modes).toEqual(['phagy', 'mutation', 'phagy']);
  f.stop();
  expect(f.timers.size).toBe(0);
});

test('S37 yields to foreground work without spending its coin', async () => {
  let idle = false;
  const f = fixture([0, 0.9, 0.5, 0], {
    idleMin: 3,
    idleMax: 3,
    eligible: () => idle,
  });
  await f.tick(3000);
  expect(f.modes).toEqual([]);
  idle = true;
  await f.tick(3000);
  expect(f.modes).toEqual(['mutation']);
  f.stop();
});

test('S37 does not overlap a pending job or rearm after cleanup', async () => {
  const job = Promise.withResolvers();
  const f = fixture([0, 0.5], { run: () => job.promise });
  const fired = f.tick(60000);
  expect(f.timers.size).toBe(0);
  f.stop();
  job.resolve();
  await fired;
  expect(f.timers.size).toBe(0);
});

test('S37 reports failed maintenance then waits a freshly drawn delay', async () => {
  let calls = 0;
  const f = fixture([0.1, 0.1, 0.9, 0.9, 0], {
    run: async () => {
      if (++calls === 1) throw new Error('Review interrupted');
    },
  });
  await f.tick(66000);
  expect(f.errors).toEqual(['Review interrupted']);
  await f.tick(114000);
  expect(calls).toBe(2);
  f.stop();
});

test('S37 pauses the current idle interval during foreground work', async () => {
  const f = fixture([0.5, 0, 0.25]);
  f.advance(30000);
  f.pause();
  f.advance(150000);
  expect(f.timers.size).toBe(0);
  f.resume();
  f.resume();
  await f.tick(60000);
  expect(f.modes).toEqual(['phagy']);
  f.stop();
});

test('S37 warns on a committed native race and discards stale browser proposals', () => {
  for (const desktop of [true, false]) {
    const calls = [];
    applyIdleReview(
      { desktop, overtaken: true, aborted: true },
      () => calls.push('commit'),
      (message) => calls.push(message),
    );
    if (desktop) {
      expect(calls[0]).toBe('commit');
      expect(calls[1]).toContain('Repeat your last change');
    } else expect(calls).toEqual([]);
  }
});
