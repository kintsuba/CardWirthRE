use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::event::{Member, MemberAptitudes};
use serde_json::{json, Value};

/// Player-facing profile. Debug-only titles are separate from the normal list.
pub(crate) fn details(member: &Member, status: Option<&crate::skill::MemberStatus>) -> Value {
    let mut details = json!({
        "name": member.name,
        "level": status.map_or(member.level, |status| status.level),
        "titles": member.coupons.keys().filter(|name| {
            !name.trim().is_empty() && !name.starts_with(['＿', '＠', '：', '；', '_', '@', ':', ';'])
        }).collect::<Vec<_>>(),
    });
    if crate::numeric_debug() {
        details["debug_details"] = json!({"titles": member.ordered_coupon_names().into_iter()
            .filter(|name| !name.trim().is_empty() && !name.starts_with(['＠', '@']))
            .collect::<Vec<_>>()});
    }
    if let Some(source) = &member.source_profile {
        details["description"] = json!(source.description);
    } else if let Some(profile) = member.registration.as_ref().and_then(|r| r.profile.as_ref()) {
        // Older RE registrations have no stored text. An explicit empty profile stays empty.
        details["description"] = json!(profile.initial_description());
    }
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
        if let Some(race) = &profile.race { details["race"] = json!(race); }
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

// The editor cannot change registration attributes independently of profile or
// statistics (Reboot cw/debug/edit.py CouponEditDialog.syscoupons).
pub(super) fn protected_profile_coupon(member: &Member, name: &str) -> bool {
    let Some(label) = name.strip_prefix(['＿', '_']) else { return false; };
    if matches!(label, "♂" | "♀" | "死亡" | "消滅予約" | "凡庸型" | "英明型" | "無双型" | "天才型" | "英雄型" | "神仙型") ||
        SEXES.iter().chain(&AGES).chain(&APTITUDES).chain(&TRAITS).any(|entry| entry.0 == label) {
        return true;
    }
    member.registration.as_ref().and_then(|r| r.profile.as_ref()).is_some_and(|profile|
        label == profile.sex || label == profile.age || label == profile.aptitude ||
        profile.traits.iter().any(|trait_name| label == trait_name))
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
    pub(super) age: String,
    aptitude: String,
    traits: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    race: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skin_id: Option<String>,
    pub(super) portrait: Option<String>,
}

type Modifier = (&'static str, [i32; 6], [i32; 5]);

impl Profile {
    fn initial_description(&self) -> String {
        // Classic/Py use full-width spaces, three columns and a blank line after the aptitude.
        let mut text = format!("{}{}", "　".repeat(8), self.aptitude);
        for (index, name) in self.traits.iter().enumerate() {
            if index == 0 {
                text.push_str("\n\n");
            } else if index % 3 == 0 {
                text.push('\n');
            } else {
                let width = self.traits[index - 1].chars().count();
                text.push_str(&"　".repeat(7usize.saturating_sub(width).max(1)));
            }
            text.push_str(name);
        }
        text
    }

    fn initial_source(&self) -> std::sync::Arc<crate::event::SourceProfile> {
        std::sync::Arc::new(crate::event::SourceProfile {
            description: self.initial_description(),
            ..Default::default()
        })
    }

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
        if self.skin_id.is_some() {
            if [&self.sex,&self.age,&self.aptitude].iter().any(|v|v.trim().is_empty()) ||
                self.traits.iter().collect::<BTreeSet<_>>().len()!=self.traits.len() ||
                self.portrait.as_ref().is_some_and(|p|p.trim().is_empty()) { return Err("invalid variant adventurer profile".into()); }
            return Ok(());
        }
        if self.race.is_some(){return Err("race requires a skin".into());}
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
    if profile.race.is_some() || profile.skin_id.is_some(){return Err("race or skin profile requires a variant definition".into());}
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
        source_profile: Some(profile.initial_source()),
        coupon_order,
        classic_slot_coupons: Default::default(),
        auto_hold_pockets: Default::default(),
        level_card_memories: Vec::new(),
        first_slot_coupon: None,
        aptitudes: Some(MemberAptitudes {
            growth: Default::default(),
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

pub(super) fn make_variant_adventurer(name:String,id:u64,mut profile:Profile,skin:&crate::skin::Definition,mut genealogy:super::genealogy::Genealogy)->Result<Member,String>{
    use crate::skin::Feature;
    use crate::event::InnateTraits;
    if profile.skin_id.is_some(){return Err("skin_id cannot be supplied in an adventurer profile".into());}
    let rules=&skin.registration;
    fn find<'a>(values:&'a [Feature], value:&str,field:&str)->Result<&'a Feature,String>{
        values.iter().find(|f| f.name==value).ok_or_else(||format!("unknown adventurer {field}: {value}"))
    }
    let sex_name=if rules.sexes.iter().any(|s|s.name==profile.sex){profile.sex.as_str()}else{match profile.sex.as_str(){"男性"=>"♂","女性"=>"♀",s=>s}};
    let sex=find(&rules.sexes,sex_name,"sex")?;
    let period=find(&rules.periods,&profile.age,"age")?;
    let nature=find(&rules.natures,&profile.aptitude,"aptitude")?;
    if nature.attributes.get("special").is_some_and(|v|v.eq_ignore_ascii_case("true")){return Err("special nature requires inherited genealogy".into());}
    let (nature, gene) = genealogy.resolve(nature,&rules.natures)?;
    profile.aptitude = nature.name.clone();
    let race=profile.race.as_ref().map(|name|rules.races.iter().find(|r|r.name==*name).ok_or("unknown race")).transpose()?;
    let mut physical=race.map_or([6.0;6],|r|r.physical.map(f64::from));
    let max=physical.map(|v|v+6.0);
    let mut mental=race.map_or([0.0;5],|r|r.mental);
    let mut selected=vec![sex,period,nature];
    let mut pairs=BTreeSet::new();
    for chosen in &profile.traits {
        let (index,feature)=rules.makings.iter().enumerate().find(|(_,f)|f.name==*chosen).ok_or("unknown trait")?;
        if !pairs.insert(index/2){return Err("at most one trait per pair".into());}
        selected.push(feature);
    }
    for f in selected{
        for (v,d) in physical.iter_mut().zip(f.physical){*v+=d;}
        for (v,d) in mental.iter_mut().zip(f.mental){*v+=d;}
    }
    let limit=nature.attributes.get("levelMax").map(|v|v.parse::<i32>()).transpose().map_err(|_|"invalid levelMax")?.unwrap_or(10);
    let mut ordered=genealogy.titles;
    fn put(ordered:&mut Vec<(String,i32)>,name:String,value:i32){
        if let Some(entry)=ordered.iter_mut().find(|(n,_)|*n==name){if name=="＠レベル上限"{entry.1=entry.1.max(value);}}else{ordered.push((name,value));}
    }
    put(&mut ordered,"＠レベル上限".into(),limit);
    put(&mut ordered,gene,0);
    put(&mut ordered,format!("＿{}",sex.name),0);
    put(&mut ordered,format!("＿{}",period.name),0);
    if let Some(r)=race{
        put(&mut ordered,format!("＠Ｒ{}",r.name),0);
        for (n,v) in &r.coupons {put(&mut ordered,n.clone(),*v);}
    }
    put(&mut ordered,format!("＿{}",nature.name),0);
    for t in &profile.traits {put(&mut ordered,format!("＿{t}"),0);}
    for (n,v) in &period.coupons {put(&mut ordered,n.clone(),*v);}
    let limit=ordered.iter().find(|(n,_)|n=="＠レベル上限").map(|(_,v)|*v).unwrap_or(limit);
    if !(1..=255).contains(&limit){return Err("unsupported level limit".into());}
    let total=ordered.iter().filter(|(n,_)|!n.starts_with('＠')).map(|(_,v)|i64::from(*v)).sum::<i64>();
    let coefficient=race.map_or(1.0,|r|r.level_coefficient);
    let mut level=1u8;
    for lv in 1..limit {if (f64::from(lv*(lv+1))*coefficient).trunc()<=total as f64{level=(lv+1) as u8;}else{break;}}
    put(&mut ordered,"＠レベル原点".into(),i32::from(level));
    put(&mut ordered,"＠ＥＰ".into(),0);
    let innate=race.map_or_else(InnateTraits::default,|r|InnateTraits{flags:r.flags,weaknesses:r.weaknesses,
        avoidance:r.enhance[0].clamp(-10,10),resistance:r.enhance[1].clamp(-10,10),defense:r.enhance[2].clamp(-10,10)});
    profile.skin_id=Some(skin.selection.id.clone());
    profile.validate()?;
    // Py calculates initial Life before wrap_ability clamps physical stats.
    // calc_maxlife truncates only the final positive floating-point result;
    // retain the resulting discrepancy as its imported life coefficient.
    let initial_life = ((physical[4].max(1.0) / 2.0 + 4.0)
        * (f64::from(level) + 1.0) + physical[5].max(1.0) / 2.0).trunc();
    if !initial_life.is_finite() || !(1.0..=f64::from(u32::MAX)).contains(&initial_life) {
        return Err("invalid initial skin life".into());
    }
    let mut base=[0;6];
    for (i,v) in physical.iter().enumerate(){base[i]=v.clamp(1.0,max[i]) as i32;}
    let mut stats=MemberAptitudes{physical:base,mental:mental.map(|v|v.clamp(-4.0,4.0) as i32),life:None,innate,growth:crate::event::GrowthCoefficients{level:coefficient,ep:race.map_or(10,|r|r.ep_coefficient)}};
    stats.import_life(level, initial_life as u32, None);
    let coupon_order=ordered.iter().map(|(n,_)|n.clone()).collect();
    Ok(Member { name:Some(name),level,coupons:ordered.into_iter().collect(),source_profile:Some(profile.initial_source()),coupon_order,
        classic_slot_coupons:Default::default(),auto_hold_pockets:Default::default(),level_card_memories:Vec::new(),first_slot_coupon:None,aptitudes:Some(stats),
        registration:Some(Registration{id,profile:Some(profile)}),binary_attachment_materials:Default::default(),
        classic_attachments:vec![],next_attachments:vec![],wsn_attachments:vec![],skills:vec![],items:vec![]})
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
