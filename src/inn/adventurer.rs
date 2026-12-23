use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::event::{Member, MemberAptitudes};
use serde_json::{json, Value};

/// Player-facing profile. Never return scenario flags, coupon scores or aptitudes.
pub(crate) fn details(member: &Member, status: Option<&crate::skill::MemberStatus>) -> Value {
    let mut details = json!({
        "name": member.name,
        "level": status.map_or(member.level, |status| status.level),
        "titles": member.coupons.keys().filter(|name| {
            !name.trim().is_empty() && !name.starts_with(['＿', '＠', '：', '_', '@', ':'])
        }).collect::<Vec<_>>(),
    });
    if let Some(ep) = member.coupons.get("＠ＥＰ") {
        details["ep"] = json!(ep);
    }
    if let Some(profile) = member
        .registration
        .as_ref()
        .and_then(|entry| entry.profile.as_ref())
    {
        details["sex"] = json!(profile.sex);
        details["age"] = json!(profile.age);
        details["aptitude"] = json!(profile.aptitude);
        if let Some(portrait) = &profile.portrait {
            details["portrait"] = json!(portrait);
        }
    } else {
        for (key, choices) in [("age", AGES.as_slice()), ("aptitude", APTITUDES.as_slice())] {
            if let Some(entry) = choices
                .iter()
                .find(|entry| member.coupons.contains_key(&format!("＿{}", entry.0)))
            {
                details[key] = json!(entry.0);
            }
        }
        // Original-engine special aptitudes cannot be selected in the normal
        // creation screen, but legitimately occur on recruited adventurers.
        if details.get("aptitude").is_none() {
            for name in ["凡庸型", "英明型", "無双型", "天才型", "英雄型", "神仙型"] {
                if member.coupons.contains_key(&format!("＿{name}")) {
                    details["aptitude"] = json!(name);
                    break;
                }
            }
        }
        for (coupon, label) in [("＿♂", "男性"), ("＿♀", "女性")] {
            if member.coupons.contains_key(coupon) {
                details["sex"] = json!(label);
                break;
            }
        }
    }
    if let Some(status) = status {
        details["conditions"] = json!(status.public_conditions());
    }
    if crate::numeric_display() {
        let numeric = super::super::event::member_numeric_view(member, status);
        if numeric.as_object().is_some_and(|fields| !fields.is_empty()) {
            details["numeric_details"] = numeric;
        }
    }
    details
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Registration {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    sex: String,
    age: String,
    aptitude: String,
    traits: Vec<String>,
    pub(super) portrait: Option<String>,
}

type Modifier = (&'static str, [i32; 6], [i32; 5]);

impl Profile {
    fn modifiers(&self) -> Result<Vec<&'static Modifier>, String> {
        if self
            .portrait
            .as_ref()
            .is_some_and(|portrait| portrait.trim().is_empty())
        {
            return Err("portrait must be a nonempty string or null".into());
        }
        let mut modifiers = vec![
            modifier(&SEXES, &self.sex, "sex")?,
            modifier(&AGES, &self.age, "age")?,
            modifier(&APTITUDES, &self.aptitude, "aptitude")?,
        ];
        let mut used_pairs = BTreeSet::new();
        for chosen in &self.traits {
            let (index, entry) = TRAITS
                .iter()
                .enumerate()
                .find(|(_, entry)| entry.0 == chosen)
                .ok_or_else(|| format!("unknown adventurer trait: {chosen}"))?;
            if !used_pairs.insert(index / 2) {
                return Err(format!("at most one adventurer trait per pair: {chosen}"));
            }
            modifiers.push(entry);
        }
        Ok(modifiers)
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        self.modifiers().map(|_| ())
    }
}

fn modifier(
    entries: &'static [Modifier],
    name: &str,
    field: &str,
) -> Result<&'static Modifier, String> {
    entries
        .iter()
        .find(|entry| entry.0 == name)
        .ok_or_else(|| format!("unknown adventurer {field}: {name}"))
}

pub(super) fn make_adventurer(name: String, id: u64, profile: Profile) -> Result<Member, String> {
    let mut physical = [6; 6];
    let mut mental = [0; 5];
    for (_, physical_delta, mental_delta) in profile.modifiers()? {
        for (stat, delta) in physical.iter_mut().zip(physical_delta) {
            *stat += delta;
        }
        for (stat, delta) in mental.iter_mut().zip(mental_delta) {
            *stat += delta;
        }
    }
    let (level, age_coupon) = match profile.age.as_str() {
        "大人" => (2, Some(("熟練", 2))),
        "老人" => (2, Some(("老獪", 4))),
        _ => (1, None),
    };
    let sex_coupon = if profile.sex == "男性" {
        "＿♂"
    } else {
        "＿♀"
    };
    let mut ordered = vec![
        (sex_coupon.to_owned(), 0),
        (format!("＿{}", profile.age), 0),
        (format!("＿{}", profile.aptitude), 0),
        ("＠レベル上限".to_owned(), 10),
        ("＠レベル原点".to_owned(), i32::from(level)),
        ("＠ＥＰ".to_owned(), 0),
    ];
    ordered.extend(
        profile
            .traits
            .iter()
            .map(|trait_name| (format!("＿{trait_name}"), 0)),
    );
    if let Some((name, value)) = age_coupon {
        ordered.push((name.to_owned(), value));
    }
    let coupon_order = ordered.iter().map(|(name, _)| name.clone()).collect();
    let coupons = ordered.into_iter().collect();
    Ok(Member {
        name: Some(name),
        level,
        coupons,
        source_profile: None,
        coupon_order,
        classic_slot_coupons: Default::default(),
        aptitudes: Some(MemberAptitudes {
            life: None,
            innate: Default::default(),
            physical: physical.map(|value| value.clamp(1, 12)),
            mental: mental.map(|value| value.clamp(-8, 8) / 2),
        }),
        registration: Some(Registration {
            id,
            profile: Some(profile),
        }),
        binary_attachment_materials: Default::default(),
        classic_attachments: Vec::new(),
        wsn_attachments: Vec::new(),
        next_attachments: Vec::new(),
        skills: Vec::new(),
        items: Vec::new(),
    })
}

// Default SkinBase modifiers from CardWirthPy-Reboot at 9bb61f1.
// Mental deltas are in half-points. Adjacent traits form a pair.
const SEXES: [Modifier; 2] = [
    ("男性", [0, 0, 0, 1, 0, 0], [1, 0, 0, 0, 0]),
    ("女性", [1, 0, 0, 0, 0, 0], [0, 0, 0, 1, 0]),
];

const AGES: [Modifier; 4] = [
    ("子供", [1, 1, 0, -1, -1, 0], [0, 1, 0, -1, 0]),
    ("若者", [0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0]),
    ("大人", [0, 0, 0, 0, -1, 0], [-1, 0, 0, 1, 0]),
    ("老人", [-1, -1, 1, -1, -1, 1], [-1, 0, -1, 1, 1]),
];

const APTITUDES: [Modifier; 6] = [
    ("標準型", [0, 0, 0, 0, 0, 1], [-1, 0, 0, 1, 0]),
    ("万能型", [1, 1, 0, 0, 0, -1], [0, 1, 0, 0, 0]),
    ("勇将型", [-1, 0, -1, 2, 0, 0], [0, 0, 2, 0, 0]),
    ("豪傑型", [-2, -1, -2, 3, 1, -1], [1, 0, 1, -1, 0]),
    ("知将型", [0, 0, 2, -1, -1, 0], [0, 0, 0, 1, 0]),
    ("策士型", [0, -1, 3, -2, -2, 0], [0, 0, 0, 1, 1]),
];

const TRAITS: [Modifier; 48] = [
    ("秀麗", [0, 0, 0, 0, -1, 0], [0, 1, 0, 0, 0]),
    ("醜悪", [0, 0, 0, 0, 1, 0], [0, -1, 0, 0, 0]),
    ("高貴の出", [0, 0, 0, 0, 0, 0], [-1, 0, 1, 0, 0]),
    ("下賎の出", [0, 0, 0, 0, 0, 0], [0, 0, 0, -1, 1]),
    ("都会育ち", [0, 0, 1, 0, -1, 0], [0, 1, 0, 0, 1]),
    ("田舎育ち", [0, -1, 0, 0, 1, 0], [0, 0, 0, 0, -1]),
    ("裕福", [0, 0, 0, 0, 0, -1], [-1, 0, 0, 0, -1]),
    ("貧乏", [0, 0, 0, 0, 0, 1], [1, 0, -1, 0, 0]),
    ("厚き信仰", [0, 0, -1, 0, 0, 1], [0, 0, 1, 0, -1]),
    ("不心得者", [0, 0, 0, 0, 0, 0], [0, 0, 0, 1, 1]),
    ("誠実", [0, 0, 0, 0, 0, 0], [0, 0, 1, 0, -1]),
    ("不実", [0, 0, 0, 0, 0, 0], [0, 0, -1, 0, 1]),
    ("冷静沈着", [0, -1, 1, 0, 0, 0], [0, 0, 0, 1, 1]),
    ("猪突猛進", [0, 1, 0, 0, 0, -1], [0, 0, 0, -1, 0]),
    ("貪欲", [0, 0, 0, 0, 1, -1], [1, 0, -1, -1, 0]),
    ("無欲", [0, 0, 0, 0, 0, 0], [-1, 0, 0, 0, 0]),
    ("献身的", [0, 0, 0, 0, -1, 1], [-1, 0, 0, 0, 0]),
    ("利己的", [-1, 1, 0, 0, 0, 0], [1, -1, 0, 0, 1]),
    ("秩序派", [0, 0, 0, 0, 0, 0], [1, 0, 0, 0, -1]),
    ("混沌派", [0, 0, 0, 1, 0, -1], [1, 0, 0, 0, 1]),
    ("進取派", [0, 1, 0, 0, -1, 0], [0, 0, 1, -1, 0]),
    ("保守派", [0, 0, 0, -1, 0, 1], [-1, 0, 0, 1, 0]),
    ("神経質", [0, 1, 0, -1, 0, 0], [0, -1, 0, 1, 0]),
    ("鈍感", [0, 0, -1, 0, 1, 0], [0, 0, 0, 0, 0]),
    ("好奇心旺盛", [1, 0, 0, 0, -1, 0], [0, 0, 0, 0, 0]),
    ("無頓着", [0, -1, 0, 0, 0, 1], [0, -1, 0, 0, 0]),
    ("過激", [0, 0, 0, 1, -1, 0], [1, 0, 0, -1, 0]),
    ("穏健", [0, 0, 0, 0, 0, 0], [-1, 0, 0, 1, 0]),
    ("楽観的", [1, -1, 0, 0, 0, 0], [0, 0, 1, -1, 0]),
    ("悲観的", [0, 0, 1, 0, 0, -1], [0, 0, -1, 1, 0]),
    ("勤勉", [-1, 0, 0, 0, 1, 0], [0, 0, 0, 0, 0]),
    ("遊び人", [1, 0, -1, 0, 0, 0], [0, 1, 0, 0, 1]),
    ("陽気", [0, 0, 0, 0, 0, 0], [0, 1, 0, 0, 0]),
    ("内気", [0, 0, 0, 0, 0, 0], [0, 0, -1, 0, 0]),
    ("派手", [0, 1, -1, 0, 0, 0], [0, 1, 0, -1, 0]),
    ("地味", [0, 0, 0, -1, 1, 0], [0, 0, -1, 0, 0]),
    ("高慢", [-1, 0, 0, 0, 0, 1], [1, -1, 0, 0, 0]),
    ("謙虚", [-1, 0, 1, 0, 0, 0], [0, 0, 0, 1, 0]),
    ("上品", [0, 0, 1, -1, 0, 0], [-1, 1, 0, 0, 0]),
    ("粗野", [0, 0, -1, 1, 0, 0], [1, -1, 0, 0, 0]),
    ("武骨", [-1, 0, 0, 1, 0, 0], [0, -1, 1, 0, 0]),
    ("繊細", [1, 0, 0, -1, 0, 0], [0, 0, -1, 1, 0]),
    ("硬派", [0, -1, 0, 1, 0, 0], [0, 0, 1, 0, -1]),
    ("軟派", [1, 0, 0, 0, 0, -1], [0, 1, -1, 0, 0]),
    ("お人好し", [0, 0, 0, 0, 0, 0], [0, 1, 0, 0, -1]),
    ("ひねくれ者", [0, 0, 0, 0, 0, 0], [0, -1, 0, 0, 0]),
    ("名誉こそ命", [0, 0, 0, 0, 0, 0], [0, 0, 1, -1, -1]),
    ("愛に生きる", [0, 0, 0, 0, 0, 0], [-1, 0, 0, 0, 0]),
];
