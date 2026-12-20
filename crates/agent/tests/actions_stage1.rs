use crate::support::*;
use serde_json::{json, Value};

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
    assert!((8..=24).contains(&actions.len()), "{actions:?}");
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
    assert!((8..=24).contains(&actions.len()), "{actions:?}");
    assert!(serde_json::to_vec(actions).unwrap().len() < 12_000);
}
use kernel::state::{CharacterState, StateKind};

#[test]
fn hidden_people_disappear_from_observation_but_leave_a_sound_hint() {
    let mut w = world();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    w.apply_state(
        "r2",
        CharacterState::new(StateKind::Hidden, "躲藏", 420.0, Some(30.0), None),
    )
    .unwrap();
    let (observation, _) = agent::observation::observe(&w, "r1", 0).unwrap();
    assert_eq!(observation["people_here"], json!([]));
    assert_eq!(observation["nearby_sounds"]["unseen"], json!(1));
    assert!(observation["perception"]["light"].is_string());
    assert!(observation["perception"]["exposure"].is_string());
}

#[test]
fn world_behavior_filters_and_enriches_human_actions() {
    use agent::action_pool::available_actions;
    use protocol::{WorldBehavior, WorldTendency};
    let mut w = world();
    let mut flags = w.features();
    flags.actions_core = true;
    w.set_features(flags);
    w.spawn("r2", "小禾", "loc_a").unwrap();
    let (observation, _) = agent::observation::observe(&w, "r1", 0).unwrap();
    let default_ids: Vec<String> = available_actions(&observation, &WorldBehavior::default())
        .iter()
        .filter_map(|action| action["action_id"].as_str().map(str::to_owned))
        .collect();
    for id in ["push", "insult", "confess_love", "manipulate"] {
        assert!(
            default_ids.contains(&id.to_string()),
            "missing {id}: {default_ids:?}"
        );
    }
    let forbidden = WorldBehavior {
        conflict: WorldTendency::Forbid,
        insult: WorldTendency::Forbid,
        property: WorldTendency::Forbid,
        deception: WorldTendency::Forbid,
        romance: WorldTendency::Forbid,
        ..Default::default()
    };
    let forbidden_ids: Vec<String> = available_actions(&observation, &forbidden)
        .iter()
        .filter_map(|action| action["action_id"].as_str().map(str::to_owned))
        .collect();
    for id in ["push", "insult", "snatch", "manipulate", "confess_love"] {
        assert!(
            !forbidden_ids.contains(&id.to_string()),
            "unexpected {id}: {forbidden_ids:?}"
        );
    }
}
