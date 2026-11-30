//! 把内核动作目录裁剪成给模型看的紧凑动作列表。
//! 这里不执行动作；模型仍只通过 `run_actions` 提交，内核逐项校验。

use kernel::action_pool::{ActionDef, ACTIONS};
use serde_json::{json, Value};

const BASE: &[&str] = &["goto", "stay", "look", "search"];
const INVENTORY: &[&str] = &["pick_up", "drop", "store", "retrieve", "take"];
const MAX_ACTIONS: usize = 15;

/// 按当前场景挑 8–15 个动作。基础动作和背包操作常驻，道具与在场人物只补最相关的。
pub fn available_actions(observation: &Value) -> Vec<Value> {
    let mut actions = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for id in BASE.iter().chain(INVENTORY) {
        if let Some(def) = ActionDef::by_id(id) {
            push_def(&mut actions, &mut seen, def, None, None);
        }
    }

    if let Some(people) = observation["people_here"].as_array() {
        let mut added = 0;
        if let Some(person) = people.first() {
            let id = person["id"].as_str().unwrap_or_default();
            for action_id in ["snatch", "strike", "deceive"] {
                if added >= 3 || id.is_empty() || actions.len() >= MAX_ACTIONS {
                    break;
                }
                if let Some(def) = ActionDef::by_id(action_id) {
                    push_def(&mut actions, &mut seen, def, Some(id), None);
                    added += 1;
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

    if let Some(people) = observation["people_here"].as_array() {
        let mut added = 0;
        for person in people {
            if added >= 1 || actions.len() >= MAX_ACTIONS {
                break;
            }
            let Some(id) = person["id"].as_str() else {
                continue;
            };
            let Some(verbs) = person["force_verbs"].as_array() else {
                continue;
            };
            for verb in verbs {
                if added >= 1 || actions.len() >= MAX_ACTIONS {
                    break;
                }
                let Some(label) = verb.as_str() else {
                    continue;
                };
                let Some(def) = ActionDef::by_verb(label) else {
                    continue;
                };
                let key = format!("force:{}:{id}", def.action_id);
                if !seen.insert(key) {
                    continue;
                }
                push_def(&mut actions, &mut seen, def, Some(id), None);
                added += 1;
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
                "reflection_hint": def.reflection_hint,
            })
        })
        .collect()
}
