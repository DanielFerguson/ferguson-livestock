/**
 * Live drop status for every page.
 *
 * Polls /api/drop while something can change: every couple of seconds while a drop is live (or about to open),
 * every 30 seconds while one is scheduled, and not at all otherwise or while the tab is hidden. Each snapshot
 * is published as a `drop-status` event on window, and elements opt in with data attributes:
 *
 *   data-drop-show="live sold_out"   shown only in these states (none, scheduled, live, sold_out, closed, announced)
 *                                    "announced" stands in for none/closed while the next drop's date is announced
 *   data-drop-stock="product-slug"   "3 left", "Sold out" or "Available"
 *   data-drop-announced              shown only while the next drop's date is announced and hasn't passed
 *   data-drop-countdown              time until the drop opens, or until an announced date while that is what's
 *                                    showing, by the server's clock
 *   data-drop-held                   how many checkouts could still free stock up
 *   data-drop-paused                 shown while updates can't get through
 *
 * Dispatch `drop-status-refresh` on window to poll straight away.
 */
const root = document.body;
const url = root.dataset.dropStatus;
const every = Number(root.dataset.dropPoll) || 2000;

let snapshot = null;
let offset = 0; // the server's clock minus this device's, in milliseconds
let failures = 0;
let retryAfter = 0; // milliseconds the server asked us to wait, from its Retry-After
let timer;
let controller = null;
let lastState;
let lastView;

const serverNow = () => Date.now() + offset;
const opensIn = () => (snapshot?.drop ? Date.parse(snapshot.drop.opens_at) - serverNow() : Infinity);

/** The drop's state now. A scheduled drop turns live the moment it opens, without waiting for a poll. */
function state() {
    if (!snapshot?.drop) return 'none';
    if (snapshot.drop.state === 'scheduled' && opensIn() <= 0) return 'live';
    return snapshot.drop.state;
}

/** Whether a draft drop's date is announced and still ahead. It lapses on its own clock, with no poll. */
const announced = () => Boolean(snapshot?.announced) && Date.parse(snapshot.announced.opens_at) > serverNow();

/** What data-drop-show matches against: the state, except that an announced date replaces none and closed. */
function shown() {
    const now = state();
    return announced() && (now === 'none' || now === 'closed') ? 'announced' : now;
}

const viewKey = () => `${shown()}:${announced()}`;

/** Milliseconds until what's coming next opens: the announced date while that is what's showing, else the drop. */
const countdownLeft = () =>
    shown() === 'announced' ? Date.parse(snapshot.announced.opens_at) - serverNow() : opensIn();

/** Keep in step with crate::support::stock_label. */
function stockText(item) {
    if (!item) return '';
    if (item.available < 1) return 'Sold out';
    return item.available <= 10 ? `${item.available} left` : 'Available';
}

function countdown(ms) {
    const s = Math.max(0, Math.floor(ms / 1000));
    const [d, h, m] = [Math.floor(s / 86400), Math.floor(s / 3600) % 24, Math.floor(s / 60) % 60];
    if (d) return `${d}d ${h}h`;
    if (h) return `${h}h ${m}m`;
    return m ? `${m}m ${s % 60}s` : `${s % 60}s`;
}

function nextPollIn() {
    if (document.hidden) return null;
    // Back off from a struggling server, a little longer each time and never all together.
    if (failures)
        return Math.max(retryAfter, Math.min(30000, 2000 * 2 ** (failures - 1))) * (0.75 + Math.random() * 0.5);
    const now = state();
    if (now === 'live' || now === 'sold_out' || (now === 'scheduled' && opensIn() < 120000)) {
        return every * (0.85 + Math.random() * 0.3);
    }
    return now === 'scheduled' ? 30000 : null;
}

function schedule() {
    clearTimeout(timer);
    const wait = nextPollIn();
    if (wait !== null) timer = setTimeout(poll, wait);
}

async function poll() {
    clearTimeout(timer);
    if (document.hidden) return;
    controller?.abort();
    controller = new AbortController();
    const sent = Date.now();

    try {
        const response = await fetch(url, {
            headers: { Accept: 'application/json' },
            signal: controller.signal,
        });
        if (!response.ok) {
            retryAfter = (Number(response.headers.get('Retry-After')) || 0) * 1000;
            throw new Error(`HTTP ${response.status}`);
        }
        const data = await response.json();
        const received = Date.now();
        // Half the round trip, plus however long an edge cache held the response.
        const age = (Number(response.headers.get('Age')) || 0) * 1000;
        offset = Date.parse(data.server_time) + age + (received - sent) / 2 - received;
        failures = 0;
        retryAfter = 0;
        snapshot = data;
        publish();
    } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        failures++;
        render();
    }

    schedule();
}

function publish() {
    lastState = state();
    window.dropStatus = { ...snapshot, state: lastState, serverNow };
    render();
    window.dispatchEvent(new CustomEvent('drop-status', { detail: window.dropStatus }));
}

function render() {
    for (const el of document.querySelectorAll('[data-drop-paused]')) el.hidden = failures === 0;
    if (!snapshot) return; // keep the server's own rendering until the first snapshot arrives

    lastView = viewKey();
    const now = shown();
    for (const el of document.querySelectorAll('[data-drop-show]'))
        el.hidden = !el.dataset.dropShow.split(' ').includes(now);
    for (const el of document.querySelectorAll('[data-drop-announced]')) el.hidden = !announced();
    for (const el of document.querySelectorAll('[data-drop-stock]'))
        el.textContent = stockText(snapshot.items?.[el.dataset.dropStock]);
    for (const el of document.querySelectorAll('[data-drop-held]')) el.textContent = snapshot.held;
    for (const el of document.querySelectorAll('[data-drop-held-wrap]')) el.hidden = !snapshot.held;
    for (const el of document.querySelectorAll('[data-drop-held-label]')) {
        el.textContent = snapshot.held === 1 ? '1 order is' : snapshot.held > 1 ? `${snapshot.held} orders are` : '';
    }
    tick();
}

function tick() {
    for (const el of document.querySelectorAll('[data-drop-countdown]')) el.textContent = countdown(countdownLeft());
}

setInterval(() => {
    if (!snapshot) return;
    if (state() !== lastState) {
        publish(); // the drop just opened on the server's clock
        void poll();
    } else if (viewKey() !== lastView) {
        render(); // an announced date has just passed
    } else if (['scheduled', 'announced'].includes(shown())) {
        tick();
    }
}, 1000);

document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
        clearTimeout(timer);
        controller?.abort();
    } else if (url) {
        void poll();
    }
});
window.addEventListener('online', () => {
    if (url) void poll();
});
// The order form asks for fresh numbers right after checkout turns someone away.
window.addEventListener('drop-status-refresh', () => {
    if (url) void poll();
});

if (url) void poll();
