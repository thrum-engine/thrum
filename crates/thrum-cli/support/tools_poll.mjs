// An idle page checks for updates every 55 ms. Waiting twice, once to send an
// edit and once to read its receipt, can take longer than the 100 ms edit budget.
export function toolsPoll(exchange, clock = globalThis) {
    const waiting = new Set();
    let until = 0;
    let timer = clock.setTimeout(poll, 0);

    async function poll() {
        timer = undefined;
        const connected = await exchange();
        // A shared edit can wait for another machine. Resume the normal cadence
        // after the initial burst even if its answer is still outstanding.
        const urgent = waiting.size > 0 && clock.performance.now() < until;
        const delay = urgent ? 12 : 55;
        timer = clock.setTimeout(poll, connected ? delay : 300);
    }

    return {
        edit(id) {
            waiting.add(id);
            until = clock.performance.now() + 100;
            // Do not race a poll already in flight. It schedules its successor.
            if (timer !== undefined) {
                clock.clearTimeout(timer);
                timer = clock.setTimeout(poll, 0);
            }
        },
        answered(id) { waiting.delete(id); },
        reset() { waiting.clear(); },
    };
}
