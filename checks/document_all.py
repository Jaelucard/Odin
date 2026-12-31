import json
from pathlib import Path
import sys

from .servo_api import engine, require


PROBE = """JSON.stringify((() => {
  const all = document.all
  const results = {
    present: 'all' in document && all !== undefined && all !== null,
    binding: ({}).hideContents !== all,
    legacy: !all && typeof all === 'undefined' && all == undefined && all == null
  }
  if (!results.present) return results
  const throwsTypeError = fn => {
    try { fn() } catch (error) { return error instanceof TypeError }
    return false
  }
  results.interface = all instanceof HTMLAllCollection && !(all instanceof HTMLCollection) &&
    Object.prototype.toString.call(all) === '[object HTMLAllCollection]' &&
    throwsTypeError(() => new HTMLAllCollection()) && throwsTypeError(() => new all())
  const start = all.length
  document.body.innerHTML = '<div id="group" name="ignored"></div><input name="group">' +
    '<span id="01"></span><b id="0"></b><b id="4294967295"></b><p id="length"></p>'
  const [div, input, padded, zero, max, length] = document.body.children
  results.order = all.length === start + 6 && all[0] === document.documentElement &&
    all[start] === div && all.item(start + 1) === input && all.item('01') === padded &&
    all.item('0') === all[0] && all.namedItem('0') === zero && all.item('4294967295') === max
  results.absent = all.item() === null && all.item(undefined) === null &&
    all.item('') === null && all.namedItem('') === null && all.item(1000000) === null &&
    all[1000000] === undefined && all.ignored === undefined && all.namedItem('ignored') === null
  results.call = all() === null && all(undefined) === null && all(0) === all[0] &&
    all('01', 'extra') === padded && all('missing') === null && throwsTypeError(() => all(Symbol()))
  results.shadowing = typeof all.length === 'number' && all.namedItem('length') === length &&
    all['01'] === padded && !Object.keys(all).includes('group') &&
    Object.getOwnPropertyNames(all).includes('group')
  const group = all.group
  results.duplicates = group instanceof HTMLCollection && group.length === 2 &&
    group[0] === div && group[1] === input && all('group').length === 2
  input.name = 'renamed'
  results.rename = all.renamed === input && all.group === div && group.length === 1
  div.remove()
  results.live = all === document.all && group.length === 0 && all.length === start + 5 &&
    all[start] === input && all.namedItem('group') === null
  const byId = all({toString() { return 'renamed' }})
  results.conversion = byId === input && all(null) === null && all.item(null) === null &&
    throwsTypeError(() => all({toString() { throw new TypeError() }})) && all('renamed') === input
  const other = document.implementation.createHTMLDocument('peer')
  results.isolation = other.all !== all && other.all === other.all && other.all.renamed === undefined &&
    other.all[0] === other.documentElement && other.all(0) === other.documentElement
  results.ordinary = Boolean(document.forms) && typeof document.forms === 'object' &&
    document.forms != null && throwsTypeError(() => document.forms(0))
  window.savedAll = all
  window.savedGroup = group
  return results
})())"""


KEYS = r"""JSON.stringify((() => {
  const all = document.all
  const ids = ['a\x00b', '\u65e5\u672c\u8a9e', '\u00e9', '\u{1f98a}']
  const elements = ids.map(id => {
    const element = document.createElement('div')
    element.id = id
    document.body.appendChild(element)
    return element
  })
  const names = Object.getOwnPropertyNames(all)
  const visible = ids.every((key, i) => names.includes(key) && all[key] === elements[i] &&
    all.namedItem(key) === elements[i] && all(key) === elements[i])
  const unique = new Set(names).size === names.length && !names.includes('length') &&
    names.includes('01') && !Object.hasOwn(all, 'length')
  const symbol = Symbol()
  all.later = 5
  all[symbol] = 9
  const added = document.createElement('span')
  added.id = 'later'
  document.body.appendChild(added)
  const keys = Reflect.ownKeys(all)
  const expando = keys.filter(key => key === 'later').length === 1 && keys.includes(symbol) &&
    all.later === 5 && all[symbol] === 9 && all.namedItem('later') === added
  return {visible, unique, expando}
})())"""


RESUME = """JSON.stringify((() => {
  const input = document.all.renamed
  const div = document.createElement('div')
  div.id = 'group'
  document.body.prepend(div)
  input.name = 'group'
  return savedAll === document.all && savedGroup.length === 2 &&
    savedGroup[0] === div && savedGroup[1] === input
})())"""


DESCRIPTORS = r"""JSON.stringify((() => {
  const key = 'pair\x00\u96ea'
  const doc = document.implementation.createHTMLDocument('collections')
  const elements = [doc.createElement('div'), doc.createElement('div')]
  for (const element of elements) {
    element.id = key
    doc.body.appendChild(element)
  }
  const all = doc.all
  const group = all.namedItem(key)
  const valid = collection => {
    const hidden = {value: 1, configurable: true}
    const indexed = !Reflect.defineProperty(collection, '0', hidden) &&
      !Reflect.defineProperty(collection, '1000', hidden)
    const named = !Reflect.defineProperty(collection, key, hidden)
    Object.defineProperty(collection, 'extra', hidden)
    const names = Object.getOwnPropertyNames(collection)
    const flags = names.includes('extra') && !Object.keys(collection).includes('extra') &&
      names.filter(name => name === '0').length === 1 && names.includes(key)
    Object.setPrototypeOf(collection, null)
    return indexed && named && flags && !Object.hasOwn(collection, 'absent') &&
      Object.hasOwn(collection, key) && Object.getOwnPropertyNames(collection).includes(key)
  }
  return {direct:valid(all), duplicate:group instanceof HTMLCollection && valid(group)}
})())"""


def check(runtime):
    page, _ = runtime.open("about:blank")
    results = runtime.evaluate(page, PROBE)
    require(results and all(results.values()), f"document.all failed: {results}")
    keys = runtime.evaluate(page, KEYS)
    require(keys and all(keys.values()), f"document.all keys failed: {keys}")
    descriptors = runtime.evaluate(page, DESCRIPTORS)
    require(descriptors and all(descriptors.values()), f"collection descriptors failed: {descriptors}")
    peer, _ = runtime.open("about:blank")
    require(runtime.evaluate(peer, "JSON.stringify(document.all.renamed === undefined)"),
            "named elements crossed pages")
    runtime.show(page)
    require(runtime.evaluate(page, RESUME), "collection did not update after resuming")
    runtime.close(peer)
    runtime.close(page)
    return {**results, **keys, **descriptors, "resume": True}


if __name__ == "__main__":
    with engine(Path(sys.argv[1]).resolve(strict=True)) as run:
        print(json.dumps(check(run)))
