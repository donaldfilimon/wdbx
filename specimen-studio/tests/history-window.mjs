// Observe only synthetic history on the disposable offline browser origin.
import { expect } from '@playwright/test';
import assert from 'node:assert/strict';
import fixture from '../conformance/history-window-v1.json';
import { storedWorkspace } from './stored-workspace.mjs';

// Observe the production worker's completed cycles without modifying messages.
function collectWorkerCycles(page) {
  return page.addInitScript(() => {
    const post = Reflect.get(Worker.prototype, 'postMessage');
    window.workerCycleIds = [];
    Worker.prototype.postMessage = function (...args) {
      if (args[0]?.type === 'init') {
        this.addEventListener('message', ({ data }) => {
          if (data.type === 'result' && data.reply?.ok?.cycle)
            window.workerCycleIds.push(data.reply.ok.cycle.id);
        });
      }
      return Reflect.apply(post, this, args);
    };
  });
}

function verifyAnswer(cycle, expected, past) {
  assert.equal(cycle.status, 'complete');
  const answer = cycle.segments[0].text;
  if (!expected.includes(':')) return assert.equal(answer, expected);
  const [kind, key] = expected.split(':');
  const stamp = (row) => row.createdAt + ': ' + row.input;
  assert(answer.endsWith(stamp(past.get(key))));
  if (kind === 'previous') return assert(answer.includes('Previous input at '));
  assert.equal(kind, 'pin');
  for (const [id, row] of past)
    if (id !== key) assert(!answer.includes(stamp(row)));
}

export async function verifyHistory({
  launch,
  button,
  field,
  panel,
  run,
  settings,
}) {
  assert.equal(fixture.version, 1);
  const past = new Map();
  const observations = [];
  let saved;
  for (const [session, steps] of fixture.sessions.entries()) {
    await launch(
      'history',
      'window ' + session,
      async (page) => {
        const workerIds = [];
        if (session === 0) {
          await settings(page);
          await field(page, 'History record limit').fill(
            String(fixture.historyLimit),
          );
          await field(page, 'Pinned record limit').fill(
            String(fixture.pinLimit),
          );
          await button(page, 'Save settings').click();
          await expect(page.locator('.toast')).toContainText('Settings saved');
          await panel(page, 'studio');
        }
        for (const [op, id, expected] of steps) {
          const [input, answer] = fixture.prompts[id] ?? [];
          if (op === 'run') {
            await run(page, input);
            await expect
              .poll(
                async () =>
                  (await storedWorkspace(page)).active.history.at(-1)?.input,
              )
              .toBe(input);
            const cycle = (await storedWorkspace(page)).active.history.at(-1);
            await expect(page.locator('.answer-text')).toHaveText(
              cycle.segments[0].text,
            );
            verifyAnswer(cycle, answer, past);
            past.set(id, cycle);
            workerIds.push(cycle.id);
          } else if (op === 'refuse') {
            await button(page, 'Pin answer').click();
            await expect(page.getByRole('alert')).toContainText(
              fixture.refusal,
            );
            assert.deepEqual(await storedWorkspace(page), saved);
          } else if (op === 'reopen') {
            assert.deepEqual(await storedWorkspace(page), saved);
            await panel(page, 'memory');
            await button(page, 'Pinned').click();
            const pinned = saved.active.history.filter((row) => row.pinned);
            assert.equal(pinned.length, 1);
            await expect(
              button(page, 'Unpin ' + pinned[0].input),
            ).toBeVisible();
            await panel(page, 'studio');
          } else {
            assert(['pin', 'unpin'].includes(op));
            await panel(page, 'memory');
            await button(page, 'Conversation').click();
            await button(
              page,
              (op === 'pin' ? 'Pin ' : 'Unpin ') + input,
            ).click();
            await expect
              .poll(
                async () =>
                  (await storedWorkspace(page)).active.history.find(
                    (row) => row.input === input,
                  )?.pinned,
              )
              .toBe(op === 'pin' ? true : undefined);
            past.get(id).pinned = op === 'pin';
            await panel(page, 'studio');
          }
          saved = await storedWorkspace(page);
          const { history, settings: limits } = saved.active;
          assert.equal(limits.historyLimit, fixture.historyLimit);
          assert.equal(limits.pinLimit, fixture.pinLimit);
          const observed = history
            .map((row) => {
              const [key, original] = [...past].find(
                ([, r]) => r.id === row.id,
              );
              assert.deepEqual(row, original);
              return key + (row.pinned ? '*' : '');
            })
            .join('');
          assert.equal(observed, expected, op + ' ' + id);
          observations.push(observed);
        }
        assert.deepEqual(
          await page.evaluate(() => window.workerCycleIds),
          workerIds,
        );
      },
      collectWorkerCycles,
    );
  }
  console.log('history-window-v1', JSON.stringify(observations));
}
