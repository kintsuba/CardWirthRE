"""Build and test the engine. Pass suite names to select integration tests."""

import argparse
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from engine_test_client import ENGINE_ENV, ROOT


SUITES = (
    "error_codes",
    "protocol_contract",
    "debug_trace",
    "debug_trace_decisions",
    "debug_checkpoints",
    "debug_stepping",
    "debug_diagnostics", "debug_cases",
    "dialogue",
    "companion_recruitment",
    "engine_detection",
    "dialogue_special_text",
    "dialogue_large_glyphs",
    "dialogue_virtual_steps",
    "coupon_roundtrip",
    "gossip_roundtrip",
    "inn_management",
    "card_disposal",
    "party_rename",
    "inn_import",
    "py_managed_portraits",
    "classic_inn_import",
    "next_inn_import",
    "next_transfer_inn",
    "inspector",
    "enemy_owned_cards",
    "numeric_display",
    "skill_roundtrip",
    "skill_transfer",
    "next_opening",
    "next_combat_cards",
    "card_battle_compatibility",
    "runtime_card_consumption",
    "field_card_consumption",
    "reboot_auto_selection",
    "reboot_priority_history",
    "card_visual_cues",
    "next_empty_effect",
    "scenario_catalog",
    "scenario_catalog_scan",
    "scenario_cache_pages",
    "scenario_content_access",
    "scenario_list_rows",
    "archive_runtime",
    "catalogue_archives",
    "wsn_scenario",
    "wsn_event_budget",
    "event_limits",
    "wsn_owned_scopes",
    "wsn_selected_loss",
    "wsn_expanded_coupon",
    "wsn_step_value",
    "wsn_flag_value",
    "wsn_completion_stamp",
    "wsn_environment",
    "wsn_skin_type",
    "wsn_common_functions",
    "wsn_status",
    "wsn_branch_battle",
    "wsn_card_move",
    "wsn_auto_spread",
    "background_inheritance",
    "scene_framing",
    "owned_materials",
    "wsn_image_layers",
    "wsn_background_layers",
    "wsn_talk_layers",
    "effect_booster",
    "effect_booster_jptx",
    "effect_booster_retouch",
    "eb_timeline",
    "eb_motion",
    "eb_blend",
    "eb_zoom",
    "eb_replace",
    "jpdc",
    "jpdc_checkpoint",
    "jpdc_ordered_many",
    "jpdc_nested_order",
    "jpdc_mixed_order",
    "eb_active_checkpoint",
    "eb_live_overlay",
    "eb_screen_overlay",
    "eb_initial_background",
    "jpdc_direct_occurrences",
    "suspend_area",
    "wsn_effect_checkpoint",
    "resume_variable_markers",
    "script_wait",
    "keyboard_progress",
    "scenario_import",
    "scenario_import_7z",
    "scenario_archive_copy",
    "skin_metadata",
    "skin_registration",
    "skin_slot_coupons",
    "skin_materials",
    "skin_action_cards",
    "skin_system",
    "skin_vocation",
    "skin_growth",
    "return_growth",
    "inn_disposal_growth_integration",
    "skin_genealogy",
    "skin_import",
    "skin_aging",
    "skin_scenario_type",
    "skin_revision",
)


def build_engine(cargo_flags):
    build = subprocess.run(
        ["cargo", "build", *cargo_flags, "--bin", "cardwirth-engine",
         "--message-format=json-render-diagnostics"],
        cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8",
    )
    for line in build.stdout.splitlines():
        message = json.loads(line)
        if (message["reason"] == "compiler-artifact"
                and message["target"]["name"] == "cardwirth-engine"
                and message["target"]["kind"] == ["bin"]
                and message["executable"]):
            return (ROOT / message["executable"]).resolve()
    raise SystemExit("Cargo did not report the cardwirth-engine executable.")


def run_suite(suite, env):
    start = time.monotonic()
    # Archive caches and temporary inn files must be private to each process.
    with tempfile.TemporaryDirectory(prefix="cw-") as folder:
        result = subprocess.run(
            [sys.executable, "-X", "utf8", ROOT / "tests" / f"{suite}.py"],
            cwd=ROOT, env=dict(env, TEMP=folder, TMP=folder, TMPDIR=folder),
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
            errors="replace",
        )
    return result, time.monotonic() - start


def run_suites(suites, env, jobs):
    remaining = iter(dict.fromkeys(suites))
    failed = []
    pending = {}
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        while True:
            while not failed and len(pending) < jobs:
                suite = next(remaining, None)
                if suite is None:
                    break
                print(f"Running {suite}", flush=True)
                pending[pool.submit(run_suite, suite, env)] = suite
            if not pending:
                break
            done, _ = wait(pending, return_when=FIRST_COMPLETED)
            for future in done:
                suite = pending.pop(future)
                result, elapsed = future.result()
                if result.returncode:
                    failed.append(suite)
                status = "FAIL" if result.returncode else "PASS"
                print(f"{status} {suite} ({elapsed:.2f}s)\n{result.stdout}", end="", flush=True)
    if failed:
        raise SystemExit("Failed suites: " + ", ".join(failed))


def main():
    sys.stdout.reconfigure(errors="backslashreplace")
    parser = argparse.ArgumentParser(description=__doc__, epilog="Suites: " + ", ".join(SUITES))
    parser.add_argument("--offline", action="store_true", help="Run Cargo without network access")
    parser.add_argument("-j", "--jobs", type=int, default=min(4, os.cpu_count() or 1),
                        help="Concurrent integration suites (default up to 4, use 1 for serial)")
    parser.add_argument("suites", nargs="*", metavar="SUITE")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    suites = args.suites or SUITES
    for suite in suites:
        if suite not in SUITES:
            parser.error(f"unknown suite: {suite}")

    cargo_flags = ["--locked"]
    if args.offline:
        cargo_flags.append("--offline")
    try:
        subprocess.run(["cargo", "test", *cargo_flags], cwd=ROOT, check=True)
        engine = build_engine(cargo_flags)
        env = {**os.environ, ENGINE_ENV: str(engine)}
        run_suites(suites, env, args.jobs)
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.returncode) from error


if __name__ == "__main__":
    main()
