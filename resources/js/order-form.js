/**
 * Vanilla JS order form controller.
 *
 * Choices happen locally in the browser and trim dynamically as live drop-status
 * updates arrive. Clicking "Continue to payment" posts JSON to POST /checkout
 * with X-CSRF-TOKEN, handling 200 redirects, 409 stock cuts, and 422/429/503 alerts.
 */
const money = (cents) =>
    new Intl.NumberFormat('en-AU', {
        style: 'currency',
        currency: 'AUD',
        minimumFractionDigits: cents % 100 === 0 ? 0 : 2,
    }).format(cents / 100);

function initOrderForm(root) {
    const dropId = Number(root.dataset.dropId);
    const initialOpen = root.dataset.open === 'true';
    const items = JSON.parse(root.dataset.items || '{}');
    const deliveryFee = Number(root.dataset.deliveryFee || 0);
    const earlyAccessToken = root.dataset.earlyAccessToken || null;
    const checkoutUrl = root.dataset.checkoutUrl || '/checkout';
    const csrfToken = root.dataset.csrfToken || '';
    const eitherNight = root.dataset.eitherNight || 'either';

    const form = root.querySelector('[data-order-form-submit]');
    const noticesEl = root.querySelector('[data-order-notices]');
    const problemEl = root.querySelector('[data-order-problem]');
    const deliverySection = root.querySelector('[data-delivery-section]');
    const deliveryDaysSection = root.querySelector('[data-delivery-days-section]');
    const summarySection = root.querySelector('[data-summary-section]');
    const summaryLinesEl = root.querySelector('[data-summary-lines]');
    const summaryTotalRow = root.querySelector('[data-summary-total-row]');
    const summaryTotalEl = root.querySelector('[data-summary-total]');
    const submitButton = root.querySelector('[data-submit-button]');
    const submitOpenLabel = root.querySelector('[data-submit-open-label]');
    const submitClosedLabel = root.querySelector('[data-submit-closed-label]');
    const submitLoading = root.querySelector('[data-submit-loading]');
    const noBoxesLeft = root.querySelector('[data-no-boxes-left]');
    const anyBoxesLeft = root.querySelector('[data-any-boxes-left]');
    const noExtrasLeft = root.querySelector('[data-no-extras-left]');

    let open = initialOpen;
    let box = '';
    const extras = {};
    for (const [id, item] of Object.entries(items)) {
        if (!item.box) extras[id] = 0;
    }
    let deliveryMethod = '';
    let deliveryDay = '';
    let notices = [];
    let problem = null;
    let submitting = false;

    const quantity = (id) => Number(extras[id] ?? 0);
    const chosen = (id) => (items[id]?.box ? Number(box === String(id)) : quantity(id));

    const poolLeft = (item) => Object.values(items).find((other) => other.slug === item.pool)?.available ?? 0;

    const usedByOthers = (id) => {
        const pool = items[id].pool;
        return Object.entries(items)
            .filter(([otherId, other]) => String(otherId) !== String(id) && other.pool === pool)
            .reduce((sum, [otherId, other]) => sum + chosen(otherId) * other.units, 0);
    };

    const limit = (id) => {
        const item = items[id];
        const room = Math.floor((poolLeft(item) - usedByOthers(id)) / item.units);
        return Math.max(0, Math.min(item.max, room));
    };

    const anyLeft = (boxes) => Object.values(items).some((item) => item.box === boxes && item.available > 0);

    const hasItems = () =>
        (box !== '' && box !== 'none') || Object.keys(items).some((id) => !items[id].box && quantity(id) > 0);

    const ready = () => {
        if (!hasItems()) return false;
        if (deliveryMethod === 'pickup') return true;
        if (deliveryMethod !== 'delivery') return false;
        return deliveryDaysSection ? deliveryDay !== '' : true;
    };

    const lines = () =>
        Object.entries(items)
            .map(([id, item]) => ({
                name: item.name,
                count: item.box ? Number(box === String(id)) : quantity(id),
                price: item.price,
            }))
            .filter((line) => line.count > 0)
            .map((line) => ({
                ...line,
                label: line.count > 1 ? `${line.count} × ${line.name}` : line.name,
                total: line.count * line.price,
            }));

    const totalCents = () => {
        const itemSum = lines().reduce((sum, line) => sum + line.total, 0);
        return itemSum + (deliveryMethod === 'delivery' ? deliveryFee : 0);
    };

    const resetTurnstile = () => {
        if (window.turnstile && document.getElementById('order-turnstile')) {
            window.turnstile.reset('#order-turnstile');
        }
    };

    const turnstileToken = () => root.querySelector('[name="cf-turnstile-response"]')?.value ?? '';

    function render() {
        const hasBoxes = anyLeft(true);
        const hasExtras = anyLeft(false);

        if (noBoxesLeft) noBoxesLeft.hidden = hasBoxes;
        if (anyBoxesLeft) anyBoxesLeft.hidden = !hasBoxes;
        if (noExtrasLeft) noExtrasLeft.hidden = hasExtras;

        for (const row of root.querySelectorAll('[data-item-row]')) {
            const id = row.dataset.itemRow;
            const item = items[id];
            if (!item) continue;

            row.hidden = item.available < 1;

            if (row.dataset.itemKind === 'box') {
                const radio = row.querySelector('[data-box-radio]');
                if (radio) {
                    radio.disabled = item.available < 1;
                    radio.checked = box === String(id);
                }
            } else {
                const qty = quantity(id);
                const qtyEl = row.querySelector(`[data-extra-qty="${id}"]`);
                const removeBtn = row.querySelector(`[data-extra-remove="${id}"]`);
                const addBtn = row.querySelector(`[data-extra-add="${id}"]`);

                if (qtyEl) qtyEl.textContent = String(qty);
                if (removeBtn) removeBtn.disabled = qty < 1;
                if (addBtn) addBtn.disabled = qty >= limit(id);
            }
        }

        const noneBoxRadio = root.querySelector('[data-box-radio][value="none"]');
        if (noneBoxRadio) noneBoxRadio.checked = box === 'none';

        if (deliverySection) deliverySection.inert = !hasItems();
        if (deliveryDaysSection) deliveryDaysSection.hidden = deliveryMethod !== 'delivery';
        if (summarySection) summarySection.inert = !ready();

        if (summaryLinesEl && summaryTotalRow) {
            for (const existing of summaryLinesEl.querySelectorAll('[data-summary-line]')) {
                existing.remove();
            }
            for (const line of lines()) {
                const li = document.createElement('li');
                li.className = 'flex justify-between gap-4';
                li.dataset.summaryLine = 'true';

                const labelSpan = document.createElement('span');
                labelSpan.textContent = line.label;

                const totalSpan = document.createElement('span');
                totalSpan.textContent = money(line.total);

                li.append(labelSpan, totalSpan);
                summaryLinesEl.insertBefore(li, summaryTotalRow);
            }

            if (deliveryMethod === 'delivery' && deliveryFee > 0) {
                const li = document.createElement('li');
                li.className = 'flex justify-between gap-4';
                li.dataset.summaryLine = 'true';

                const labelSpan = document.createElement('span');
                labelSpan.textContent = 'Delivery';

                const totalSpan = document.createElement('span');
                totalSpan.textContent = money(deliveryFee);

                li.append(labelSpan, totalSpan);
                summaryLinesEl.insertBefore(li, summaryTotalRow);
            }
        }

        if (summaryTotalEl) summaryTotalEl.textContent = money(totalCents());

        if (submitButton) submitButton.disabled = !open || submitting;
        if (submitOpenLabel) submitOpenLabel.hidden = !open;
        if (submitClosedLabel) submitClosedLabel.hidden = open;
        if (submitLoading) submitLoading.hidden = !submitting;

        if (noticesEl) {
            noticesEl.replaceChildren(
                ...notices.map((message) => {
                    const p = document.createElement('p');
                    p.className = 'border-l-4 border-warm bg-white px-4 py-3';
                    p.textContent = message;
                    return p;
                }),
            );
        }

        if (problemEl) {
            problemEl.hidden = !problem;
            problemEl.textContent = problem ?? '';
        }
    }

    function apply(status) {
        if (earlyAccessToken) {
            open =
                status.state !== 'closed' &&
                status.state !== 'none' &&
                (initialOpen || status.state === 'live' || status.state === 'sold_out');
        } else {
            open = status.state === 'live' || status.state === 'sold_out';
        }

        for (const item of Object.values(items)) {
            const live = status.items?.[item.slug];
            if (!live) continue;
            item.available = live.available;
            item.pool = live.pool ?? item.pool;
            item.units = live.units ?? item.units;
        }

        // Trim items that share stock together (biggest bundles first, matching StockLedger::fit).
        const left = {};
        const byBundleSize = Object.entries(items).sort(
            ([idA, a], [idB, b]) => b.units - a.units || Number(idA) - Number(idB),
        );

        for (const [id, item] of byBundleSize) {
            const wanted = chosen(id);
            if (wanted < 1) continue;

            const have = (left[item.pool] ??= poolLeft(item));
            const fits = Math.min(wanted, Math.floor(have / item.units));
            left[item.pool] = have - fits * item.units;
            if (fits >= wanted) continue;

            if (item.box) {
                box = '';
            } else {
                extras[id] = fits;
            }

            notices.push(
                fits > 0
                    ? `There are only ${fits} of the ${item.name} left, so we’ve changed your order to ${fits}.`
                    : `The ${item.name} just sold out, so we’ve taken it off your order.`,
            );
        }

        render();
    }

    root.addEventListener('change', (event) => {
        const target = event.target;
        if (!(target instanceof HTMLInputElement)) return;

        if (target.matches('[data-box-radio]')) {
            box = target.value;
            render();
        } else if (target.matches('[data-delivery-method]')) {
            deliveryMethod = target.value;
            render();
        } else if (target.matches('[data-delivery-day]')) {
            deliveryDay = target.value;
            render();
        }
    });

    root.addEventListener('click', (event) => {
        const target = event.target;
        if (!(target instanceof Element)) return;

        const addBtn = target.closest('[data-extra-add]');
        if (addBtn instanceof HTMLButtonElement) {
            const id = addBtn.dataset.extraAdd;
            if (id && items[id]) {
                extras[id] = Math.min(quantity(id) + 1, limit(id));
                render();
            }
            return;
        }

        const removeBtn = target.closest('[data-extra-remove]');
        if (removeBtn instanceof HTMLButtonElement) {
            const id = removeBtn.dataset.extraRemove;
            if (id && items[id]) {
                extras[id] = Math.max(quantity(id) - 1, 0);
                render();
            }
        }
    });

    form?.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (submitting || !open) return;

        notices = [];
        problem = null;

        if (!deliveryMethod) {
            problem = 'Choose delivery or farm pickup.';
            render();
            return;
        }

        submitting = true;
        render();

        const selectedExtras = {};
        for (const [id, qty] of Object.entries(extras)) {
            if (qty > 0) selectedExtras[id] = qty;
        }

        const payload = {
            drop_id: dropId,
            box: box !== '' && box !== 'none' ? box : null,
            extras: selectedExtras,
            delivery_method: deliveryMethod,
            delivery_day:
                deliveryMethod === 'delivery' && deliveryDay && deliveryDay !== eitherNight ? deliveryDay : null,
            either_night: deliveryMethod === 'delivery' && deliveryDay === eitherNight,
            early_access_token: earlyAccessToken,
            'cf-turnstile-response': turnstileToken() || null,
        };

        try {
            const response = await fetch(checkoutUrl, {
                method: 'POST',
                headers: {
                    Accept: 'application/json',
                    'Content-Type': 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify(payload),
            });

            resetTurnstile();

            const data = await response.json().catch(() => ({}));

            if (response.ok && data.redirect_url) {
                window.location.assign(data.redirect_url);
                return;
            }

            if (response.status === 409) {
                if (data.cut && typeof data.cut === 'object') {
                    for (const [cutId, cutQty] of Object.entries(data.cut)) {
                        if (String(cutId) === box) {
                            box = '';
                        } else if (Object.hasOwn(extras, cutId)) {
                            extras[cutId] = Number(cutQty);
                        }
                    }
                }
                notices = Array.isArray(data.notices) ? data.notices : [];
                problem = data.problem ?? null;
                window.dispatchEvent(new CustomEvent('drop-status-refresh'));
            } else {
                problem =
                    data.problem ??
                    data.message ??
                    'We couldn’t start your checkout right now. Please try again in a minute.';
            }
        } catch {
            resetTurnstile();
            problem = 'We couldn’t reach the server, so your order wasn’t placed. Please try again in a minute.';
        }

        submitting = false;
        render();
    });

    window.addEventListener('drop-status', (event) => {
        if (event instanceof CustomEvent && event.detail) {
            apply(event.detail);
        }
    });

    if (window.dropStatus) {
        apply(window.dropStatus);
    } else {
        render();
    }
}

for (const el of document.querySelectorAll('[data-order-form]')) {
    initOrderForm(el);
}
