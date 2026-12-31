use dom_struct::dom_struct;
use html5ever::ns;
use js::context::{JSContext, NoGC};
use script_bindings::domstring::TracedDOMString;
use script_bindings::reflector::{Reflector, reflect_dom_object};
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::HTMLAllCollectionBinding::HTMLAllCollectionMethods;
use crate::dom::bindings::codegen::Bindings::HTMLCollectionBinding::HTMLCollectionMethods;
use crate::dom::bindings::codegen::UnionTypes::HTMLCollectionOrElement;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::document::Document;
use crate::dom::element::Element;
use crate::dom::html::htmlcollection::{CollectionFilter, HTMLCollection};
use crate::dom::node::Node;

#[dom_struct]
pub(crate) struct HTMLAllCollection {
    reflector_: Reflector,
    elements: Dom<HTMLCollection>,
}

impl HTMLAllCollection {
    pub(crate) fn new(cx: &mut JSContext, document: &Document) -> DomRoot<Self> {
        let window = document.window();
        let elements =
            HTMLCollection::new_with_filter_fn(cx, window, document.upcast(), |_, _| true);
        let all = Box::new(Self {
            reflector_: Reflector::new(),
            elements: Dom::from_ref(&elements),
        });
        reflect_dom_object(cx, all, window)
    }
}

fn eligible_name(element: &Element) -> Option<Atom> {
    if *element.namespace() != ns!(html) {
        return None;
    }
    match &**element.local_name() {
        "a" | "button" | "embed" | "form" | "frame" | "frameset" | "iframe" | "img" | "input"
        | "map" | "meta" | "object" | "select" | "textarea" => element.get_name(),
        _ => None,
    }
}

#[derive(JSTraceable, MallocSizeOf)]
struct AllNamed(#[no_trace] Atom);

impl CollectionFilter for AllNamed {
    fn filter(&self, element: &Element, _: &Node) -> bool {
        element.get_id().as_ref() == Some(&self.0)
            || eligible_name(element).as_ref() == Some(&self.0)
    }
}

impl HTMLAllCollectionMethods<crate::DomTypeHolder> for HTMLAllCollection {
    fn Length(&self, cx: &JSContext) -> u32 {
        self.elements.Length(cx)
    }

    fn IndexedGetter(&self, cx: &JSContext, index: u32) -> Option<DomRoot<Element>> {
        self.elements.Item(cx, index)
    }

    fn Item(&self, cx: &mut JSContext, key: Option<DOMString>) -> Option<HTMLCollectionOrElement> {
        let key = key?;
        let s = key.str();
        if let Ok(i) = s.parse::<u32>() {
            if i != u32::MAX && i.to_string() == s.as_ref() {
                return self
                    .IndexedGetter(cx, i)
                    .map(HTMLCollectionOrElement::Element);
            }
        }
        drop(s);
        self.NamedItem(cx, key)
    }

    fn NamedItem(&self, cx: &mut JSContext, key: DOMString) -> Option<HTMLCollectionOrElement> {
        if key.is_empty() {
            return None;
        }
        let predicate = AllNamed(Atom::from(key));
        let root = self.elements.root_node();
        {
            let mut found = self
                .elements
                .elements_iter(cx.no_gc())
                .filter(|e| predicate.filter(e, &root));
            let first = found.next()?;
            if found.next().is_none() {
                return Some(HTMLCollectionOrElement::Element(first.as_rooted()));
            }
        }
        let matches =
            HTMLCollection::create(cx, self.global().as_window(), &root, Box::new(predicate));
        Some(HTMLCollectionOrElement::HTMLCollection(matches))
    }

    fn NamedGetter(&self, cx: &mut JSContext, key: DOMString) -> Option<HTMLCollectionOrElement> {
        self.NamedItem(cx, key)
    }

    fn SupportedPropertyNames(&self, no_gc: &NoGC) -> Vec<DOMString> {
        let mut names = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for element in self.elements.elements_iter(no_gc) {
            for name in [element.get_id(), eligible_name(&element)]
                .into_iter()
                .flatten()
            {
                if !name.is_empty() && seen.insert(name.clone()) {
                    names.push(TracedDOMString::from(name).root());
                }
            }
        }
        names
    }
}
