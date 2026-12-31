pub(crate) fn append_collection_name(
    cx: &mut JSContext,
    proxy: HandleObject,
    name: DOMString,
    props: RawMutableHandleIdVector,
) -> bool {
    use js::rust::wrappers2::{JS_NewUCStringCopyN, JS_StringToId};
    let units: Vec<_> = name.str().encode_utf16().collect();
    unsafe {
        rooted!(&in(cx) let string = JS_NewUCStringCopyN(cx, units.as_ptr(), units.len()));
        rooted!(&in(cx) let mut key: jsid);
        if string.is_null() || !JS_StringToId(cx, string.handle(), key.handle_mut()) {
            return false;
        }
        let id = key.handle();
        if crate::utils::get_array_index_from_id(id).is_some() {
            return true;
        }
        rooted!(&in(cx) let mut expando = ptr::null_mut::<JSObject>());
        get_expando_object(proxy, expando.handle_mut());
        let mut hidden = false;
        if !expando.is_null()
            && !JS_AlreadyHasOwnPropertyById(cx, expando.handle(), id, &mut hidden)
        {
            return false;
        }
        if !hidden && !crate::utils::has_property_on_prototype(cx, proxy, id, &mut hidden) {
            return false;
        }
        hidden || AppendToIdVector(props, id)
    }
}
