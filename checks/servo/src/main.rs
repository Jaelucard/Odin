//! Run before diagnosing window issues. No network pages, fixture server or UI required.
use dpi::PhysicalSize;
use servo::{
    JSValue, LoadStatus, RenderingContext, Servo, ServoBuilder, SoftwareRenderingContext, WebView,
    WebViewBuilder,
};
use std::{
    cell::RefCell,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

fn spin(servo: &Servo, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !ready() {
        assert!(Instant::now() < deadline, "Servo event loop timed out");
        servo.spin_event_loop();
        thread::sleep(Duration::from_millis(4));
    }
}

fn assert_script(servo: &Servo, page: &WebView, script: &str, expected: &str) {
    let reply = Rc::new(RefCell::new(None));
    let sender = reply.clone();
    page.evaluate_javascript(script.to_owned(), move |result| {
        sender.replace(Some(result));
    });
    spin(servo, || reply.borrow().is_some());
    let result = reply.take().unwrap().expect("JavaScript failed");
    assert_eq!(result, JSValue::String(expected.into()));
}

fn main() {
    let servo = ServoBuilder::default().build();
    let pages: Vec<_> = ["alpha", "beta"]
        .into_iter()
        .map(|label| {
            let ctx = Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(480, 320)).unwrap());
            ctx.make_current().unwrap();
            let page = WebViewBuilder::new(&servo, ctx).build();
            spin(&servo, || {
                matches!(page.load_status(), LoadStatus::Complete) && page.url().is_some()
            });
            assert_script(&servo, &page, &format!("document.title = '{label}'"), label);
            page
        })
        .collect();
    assert_script(&servo, &pages[0], "document.title", "alpha");
    assert_script(&servo, &pages[1], "document.title", "beta");
    println!("PASS Servo two independent about:blank documents and JS callbacks");
}
