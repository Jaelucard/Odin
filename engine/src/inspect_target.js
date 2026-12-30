(selector, index) => {
  const matches = document.querySelectorAll(selector)
  const target = matches[index]
  const box = target?.getBoundingClientRect()
  const shown = !!box && box.width > 0 && box.height > 0 && getComputedStyle(target).visibility !== 'hidden'
  const intersects = shown && box.top < innerHeight && box.bottom > 0 && box.left < innerWidth && box.right > 0
  const hit = intersects && document.elementFromPoint(
    (Math.max(0, box.left) + Math.min(innerWidth, box.right)) / 2,
    (Math.max(0, box.top) + Math.min(innerHeight, box.bottom)) / 2
  )
  return JSON.stringify({
    status: performance.getEntriesByType('navigation')[0]?.responseStatus || 0,
    state: document.readyState,
    visible: document.visibilityState === 'visible',
    path: location.origin + location.pathname,
    title: document.title.slice(0, 256),
    count: matches.length,
    shown,
    hit: !!hit && (target.contains(hit) || hit.contains(target)),
    offset: shown ? box.top + box.height / 2 - innerHeight / 2 : null,
    scroll: Math.round(scrollY)
  })
}
