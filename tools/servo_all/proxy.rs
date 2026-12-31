static ALL_PROXY_CLASS: ThreadUnsafeOnceLock<js::jsapi::JSClass> = ThreadUnsafeOnceLock::new();

fn init_all_proxy_class() {
    let mut class = unsafe { js::jsapi::ProxyClass };
    class.name = c"HTMLAllCollection".as_ptr();
    class.flags |= js::jsapi::JSCLASS_EMULATES_UNDEFINED;
    ALL_PROXY_CLASS.set(class);
}

unsafe extern "C" fn all_is_callable(_: *mut JSObject) -> bool {
    true
}

unsafe extern "C" fn all_call<D: DomTypes>(
    cx: *mut RawJSContext,
    proxy: RawHandleObject,
    args: *const CallArgs,
) -> bool {
    unsafe {
        let args = &*args;
        js::glue::CallJitMethodOp(
            BindingTables::<D>::item_methodinfo as *const _ as *const JSJitInfo,
            cx,
            proxy,
            UnwrapProxy::<D>(proxy) as *mut libc::c_void,
            args.argc_,
            args.rval().as_ptr(),
        )
    }
}
