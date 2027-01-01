//! Keep protocol codes stable while the underlying readers return diagnostic strings.
use serde_json::{json, Value};

pub(crate) fn attach(response: &mut Value, message: &str) {
    let (code, args) = classify(message);
    response["error"] = json!(message);
    response["error_code"] = json!(code);
    response["error_args"] = args;
}

fn classify(message: &str) -> (&'static str, Value) {
    if let Some(reason)=message.strip_prefix("debug case: ") {return ("debug_case.rejected",json!({"reason":reason}));}
    if let Some(reason)=message.strip_prefix("debug diagnostics: ") {return ("debug_diagnostics.rejected",json!({"reason":reason}));}
    if let Some(reason)=message.strip_prefix("debug step: ") {
        let code=match reason {"stale generation"=>"debug_checkpoint.stale_generation","stale continuation"=>"debug_step.stale_continuation",_=>"debug_step.rejected"};
        return (code,json!({"reason":reason}));
    }
    if let Some(reason)=message.strip_prefix("debug checkpoint: ") {
        let code=match reason {
            "stale generation"=>"debug_checkpoint.stale_generation",
            "source changed"=>"debug_checkpoint.source_changed",
            "current interaction cannot be saved"=>"debug_checkpoint.unavailable",
            "capacity exceeded"=>"debug_checkpoint.capacity",
            "corrupt or incompatible checkpoint"|"corrupt data"|"corrupt preparation"=>"debug_checkpoint.corrupt",
            "environment already open"=>"debug_checkpoint.busy",
            _=>"debug_checkpoint.rejected"
        }; return (code,json!({"reason":reason}));
    }
    if message.starts_with("inn card disposal write failed: ") { return ("inventory.disposal_write", json!({})); }
    if let Some(reason) = message.strip_prefix("inn card disposal blocked: ") {
        return ("inventory.disposal_blocked", json!({"reason": reason}));
    }
    if let Some(reason) = message.strip_prefix("NEXT transfer blocked: ") {
        return ("inn.next_transfer_blocked", json!({"name": reason}));
    }
    if let Some(name) = message.strip_prefix("unsupported binary inn card: ") {
        return ("inn.export_card", json!({"name": name}));
    }
    if let Some(name) = message.strip_prefix("missing WSN resource ") {
        return ("scenario.missing_resource", json!({"name": name}));
    }
    if let Some(kind) = message
        .strip_prefix("unsupported WSN event content: ")
        .or_else(|| message.strip_prefix("unsupported WSN content "))
    {
        return ("scenario.unsupported_content", json!({"name": kind}));
    }
    if let Some(reason) = message.strip_prefix("invalid 7z archive: ") {
        let code = match reason {
            "decoder dictionary memory exceeds limit" | "expanded size exceeds limit" |
            "expanded size overflow" | "entry exceeds expanded size limit" => "scenario.expanded_limit",
            "too many packed streams" | "too many compression blocks" | "too many substreams" |
            "too many files" => "scenario.entry_limit",
            "empty 7z archive" => "scenario.archive_contents",
            "file name is too long" => "scenario.long_path",
            _ => "scenario.invalid_7z",
        };
        return (code, json!({}));
    }
    if message.starts_with("7z archive uses an unsupported compression or container feature: ") {
        return ("scenario.unsupported_compression", json!({}));
    }
    // Inn and card operations may prepend a path or a move number.
    let reason = message
        .rsplit_once(": ")
        .map_or(message, |(_, reason)| reason);
    let code = match reason {
        "stale debug trace generation" => "debug_trace.stale_generation",
        "invalid debug trace cursor" => "debug_trace.invalid_cursor",
        "invalid debug trace limit" => "debug_trace.invalid_limit",
        "invalid debug trace generation" => "debug_trace.invalid_generation",
        "invalid debug trace details" | "invalid debug trace detail" | "invalid debug trace candidate" | "invalid debug trace source path" => "debug_trace.invalid_option",
        "debug trace row not retained" => "debug_trace.not_retained",
        "invalid debug_trace" | "invalid debug_trace enabled" => "debug_trace.invalid_option",
        "no active adventure for debug trace" => "debug_trace.inactive",
        "元のエンジンで冒険を終えて保存してください。"
        | "冒険途中のパーティがあります。元のエンジンで冒険を終えて保存してください。"
        | "冒険を終えてから宿を移行してください。"
        | "冒険中のカードを含む宿は移行できません。" => "inn.import_in_progress",
        "external portrait in Py export" => "inn.export_portrait",
        "cannot create export directory" => "inn.export_destination",
        "取り込み時に保留したデータがあります。" => "inn.export_archive",
        "未対応のバイナリカードです。" | "カード固有の保存変数には未対応です。" | "カードの追加画像には未対応です。" => "inn.export_card",
        "scenario archive is missing" | "archive member no longer exists" => "scenario.archive_missing",
        "scenario archive changed after inspection; select the scenario again" | "scenario archive changed while opening" | "scenario archive changed while reading" | "archive source changed after inspection" => "scenario.source_changed",
        "invalid archive scenario reference in checkpoint" | "invalid archive scenario reference" | "archive_member and archive_revision are required together" => "scenario.archive_reference",
        "invalid scenario scan cursor" => "scenario.scan_cursor",
        "unknown scenario scan" => "scenario.scan_unknown",
        "unknown command" => "engine.unknown_command",
        "unsupported protocol version" => "engine.version",
        "input is not a supported ZIP or WSN archive" => "scenario.invalid_archive",
        "input is not a CAB archive" => "scenario.invalid_cab",
        "input is not a supported LZH archive" => "scenario.invalid_lzh",
        "LZH archive uses an unsupported compression method" => "scenario.unsupported_compression",
        "unsupported scenario input; select a folder, Summary.wsm, Summary.xml, WSN, ZIP, CAB, LZH or LHA" | "unsupported scenario input; select a folder, Summary.wsm, Summary.xml, WSN, ZIP, 7z, CAB, LZH or LHA" => "scenario.unsupported_input",
        "scenario archive exceeds the input size limit" => "scenario.archive_limit",
        "scenario exceeds the expanded size limit" | "CAB exceeds the decompression work limit" => "scenario.expanded_limit",
        "archive or folder has too many entries" | "scenario input contains too many scenarios" => "scenario.entry_limit",
        "ZIP archive is empty or has too many entries" | "CAB is empty, has too many entries, or spans multiple files" | "LZH archive is empty" | "invalid or oversized scenario archive" => "scenario.archive_contents",
        "ZIP contains a symbolic link or special entry" | "LZH contains a symbolic link or special entry" | "7z contains a symbolic link, reparse point, or special entry" | "scenario contains an unsafe file or folder name" | "scenario contains a reserved Windows device name" => "scenario.unsafe_entry",
        "scenario entry path is too long" | "scenario directory tree is too deep" | "CAB entry name is too long" => "scenario.long_path",
        "no readable CardWirth scenario was found; expected Summary.wsm, Summary.xml, or WSN" => "scenario.empty",
        "archive copy requires a packed scenario" => "scenario.unsupported_input",
        "scenario source changed after inspection; inspect it again" => "scenario.source_changed",
        "scenario destination changed during import" => "scenario.destination_changed",
        "destination_directory must be an existing scenario folder" => "scenario.destination_missing",
        "cannot stage an import inside its source folder" => "scenario.nested_destination",
        "too many copies of this scenario already exist" => "scenario.duplicates",
        "scenario required coupons are not met" => "scenario.requirements_unmet",
        "scenario skin type does not match the selected inn" => "scenario.skin_type_mismatch",
        "skin definition changed during the adventure" => "scenario.skin_changed",
        "selected skin is not installed" => "scenario.skin_missing",
        "cannot retire an adventurer with non-transferable learned skills" => "inn.retire_bound_skills",
        "age title does not identify a single skin period" | "unknown race for age progression" => "inn.age_mismatch",
        "retirement requires explicit confirmation" => "inn.retire_confirmation",
        "missing WSN start area" | "missing Classic start area" | "invalid binary scenario format" | "expected a Summary.wsm, Summary.xml, or .wsn path" => "scenario.invalid",
        "inn already exists" | "destination already exists" => "inn.exists",
        "inn does not exist" => "inn.missing",
        "inn was changed by another session" => "inn.conflict",
        "invalid inn card disposal request" => "inventory.disposal_invalid",
        "inn card disposal quote changed" => "inventory.disposal_quote_changed",
        "cannot dispose inn cards during an active adventure" => "inventory.disposal_active",
        "committed inn was changed by another session" => "inn.committed_conflict",
        "inn has invalid party members" | "inn has invalid party money" => "inn.invalid",
        "unsupported inn save format or version" => "inn.unsupported",
        "inn editing session does not exist" | "inn editing session has no working save" => "inn.edit_missing",
        "inn editing session already exists" => "inn.edit_exists",
        "inn snapshot was changed by another session" => "snapshot.conflict",
        "restored inn requires a different name" => "snapshot.name",
        "inn snapshot does not exist" => "snapshot.missing",
        "cannot save an inn snapshot with a suspended adventure" | "resume or discard the saved adventure before committing the inn" => "snapshot.suspended",
        "party already has six members" => "party.full",
        "party is empty" | "card transfer requires a party" | "money redistribution requires a party" => "party.empty",
        "unknown adventurer" | "unknown party member" | "member_slot is outside the party" | "adventurer is not waiting at the inn" => "party.member",
        "party money is outside the available balance range" => "party.money",
        "invalid party name" => "party.name",
        "技能の持ち札がいっぱいです。" | "the member's skill pocket is full" => "inventory.skill_full",
        "アイテムの持ち札がいっぱいです。" | "member's item pocket is full" => "inventory.item_full",
        "召喚獣の持ち札がいっぱいです。" => "inventory.beast_full",
        "この召喚獣は渡せません。" | "temporary beasts cannot be stored" => "inventory.bound",
        "習得した技能は荷物袋に移せません。" => "inventory.learned",
        "unknown card in the backpack" | "unknown card in the member's pocket" | "unknown skill at that index" | "unknown beast at that index" | "insufficient cards in source stack" => "inventory.missing",
        "no saved adventure" => "adventure.no_save",
        "unsupported WSN checkpoint version" | "unsupported NEXT checkpoint version" | "unsupported area checkpoint version" => "adventure.save_version",
        "no active adventure session" | "no active classic session" | "no active NEXT session" | "no adventure session" | "scenario already finished" => "adventure.inactive",
        "not in area" => "adventure.not_in_area",
        "invalid card target" | "invalid or hidden menu card target" | "unknown menu card target" | "menu card targets are not supported for NEXT" => "battle.target",
        _ if message.starts_with("invalid area checkpoint:") || message.starts_with("invalid NEXT checkpoint:") => "adventure.save_invalid",
        _ if ["invalid inn save:", "invalid inn party:", "invalid inn storage:"]
            .iter().any(|part| message.contains(part)) => "inn.invalid",
        _ => "engine.unknown",
    };
    (code, json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_reasons_preserve_diagnostics() {
        for (reason, code) in [
            (
                "C:/Inn/a.json: inn was changed by another session",
                "inn.conflict",
            ),
            (
                "move 1: temporary beasts cannot be stored",
                "inventory.bound",
            ),
            (
                "inn snapshot was changed by another session",
                "snapshot.conflict",
            ),
            ("unrecognized diagnostic", "engine.unknown"),
        ] {
            let mut response = json!({"version":1});
            attach(&mut response, reason);
            assert_eq!(
                response,
                json!({"version":1, "error":reason, "error_code":code, "error_args":{}})
            );
        }
        assert_eq!(
            classify("missing WSN resource 顔.png"),
            ("scenario.missing_resource", json!({"name":"顔.png"}))
        );
        assert_eq!(
            classify("unsupported WSN event content: Branch/Status"),
            (
                "scenario.unsupported_content",
                json!({"name":"Branch/Status"})
            )
        );
    }
}
