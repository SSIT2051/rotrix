#!/usr/bin/env python3
"""Compare the Motrix (TypeScript) answers with Rotrix's, case by case.

Exits 1 on the first category that differs, printing the first few mismatches.
"""

from __future__ import annotations

import json
import sys

BUCKETS = [
    "format",
    "speed",
    "speedLimit",
    "window",
    "limits",
    "progress",
    "pureProgress",
    "segment",
    "percent",
    "share",
    "traySpeed",
    "trayPolicy",
    "traySvg",
    "mediaClassify",
    "mediaSite",
    "mediaYouTube",
    "downloadSources",
    "sourceLists",
    "hlsMaster",
    "hlsMedia",
    "dash",
]

CASE_KEYS = {
    "format": "format",
    "speed": "format",
    "speedLimit": "format",
    "window": "window",
    "limits": "limits",
    "progress": "progress",
    "pureProgress": "pureProgress",
    "segment": "segment",
    "percent": "pureProgress",
    "share": "share",
    "traySpeed": "traySpeed",
    "trayPolicy": "trayPolicy",
    "traySvg": "traySvg",
    "mediaClassify": "mediaUrls",
    "mediaSite": "mediaUrls",
    "mediaYouTube": "mediaUrls",
    "downloadSources": "downloadSources",
    "sourceLists": "sourceLists",
    "hlsMaster": "hls",
    "hlsMedia": "hls",
    "dash": "dash",
}

# Rotrix dropped third-party plugin support on request: no plugin sandbox, no
# plugin registry and no plugin RPC channels. These are the channels Motrix has
# and Rotrix no longer answers; anything else missing from the catalogue is a
# regression and still fails the run.
PLUGIN_CHANNELS = {
    "commands": [
        "command:cancelPluginInstall",
        "command:cancelPluginOperation",
        "command:checkPluginUpdates",
        "command:clearPluginLogs",
        "command:confirmPluginInstall",
        "command:disablePlugin",
        "command:discardPluginOperation",
        "command:enablePlugin",
        "command:getPluginOperationJob",
        "command:getPluginOperationPicker",
        "command:getPluginOperations",
        "command:installPlugin",
        "command:pickPluginOperationFile",
        "command:preparePluginOperation",
        "command:revealPluginOperation",
        "command:setPluginLogVerbose",
        "command:startPluginOperation",
        "command:uninstallPlugin",
        "command:updatePluginConfig",
        "command:updatePluginGrants",
        "command:updatePluginOperationDraft",
        "command:updatePluginOrder"
    ],
    "queries": [
        "query:checkPluginCompatibility",
        "query:getPluginCommandGraph",
        "query:getPluginConfig",
        "query:getPluginGrants",
        "query:getPluginHookRank",
        "query:getPluginLogState",
        "query:getPluginLogs",
        "query:getPluginManifest",
        "query:getRegistryPlugin",
        "query:listPluginGrants",
        "query:listPlugins",
        "query:listRegistryPlugins"
    ],
    "events": [
        "event:pluginActivationCapExceeded",
        "event:pluginCommandInvoked",
        "event:pluginConfigChanged",
        "event:pluginError",
        "event:pluginEvicted",
        "event:pluginGrantsChanged",
        "event:pluginInstallConsentRequested",
        "event:pluginInstallProgress",
        "event:pluginInstalled",
        "event:pluginLog",
        "event:pluginSecurityChanged",
        "event:pluginStatusChanged",
        "event:pluginTimeout",
        "event:pluginUninstalled"
    ],
}


def load(path: str):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def main(out_dir: str) -> int:
    expected = load(f"{out_dir}/expected.json")
    actual = load(f"{out_dir}/actual.json")
    cases = load(f"{out_dir}/cases.json")
    catalog_expected = load(f"{out_dir}/catalog-expected.json")
    catalog_actual = load(f"{out_dir}/catalog-actual.json")

    failures = 0
    for bucket in BUCKETS:
        left = expected[bucket]
        right = actual[bucket]
        if len(left) != len(right):
            print(f"{bucket}: case count {len(right)} != {len(left)}")
            failures += 1
            continue
        mismatches = [(index, a, b) for index, (a, b) in enumerate(zip(left, right)) if a != b]
        status = "ok" if not mismatches else f"{len(mismatches)} mismatches"
        print(f"{bucket}: {len(left)} cases, {status}")
        for index, want, got in mismatches[:5]:
            bucket_cases = cases.get(CASE_KEYS.get(bucket, ""), [])
            detail = bucket_cases[index] if index < len(bucket_cases) else {}
            print(f"  #{index}: motrix={want!r} rotrix={got!r} case={json.dumps(detail)[:160]}")
        failures += len(mismatches)

    for key in ("commands", "queries", "events", "locales", "enUSKeys"):
        want = catalog_expected[key]
        got = catalog_actual[key]
        dropped = PLUGIN_CHANNELS.get(key, [])
        want = [name for name in want if name not in dropped]
        if want == got:
            note = f" ({len(dropped)} plugin channels dropped on request)" if dropped else ""
            print(f"catalog.{key}: {len(want)} entries, ok{note}")
            continue
        only_motrix = sorted(set(want) - set(got))
        only_rotrix = sorted(set(got) - set(want))
        order_only = not only_motrix and not only_rotrix
        print(
            f"catalog.{key}: {len(got)} vs {len(want)} (missing={only_motrix[:5]}, extra={only_rotrix[:5]}, order_differs={order_only})"
        )
        failures += 1

    if failures:
        print(f"parity: FAILED ({failures} problems)")
        return 1
    print("parity: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else "/tmp/rotrix-parity"))
