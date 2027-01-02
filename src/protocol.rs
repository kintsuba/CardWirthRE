//! Public wire negotiation. Existing v1 clients may omit hello.
use serde_json::{json, Value};

pub(crate) const VERSION: u64 = 1;
const CAPABILITIES: &[&str] = &[
    "visual_playback", "yield_waits", "capture_stage", "scenario_catalog", "scenario_cache_pages", "scenario_list_rows", "scenario_content_access",
    "effect_booster_playback", "effect_booster_blend_capture", "effect_booster_checkpoint", "effect_booster_live_overlay", "effect_booster_screen_overlay", "numeric_display", "experimental_auto_selection", "field_card_menu_target", "spend_noeffect_card", "debug_trace", "debug_trace_decisions", "debug_checkpoints", "debug_stepping", "debug_diagnostics", "debug_cases",
];

pub(crate) fn hello(req: &Value) -> Result<Value, String> {
    if let Some(versions) = req.get("supported_versions") {
        let versions = versions.as_array().ok_or("invalid supported_versions")?;
        if versions.iter().any(|v| v.as_u64().is_none()) || !versions.iter().any(|v| v.as_u64() == Some(VERSION)) {
            return Err("unsupported protocol version".into());
        }
    }
    let offered = match req.get("client_capabilities") {
        None => vec![],
        Some(value) => value.as_array().ok_or("invalid client_capabilities")?.iter()
            .map(|v| v.as_str().ok_or("invalid client_capabilities"))
            .collect::<Result<Vec<_>, _>>()?,
    };
    let mut selected: Vec<&str> = CAPABILITIES.iter().copied().filter(|c| offered.contains(c)).collect();
    // Captures and blend frames require the corresponding playback protocol.
    if !selected.contains(&"effect_booster_playback") {
        selected.retain(|c| !matches!(*c, "effect_booster_blend_capture" | "effect_booster_screen_overlay"));
    }
    if !selected.contains(&"capture_stage") {
        selected.retain(|c| *c != "effect_booster_blend_capture");
    }
    if !selected.contains(&"effect_booster_blend_capture") {
        selected.retain(|c| !matches!(*c, "effect_booster_checkpoint" | "effect_booster_live_overlay"));
    }
    let manifest: Value = serde_json::from_str(include_str!("../docs/client-api-manifest.json"))
        .expect("checked public API manifest");
    let commands: Vec<_> = manifest["commands"].as_array().expect("commands")
        .iter().map(|row| row["command"].as_str().expect("command")).collect();
    Ok(json!({
        "protocol_versions": [VERSION],
        "selected_version": VERSION,
        "engine_version": env!("CARGO_PKG_VERSION"),
        "commands": commands,
        "scenario_formats": ["Classic", "NEXT", "WSN"],
        "capabilities": CAPABILITIES,
        "selected_capabilities": selected,
    }))
}
