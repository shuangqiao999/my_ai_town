//! 把内核动作目录裁剪成给模型看的紧凑动作列表。
//! 这里不执行动作；模型仍只通过 `run_actions` 提交，内核逐项校验。

use kernel::action_pool::{ActionDef, ACTIONS};
use serde_json::{json, Value};

const BASE: &[&str] = &["goto", "stay", "look", "search"];
const INVENTORY: &[&str] = &["pick_up", "drop", "store", "retrieve", "take"];
const MAX_ACTIONS: usize = 24;

/// 按当前场景与世界观行为倾向裁剪到 8–24 个动作，避免动作表过长让模型跑偏。
pub fn available_actions(observation: &Value, behavior: &protocol::WorldBehavior) -> Vec<Value> {
    let mut actions = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for id in BASE.iter().chain(["pick_up", "drop"].iter()) {
        if let Some(def) = ActionDef::by_id(id) {
            push_def(&mut actions, &mut seen, def, None, None);
        }
    }

    if let Some(offers) = observation["social_offers"].as_array() {
        for offer in offers {
            let Some(offer_id) = offer["id"].as_str() else {
                continue;
            };
            for action_id in ["accept_social", "reject_social"] {
                if actions.len() >= MAX_ACTIONS {
                    break;
                }
                if let Some(def) = ActionDef::by_id(action_id) {
                    push_offer_action(&mut actions, &mut seen, def, offer_id);
                }
            }
        }
    }

    let people = observation["people_here"].as_array();
    if people.and_then(|list| list.first()).is_none() {
        for action_id in ["set_trap", "barricade", "mark", "ignite", "sabotage"] {
            if actions.len() >= MAX_ACTIONS {
                break;
            }
            if let Some(def) = ActionDef::by_id(action_id) {
                push_def(&mut actions, &mut seen, def, None, None);
            }
        }
    }
    if let Some(person) = people.and_then(|list| list.first()) {
        let id = person["id"].as_str().unwrap_or_default();
        if !id.is_empty() {
            let has_props = observation["visible_props"]
                .as_array()
                .is_some_and(|list| !list.is_empty());
            let limit = if has_props {
                MAX_ACTIONS.saturating_sub(2)
            } else {
                MAX_ACTIONS
            };
            let mut palette: Vec<&str> = Vec::new();
            if behavior.conflict_allowed() {
                palette.extend([
                    "push",
                    "strike",
                    "threaten",
                    "challenge",
                    "provoke",
                    "extort",
                ]);
            }
            if behavior.property_allowed() {
                palette.push("snatch");
            }
            if behavior.insult_allowed() {
                palette.push("insult");
            }
            if behavior.deception_allowed() {
                palette.extend(["deceive", "manipulate"]);
            }
            palette.extend(["negotiate", "ally", "promise"]);
            palette.extend([
                "confess_love",
                "embrace",
                "comfort",
                "apologize",
                "reconcile",
            ]);
            // 亲密与修复行为归浪漫维度：禁止时一并撤下，内核也会拒绝（action_check.rs）。
            if behavior.romance.is_forbidden() {
                palette.retain(|id| {
                    !matches!(
                        *id,
                        "confess_love" | "embrace" | "comfort" | "apologize" | "reconcile"
                    )
                });
            } else {
                palette.push("befriend");
            }
            if behavior.deception_allowed() {
                palette.extend(["spread_rumor", "betray"]);
            }
            palette.push("probe");
            for action_id in palette {
                if actions.len() >= limit {
                    break;
                }
                if let Some(def) = ActionDef::by_id(action_id) {
                    push_def(&mut actions, &mut seen, def, Some(id), None);
                }
            }
        }
    }

    if let Some(props) = observation["visible_props"].as_array() {
        let mut added = 0;
        for prop in props {
            let Some(verbs) = prop["verbs"].as_array() else {
                continue;
            };
            for verb in verbs {
                if added >= 2 || actions.len() >= MAX_ACTIONS {
                    break;
                }
                if verb["available"] == false {
                    continue;
                }
                let Some(word) = verb["verb"].as_str() else {
                    continue;
                };
                if ActionDef::by_verb(word).is_some() {
                    continue;
                }
                let key = format!("prop:{word}");
                if !seen.insert(key) {
                    continue;
                }
                let prop_id = prop["id"].as_str().unwrap_or_default();
                if prop_id.is_empty() {
                    continue;
                }
                actions.push(json!({
                    "action_id": word,
                    "verb": word,
                    "category": category_of(word).as_str(),
                    "description": clip(&format!("{}：{}", prop["name"].as_str().unwrap_or_default(), word), 30),
                    "params": ["prop_id"],
                    "prop_id": prop_id,
                    "source": "prop",
                    "visibility": "mixed"
                }));
                added += 1;
            }
        }
    }

    if observation["body"]["conditions"]
        .as_array()
        .is_some_and(|conditions| !conditions.is_empty())
        && actions.len() < MAX_ACTIONS
    {
        for action_id in ["bandage", "take_medicine", "play_dead"] {
            if actions.len() >= MAX_ACTIONS {
                break;
            }
            if let Some(def) = ActionDef::by_id(action_id) {
                push_def(&mut actions, &mut seen, def, None, None);
            }
        }
    }

    if let Some(person) = people.and_then(|list| list.first()) {
        if actions.len() < MAX_ACTIONS {
            let id = person["id"].as_str().unwrap_or_default();
            for verb in person["force_verbs"].as_array().into_iter().flatten() {
                let Some(label) = verb.as_str() else {
                    continue;
                };
                let Some(def) = ActionDef::by_verb(label) else {
                    continue;
                };
                let allowed = match def.action_id {
                    "push" => behavior.conflict_allowed(),
                    "rob" | "steal" | "loot" => behavior.property_allowed(),
                    _ => true,
                };
                if !allowed {
                    continue;
                }
                push_def(&mut actions, &mut seen, def, Some(id), None);
                break;
            }
        }
    }

    if actions.len() < 8 {
        for action_id in ["sprint", "hide", "call_for_help"] {
            if actions.len() >= 8 {
                break;
            }
            if let Some(def) = ActionDef::by_id(action_id) {
                push_def(&mut actions, &mut seen, def, None, None);
            }
        }
    }

    actions.truncate(MAX_ACTIONS);
    actions
}

fn push_def(
    actions: &mut Vec<Value>,
    seen: &mut std::collections::BTreeSet<String>,
    def: &ActionDef,
    recipient: Option<&str>,
    prop_id: Option<&str>,
) {
    let mut item = json!({
        "action_id": def.action_id,
        "verb": def.verb,
        "category": def.category.as_str(),
        "description": def.description,
        "params": def.params,
        "source": "catalog",
        "visibility": def.visibility.as_str(),
        "permission": def.permission(),
    });
    if let Some(id) = recipient {
        item["recipient"] = json!(id);
    }
    if let Some(id) = prop_id {
        item["prop_id"] = json!(id);
    }
    if INVENTORY.contains(&def.action_id) {
        item["inventory_operation"] = json!(def.action_id);
    }
    // 同一动作可作用于不同对象；用对象区分，不重复塞同一份定义。
    let key = format!(
        "{}:{}:{}",
        def.action_id,
        recipient.unwrap_or_default(),
        prop_id.unwrap_or_default()
    );
    if seen.insert(key) {
        actions.push(item);
    }
}

fn push_offer_action(
    actions: &mut Vec<Value>,
    seen: &mut std::collections::BTreeSet<String>,
    def: &ActionDef,
    offer_id: &str,
) {
    let key = format!("{}:{offer_id}", def.action_id);
    if !seen.insert(key) {
        return;
    }
    actions.push(json!({
        "action_id": def.action_id,
        "verb": def.verb,
        "category": def.category.as_str(),
        "description": def.description,
        "params": ["offer_id"],
        "offer_id": offer_id,
        "source": "catalog",
        "visibility": def.visibility.as_str(),
        "permission": def.permission(),
    }));
}

fn category_of(verb: &str) -> kernel::action_pool::ActionCategory {
    use kernel::action_pool::ActionCategory as C;
    if verb.contains("吃")
        || verb.contains("喝")
        || verb.contains("睡")
        || verb.contains("包扎")
        || verb.contains("治疗")
    {
        C::Body
    } else if verb.contains("阅读") || verb.contains("查看") || verb.contains("观察") {
        C::Observation
    } else if verb.contains("买") || verb.contains("领取") || verb.contains("取") {
        C::Acquisition
    } else if verb.contains("袭击") || verb.contains("打") || verb.contains("刺") {
        C::Confrontation
    } else {
        C::Environment
    }
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// 按动作目录顺序构造一次完整列表；测试和调试用。
pub fn catalog_view() -> Vec<Value> {
    ACTIONS
        .iter()
        .map(|def| {
            json!({
                "action_id": def.action_id,
                "verb": def.verb,
                "category": def.category.as_str(),
                "description": def.description,
                "params": def.params,
                "preconditions": def.preconditions,
                "cost": {"minutes": def.cost.minutes, "energy": def.cost.energy},
                "outcome": def.outcome,
                "state_effects": def.state_effects.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
                "interactions": def.interactions,
                "visibility": def.visibility.as_str(),
                "permission": def.permission(),
                "reflection_hint": def.reflection_hint,
            })
        })
        .collect()
}
