const toggle = document.querySelector('[data-toggle-results]');
const sections = [...document.querySelectorAll('#results details')];

if (toggle && sections.length) {
    const highlight = sections.find((section) => section.hasAttribute('data-highlight'));
    if (highlight && window.matchMedia('(width < 64rem)').matches) {
        sections[0].open = false;
        highlight.open = true;
    }

    const [label, icon] = toggle.children;
    const allOpen = () => sections.every((section) => section.open);
    function syncLabel() {
        const expanded = allOpen();
        label.textContent = expanded ? 'Collapse all results' : 'Expand all results';
        icon.textContent = expanded ? '−' : '+';
        toggle.setAttribute('aria-expanded', String(expanded));
    }

    toggle.addEventListener('click', () => {
        const expand = !allOpen();
        for (const section of sections) section.open = expand;
        syncLabel();
    });
    for (const section of sections) section.addEventListener('toggle', syncLabel);
    syncLabel();
    toggle.hidden = false;
}
