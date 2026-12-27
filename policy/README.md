# Odin tab policy

`odin-policy` is a portable Rust library. The host owns page IDs, the monotonic clock, engine events and dispatch. Use one `Store` and `Policy` per regular profile. Use only disposable test data in this prototype. Private windows must remain ephemeral.

## Bridge

`PageKey`, `PageCommand` and `PageEvent` use the [Swift JSON names](../shared/Browser.swift). `Tab` and `Recovery` deserialize the [shared examples](../shared/examples.json). The v1 record also accepts optional `icon`, `lastVisitMs` and `visitCount`. Scroll and history are metadata only. Supply known-safe history URL strings. Never replay history as requests or store request bodies or drafts.

The host must identify a repeatable page explicitly. Set `navigation` to `"get"` only for a known repeatable HTTP(S) page or ordinary link. A form, including a GET form, is `"form"`. Missing or unknown provenance blocks release and replay. Use `protection: ["uncertain"]` whenever the engine cannot establish safety. Any nonempty protection list blocks automatic actions. Supply `lastInteractionMs` for standby ordering, `keep` as `"automatic"`, `"keepLoaded"`, `"keepRunning"` or null for inheritance, and boolean `pinned` and `private` flags.

```rust,no_run
use odin_policy::*;
use std::path::Path;

fn open_profile(root: &Path) -> Result<(Store, Policy), Error> {
    let store = Store::open(root, "test", Scope::Regular)?;
    let policy = Policy::from_store(false, &store);
    Ok((store, policy))
}

fn on_pressure(policy: &Policy, store: &mut Store, pressure: Pressure, tabs: &[Tab])
    -> Result<Option<PageCommand>, Error>
{
    let Some(tab) = policy.candidate(pressure, tabs) else { return Ok(None) };
    let record = Recovery::from_tab(tab)?; // add available scroll, icon and visit metadata here
    policy.prepare_unload(store, pressure, tab, record).map(Some)
}

fn on_retry(store: &mut Store, saved: &PageKey, target: &PageKey, live_next: u64)
    -> Result<PageCommand, Error>
{
    let generation = live_next.max(store.next_generation(target)?);
    store.begin_restore(saved, target, generation)
}
```

## Automatic policy

- `Policy::default()` starts disabled. Enable with `set_enabled(true)`. With it off, `pump` passes queued user opens through without throttling. Automatic suspension and unloading are disabled. Explicit save, recovery and restart still work.
- Use `enqueue(command, Navigation::Get)` only for new background opens. Dispatch `pump(now_ms, pressure).starts` in order. Call it again on queue changes, completions, pressure changes and the absolute monotonic `wakeAtMs` deadline when provided. Pass exact events to `finish`. Call `forget` on close or superseding navigation. Dispatch a command returned by `select` immediately, even during critical pressure.
- Four background loads can be in flight. Eight unseen pages count from start, including those still loading. Each loses its unseen allowance after ten minutes. An unfinished request remains in flight until completion, selection or cancellation. Critical pressure pauses automatic starts and asks for a fresh sample every five seconds.
- `candidate` suggests one eligible dormant page, then the least recently used eligible standby page. Recheck with `prepare_unload` on the current tab and pressure sample. Dispatch only its successful return, without yielding between validation and send. Mark the page busy until the matching engine outcome. Resample after each release. Stop on normal pressure. Both visible panes, active and continuing background work, unsafe pages and uncertain state stay protected.
- A tab override takes precedence over the exact site origin, then the global rule. Pinning is independent. Keep loaded permits suspension. Keep running prevents both. Update `Session.rules` and the corresponding tab settings through `save_session` and keep `policy.rules` in sync. A mismatch blocks release.

## Persistence and recovery

1. Use an application-owned directory. `Store::open` locks one hex-encoded profile name. Writes flush a same-directory staging file, replace the committed JSON, then sync the parent directory on Unix or the file again on Windows. No incomplete staging file is promoted. Invalid committed data fails closed. Saves, session checkpoints and restore reservations require the final sync. If it fails, the replacement can already be visible. Keep the source live and re-read before retrying.
2. `save(record, kind, source)` stores metadata only. It grants no authority to release a page. For risky manual saves, offer a separate known-safe link under a fresh key and keep the source open. Use `Temporary` or `Permanent` for Visit Later. `entries()` lists the owning profile's records and `read(&key)` returns one. Unloaded pages resume under the same key. A library entry can target a fresh key in that profile.
3. `begin_restore` reserves a strictly newer target generation durably before returning a restore command. Call `cancel(&target)` before close, cancellation or superseding navigation. Pass the saved key, exact engine event and independent confirmation to `ack`. A matching command, successful outcome and byte-identical actual URL are all required. Pass `false` for ambiguous content, including unexpected sign-in at the original URL. `Permanent` stays saved, `Retained` needs a fresh attempt and `Ignored` has no effect. A later pressure save against an unresolved record returns `Error::Conflict`. Keep that page live and skip it when resampling.
4. Checkpoint the complete ordered regular session with `save_session`. Recreate shells from `session().pages`. Dispatch only `restart()` results, which cover the selection and Keep running pages with repeatable requests. Use `activate(&key)` for a deferred shell on selection, or `activate_at` when the UI has already chosen the next generation. Each retry needs a new durable reservation. Use `reserve_at(&key, generation, false)` when restoring the inactive pane of a split. It reserves the generation without moving the saved selection. Previews never activate a shell. Never enqueue session restores in the background queue.

**Acknowledgment has a distinct commit point.** If the replacement fails, `ack` returns an I/O error and the original entry remains retryable. Once the replacement removes a temporary or unloaded entry, `ack` returns `Ack::Consumed` (wire value `"consumed"`). Keep the independently verified view. If the final sync fails after replacement, the entry could reappear after power loss. Rejecting the view at that point would leave no live page and no current recovery record.

## Engine boundary

`can_suspend` is a policy decision. The shared engine has no suspend command. Hiding a view does not establish suspension. Only a matching successful unload event can mark a page unloaded. On `failed` or `unsupported` keep the view live, retain its record and report the limitation. This library does not measure memory or enforce a byte limit. See the [test report](TEST-REPORT.md).
