(x, y) => {
    const link = document.elementFromPoint(x, y)?.closest("a[href],area[href]");
    if (!link) return "";
    try {
        const url = new URL(link.getAttribute("href"), link.baseURI);
        if (!["https:", "http:"].includes(url.protocol) || url.username || url.password) return "";
        return url.href;
    } catch {
        return "";
    }
}
