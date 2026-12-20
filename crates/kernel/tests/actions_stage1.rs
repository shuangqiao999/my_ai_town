use crate::common;
use kernel::action_pool::ActionDef;
use kernel::state::{CharacterState, StateKind};
use kernel::World;
use protocol::{ActionDraft, BodyConditionKind, IntentDraft};

fn world() -> World {
    common::world_with(
        common::two_places(serde_json::json!([
            {"id":"board", "name":"公告栏", "locale":"loc_a",
             "verbs":[{"verb":"查看公告栏","duration_minutes":1}]}
        ])),
        420.0,
        &[("r1", "阿树", "loc_a")],
    )
}

fn action(verb: &str) -> ActionDraft {
    ActionDraft {
        intent: IntentDraft {
            verb: verb.into(),
            locale: None,
            target: None,
            duration_minutes: None,
            until: None,
        },
        inventory: None,
        prop_id: None,
        recipient: None,
        writing: None,
        gather: None,
        action_id: None,
        params: Default::default(),
        depends_on: None,
    }
}

#[test]
fn character_state_is_mounted_persisted_and_expires() {
    let mut w = world();
    w.apply_state(
        "r1",
        CharacterState::new(StateKind::Deceived, "语言迷惑", 420.0, Some(5.0), None),
    )
    .unwrap();
    assert_eq!(w.states("r1").len(), 1);
    assert_eq!(w.states("r1")[0].success_bonus("snatch"), 0.30);

    let restored = common::restore(&w, world());
    assert_eq!(restored.states("r1").len(), 1);

    w.step(6.0);
    assert!(w.states("r1").is_empty());
}

#[test]
fn depends_on_must_point_backwards_and_chain_runs_in_order() {
    let mut w = world();
    let revision = w.actor("r1").unwrap().actions.revision;
    let mut first = action("查看公告栏");
    first.prop_id = Some("board".into());
    let mut second = action("停留");
    second.intent.duration_minutes = Some(1.0);
    second.depends_on = Some(0);
    let group = w
        .run_actions("r1", "chain", revision, &[first, second])
        .unwrap();
    assert_eq!(group.actions[1].depends_on, Some(0));

    let mut bad = action("停留");
    bad.intent.duration_minutes = Some(1.0);
    bad.depends_on = Some(1);
    assert!(w.run_actions("r1", "bad-chain", revision, &[bad]).is_err());
}

#[test]
fn stage_2a_semantic_actions_apply_states() {
    let mut w = world();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    let revision = w.actor("r1").unwrap().actions.revision;

    let mut strike = action("strike");
    strike.action_id = Some("strike".into());
    strike.recipient = Some("r2".into());
    strike.params.insert("intensity".into(), "heavy".into());
    w.run_actions("r1", "strike", revision, &[strike]).unwrap();
    common::finish(&mut w, "r1", "strike");
    assert!(w
        .states("r2")
        .iter()
        .any(|state| state.kind == StateKind::Stunned));

    let revision = w.actor("r1").unwrap().actions.revision;
    let mut deceive = action("deceive");
    deceive.action_id = Some("deceive".into());
    deceive.recipient = Some("r2".into());
    deceive.params.insert("claim".into(), "东边有水源".into());
    w.run_actions("r1", "deceive", revision, &[deceive])
        .unwrap();
    common::finish(&mut w, "r1", "deceive");
    assert!(w
        .states("r2")
        .iter()
        .any(|state| state.kind == StateKind::Deceived));

    let revision = w.actor("r1").unwrap().actions.revision;
    let mut sprint = action("sprint");
    sprint.action_id = Some("sprint".into());
    sprint.params.insert("destination".into(), "loc_b".into());
    w.run_actions("r1", "sprint", revision, &[sprint]).unwrap();
    common::finish(&mut w, "r1", "sprint");
    assert!(w
        .states("r1")
        .iter()
        .any(|state| state.kind == StateKind::Fleeing));
}

#[test]
fn later_action_batches_are_registered_with_stable_ids() {
    for id in [
        "eavesdrop",
        "peek",
        "scout",
        "tail",
        "probe",
        "spread_rumor",
        "call_for_help",
        "rescue",
        "cover",
        "watch",
        "share",
        "set_trap",
        "sabotage",
        "stash",
        "mark",
        "ignite",
        "barricade",
        "bandage",
        "take_medicine",
        "play_dead",
        "feint",
        "hold_breath",
        "negotiate",
        "bribe",
        "promise",
        "ally",
        "betray",
        "insult",
        "provoke",
        "challenge",
        "extort",
        "manipulate",
        "befriend",
        "apologize",
        "comfort",
        "reconcile",
        "confess_love",
        "embrace",
    ] {
        let def = ActionDef::by_id(id).unwrap_or_else(|| panic!("missing {id}"));
        assert!(!def.verb.is_empty() && !def.description.is_empty());
    }
}

#[test]
fn rescue_cures_an_injury() {
    let mut w = world();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    w.apply_condition("r2", BodyConditionKind::Injury, 2.0, "test")
        .unwrap();
    let revision = w.actor("r1").unwrap().actions.revision;
    let mut rescue = action("rescue");
    rescue.action_id = Some("rescue".into());
    rescue.recipient = Some("r2".into());
    w.run_actions("r1", "rescue", revision, &[rescue]).unwrap();
    common::finish(&mut w, "r1", "rescue");
    assert!(w
        .actor("r2")
        .unwrap()
        .needs
        .active_conditions()
        .iter()
        .all(|c| c.kind != BodyConditionKind::Injury));
}

#[test]
fn human_social_actions_change_relationships_and_states() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        relationships: true,
        emotions: true,
        conflicts: true,
        ..Default::default()
    });
    w.spawn("r2", "小禾", "loc_a").unwrap();
    w.spawn("r3", "阿岚", "loc_a").unwrap();
    let affinity = |w: &World, from: &str, to: &str| {
        w.relationship_views(from)
            .into_iter()
            .find(|rel| rel.actor_id == to)
            .map_or(0.0, |rel| rel.affinity)
    };
    let run = |w: &mut World, action_id: &str, recipient: &str, params: &[(&str, &str)]| {
        let revision = w.actor("r1").unwrap().actions.revision;
        let mut draft = action("");
        draft.action_id = Some(action_id.into());
        draft.recipient = Some(recipient.into());
        for (key, value) in params {
            draft.params.insert((*key).into(), (*value).into());
        }
        w.run_actions("r1", action_id, revision, &[draft]).unwrap();
        common::finish(w, "r1", action_id);
    };
    run(&mut w, "insult", "r2", &[("words", "你什么都做不好")]);
    assert!(affinity(&w, "r2", "r1") <= -8.0);
    assert!(w
        .states("r2")
        .iter()
        .any(|state| state.kind == StateKind::Wary));
    let after_insult = affinity(&w, "r2", "r1");
    run(&mut w, "apologize", "r2", &[("words", "对不起")]);
    assert!(affinity(&w, "r2", "r1") > after_insult);
    let before_love = affinity(&w, "r1", "r2");
    run(&mut w, "confess_love", "r2", &[("words", "我很喜欢你")]);
    assert!(affinity(&w, "r1", "r2") > before_love);
    let before_plot = affinity(&w, "r2", "r3");
    run(
        &mut w,
        "manipulate",
        "r2",
        &[("about", "r3"), ("words", "他在背后说你坏话")],
    );
    assert!(affinity(&w, "r2", "r3") < before_plot - 8.0);
    let before_extort = affinity(&w, "r2", "r1");
    run(&mut w, "extort", "r2", &[("demand", "把食物交出来")]);
    assert!(affinity(&w, "r2", "r1") < before_extort);
}
