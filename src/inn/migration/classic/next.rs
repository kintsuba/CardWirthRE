//! NEXT 1.60-15, DATAVERSION_13. Only accept verified at-inn layouts.
use super::*;
use crate::event::{EquippedItem, InnateTraits, MemberAptitudes, NextCardStack, SLOT_COUPONS};
use crate::scenario_runtime::{number, signed_number, skip_owned_next_card, text, InnParty};

pub(super) fn card(
    input: &mut &[u8],
    kind: u8,
    level: u8,
    root: &Path,
    uses: Option<u32>,
    member_pocket: bool,
) -> Result<BackpackCard, String> {
    let start = *input;
    skip_owned_next_card(input, kind, level)?;
    let raw = &start[..start.len() - input.len()];
    let mut h = &raw[3..];
    read_field(&mut h, "絵柄")?;
    let name = text(&mut h, "カード名")?;
    let id = number(&mut h, "カードID")?;
    let origin = root.to_owned();
    let card = if kind == 5 {
        let mut skill = BackpackSkill {
            materials: None,
            id,
            name,
            origin,
            wid: raw.into(),
            wsn: None,
            learned: false,
            remaining_uses: None,
            return_uses: None,
        };
        skill.learned = !crate::scenario_runtime::read_owned_skill(&skill)?.backpack_compatible;
        BackpackCard::NextSkill(skill)
    } else {
        let item = NextCardStack {
            materials: None,
            id,
            name,
            quantity: 1,
            origin,
            next_wid: raw.into(),
            remaining_uses: if kind == 3 {
                crate::scenario_runtime::inventory::next_inn_item_uses(raw, uses)?
            } else {
                None
            },
        };
        if kind == 3 {
            BackpackCard::NextItem(item)
        } else {
            BackpackCard::NextBeast(item)
        }
    };
    match &card {
        BackpackCard::NextSkill(skill) if member_pocket => super::super::super::validate_skill(skill)?,
        _ => validate_inventory(std::slice::from_ref(&card))?,
    }
    Ok(card)
}

pub(super) fn member(
    d: &mut &[u8],
    root: &Path,
    personal: &mut Vec<BackpackCard>,
    header_portrait: &[u8],
) -> Result<Member, String> {
    if take(d, 3, "NEXT冒険者")? != [128, 7, 0] {
        return Err("未対応のNEXT冒険者形式です。".into());
    }
    let embedded = image(d)?;
    // Standby characters store their portrait in WCH; party members embed it in WPT.
    let portrait = if embedded.is_empty() {
        header_portrait
    } else {
        embedded
    };
    let name = text(d, "冒険者名")?;
    number(d, "ID")?;
    let traits = take(d, 2, "特性")?;
    let level = u8::try_from(number(d, "レベル")?).map_err(|_| "レベルが不正です。")?;
    let desc = text(d, "解説")?.replace("\r\n", "\n");
    number(d, "生命力")?;
    let maximum = number(d, "最大生命力")?;
    number(d, "麻痺")?;
    number(d, "中毒")?;
    let innate = InnateTraits {
        flags: traits[0],
        weaknesses: traits[1],
        avoidance: signed_number(d, "回避")?,
        resistance: signed_number(d, "抵抗")?,
        defense: signed_number(d, "防御")?,
    };
    let mut a = MemberAptitudes {
        growth: Default::default(),
        physical: [0; 6],
        mental: [0; 5],
        life: None,
        innate,
    };
    for v in &mut a.physical {
        *v = i32::try_from(number(d, "身体能力")?).map_err(|_| "身体能力が不正です。")?
    }
    for v in &mut a.mental {
        *v = signed_number(d, "精神傾向")?
    }
    if maximum > 0 {
        a.import_life(level, maximum, None)
    }
    take(d, 1, "精神状態")?;
    for _ in 0..13 {
        number(d, "状態")?;
    }
    let mut items = vec![];
    let mut skills = vec![];
    let mut next_attachments = vec![];
    for kind in [3, 5, 6] {
        for _ in 0..number(d, "所有カード数")? {
            match card(d, kind, level, root, None, true)? {
                BackpackCard::NextItem(i) => items.push(EquippedItem::Next(i)),
                BackpackCard::NextSkill(s) => skills.push(s),
                BackpackCard::NextBeast(b) => {
                    next_attachments.push(std::rc::Rc::from(b.next_wid.as_ref()))
                }
                _ => unreachable!(),
            }
        }
    }
    for _ in 0..number(d, "個人用バックパックの枚数")? {
        let kind = take(d, 1, "個人用バックパックのカード種別")?[0];
        personal.push(
            card(d, kind, level, root, None, false)
                .map_err(|e| format!("{name}の個人用バックパックを読み込めません。{e}"))?,
        );
    }
    let mut coupons = BTreeMap::new();
    let mut original_coupons = vec![];
    for _ in 0..number(d, "称号数")? {
        let key = string(d)?;
        let value = read_i32(d, "点数")?;
        original_coupons.push((key.clone(), value));
        if !key.is_empty()
            && !key.starts_with(['：', '；'])
            && !SLOT_COUPONS.contains(&key.as_str())
        {
            coupons.insert(key, value);
        }
    }
    Ok(Member {
        name: Some(name),
        level,
        coupons,
        aptitudes: Some(a),
        skills,
        items,
        next_attachments,
        source_profile: Some(Arc::new(SourceProfile {
            portrait_layers: Vec::new(),
            description: desc.strip_prefix("TEXT\n").unwrap_or(&desc).into(),
            portraits: if portrait.is_empty() {
                vec![]
            } else {
                vec![portrait.to_vec()]
            },
            original_coupons,
        })),
        registration: None,
        binary_attachment_materials: Default::default(),
        classic_attachments: vec![],
        wsn_attachments: vec![],
        coupon_order: Vec::new(),
        classic_slot_coupons: Default::default(),
        auto_hold_pockets: Default::default(),
        level_card_memories: Vec::new(),
        first_slot_coupon: None,
    })
}

pub(super) fn party(
    mut d: &[u8],
    root: &Path,
    mut h: &[u8],
    personal: &mut Vec<BackpackCard>,
) -> Result<InnParty, String> {
    let n = count(&mut d)?;
    if !(71..=76).contains(&n) {
        return Err("NEXTのパーティ人数が不正です。".into());
    }
    let mut members = vec![];
    for _ in 70..n {
        members.push(member(&mut d, root, personal, &[])?)
    }
    if take(&mut d, 1, "消失者")? != [0] {
        return Err("消失者の記録は未対応です。".into());
    }
    let name = text(&mut d, "パーティ名")?;
    let mut bag = vec![];
    for _ in 0..count(&mut d)? {
        bag.push((string(&mut d)?, count(&mut d)?));
        take(&mut d, 1, "荷物袋")?;
    }
    let money = count(&mut d)?;
    if d != [0; 9] {
        return Err("冒険中または未対応のパーティ記録です。".into());
    }
    take(&mut h, 2, "見出し")?;
    string(&mut h)?;
    image(&mut h)?;
    let names = string(&mut h)?;
    if !names.lines().eq(members
        .iter()
        .map(|m| m.name.as_deref().unwrap_or_default()))
        || string(&mut h)? != name
        || count(&mut h)? != money
    {
        return Err("パーティ見出しと保存内容が一致しません。".into());
    }
    Ok(InnParty {
        name,
        members,
        money,
        bag,
    })
}
