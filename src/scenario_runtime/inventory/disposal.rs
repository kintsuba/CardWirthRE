use super::*;
use crate::event::MAX_PARTY_MONEY;
use serde_json::{Value, json};

const UNKNOWN: &str = "unknown_metadata";
const PREMIUM: &str = "premium";
const LEARNED: &str = "learned";
const STARRED: &str = "starred";
const TEMPORARY: &str = "temporary_beast";
const PRICE: &str = "unknown_price";
const BALANCE: &str = "money_limit";
const SUSPENDED: &str = "suspended";
const NO_PARTY: &str = "no_party";

#[derive(Clone, Copy)]
struct Context {
    has_party: bool,
    suspended: bool,
    money: u32,
    shared_money: u32,
}
impl Context {
    fn account(self) -> &'static str {
        if self.has_party {
            "money"
        } else {
            "shared_money"
        }
    }
    fn balance(self) -> u32 {
        if self.has_party {
            self.money
        } else {
            self.shared_money
        }
    }
}

#[derive(Default)]
struct CardInfo {
    rarity: Option<u8>,
    starred: bool,
    old_price: bool,
    learned: bool,
    temporary: bool,
    price: Option<u64>,
    usage: Option<(u32, u32)>,
}

// Protection and price are read from the saved definition, never the source
// scenario or a UI hint. WSN preserves the authored XML, including Py's
// optional versionHint and Star elements. The original binary formats have
// no reliable saved scenario compatibility hint; use Py's default there.
#[derive(Default)]
struct XmlInfo {
    starred: bool,
    old_price: bool,
    price_known: bool,
}
fn xml_info(wsn: Option<&event::WsnItem>) -> Result<XmlInfo, ()> {
    let Some(wsn) = wsn else {
        return Ok(XmlInfo {
            price_known: true,
            ..Default::default()
        });
    };
    let doc = roxmltree::Document::parse(&wsn.xml).map_err(|_| ())?;
    let props = doc
        .root_element()
        .children()
        .find(|node| node.has_tag_name("Property"))
        .ok_or(())?;
    let star = props
        .children()
        .find(|node| node.has_tag_name("Star"))
        .map(|node| node.text().ok_or(())?.trim().parse::<i32>().map_err(|_| ()))
        .transpose()?
        .unwrap_or(0);
    let old_price = props
        .attribute("versionHint")
        .and_then(|s| s.parse::<f64>().ok())
        .is_some_and(|v| v <= 1.30);
    Ok(XmlInfo {
        starred: star != 0,
        old_price,
        price_known: props
            .children()
            .any(|n| n.has_tag_name("Price") && n.text().is_some()),
    })
}
fn item_info(
    def: Result<ItemUse, String>,
    remaining: Option<u32>,
    wsn: Option<&event::WsnItem>,
) -> Result<CardInfo, ()> {
    let def = def.map_err(|_| ())?;
    let xml = xml_info(wsn)?;
    let uses = def.remaining(remaining).unwrap_or(0);
    Ok(CardInfo {
        rarity: def.rarity,
        starred: xml.starred,
        old_price: xml.old_price,
        price: xml
            .price_known
            .then(|| u64::try_from(def.price).ok())
            .flatten(),
        usage: (def.max_uses > 0).then_some((uses, def.max_uses)),
        ..Default::default()
    })
}
fn skill_info(skill: &BackpackSkill) -> Result<CardInfo, ()> {
    let def = read_owned_skill(skill).map_err(|_| ())?;
    let xml = xml_info(skill.wsn.as_ref())?;
    Ok(CardInfo {
        rarity: def.rarity,
        starred: xml.starred,
        old_price: xml.old_price,
        learned: !def.backpack_compatible || (skill.learned && def.rarity == Some(2)),
        // Py assigns the fixed skill price, independent of remaining uses.
        price: u64::try_from(400 + i64::from(def.level) * 200).ok(),
        ..Default::default()
    })
}
fn beast_info(
    card: Result<CombatCard, String>,
    wsn: Option<&event::WsnItem>,
) -> Result<CardInfo, ()> {
    let def = card.map_err(|_| ())?;
    let xml = xml_info(wsn)?;
    Ok(CardInfo {
        rarity: def.rarity,
        starred: xml.starred,
        old_price: xml.old_price,
        temporary: !def.attached,
        price: Some(1000),
        ..Default::default()
    })
}
fn stock_info(card: &BackpackCard) -> Result<CardInfo, ()> {
    match card {
        BackpackCard::ClassicItem(item) => item_info(
            ItemUse::read_stored(item),
            item.remaining_uses,
            item.wsn.as_ref(),
        ),
        BackpackCard::NextItem(item) => {
            item_info(ItemUse::read(&item.next_wid), item.remaining_uses, None)
        }
        BackpackCard::NextSkill(skill) => skill_info(skill),
        BackpackCard::ClassicBeast(beast) if beast.wsn.is_some() => {
            beast_info(wsn_content::read_owned_beast(beast, 1), beast.wsn.as_ref())
        }
        BackpackCard::ClassicBeast(beast) => {
            beast_info(read_classic_beast(&beast.classic_wid), None)
        }
        BackpackCard::NextBeast(beast) => beast_info(
            read_beast_record(&mut beast.next_wid.as_ref(), 0).map(|(_, c)| c),
            None,
        ),
    }
}
fn pocket_info(member: &Member, kind: &str, index: usize) -> Result<CardInfo, ()> {
    match kind {
        "skill" => skill_info(member.skills.get(index).ok_or(())?),
        "item" => {
            let item = member.items.get(index).ok_or(())?;
            let wsn = if let EquippedItem::Classic(i) = item {
                i.wsn.as_ref()
            } else {
                None
            };
            item_info(ItemUse::for_equipped(item), item.remaining_uses(), wsn)
        }
        "beast" => {
            if let Some(data) = member.classic_attachments.get(index) {
                beast_info(
                    classic_binary::read_classic_attachment(data, member.level),
                    None,
                )
            } else {
                let index = index - member.classic_attachments.len();
                if let Some(data) = member.next_attachments.get(index) {
                    beast_info(
                        read_beast_record(&mut data.as_ref(), 0).map(|(_, c)| c),
                        None,
                    )
                } else {
                    let beast = member
                        .wsn_attachments
                        .get(index - member.next_attachments.len())
                        .ok_or(())?;
                    beast_info(
                        wsn_content::read_owned_beast(beast, member.level),
                        beast.wsn.as_ref(),
                    )
                }
            }
        }
        _ => Err(()),
    }
}
fn price(info: &CardInfo) -> Option<u64> {
    let base = info.price?;
    let price = if info.old_price || info.rarity == Some(0) {
        base / 2
    } else {
        base.checked_mul(3)? / 4
    };
    match info.usage {
        Some((uses, max)) if uses <= max => {
            Some(price.checked_mul(u64::from(uses))? / u64::from(max))
        }
        Some(_) => None,
        None => Some(price),
    }
}
fn denied(reason: &str) -> Value {
    json!({"allowed":false,"reason":reason})
}
fn decision(info: Result<CardInfo, ()>, ctx: Context, source: &str) -> Value {
    let protection = if ctx.suspended {
        Some(SUSPENDED)
    } else if !ctx.has_party && source != "storage" {
        Some(NO_PARTY)
    } else {
        match &info {
            Err(()) => Some(UNKNOWN),
            Ok(info) if !matches!(info.rarity, Some(0..=2)) => Some(UNKNOWN),
            Ok(info) if info.rarity == Some(2) => Some(PREMIUM),
            Ok(info) if info.starred => Some(STARRED),
            Ok(info) if info.learned => Some(LEARNED),
            _ => None,
        }
    };
    if let Some(reason) = protection {
        let mut value = json!({"sell":denied(reason),"discard":denied(reason)});
        // Utility mode can waive only the premium rarity restriction. Keep
        // the normal offer unchanged and advertise the exceptional discard
        // separately so even an older client cannot enable it accidentally.
        if reason == PREMIUM
            && matches!(&info, Ok(info) if !info.starred && !info.learned)
        {
            value["utility_discard"] = json!(true);
        }
        return value;
    }
    let info = info.unwrap_or_default();
    let sell = if info.temporary {
        denied(TEMPORARY)
    } else {
        match price(&info) {
            Some(amount) if amount <= u64::from(MAX_PARTY_MONEY - ctx.balance()) => {
                json!({"allowed":true,"amount":amount,"account":ctx.account()})
            }
            Some(amount) => {
                json!({"allowed":false,"reason":BALANCE,"amount":amount,"account":ctx.account()})
            }
            None => denied(PRICE),
        }
    };
    json!({"sell":sell,"discard":{"allowed":true}})
}

pub(crate) fn add_view(
    view: &mut Value,
    party: &Party,
    storage: &[BackpackCard],
    shared_money: u32,
    has_party: bool,
    suspended: bool,
) {
    let ctx = Context {
        has_party,
        suspended,
        money: party.money,
        shared_money,
    };
    for (key, stock) in [
        ("backpack", party.backpack.as_slice()),
        ("storage", storage),
    ] {
        if let Some(rows) = view[key].as_array_mut() {
            for (row, card) in rows.iter_mut().zip(stock) {
                row["disposal"] = decision(stock_info(card), ctx, key);
            }
        }
    }
    if let Some(pockets) = view["pockets"].as_array_mut() {
        for (pocket, member) in pockets.iter_mut().zip(party.members.iter().flatten()) {
            if let Some(rows) = pocket.as_array_mut() {
                for row in rows {
                    let kind = row["kind"].as_str().unwrap_or_default();
                    let index = row["index"].as_u64().unwrap_or(usize::MAX as u64) as usize;
                    row["disposal"] = decision(pocket_info(member, kind, index), ctx, "member");
                }
            }
        }
    }
}

const INVALID: &str = "invalid inn card disposal request";
fn reject(reason: &str) -> String {
    format!("inn card disposal blocked: {reason}")
}
pub(crate) fn dispose(
    party: &mut Party,
    storage: &mut Vec<BackpackCard>,
    shared_money: &mut u32,
    has_party: bool,
    request: &Value,
) -> Result<(), String> {
    let source = request["source"]
        .as_str()
        .filter(|s| matches!(*s, "backpack" | "storage" | "member"))
        .ok_or(INVALID)?;
    let kind = request["kind"]
        .as_str()
        .filter(|s| matches!(*s, "skill" | "item" | "beast"))
        .ok_or(INVALID)?;
    let action = request["action"]
        .as_str()
        .filter(|s| matches!(*s, "sell" | "discard"))
        .ok_or(INVALID)?;
    let allow_premium_discard = match request.get("allow_premium_discard") {
        None => false,
        Some(value) if action == "discard" => value.as_bool().ok_or(INVALID)?,
        Some(_) => return Err(INVALID.into()),
    };
    let index = request["card_index"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(INVALID)?;
    if request.get("quantity").is_some()
        || request.get("moves").is_some()
        || source != "member" && request.get("member_slot").is_some()
        || action == "discard"
            && (request.get("expected_amount").is_some()
                || request.get("expected_account").is_some())
    {
        return Err(INVALID.into());
    }
    let slot = if source == "member" {
        Some(
            request["member_slot"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(INVALID)?,
        )
    } else {
        None
    };
    let ctx = Context {
        has_party,
        suspended: false,
        money: party.money,
        shared_money: *shared_money,
    };
    if !ctx.has_party && source != "storage" {
        return Err(reject(NO_PARTY));
    }
    let info = if let Some(slot) = slot {
        let member = party
            .members
            .as_ref()
            .and_then(|members| members.get(slot))
            .ok_or(INVALID)?;
        if !member_pocket(member)
            .iter()
            .any(|row| row["kind"] == kind && row["index"] == index)
        {
            return Err(INVALID.into());
        }
        pocket_info(member, kind, index)
    } else {
        let card = if source == "storage" {
            storage.get(index)
        } else {
            party.backpack.get(index)
        }
        .ok_or(INVALID)?;
        let (actual, quantity) = stock_kind_and_quantity(card);
        if actual != kind || quantity == 0 {
            return Err(INVALID.into());
        }
        stock_info(card)
    };
    let offers = decision(info, ctx, source);
    let result = &offers[action];
    let utility_allowed = allow_premium_discard && offers["utility_discard"] == true;
    if result["allowed"] != true && !utility_allowed {
        return Err(reject(result["reason"].as_str().unwrap_or(UNKNOWN)));
    }
    let amount = if action == "sell" {
        let amount = result["amount"].as_u64().ok_or(INVALID)?;
        if request["expected_amount"].as_u64() != Some(amount)
            || request["expected_account"].as_str() != Some(ctx.account())
        {
            return Err("inn card disposal quote changed".into());
        }
        amount as u32
    } else {
        0
    };
    if let Some(slot) = slot {
        let member = &mut party.members.as_mut().unwrap()[slot];
        match kind {
            "skill" => {
                member.skills.remove(index);
            }
            "item" => {
                member.items.remove(index);
            }
            "beast" if index < member.classic_attachments.len() => {
                member.classic_attachments.remove(index);
                member.binary_attachment_materials.remove(true, index);
            }
            "beast" => {
                let index = index - member.classic_attachments.len();
                if index < member.next_attachments.len() {
                    member.next_attachments.remove(index);
                    member.binary_attachment_materials.remove(false, index);
                } else {
                    member
                        .wsn_attachments
                        .remove(index - member.next_attachments.len());
                }
            }
            _ => unreachable!(),
        }
    } else {
        let stock = if source == "storage" {
            storage
        } else {
            &mut party.backpack
        };
        let quantity = stock_kind_and_quantity(&stock[index]).1;
        if quantity == 1 {
            stock.remove(index);
        } else {
            set_stock_quantity(&mut stock[index], quantity - 1);
        }
    }
    if ctx.has_party {
        party.money += amount;
    } else {
        *shared_money += amount;
    }
    Ok(())
}
