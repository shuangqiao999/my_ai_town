use crate::common;
use kernel::state::{CharacterState, StateKind};
use kernel::World;
use protocol::{ActionDraft, IntentDraft};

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
