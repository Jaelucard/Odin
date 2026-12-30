use super::*;

extern "C" fn notify() {}

fn settle(app: &mut Product, browser: &mut Managed, id: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(35);
    while Instant::now() < deadline {
        for event in browser.pump()? {
            app.observe(browser, &event);
            if let Event::Completed {
                id: key, result, ..
            } = event
            {
                if key == id {
                    return result;
                }
                result?;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("Timed out loading {id}")
}

#[test]
#[ignore = "run via checks.native_read_only with a packaged engine"]
fn passive_pressure() -> Result<(), String> {
    let dir = PathBuf::from(env::var_os("ODIN_TEST_DIR").unwrap());
    let profile = PathBuf::from(env::var_os("ODIN_TEST_PROFILE").unwrap());
    let origin = env::var("ODIN_TEST_ORIGIN").unwrap();
    setup(&profile)?;
    let mut browser = Managed::new(
        &dir.join("odin_engine.dll"),
        &dir.join("odin_recovery.dll"),
        &profile,
        true,
        notify,
        Viewport {
            width: 960,
            height: 640,
            scale: 1.0,
        },
    )?;
    let options = Options::parse(["--window", "full", "--policy", "on"].map(String::from))?;
    let mut app = Product::start(&options, &profile, &[], &mut browser)?;
    for id in [
        "t19", "t20", "t21", "t22", "t23", "t01", "t02", "t03", "t04", "t05", "t06", "t24",
    ] {
        app.open(&mut browser, id, &format!("{origin}/page/{id}"), None)?;
        if id == "t20" {
            app.checkpoint(&mut browser)?;
        }
        settle(&mut app, &mut browser, id)?;
        assert!(browser.ready(id), "{id} missing ready signal");
        assert_eq!(
            browser.url(id),
            Some(format!("{origin}/page/{id}").as_str())
        );
        assert!(browser.restartable(id), "{id} did not finish a GET");
        assert_eq!(
            browser.read_identity(id).is_some(),
            !id.starts_with("t0"),
            "{id}"
        );
    }
    browser.set_keep("t21", "keep_loaded")?;
    browser.set_keep("t22", "keep_running")?;
    browser.set_split("t23", true)?;
    for id in ["t19", "t20"] {
        assert!(
            browser.read_identity(id).is_some(),
            "{id} lost its identity after load"
        );
    }
    assert_eq!(app.pressure(&mut browser, "normal")?, None);
    assert_eq!(
        app.pressure(&mut browser, "warning")?.as_deref(),
        Some("t19")
    );
    assert_eq!(
        app.pressure(&mut browser, "critical")?.as_deref(),
        Some("t20")
    );
    assert_eq!(app.pressure(&mut browser, "critical")?, None);
    for id in browser.ids() {
        assert_eq!(
            browser.ready(&id),
            !matches!(id.as_str(), "t19" | "t20"),
            "{id}"
        );
    }
    assert!(browser.select("t19")?);
    settle(&mut app, &mut browser, "t19")?;
    assert!(!browser.needs_restore("t19"));
    assert!(browser.select("t20")?);
    let failure = settle(&mut app, &mut browser, "t20").unwrap_err();
    assert!(browser.failure("t20").is_some(), "{failure}");
    assert!(browser.needs_restore("t20"));
    browser.restore("t20")?;
    settle(&mut app, &mut browser, "t20")?;
    assert!(!browser.needs_restore("t20"));
    app.checkpoint(&mut browser)?;
    Ok(())
}
