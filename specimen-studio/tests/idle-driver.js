// Run the actual idle policy with a bounded, controlled clock. Both WASM and
// the native invocation suite consume this driver's events.
import assert from 'node:assert/strict';
import fixture from '../conformance/trace-idle-v1.json';
import { scheduleIdleMaintenance } from '../app/state/idle-maintenance';

export async function driveIdle(run) {
  const { min, max, draws, schedule } = fixture.S37;
  const pending = new Map();
  const events = [];
  let now = 0,
    last = 0,
    paused = 0,
    random = 0,
    serial = 0;
  const onlyTimer = () => {
    assert.equal(pending.size, 1);
    return [...pending.values()][0];
  };
  const errors = [];
  const idle = scheduleIdleMaintenance(
    {
      idleMin: min,
      idleMax: max,
      eligible: () => true,
      run: async (mode) => {
        assert.equal(pending.size, 0);
        events.push([now - last - paused, mode]);
        last = now;
        paused = 0;
        await run(mode);
        assert.equal(pending.size, 0);
      },
      onError: (error) => errors.push(error),
    },
    {
      now: () => now,
      random() {
        assert.ok(random < draws.length);
        return draws[random++];
      },
      setTimeout(fire, delay) {
        assert.equal(pending.size, 0);
        pending.set(++serial, { id: serial, delay, fire });
        return serial;
      },
      clearTimeout(id) {
        pending.delete(id);
      },
    },
  );
  const stale = onlyTimer();
  assert.equal(stale.delay, 60000);
  now = 20000;
  idle.pause();
  paused = 180000;
  now += paused;
  idle.resume();
  await stale.fire();
  assert.equal(random, 1);
  assert.equal(onlyTimer().delay, 40000);
  for (const expected of schedule) {
    const timer = onlyTimer();
    pending.delete(timer.id);
    now += timer.delay;
    await timer.fire();
    if (errors.length) throw errors[0];
    assert.deepEqual(events.at(-1), expected);
  }
  assert.equal(random, draws.length);
  const final = onlyTimer();
  idle.stop();
  await final.fire();
  assert.equal(pending.size, 0);
  assert.deepEqual(events, schedule);
  return events;
}

// The desktop suite requests the observed timer events and invokes the
// native handler on a disposable store. No wall-clock sleeps are needed.
if (import.meta.main) {
  const events = await driveIdle(async () => {});
  console.log(JSON.stringify(events));
}
