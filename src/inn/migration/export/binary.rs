//! Py-Reboot cw/binary/{base,effectmotion,item,skill,beast}.py.
//! Read the saved WID directly: the combat view normalizes uses, strips hold
//! flags and drops source fields that have to survive migration.
use super::{boolean, esc, Output};
use crate::event::{decode, read_field, read_i32, take};
use crate::scenario_runtime::{number, signed_number, text};
use std::fmt::Write as _;

const LABEL: &str = "カード";
const UNSUPPORTED: &str = "未対応のバイナリカードです。";

struct Reader<'a> {
    input: &'a [u8],
    next: bool,
    name: String,
    materials: Option<&'a crate::event::owned_materials::MaterialSet>,
}

fn choice(values: &'static [&'static str], index: u8) -> Result<&'static str, String> {
    values
        .get(index as usize)
        .copied()
        .ok_or_else(|| UNSUPPORTED.into())
}

fn wrap(s: &str) -> String {
    esc(&s
        .replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace('\n', "\\n"))
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        Ok(take(&mut self.input, 1, LABEL)?[0])
    }
    fn flag(&mut self) -> Result<bool, String> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(UNSUPPORTED.into()),
        }
    }
    fn fixed(&mut self) -> Result<i32, String> {
        read_i32(&mut self.input, LABEL)
    }
    fn signed(&mut self) -> Result<i32, String> {
        if self.next {
            signed_number(&mut self.input, LABEL)
        } else {
            self.fixed()
        }
    }
    fn count(&mut self) -> Result<u32, String> {
        if self.next {
            number(&mut self.input, LABEL)
        } else {
            u32::try_from(self.fixed()?).map_err(|_| UNSUPPORTED.into())
        }
    }
    fn string(&mut self) -> Result<String, String> {
        if self.next {
            text(&mut self.input, LABEL)
        } else {
            decode(read_field(&mut self.input, LABEL)?)
        }
    }
    fn bonus(&mut self, tag: &str) -> Result<String, String> {
        Ok(format!(
            r#"<{tag} avoid="{}" resist="{}" defense="{}"/>"#,
            self.signed()?,
            self.signed()?,
            self.signed()?
        ))
    }
    fn sound(&mut self, out: &mut Output) -> Result<String, String> {
        if self.next {
            match self.byte()? {
                0 => return Ok(String::new()),
                1 => (),
                2 => {
                    let len = self.count()? as usize;
                    if len == 0 {
                        return Ok(String::new());
                    }
                    let bytes = take(&mut self.input, len, LABEL)?;
                    let ext = if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
                        "wav"
                    } else if bytes.starts_with(b"OggS") {
                        "ogg"
                    } else {
                        return Err(UNSUPPORTED.into());
                    };
                    let key = format!("Material/S{:06}.{ext}", out.files.len());
                    out.put(key.clone(), bytes.to_vec())?;
                    return Ok(key);
                }
                _ => return Err(UNSUPPORTED.into()),
            }
        }
        // Py resolves skin sounds by basename. Never open paths supplied by a WID.
        let path = self.string()?;
        if let Some(materials) = self.materials {
            if let Some(bytes) = materials.get(&path) {
                let ext = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).ok_or(UNSUPPORTED)?;
                let key = format!("Material/S{:06}.{ext}", out.files.len());
                out.put(key.clone(), bytes.to_vec())?;
                return Ok(key);
            }
            if !matches!(path.as_str(), "" | "（なし）" | "（なし）.wav") &&
                crate::material::read_shared(&path, crate::material::MaterialKind::Sound, 8 * 1024 * 1024)?.is_none() {
                return Err(format!("カードの音声素材を復元できません: {path}"));
            }
        }
        match path.as_str() {
            "" | "（なし）" | "（なし）.wav" => Ok(String::new()),
            "." | ".." => Err(UNSUPPORTED.into()),
            _ if path.contains(['/', '\\', ':']) || path.chars().any(char::is_control) => {
                Err(UNSUPPORTED.into())
            }
            _ => Ok(esc(&path)),
        }
    }
    fn motions(&mut self, out: &mut Output, legacy: bool, depth: u8) -> Result<String, String> {
        let mut xml = String::new();
        for _ in 0..self.count()? {
            let group = self.byte()?;
            if !legacy {
                take(&mut self.input, 5, LABEL)?;
            }
            let element = choice(
                &["All", "Health", "Mind", "Miracle", "Magic", "Fire", "Ice"],
                self.byte()?,
            )?;
            if group == 8 {
                xml.push_str(&format!(
                    r#"<Motion type="SummonBeast" element="{element}"><Beasts>"#
                ));
                for _ in 0..u32::try_from(self.fixed()?).map_err(|_| UNSUPPORTED)? {
                    xml.push_str(&self.record(out, "BeastCard", None, depth + 1)?);
                }
                xml.push_str("</Beasts></Motion>");
                continue;
            }
            let names: &'static [&str] = match group {
                0 => &["Heal", "Damage", "Absorb"],
                1 => &["Paralyze", "DisParalyze", "Poison", "DisPoison"],
                2 => &["GetSkillPower", "LoseSkillPower"],
                3 => &["Sleep", "Confuse", "Overheat", "Brave", "Panic", "Normal"],
                4 => &[
                    "Bind",
                    "DisBind",
                    "Silence",
                    "DisSilence",
                    "FaceUp",
                    "FaceDown",
                    "AntiMagic",
                    "DisAntiMagic",
                ],
                5 => &[
                    "EnhanceAction",
                    "EnhanceAvoid",
                    "EnhanceResist",
                    "EnhanceDefense",
                ],
                6 => &["VanishTarget", "VanishCard", "VanishBeast"],
                7 => &[
                    "DealAttackCard",
                    "DealPowerfulAttackCard",
                    "DealCriticalAttackCard",
                    "DealFeintCard",
                    "DealDefenseCard",
                    "DealDistanceCard",
                    "DealConfuseCard",
                    "DealSkillCard",
                    "CancelAction",
                ],
                _ => return Err(UNSUPPORTED.into()),
            };
            let name = choice(names, self.byte()?)?;
            write!(xml, r#"<Motion type="{name}" element="{element}""#).unwrap();
            match group {
                0 | 1 => {
                    let mode = choice(&["LevelRatio", "Normal", "Max"], self.byte()?)?;
                    write!(xml, r#" damagetype="{mode}" value="{}""#, self.fixed()?).unwrap();
                }
                3..=5 => {
                    if group == 5 {
                        write!(xml, r#" value="{}""#, self.fixed()?).unwrap();
                    }
                    let duration = if legacy { 10 } else { self.fixed()? };
                    write!(xml, r#" duration="{duration}""#).unwrap();
                }
                _ => (),
            }
            xml.push_str("/>");
        }
        Ok(xml)
    }

    fn record(
        &mut self,
        out: &mut Output,
        tag: &str,
        remaining: Option<u32>,
        depth: u8,
    ) -> Result<String, String> {
        if depth > 16 {
            return Err(UNSUPPORTED.into());
        }
        let kind = match tag {
            "ItemCard" => 3,
            "SkillCard" => 5,
            "BeastCard" => 6,
            _ => return Err(UNSUPPORTED.into()),
        };
        if self.next && take(&mut self.input, 2, LABEL)? != [128, 7] {
            return Err(UNSUPPORTED.into());
        }
        let stored = self.byte()?;
        let len = usize::try_from(self.fixed()?).map_err(|_| UNSUPPORTED)?;
        if len > crate::scenario::MAX_IMAGE_BYTES {
            return Err(UNSUPPORTED.into());
        }
        let image = if len == 0 {
            String::new()
        } else {
            out.image(take(&mut self.input, len, LABEL)?)?
        };
        let raw_name = self.string()?;
        let name = esc(&raw_name);
        if depth == 0 {
            self.name = raw_name;
        }
        let raw = self.count()?;
        let (version, id) = if self.next {
            (7, raw)
        } else {
            match raw {
                0..=19999 => (0, raw),
                20000..=39999 => (2, raw - 20000),
                40000..=49999 => (4, raw - 40000),
                50000..=59999 => (5, raw - 50000),
                _ => return Err(UNSUPPORTED.into()),
            }
        };
        if stored != kind && !(version == 5 && stored == 0) {
            return Err(UNSUPPORTED.into());
        }
        let desc = self.string()?;
        let desc = wrap(desc.strip_prefix("TEXT\r\n").unwrap_or(&desc));
        let physical = choice(
            &["Dex", "Agl", "Int", "Str", "Vit", "Min"],
            u8::try_from(self.signed()?).map_err(|_| UNSUPPORTED)?,
        )?;
        let m = self.signed()?;
        let mental = match m {
            1..=5 => choice(
                &["Aggressive", "Cheerful", "Brave", "Cautious", "Trickish"],
                (m - 1) as u8,
            )?,
            -5..=-1 => choice(
                &[
                    "Unaggressive",
                    "Uncheerful",
                    "Unbrave",
                    "Uncautious",
                    "Untrickish",
                ],
                (-m - 1) as u8,
            )?,
            _ => return Err(UNSUPPORTED.into()),
        };
        let spell = boolean(self.flag()?);
        let all = boolean(self.flag()?);
        let target = choice(&["None", "User", "Party", "Enemy", "Both"], self.byte()?)?;
        let effect = choice(
            &["Physic", "Magic", "MagicalPhysic", "PhysicalMagic", "None"],
            self.byte()?,
        )?;
        let resist = choice(&["Avoid", "Resist", "Unfail"], self.byte()?)?;
        let rate = self.signed()?;
        let visual = choice(&["None", "Reverse", "Horizontal", "Vertical"], self.byte()?)?;
        let motions = self.motions(out, version < 4, depth)?;
        let enhance = self.bonus("Enhance")?;
        let sound = self.sound(out)?;
        let sound2 = self.sound(out)?;
        let mut codes = Vec::new();
        for _ in 0..if self.next { self.count()? } else { 5 } {
            let code = self.string()?;
            if !code.is_empty() {
                codes.push(code);
            }
        }
        let codes = wrap(&codes.join("\n"));
        let rarity = if version >= 2 { self.byte()? } else { 0 };
        if self.next && self.byte()? > 1 {
            return Err(UNSUPPORTED.into());
        }
        let premium = choice(
            &["Normal", "Rare", "Premium"],
            if !self.next && rarity >= 3 {
                rarity - 3
            } else {
                rarity
            },
        )?;
        let (scenario, author, hold) = if version >= 4 {
            let s = esc(&self.string()?);
            let a = esc(&self.string()?);
            if self.count()? != 0 {
                return Err(UNSUPPORTED.into());
            }
            (s, a, boolean(self.flag()?))
        } else {
            (String::new(), String::new(), "False")
        };
        if version == 5 {
            self.fixed()?;
        }
        let tail = match kind {
            3 => {
                let original = self.count()?;
                let uses = remaining.unwrap_or(original);
                let max = self.count()?;
                let price = self.count()?;
                let owner = self.bonus("EnhanceOwner")?;
                format!(r#"<UseLimit max="{max}">{uses}</UseLimit><Price>{price}</Price>{owner}"#)
            }
            5 => {
                let level = self.signed()?;
                let uses = self.count()?;
                if self.next {
                    self.flag()?;
                }
                format!("<Level>{level}</Level><UseLimit>{uses}</UseLimit>")
            }
            _ => {
                let uses = self.count()?;
                let attached = if version == 5 {
                    !self.flag()?
                } else {
                    if self.next {
                        self.flag()?;
                    }
                    depth == 0 && uses == 0
                };
                format!(
                    "<UseLimit>{uses}</UseLimit><Attachment>{}</Attachment>",
                    boolean(attached)
                )
            }
        };
        Ok(format!(
            r#"<{tag}><Property><Id>{id}</Id><Name>{name}</Name><ImagePath>{image}</ImagePath><Description>{desc}</Description>
<Scenario>{scenario}</Scenario><Author>{author}</Author><Ability physical="{physical}" mental="{mental}"/>
<Target allrange="{all}">{target}</Target><EffectType spell="{spell}">{effect}</EffectType><ResistType>{resist}</ResistType>
<SuccessRate>{rate}</SuccessRate><VisualEffect>{visual}</VisualEffect>{enhance}<SoundPath>{sound}</SoundPath><SoundPath2>{sound2}</SoundPath2>
<KeyCodes>{codes}</KeyCodes><Premium>{premium}</Premium>{tail}<Hold>{hold}</Hold></Property>
<Motions>{motions}</Motions><Events/></{tag}>"#
        ))
    }
}

pub(super) fn convert(
    out: &mut Output,
    input: &[u8],
    tag: &str,
    remaining: Option<u32>,
    materials: Option<&crate::event::owned_materials::MaterialSet>,
) -> Result<String, String> {
    let mut reader = Reader {
        input,
        next: input.starts_with(&[128, 7]),
        name: String::new(),
        materials,
    };
    match reader.record(out, tag, remaining, 0) {
        Ok(xml) if reader.input.is_empty() => Ok(xml),
        _ if !reader.name.is_empty() => {
            Err(format!("unsupported binary inn card: {}", reader.name))
        }
        _ => Err(UNSUPPORTED.into()),
    }
}
