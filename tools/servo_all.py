from pathlib import Path

SOURCES = Path(__file__).with_name("servo_all")
COLLECTION = "dom/htmlallcollection.rs"
INTERFACE = "webidls/HTMLAllCollection.webidl"
INPUTS = {
    "servo-script-0.9.0": ("dom/mod.rs", COLLECTION),
    "servo-script-bindings-0.9.0": ("webidls/Document.webidl", INTERFACE, "codegen/Bindings.conf",
                                    "codegen/codegen.py", "wrap.rs", "proxyhandler.rs", "utils.rs"),
}
ADDITIONS = (COLLECTION, INTERFACE)


def addition(path):
    if path == INTERFACE:
        return """[Exposed=Window, LegacyUnenumerableNamedProperties]
interface HTMLAllCollection {
  readonly attribute unsigned long length;
  getter Element (unsigned long index);
  getter (HTMLCollection or Element)? namedItem(DOMString name);
  (HTMLCollection or Element)? item(optional DOMString nameOrIndex);
};
"""
    if path == COLLECTION:
        return (SOURCES / "htmlallcollection.rs").read_text(encoding="utf-8")
    raise ValueError("unexpected document.all addition " + path)


def patch(path, source, change):
    if path == "dom/mod.rs":
        anchor = "pub(crate) mod html;"
        return change(source, anchor, anchor + "\npub(crate) mod htmlallcollection;")
    if path == "dom/document/document.rs":
        anchor = "use crate::dom::html::htmlcollection::{CollectionFilter, HTMLCollection};"
        source = change(source, anchor, anchor + "\nuse crate::dom::htmlallcollection::HTMLAllCollection;")
        anchor = "    images: MutNullableDom<HTMLCollection>,"
        source = change(source, anchor, anchor + "\n    all: MutNullableDom<HTMLAllCollection>,")
        anchor = "            images: Default::default(),"
        source = change(source, anchor, anchor + "\n            all: Default::default(),")
        anchor = "impl DocumentMethods<crate::DomTypeHolder> for Document {"
        return change(source, anchor, anchor + """
    fn All(&self, cx: &mut JSContext) -> DomRoot<HTMLAllCollection> {
        self.all.or_init(|| HTMLAllCollection::new(cx, self))
    }
""")
    if path == "webidls/Document.webidl":
        anchor = "  undefined releaseEvents();"
        return change(source, anchor, anchor + "\n\n  [SameObject]\n  readonly attribute HTMLAllCollection all;")
    if path == "codegen/Bindings.conf":
        anchor = "        'AdoptNode',"
        source = change(source, anchor, anchor + "\n        'All',")
        anchor = "'HTMLCollection': {"
        return change(source, anchor, """'HTMLAllCollection': {
    'cx': ['Item', 'NamedItem', 'NamedGetter'],
    'cx_no_gc': ['Length', 'IndexedGetter'],
},

""" + anchor)
    if path == "wrap.rs":
        anchor = "                    canonical_proto.get(),\n                    ptr::null(),"
        return change(source, anchor, """                    canonical_proto.get(),
                    config.class.map_or(ptr::null(), |class| class as *const JSClass),""")
    if path == "utils.rs":
        return change(source, "    assert!(!proto.is_null());", """    if proto.is_null() {
        *found = false;
        return true;
    }""")
    if path == "proxyhandler.rs":
        anchor = "pub(crate) struct JSProxyHandlerOwnPropertyKeysConfig<T: DomObject> {"
        source = change(source, anchor, anchor + """
    pub(crate) append_name: Option<fn(&mut JSContext, HandleObject, DOMString, RawMutableHandleIdVector) -> bool>,""")
        anchor = "            for name in properties(unwrapped_proxy, &mut cx) {"
        source = change(source, anchor, anchor + """
                if let Some(append) = config.append_name {
                    if !append(&mut cx, proxy, name, props) {
                        return false;
                    }
                    continue;
                }""")
        before, marker, after = source.partition("pub(crate) fn JSProxyHandlerGetOwnEnumerablePropertyKeys<T>")
        after = change(after, "JSITER_OWNONLY | JSITER_HIDDEN | JSITER_SYMBOLS,", "JSITER_OWNONLY,")
        return before + marker + after + "\n" + (SOURCES / "collectionkeys.rs").read_text(encoding="utf-8")
    if path == "codegen/codegen.py":
        proxy = (SOURCES / "proxy.rs").read_text(encoding="utf-8")
        anchor = "                supported_named_properties: {properties},"
        collections = '("HTMLAllCollection", "HTMLCollection")'
        source = change(source, anchor, anchor + '\n                append_name: ' +
                        '{"Some(crate::proxyhandler::append_collection_name)" if self.descriptor.name in ' + collections + ' else "None"},')
        anchor = '            or self.descriptor.operations["NamedSetter"]\n        ):\n            customDefineProperty'
        source = change(source, anchor, '            or self.descriptor.name in ' + collections + '\n' + anchor)
        anchor = '                    or descriptor.operations["NamedSetter"]\n                ):\n                    cgThings.append(CGDOMJSProxyHandler_defineProperty(descriptor))'
        source = change(source, anchor, '                    or descriptor.name in ' + collections + '\n' + anchor)
        source = change(source, "(*opresult).failNoIndexedSetter()", "(*opresult).fail_no_indexed_setter()")
        anchor = "                cgThings.append(CGProxyUnwrap(descriptor))"
        source = change(source, anchor, anchor + f"""
                if descriptor.name == "HTMLAllCollection":
                    cgThings.append(CGGeneric({proxy!r}))""")
        source = change(source, '            c = "None"',
                        '            c = "Some(ALL_PROXY_CLASS.get())" if self.descriptor.name == "HTMLAllCollection" else "None"')
        anchor = '        return CGGeneric(f"""\ninit_proxy_handler_dom_class::<D>();'
        source = change(source, anchor, '        is_all = self.descriptor.name == "HTMLAllCollection"\n' +
                        anchor + '\n{"init_all_proxy_class();" if is_all else ""}')
        source = change(source, "    call: None,", '    call: {"Some(all_call::<D>)" if is_all else "None"},')
        return change(source, "    isCallable: None,", '    isCallable: {"Some(all_is_callable)" if is_all else "None"},')
    raise ValueError("unexpected document.all input " + path)
