import assert from 'node:assert/strict';
import { test } from 'node:test';
import { toolsPoll } from '../crates/thrum-cli/support/tools_poll.mjs';

// A single timer and a single exchange may own the next turn, never both.
function virtualClock() {
  let now = 0, pending, exchanging = false;
  return {
    performance: { now: () => now },
    setTimeout(run, delay) {
      assert.equal(pending, undefined, 'two polls scheduled');
      pending = { run, at: now + delay };
      return pending;
    },
    clearTimeout(timer) {
      assert.equal(timer, pending);
      pending = undefined;
    },
    advance(ms) {
      now += ms;
      assert(!pending || pending.at >= now, 'poll overtook its deadline');
    },
    delay() { return pending && pending.at - now; },
    async next() {
      assert(!exchanging, 'two requests in flight');
      assert(pending, 'no more polls');
      const { at, run } = pending;
      pending = undefined;
      now = at;
      exchanging = true;
      await run();
      exchanging = false;
    },
  };
}

// A poll submits the edit and collects replies already waiting in the broker.
// The game can first answer this edit in the following poll.
async function elapsed(phase, roundTrip) {
  const clock = virtualClock();
  let queued = false, sent = false, receipt, during;
  const edit = () => {
    queued = true;
    polls.edit(1);
  };
  const polls = toolsPoll(async () => {
    const sending = queued;
    queued = false;
    if (during !== undefined) {
      clock.advance(during);
      edit();
      assert.equal(clock.delay(), undefined, 'leave the current poll in charge');
      clock.advance(roundTrip - during);
      during = undefined;
    } else {
      clock.advance(roundTrip);
    }
    if (sent) {
      receipt = clock.performance.now();
      polls.answered(1);
    }
    sent = sending;
    return true;
  }, clock);
  await clock.next();
  assert.equal(clock.delay(), 55);
  const input = clock.performance.now() + phase;
  if (phase < 55) {
    clock.advance(phase);
    edit();
  } else {
    during = phase - 55;
  }
  for (let turn = 0; turn < 3 && receipt === undefined; turn++) await clock.next();
  assert.equal(clock.delay(), 55, 'idle again after confirmation');
  return receipt - input;
}

test('every slider phase fits the edit budget with an immediate game reply', async () => {
  for (const roundTrip of [0, 12]) {
    for (let phase = 0; phase < 55 + roundTrip; phase++) {
      const ms = await elapsed(phase, roundTrip);
      assert(ms >= 0 && ms < 100, JSON.stringify({ phase, roundTrip, ms }));
    }
  }
});

test('a trailing drag and another control share one poll until both answer', async () => {
  const clock = virtualClock();
  let turn = 0;
  const polls = toolsPoll(async () => {
    if (++turn === 3) {
      polls.answered(1);
      polls.edit(3); // the slider sends the last position in the first receipt callback
    }
    if (turn === 4) polls.answered(3);
    if (turn === 5) polls.answered(2);
    return true;
  }, clock);
  await clock.next();
  polls.edit(1);
  polls.edit(2);
  assert.equal(clock.delay(), 0);
  for (const delay of [12, 12, 12, 55]) {
    await clock.next();
    assert.equal(clock.delay(), delay);
  }
});

test('a delayed shared edit returns to idle polling and a disconnect retires it', async () => {
  const clock = virtualClock();
  let connected = true;
  const polls = toolsPoll(async () => {
    if (!connected) polls.reset();
    return connected;
  }, clock);
  await clock.next();
  polls.edit(1);
  for (let turn = 0; turn < 10; turn++) await clock.next();
  assert.equal(clock.delay(), 55);
  connected = false;
  await clock.next();
  assert.equal(clock.delay(), 300);
  connected = true;
  await clock.next();
  polls.edit(2);
  polls.answered(2);
  await clock.next();
  assert.equal(clock.delay(), 55, 'no expired edit left over from the previous game');
});
