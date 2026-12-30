(query, requested) => {
    const selection = window.getSelection();
    const empty = '{"index":0,"count":0}';
    if (!selection || !document.body) return empty;
    selection.removeAllRanges();
    if (!query) return empty;
    const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "giu");
    const walker = document.createTreeWalker(document.body, 4);
    const groups = [];
    let count = 0;
    for (let node; (node = walker.nextNode());) {
        const text = node.data;
        pattern.lastIndex = 0;
        if (!pattern.test(text)) continue;
        const el = node.parentElement;
        if (!el || el.closest("script,style,noscript,textarea,select,template,[hidden]")) continue;
        const style = getComputedStyle(el);
        if (style.visibility !== "visible") continue;
        if (!el.getClientRects().length && style.display !== "contents") continue;
        groups.push({node, first: count});
        do { count++; } while (pattern.test(text));
    }
    if (!count) return empty;
    const index = ((requested % count) + count) % count;
    let group = groups.length - 1;
    while (groups[group].first > index) group--;
    const {node, first} = groups[group];
    const text = node.data;
    pattern.lastIndex = 0;
    for (let i = first; i < index; i++) pattern.test(text);
    const hit = pattern.exec(text);
    if (!hit) return empty;
    const range = document.createRange();
    range.setStart(node, hit.index);
    range.setEnd(node, pattern.lastIndex);
    selection.addRange(range);
    const rect = range.getBoundingClientRect();
    if (!rect.height || rect.top < 100 || rect.bottom > innerHeight - 20 ||
        rect.left < 0 || rect.right > innerWidth) {
        node.parentElement.scrollIntoView({block: "center", inline: "nearest"});
        const target = range.getBoundingClientRect();
        if (target.height && (target.top < 100 || target.bottom > innerHeight - 20))
            window.scrollBy(0, target.top - innerHeight / 2);
    }
    return JSON.stringify({index, count});
}
