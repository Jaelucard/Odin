"""Paired, fail-closed reduction. Raw files are the authority on every replay."""

from pathlib import Path
from statistics import median

from .final_state import FinalFailure
from .protocol import (
    MAX_PAIR_SPREAD_PP, MAX_RELATIVE_SPREAD, SUITES, TARGET_PCT, Workload,
    order, require, strict_json,
)
from .validate import number, validate_run, validate_trial


def savings(candidate, reference):
    # Subtract first so the exact 25% boundary cannot be lost to rounding.
    return 100 * (reference - candidate) / reference


def spread(values):
    return [min(values), max(values)]


def returns(results):
    attempts = [r for r in results if r["cycle"] and r["role"] == "standby"]
    successes = [r["timings_ms"]["resume"] for r in attempts if r["outcome"] == "success"
                 and number(r["timings_ms"]["resume"])]
    return {
        "attempts": len(attempts), "within_250_ms": sum(t <= 250 for t in successes),
        "median_ms": median(successes) if successes else None,
        "range_ms": spread(successes) if successes else None,
        "timeouts": sum(r["outcome"] == "timeout" for r in attempts),
    }


def resume_by_role(results):
    timings = {}
    for role in ("active", "standby", "dormant"):
        times = [r["timings_ms"]["resume"] for r in results
                 if r["cycle"] and r["role"] == role and r["outcome"] == "success"]
        if times:
            timings[role] = {"count": len(times), "median_ms": median(times),
                             "range_ms": spread(times)}
    return timings


def diagnostics(trial, w):
    results = trial.get("results", [])
    expected = [(0, t["id"]) for t in w.tasks] + [(n, t["id"]) for n, t, _ in w.schedule()]
    observed = {(r["cycle"], r["id"]) for r in results}
    focus_loss = int(trial.get("focus_deactivated") is True and w.tasks[0]["protected"])
    return {
        "missing": [f"{cycle}/{tab}" for cycle, tab in expected if (cycle, tab) not in observed],
        "timeouts": sum(r["outcome"] == "timeout" for r in results),
        "state_failures": focus_loss + sum(r.get("state_failure") is True for r in results),
        "protected_failures": focus_loss + sum(r.get("protected_failure") is True for r in results),
        "failures": [{"id": r["id"], "cycle": r["cycle"], "outcome": r["outcome"],
                      "reason": r.get("reason")} for r in results if r["outcome"] != "success"],
        "standby": returns(results),
        "deactivations": focus_loss + sum(r.get("deactivated") is True for r in results),
        "sample_count": len(trial.get("samples", [])),
    }


def record_final_failure(summary, w, failure):
    tab = failure["id"]
    summary["state_failures"] += 1
    summary["protected_failures"] += int(any(t["id"] == tab and t["protected"] for t in w.tasks))
    summary["timeouts"] += int(failure["timeout"] is True)
    summary["failures"].append({"id": tab, "cycle": "final", "reason": failure["reason"],
                                "outcome": "timeout" if failure["timeout"] else "state_failure"})


def compare(run, w, trials):
    """Keep diagnostic failures, but never promote a partial series into a comparison."""
    validate_run(run, w)
    suite = run["suite"]
    _, pairs, reference, candidate = SUITES[suite]
    errors, summaries, versions = [], [], {}
    result = {"suite": suite, "revision": run["revision"], "run_id": run["run_id"],
              "platform": run["host"]["system"],
              "workload_version": w.version, "tabs": len(w.tasks), "status": "invalid",
              "errors": errors, "trials": summaries, "reference": reference,
              "candidate": candidate, "controls": run["controls"]}
    expected = list(order(suite))
    if len(trials) != len(expected):
        errors.append(f"expected {len(expected)} trials, got {len(trials)}")
    previous_end, power = 0, None
    for i, slot in enumerate(expected):
        name = f"trial-{i + 1:02}.json"
        if i >= len(trials) or trials[i] is None:
            errors.append(f"{name} missing")
            continue
        trial = trials[i]
        summary = {**slot, "raw": name, "valid": False}
        summaries.append(summary)
        try:
            summary.update(diagnostics(trial, w))
            if failure := trial.get("final", {}).get("failure"):
                raise FinalFailure(failure["id"], failure["reason"], timeout=failure["timeout"])
            if trial.get("error"):
                raise ValueError(trial["error"])
            validate_trial(trial, slot, run, w)
            require(trial["begin_ns"] > previous_end, "overlapping or reordered browser trials")
            previous_end = trial["end_ns"]
            power = power or trial["power_before"]
            require(trial["power_before"] == power, "unmatched power conditions")
            variant, build = slot["variant"], trial["info"]["build"]
            require(versions.setdefault(variant, build) == build, "browser version changed")
            totals = [s["bytes"] for s in trial["samples"]]
            counts = [len(s["processes"]) for s in trial["samples"]]
            summary.update(valid=True, median_bytes=median(totals), range_bytes=spread(totals),
                           build=build, process_count_range=spread(counts),
                           resume_by_role=resume_by_role(trial["results"]))
            if result["platform"] == "Windows":
                committed = [sum(p["private_bytes"] for p in s["processes"]) for s in trial["samples"]]
                shared = [sum(p["shared_commit"] for p in s["processes"]) for s in trial["samples"]]
                summary.update(median_private_bytes=median(committed), range_private_bytes=spread(committed),
                               median_shared_commit_bytes=median(shared), range_shared_commit_bytes=spread(shared),
                               peak_memory_load_pct=max(s["memory_load_pct"] for s in trial["samples"]),
                               min_available_phys_bytes=min(s["available_phys_bytes"] for s in trial["samples"]),
                               sample_retries=sum(s["retries"] for s in trial["samples"]))
        except FinalFailure as exc:
            record_final_failure(summary, w, exc.detail)
            errors.append(f"{name} {exc}")
        except (AttributeError, IndexError, KeyError, TypeError, ValueError, OverflowError) as exc:
            errors.append(f"{name} {exc}")
    if errors:
        return result

    result["summary"] = {}
    volatile = []
    for variant in (reference, candidate):
        rows = [s for s in summaries if s["variant"] == variant]
        medians = [s["median_bytes"] for s in rows]
        overall = median(medians)
        all_results = [r for trial in trials if trial["variant"] == variant for r in trial["results"]]
        relative = (max(medians) - min(medians)) / overall
        if relative > MAX_RELATIVE_SPREAD:
            volatile.append(f"{variant} trial medians span {relative:.1%}")
        result["summary"][variant] = {
            "build": versions[variant], "median_bytes": overall, "range_bytes": spread(medians),
            "trial_medians_bytes": medians, "standby": returns(all_results),
            "resume_by_role": resume_by_role(all_results),
            "deactivations": sum(s["deactivations"] for s in rows),
            "timeouts": sum(s["timeouts"] for s in rows),
            "state_failures": sum(s["state_failures"] for s in rows),
            "protected_failures": sum(s["protected_failures"] for s in rows),
        }
        if result["platform"] == "Windows":
            private_medians = [s["median_private_bytes"] for s in rows]
            shared_medians = [s["median_shared_commit_bytes"] for s in rows]
            result["summary"][variant].update(
                median_private_bytes=median(private_medians),
                range_private_bytes=spread(private_medians),
                median_shared_commit_bytes=median(shared_medians),
                range_shared_commit_bytes=spread(shared_medians),
            )
    result["pairs"] = []
    for n in range(1, pairs + 1):
        rows = [s for s in summaries if s["pair"] == n]
        by_variant = {s["variant"]: s["median_bytes"] for s in rows}
        pair_entry = {
            "pair": n, "order": list(by_variant), "trial_medians_bytes": by_variant,
            "savings_pct": savings(by_variant[candidate], by_variant[reference]),
        }
        if result["platform"] == "Windows":
            by_variant_private = {s["variant"]: s["median_private_bytes"] for s in rows}
            pair_entry["trial_medians_private_bytes"] = by_variant_private
            pair_entry["private_savings_pct"] = savings(by_variant_private[candidate],
                                                        by_variant_private[reference])
        result["pairs"].append(pair_entry)
    deltas = [p["savings_pct"] for p in result["pairs"]]
    if max(deltas) - min(deltas) > MAX_PAIR_SPREAD_PP:
        volatile.append(f"paired savings span {max(deltas) - min(deltas):.2f} percentage points")
    result["pair_range_pct"] = spread(deltas)
    result["savings_pct"] = savings(result["summary"][candidate]["median_bytes"],
                                    result["summary"][reference]["median_bytes"])
    inconclusive = list(volatile)
    if result["platform"] == "Windows":
        result["private_savings_pct"] = savings(result["summary"][candidate]["median_private_bytes"],
                                                result["summary"][reference]["median_private_bytes"])
        if result["savings_pct"] > 0 and result["private_savings_pct"] <= 0:
            inconclusive.append(
                f"private commit did not fall ({result['private_savings_pct']:.3f}%)"
            )
    result["volatility"] = volatile
    if result["platform"] == "Windows":
        result["inconclusive_reasons"] = inconclusive
    if inconclusive:
        result["status"] = "inconclusive"
    elif suite == "final":
        result["status"] = "pass" if result["savings_pct"] >= TARGET_PCT else "miss"
    else:
        result["status"] = "descriptive"
        if suite == "minimal-final":
            result["minimal_target_met"] = result["savings_pct"] >= TARGET_PCT
    return result


def replay(folder: Path):
    run = strict_json((folder / "run.json").read_bytes())
    w = Workload.load(SUITES[run["suite"]][0])
    planned = [folder / f"trial-{n:02}.json" for n, _ in enumerate(order(run["suite"]), 1)]
    require(set(folder.glob("trial-*.json")).issubset(planned), "unexpected additional trial file")
    trials = [strict_json(path.read_bytes()) if path.exists() else None for path in planned]
    return compare(run, w, trials)


def markdown(report):
    def mib(value):
        return f"{value / 1048576:.2f}"

    def standby(row):
        s = row["standby"]
        return f"{s['within_250_ms']}/{s['attempts']}" if s["attempts"] else "n/a"

    lines = [
        f"# Odin {report['suite']} | {report['platform']} | {report['status']}", "",
        f"Revision `{report['revision']}` | P2 v{report['workload_version']} | {report['tabs']} tabs",
        "", f"{report['controls']['metric']}. {report['controls']['shared_memory']}",
        f"Samples every {report['controls']['sample_ms']} ms over "
        f"{report['controls']['interval_ms'][1]} ms including both return cycles.", "",
    ]
    if report["errors"]:
        lines += ["No comparison. The series failed validation.", ""]
        lines += [f"- {error}" for error in report["errors"]]
    else:
        direction = "lower" if report["savings_pct"] >= 0 else "higher"
        metric = "private working set" if report["platform"] == "Windows" else "footprint"
        headline = [
            f"**{abs(report['savings_pct']):.3f}%** {direction} median {metric} for "
            f"{report['candidate']} versus {report['reference']}."
        ]
        if report["platform"] == "Windows":
            private_direction = "lower" if report["private_savings_pct"] >= 0 else "higher"
            headline.append(
                f"**{abs(report['private_savings_pct']):.3f}%** {private_direction} median private commit "
                f"for {report['candidate']} versus {report['reference']}."
            )
        lines += [
            *headline,
            "", "Each browser's result is the median of its trial medians. "
            "Only the full-window final 24-tab series can establish the product target. "
            "The proposed 95/100 resume threshold remains open.", "",
            "| Browser | Median MiB | Trial range MiB | Standby <=250 ms | "
            "Median standby ms | Deactivations |",
            "|---|---:|---:|---:|---:|---:|",
        ]
        for variant, row in report["summary"].items():
            low, high = row["range_bytes"]
            resume = row["standby"]["median_ms"]
            displayed = f"{resume:.2f}" if resume is not None else "n/a"
            lines.append(f"| {variant} | {mib(row['median_bytes'])} | {mib(low)} to {mib(high)} | "
                         f"{standby(row)} | {displayed} | "
                         f"{row['deactivations']} |")
        lo, hi = report["pair_range_pct"]
        if report["platform"] == "Windows":
            lines += ["", "Median private commit includes memory outside the working set.", ""]
            lines += [f"- {variant} committed {mib(row['median_private_bytes'])} MiB "
                      f"(shared commit {mib(row['median_shared_commit_bytes'])} MiB)"
                      for variant, row in report["summary"].items()]
        if "minimal_target_met" in report:
            outcome = "met" if report["minimal_target_met"] else "missed"
            lines += ["", f"The minimal window {outcome} the {TARGET_PCT}% threshold in this series."]
        lines += ["", f"Paired savings range from {lo:.3f}% to {hi:.3f}%.", ""]
        lines += [f"- Pair {p['pair']} ({' then '.join(p['order'])}) measured "
                  f"{p['savings_pct']:.3f}%" for p in report["pairs"]]
        reasons = report.get("inconclusive_reasons", report["volatility"])
        lines += [f"- Inconclusive because {reason}" for reason in reasons]
    lines += ["", "| Raw | Browser | Median MiB | Samples | Standby <=250 ms | Timeouts | "
              "State failures | Protected failures | Missing attempts |",
              "|---|---|---:|---:|---:|---:|---:|---:|---:|"]
    for row in report["trials"]:
        if "missing" not in row:
            continue
        value = mib(row["median_bytes"]) if row["valid"] else "invalid"
        lines.append(f"| [{row['raw']}]({row['raw']}) | {row['variant']} | {value} | "
                     f"{row['sample_count']} | {standby(row)} | {row['timeouts']} | "
                     f"{row['state_failures']} | {row['protected_failures']} | {len(row['missing'])} |")
    lines += ["", "Raw trial files contain task roles, setup and action states, selection-to-first-action "
              "timings, per-process footprint bytes, power, window bounds and build identities.", ""]
    return "\n".join(lines)
