//! Py's ten-bit genealogy is stored in ordinary @G coupons. Parent identities
//! are scoped to the revisioned inn, never looked up by a nonunique name.
use super::InnState;
use crate::skin::{Definition, Feature};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ParentRef {
    Adventurer { id: u64 },
    Album { index: usize },
}

#[derive(Clone)]
struct Parent {
    reference: ParentRef,
    name: String,
    level: u8,
    ep: i32,
    cost: i32,
    father: bool,
    mother: bool,
    gene: Option<(String, [bool; 10], i32)>,
}

fn enabled(feature: &Feature, key: &str, default: bool) -> bool {
    feature
        .attributes
        .get(key)
        .map_or(default, |value| value.eq_ignore_ascii_case("true"))
}

fn bits(name: &str) -> Option<[bool; 10]> {
    let value = name.strip_prefix("＠Ｇ")?;
    if value.len() != 10 || !value.bytes().all(|b| matches!(b, b'0' | b'1')) {
        return None;
    }
    let mut genes = [false; 10];
    for (slot, value) in genes.iter_mut().zip(value.bytes()) {
        *slot = value == b'1';
    }
    Some(genes)
}

fn parent(
    reference: ParentRef,
    name: &str,
    level: u8,
    coupons: &BTreeMap<String, i32>,
    skin: &Definition,
) -> Option<Parent> {
    let sex = skin
        .registration
        .sexes
        .iter()
        .find(|f| coupons.contains_key(&format!("＿{}", f.name)))?;
    let period = skin
        .registration
        .periods
        .iter()
        .find(|f| coupons.contains_key(&format!("＿{}", f.name)))?;
    let amount = period
        .attributes
        .get("spendEP")
        .map_or(Some(10), |v| v.parse::<i32>().ok())?;
    if amount <= 0 {
        return None;
    }
    let cost = if matches!(reference, ParentRef::Album { .. }) {
        amount / 2
    } else {
        amount
    };
    let ep = *coupons.get("＠ＥＰ").unwrap_or(&0);
    if ep < cost {
        return None;
    }
    let father = enabled(sex, "father", true);
    let mother = enabled(sex, "mother", true);
    if !father && !mother {
        return None;
    }
    let gene = coupons
        .iter()
        .find_map(|(name, count)| bits(name).map(|b| (name.clone(), b, *count)));
    Some(Parent {
        reference,
        name: name.to_owned(),
        level,
        ep,
        cost,
        father,
        mother,
        gene,
    })
}

fn parents(state: &InnState, skin: &Definition) -> Vec<Parent> {
    let waiting = state.adventurers.iter().filter_map(|member| {
        let id = member.registration.as_ref()?.id;
        parent(
            ParentRef::Adventurer { id },
            member.name.as_deref()?,
            member.level,
            &member.coupons,
            skin,
        )
    });
    let album = state
        .album
        .iter()
        .enumerate()
        .filter_map(|(index, member)| {
            parent(
                ParentRef::Album { index },
                &member.name,
                member.level,
                &member.coupons,
                skin,
            )
        });
    waiting.chain(album).collect()
}

pub(super) fn candidates(state: &InnState, skin: &Definition) -> Value {
    let values = parents(state, skin);
    let view = |p: &Parent| json!({"reference":p.reference,"name":p.name,"level":p.level,"ep":p.ep,"cost":p.cost});
    json!({"fathers":values.iter().filter(|p|p.father).map(view).collect::<Vec<_>>(),"mothers":values.iter().filter(|p|p.mother).map(view).collect::<Vec<_>>()})
}

fn random_bit() -> [bool; 10] {
    let mut result = [false; 10];
    result[crate::scenario_runtime::random_below(10) as usize] = true;
    result
}

fn use_parent(state: &mut InnState, p: &Parent) -> Result<([bool; 10], i32), String> {
    let (gene, count) = if let Some((_, gene, count)) = &p.gene {
        (
            *gene,
            if p.cost > 0 {
                count.checked_add(1).ok_or("gene count overflow")?
            } else {
                *count
            },
        )
    } else {
        (random_bit(), 0)
    };
    if p.cost == 0 {
        return Ok((gene, count));
    }
    let coupons = match p.reference {
        ParentRef::Adventurer { id } => {
            &mut state
                .adventurers
                .iter_mut()
                .find(|m| m.registration.as_ref().is_some_and(|r| r.id == id))
                .ok_or("parent is not waiting at the inn")?
                .coupons
        }
        ParentRef::Album { index } => {
            &mut state
                .album
                .get_mut(index)
                .ok_or("parent is not in the album")?
                .coupons
        }
    };
    // Reboot modifies the existing gene and EP coupons in place.
    if let Some(ep) = coupons.get_mut("＠ＥＰ") {
        *ep = p.ep - p.cost;
    }
    if let Some((name, _, _)) = &p.gene {
        coupons.insert(name.clone(), count);
    }
    Ok((gene, count))
}

pub(super) struct Genealogy {
    pub(super) titles: Vec<(String, i32)>,
    genes: [bool; 10],
    inherited: bool,
}

pub(super) fn prepare(
    state: &mut InnState,
    skin: &Definition,
    father: Option<ParentRef>,
    mother: Option<ParentRef>,
) -> Result<Genealogy, String> {
    let available = parents(state, skin);
    let get = |reference: Option<ParentRef>, male: bool| -> Result<Option<Parent>, String> {
        reference
            .map(|r| {
                available
                    .iter()
                    .find(|p| p.reference == r && if male { p.father } else { p.mother })
                    .cloned()
                    .ok_or_else(|| "parent is not eligible or lacks EP".to_owned())
            })
            .transpose()
    };
    let father = get(father, true)?;
    let mother = get(mother, false)?;
    let inherited = father.is_some() || mother.is_some();
    let mut titles = Vec::new();
    let title = |key: &str, default: &str, name: &str| -> Result<String, String> {
        let template = skin
            .messages
            .get(key)
            .map(String::as_str)
            .unwrap_or(default);
        let (left, right) = template
            .split_once("%s")
            .ok_or("invalid parent coupon template")?;
        if right.contains("%s") {
            return Err("invalid parent coupon template".into());
        }
        Ok(format!(
            "{}{}{}",
            left.replace("%%", "%"),
            name,
            right.replace("%%", "%")
        ))
    };
    let first = if let Some(f) = &father {
        titles.push((title("father_coupon", "父：%s", &f.name)?, 0));
        Some(use_parent(state, f)?)
    } else {
        None
    };
    let second = if let Some(m) = &mother {
        titles.push((title("mother_coupon", "母：%s", &m.name)?, 0));
        if father.as_ref().is_some_and(|f| f.reference == m.reference) {
            first
        } else {
            Some(use_parent(state, m)?)
        }
    } else {
        None
    };
    let mut fgene = first.map_or_else(random_bit, |(mut gene, count)| {
        gene.rotate_left((count.rem_euclid(10) - 1).rem_euclid(10) as usize);
        gene
    });
    let mgene = second.map_or_else(random_bit, |(mut gene, count)| {
        gene.rotate_right((count.rem_euclid(10) - 1).rem_euclid(10) as usize);
        gene
    });
    for (a, b) in fgene.iter_mut().zip(mgene) {
        *a ^= b;
    }
    Ok(Genealogy {
        titles,
        genes: fgene,
        inherited,
    })
}

impl Genealogy {
    pub(super) fn resolve<'a>(
        &mut self,
        nature: &'a Feature,
        naturals: &'a [Feature],
    ) -> Result<(&'a Feature, String), String> {
        let mut selected = nature;
        let mut zero = false;
        if self.inherited {
            let count = self.genes.iter().filter(|&&v| v).count();
            let mut special = Vec::new();
            for f in naturals.iter().filter(|f| enabled(f, "special", false)) {
                let needed = f
                    .attributes
                    .get("geneCount")
                    .map_or(Ok(0), |v| v.parse::<usize>())
                    .map_err(|_| "invalid geneCount")?;
                special.push((needed, f));
            }
            special.sort_by_key(|(needed, _)| *needed);
            for (needed, f) in special.into_iter().rev() {
                if needed == 0 && count == 0 {
                    selected = f;
                    zero = true;
                    break;
                }
                if needed > 0
                    && count >= needed
                    && (f.base_natures.is_empty() || f.base_natures.contains(&nature.name))
                {
                    selected = f;
                    for b in &mut self.genes {
                        *b = !*b;
                    }
                    break;
                }
            }
        }
        let mut pattern = |f: &Feature| -> Result<(), String> {
            let pattern = f
                .attributes
                .get("genePattern")
                .map(String::as_str)
                .unwrap_or("0000000000");
            if pattern.len() > 10 || !pattern.bytes().all(|b| matches!(b, b'0' | b'1')) {
                return Err("invalid genePattern".into());
            }
            for (bit, p) in self.genes.iter_mut().zip(pattern.bytes()) {
                *bit |= p == b'1';
            }
            Ok(())
        };
        pattern(selected)?;
        if zero {
            pattern(nature)?;
        }
        Ok((
            selected,
            format!(
                "＠Ｇ{}",
                self.genes
                    .iter()
                    .map(|&b| if b { '1' } else { '0' })
                    .collect::<String>()
            ),
        ))
    }
}
