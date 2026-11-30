use crate::support::*;
use serde_json::Value;

#[test]
fn life_request_gets_a_scene_capped_action_list() {
    let mut w = world();
    let mut flags = w.features();
    flags.actions_core = true;
    w.set_features(flags);
    w.spawn("r2", "小禾", "loc_a").unwrap();
    let mut r = runtime(&mut w, agent::budget::Limits::default());
    let q = life_request(&mut r, &mut w);
    let body: Value = serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    let actions = body["available_actions"].as_array().unwrap();
    assert!((8..=15).contains(&actions.len()), "{actions:?}");
    let ids: Vec<&str> = actions
        .iter()
        .filter_map(|action| action["action_id"].as_str())
        .collect();
    for id in ["goto", "stay", "look", "search", "pick_up"] {
        assert!(ids.contains(&id), "missing {id}: {ids:?}");
    }
    assert!(actions.iter().any(|action| action["prop_id"] == "board"));
    assert!(ids.contains(&"push"), "{ids:?}");
    assert!(actions.iter().all(|action| action["action_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty())));
}

#[test]
fn action_catalog_covers_all_batches_without_blowing_the_list() {
    assert!(kernel::action_pool::ACTIONS.len() >= 50);
    let mut w = world();
    let mut flags = w.features();
    flags.actions_core = true;
    w.set_features(flags);
    w.spawn("r2", "小禾", "loc_a").unwrap();
    let mut r = runtime(&mut w, agent::budget::Limits::default());
    let q = life_request(&mut r, &mut w);
    let body: Value = serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    let actions = body["available_actions"].as_array().unwrap();
    assert!((8..=15).contains(&actions.len()), "{actions:?}");
    assert!(serde_json::to_vec(actions).unwrap().len() < 8_000);
}
