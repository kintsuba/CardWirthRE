//! Classic inn formats 10 and 11. See Reboot cw/binary/{environment,party,adventurer,album}.py.
use super::*;
mod next;
use crate::event::{decode, read_field, read_i32, take, SourceProfile};
use crate::scenario_runtime::{read_inn_member, read_inn_party};
use std::sync::Arc;

fn string(data: &mut &[u8]) -> Result<String, String> {
    decode(read_field(data, "Classic文字列")?)
}
fn count(data: &mut &[u8]) -> Result<u32, String> {
    u32::try_from(read_i32(data, "Classic数値")?).map_err(|_| "負の件数または金額です。".into())
}
fn image<'a>(data: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let size = count(data)? as usize;
    if size > crate::scenario::MAX_IMAGE_BYTES {
        return Err("顔画像が大きすぎます。".into());
    }
    take(data, size, "顔画像")
}
fn list<T: FromIterator<String>>(data: &mut &[u8]) -> Result<T, String> {
    Ok(string(data)?
        .lines()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect())
}

pub(crate) fn owned(raw: &[u8], kind: u8, root: &Path) -> Result<BackpackCard, String> {
    let mut bytes = raw.to_vec();
    let first = bytes.first_mut().ok_or("空のカードです。")?;
    if *first != 0 && *first != kind {
        return Err("カードの種類が一致しません。".into());
    }
    *first = kind;
    let (id, name, _) = crate::cards::read_classic_card_header(&mut bytes.as_slice(), kind)?
        .ok_or("カードの形式が不正です。")?;
    let origin = root.to_owned();
    let card = match kind {
        5 => BackpackCard::NextSkill(BackpackSkill {
            materials: None,
            id: id as u32,
            name,
            origin,
            wid: bytes.into(),
            wsn: None,
            learned: false,
            remaining_uses: None,
            return_uses: None,
        }),
        3 | 6 => {
            let item = BackpackItem {
                materials: None,
                id,
                name,
                origin,
                quantity: 1,
                classic_wid: bytes.into(),
                wsn: None,
                remaining_uses: None,
            };
            if kind == 3 {
                crate::scenario_runtime::validate_import_item(&item)?;
                BackpackCard::ClassicItem(item)
            } else {
                BackpackCard::ClassicBeast(item)
            }
        }
        _ => return Err("未対応のカードです。".into()),
    };
    validate_inventory(std::slice::from_ref(&card))?;
    Ok(card)
}

fn album(mut data: &[u8], exact: bool) -> Result<AlbumEntry, String> {
    take(&mut data, 2, "アルバム")?;
    let name = string(&mut data)?;
    let portrait = image(&mut data)?;
    let level = u16::from_le_bytes(take(&mut data, 2, "レベル")?.try_into().unwrap());
    if name.trim().is_empty() || !(1..=255).contains(&level) {
        return Err("アルバムの記録が不正です。".into());
    }
    take(&mut data, 6, "アルバムの予約領域")?;
    fn signed_words<const N: usize>(data: &mut &[u8]) -> Result<[i32; N], String> {
        let mut values = [0; N];
        for v in &mut values {
            *v = i32::from(i16::from_le_bytes(
                take(data, 2, "アルバムの能力値")?.try_into().unwrap(),
            ));
        }
        Ok(values)
    }
    let aptitudes = Some(AlbumAptitudes {
        physical: signed_words(&mut data)?,
        mental: signed_words::<5>(&mut data)?.map(Into::into),
        enhance: signed_words(&mut data)?,
    });
    take(&mut data, 4, "アルバムの予約領域")?;
    let description = string(&mut data)?.replace("\r\n", "\n");
    let mut original_coupons = Vec::new();
    for _ in 0..count(&mut data)? {
        original_coupons.push((string(&mut data)?, read_i32(&mut data, "称号点数")?));
    }
    if exact && !data.is_empty() {
        return Err("アルバムに未対応の記録があります。".into());
    }
    Ok(AlbumEntry {
        aptitudes,
        name,
        level: level as u8,
        profile: None,
        coupons: original_coupons.iter().cloned().collect(),
        source_profile: Some(Arc::new(SourceProfile {
            portrait_layers: Vec::new(),
            portraits: if portrait.is_empty() {
                vec![]
            } else {
                vec![portrait.to_vec()]
            },
            description: description
                .strip_prefix("TEXT\n")
                .unwrap_or(&description)
                .into(),
            original_coupons,
        })),
    })
}

struct Records<'a> {
    root: &'a Path,
    files: BTreeMap<String, &'a [u8]>,
    next: bool,
    kinds: BTreeMap<String, u8>,
}

impl<'a> Records<'a> {
    fn get(&self, key: &str) -> Result<&'a [u8], String> {
        self.files
            .get(&key.to_lowercase())
            .copied()
            .ok_or_else(|| format!("{key} がありません。"))
    }

    fn stock(
        &self,
        refs: Vec<(String, u32)>,
        report: &mut Report,
        owner: &str,
    ) -> Result<Vec<BackpackCard>, String> {
        let mut cards = Vec::new();
        for (i, (stem, uses)) in refs.into_iter().enumerate() {
            let key = format!("{stem}.wid");
            let data = self.get(&key)?;
            let kind = *self
                .kinds
                .get(&stem.to_lowercase())
                .ok_or_else(|| format!("{key} の登録がありません。"))?;
            // Each reference has its own use count, even when sharing the same WID.
            let convert = || -> Result<BackpackCard, String> {
                // A converted inn can still reference a Classic WID (type byte 0).
                if self.next && !data.starts_with(&[0]) {
                    let mut rest = data;
                    let card = next::card(&mut rest, kind, 1, self.root, Some(uses), false)?;
                    if !rest.is_empty() {
                        return Err("カードに未対応のデータがあります。".into());
                    }
                    return Ok(card);
                }
                let mut bytes = data.to_vec();
                let offset = match kind {
                    3 => 24,
                    6 => {
                        let mut rest = data;
                        take(&mut rest, 1, "カード種別")?;
                        read_field(&mut rest, "絵柄")?;
                        read_field(&mut rest, "名前")?;
                        if count(&mut rest)? >= 50000 {
                            5
                        } else {
                            4
                        }
                    }
                    5 => 4,
                    _ => return Err("未対応のカード種別です。".into()),
                };
                let at = bytes
                    .len()
                    .checked_sub(offset)
                    .ok_or("カードが途中で切れています。")?;
                bytes[at..at + 4].copy_from_slice(&uses.to_le_bytes());
                owned(&bytes, kind, self.root)
            };
            match convert() {
                Ok(card) => {
                    cards.push(card);
                    report.cards += 1;
                }
                Err(e) => {
                    report.skipped += 1;
                    let target = format!("{owner} [{}] {key}", i + 1);
                    let dump = serde_json::to_string(&json!({"uses":uses,"data":data}))
                        .map_err(|e| e.to_string())?;
                    report.warn(&target, &format!("カードを除外します。{e}"), &dump);
                }
            }
        }
        Ok(cards)
    }
}

fn register(m: &mut Member, state: &mut InnState, report: &mut Report) {
    state.last_adventurer_id += 1;
    m.registration = Some(Registration {
        id: state.last_adventurer_id,
        profile: None,
    });
    report.cards +=
        m.items.len() + m.skills.len() + m.classic_attachments.len() + m.next_attachments.len();
}

pub(super) fn read(
    files: &Files,
    report: &mut Report,
    root: &Path,
) -> Result<(u32, InnState), String> {
    let mut expanded = Files::new();
    let mut budget = LIMIT;
    let next = files.iter().any(|(k, b)| {
        k.eq_ignore_ascii_case("Environment.wyd") && b.get(4..19) == Some(b"DATAVERSION_13\0")
    });
    if next {
        for (key, b) in files {
            if !key.contains('/') && b.starts_with(b"WDP\0") {
                let plain = crate::scenario_runtime::unpack_wid(b.clone())?;
                budget = budget
                    .checked_sub(plain.len() as u64)
                    .ok_or("展開上限を超えました。")?;
                expanded.insert(key.clone(), plain);
            }
        }
    }
    let mut records = Records {
        next,
        root,
        files: BTreeMap::new(),
        kinds: BTreeMap::new(),
    };
    for (key, bytes) in files {
        if !key.contains('/')
            && records
                .files
                .insert(key.to_lowercase(), expanded.get(key).unwrap_or(bytes))
                .is_some()
        {
            return Err("同名の記録があります。".into());
        }
    }
    let mut env = records.get("Environment.wyd")?;
    let version = match string(&mut env)?.as_str() {
        "DATAVERSION_10" => 10,
        "DATAVERSION_11" => 11,
        "DATAVERSION_8" => return Err("Classic 1.20の宿は未対応です。".into()),
        "DATAVERSION_13" => 13,
        _ => return Err("未対応の宿データです。".into()),
    };
    let parts: Vec<_> = files
        .keys()
        .filter(|key| !key.contains('/'))
        .filter_map(|key| key.rsplit_once('.'))
        .collect();
    // Check every party header before reading any cards, including unselected parties.
    for &(stem, ext) in &parts {
        match ext.to_ascii_lowercase().as_str() {
            "wpl" => {
                let mut h = records.get(&format!("{stem}.wpl"))?;
                take(&mut h, 2, "パーティ見出し")?;
                string(&mut h)?;
                image(&mut h)?;
                string(&mut h)?;
                string(&mut h)?;
                count(&mut h)?;
                if take(&mut h, 1, "冒険中フラグ")?[0] != 0 {
                    return Err("元のエンジンで冒険を終えて保存してください。".into());
                }
                records.get(&format!("{stem}.wpt"))?;
            }
            "wpt" => {
                records.get(&format!("{stem}.wpl"))?;
            }
            "wch" => {
                records.get(&format!("{stem}.wcp"))?;
            }
            "whs" => return Err("旧形式の記録が混在しています。".into()),
            _ => (),
        }
    }
    take(
        &mut env,
        if next {
            18
        } else {
            29 + usize::from(version == 11)
        },
        "宿の設定",
    )?;
    let mut state = InnState::new(0);
    state.name = Some(
        root.file_name()
            .and_then(|n| n.to_str())
            .ok_or("宿名がありません。")?
            .into(),
    );
    if next {
        // NEXT 1.60-15 preserves converted Classic stamps in the first list.
        // Its length is not a settings byte, even when the list is empty.
        for label in ["NEXT移行済印", "NEXT済印"] {
            let stamps = crate::scenario_runtime::text(&mut env, label)?;
            state
                .completion_stamps
                .extend(stamps.lines().filter(|s| !s.is_empty()).map(str::to_owned));
        }
        let gossips = crate::scenario_runtime::text(&mut env, "NEXTゴシップ")?;
        state.gossips = gossips
            .lines()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    } else {
        state.completion_stamps = list(&mut env)?;
        string(&mut env)?;
        state.gossips = list(&mut env)?;
    }
    // NEXT 1.60 retains the Classic storage reference records here.
    // Its card headers and WIDs below still use their own format.
    let mut storage = vec![];
    for _ in 0..count(&mut env)? {
        storage.push((string(&mut env)?, count(&mut env)?));
        take(&mut env, 1, "カード置場")?;
    }
    for _ in 0..if next {
        crate::scenario_runtime::number(&mut env, "カード登録数")?
    } else {
        count(&mut env)?
    } {
        take(&mut env, 2, "カード見出し")?;
        string(&mut env)?;
        string(&mut env)?;
        let kind = match take(&mut env, 1, "カード種別")?[0] {
            1 => 5,
            2 => 3,
            3 => 6,
            _ => 0,
        };
        let stem = string(&mut env)?.to_lowercase();
        if records.kinds.insert(stem, kind).is_some() {
            return Err("カードの登録が重複しています。".into());
        }
        count(&mut env)?;
    }
    state.shared_money = count(&mut env)?;
    let selected = if next {
        crate::scenario_runtime::text(&mut env, "選択中のパーティ")?
    } else {
        string(&mut env)?
    }
    .to_lowercase();
    if next && !env.is_empty() {
        return Err("未対応のNEXT宿設定です。".into());
    }
    state.storage = records.stock(storage, report, "カード置場")?;
    for (stem, ext) in parts {
        let key = format!("{stem}.{ext}");
        let mut data = records.get(&key)?;
        match ext.to_ascii_lowercase().as_str() {
            "wcp" => {
                let mut h = records.get(&format!("{stem}.wch"))?;
                take(&mut h, 2, "冒険者見出し")?;
                let name = string(&mut h)?;
                let portrait = image(&mut h)?;
                let mut personal = vec![];
                // NEXT rewrites records independently. Untouched standby characters
                // and unselected parties can still have their Classic headers.
                let mut m = if next && !data.starts_with(&[0; 5]) {
                    next::member(&mut data, root, &mut personal, portrait)
                } else {
                    take(&mut data, 5, "冒険者データ")?;
                    read_inn_member(&mut data, portrait, Some(root))
                }
                .map_err(|e| format!("{key}: {e}"))?;
                if m.name.as_ref() != Some(&name) {
                    return Err(format!("{key} の冒険者名が一致しません。"));
                }
                if next && !data.is_empty() {
                    return Err(format!("{key} に未対応の冒険者データがあります。"));
                }
                if !personal.is_empty() {
                    report.cards += personal.len();
                    report.warnings.push(json!({
                        "kind":"merge_personal_backpack",
                        "target":format!("{name}（待機中）"),
                        "reason":format!("個人用バックパックのカード{}枚を宿のカード置場に移します。",personal.len())
                    }));
                    state.storage.extend(personal);
                }
                register(&mut m, &mut state, report);
                state.adventurers.push(m);
            }
            // NEXT 1.60-15 wraps the Classic field layout in its native record container.
            "wrm" => state
                .album
                .push(album(data, next).map_err(|e| format!("{key}: {e}"))?),
            "wpt" => {
                let mut personal = vec![];
                let mut p = if next && !matches!(data, [31..=36, 0, 0, 0, 5, ..]) {
                    next::party(
                        data,
                        root,
                        records.get(&format!("{stem}.wpl"))?,
                        &mut personal,
                    )
                } else {
                    read_inn_party(data, Some(root))
                }
                .map_err(|e| format!("{key}: {e}"))?;
                for m in &mut p.members {
                    register(m, &mut state, report);
                }
                let mut backpack = records.stock(p.bag, report, stem)?;
                if !personal.is_empty() {
                    report.cards += personal.len();
                    report.warnings.push(json!({"kind":"merge_personal_backpack","target":p.name,"reason":format!("個人用バックパックのカード{}枚を、このパーティの共有荷物袋に移します。",personal.len())}));
                    backpack.extend(personal);
                }
                let party = Party {
                    money: p.money,
                    name: Some(p.name),
                    levelup_suspended: false,
                    members: Some(p.members),
                    backpack,
                };
                if selected == stem.to_lowercase() {
                    state.party = party;
                } else {
                    state.waiting_parties.push(party);
                }
            }
            _ => (),
        }
    }
    if !selected.is_empty() && !state.has_party() {
        return Err("選択中のパーティが見つかりません。".into());
    }
    Ok((version, state))
}
