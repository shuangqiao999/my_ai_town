use crate::common;
use kernel::World;
use protocol::{ActionDraft, IntentDraft};

fn action(action_id: &str, verb: &str) -> ActionDraft {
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
        action_id: Some(action_id.into()),
        params: Default::default(),
        depends_on: None,
    }
}

fn world() -> World {
    common::world_with(
        common::two_places(serde_json::json!([
            {"id":"board","name":"公告栏","locale":"loc_a","verbs":[{"verb":"查看","duration_minutes":1}]}
        ])),
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_b")],
    )
}

fn run(
    w: &mut World,
    actor: &str,
    id: &str,
    draft: ActionDraft,
) -> Result<(), kernel::KernelError> {
    let revision = w.actor(actor).unwrap().actions.revision;
    w.run_actions(actor, id, revision, &[draft])?;
    common::finish(w, actor, id);
    Ok(())
}

#[test]
fn trap_fires_when_someone_enters_the_place() {
    let mut w = world();
    let mut trap = action("set_trap", "布置陷阱");
    trap.params.insert("trap_type".into(), "尖刺".into());
    run(&mut w, "r1", "trap", trap).unwrap();
    assert_eq!(w.environment().traps.len(), 1);

    let mut go = action("goto", "前往");
    go.intent.locale = Some("loc_a".into());
    run(&mut w, "r2", "go", go).unwrap();
    w.step(1.0);
    assert!(w.environment().traps.is_empty());
    assert!(w
        .states("r2")
        .iter()
        .any(|state| state.kind == kernel::state::StateKind::Injured));
}

#[test]
fn barricade_blocks_entry_and_sabotaged_prop_cannot_be_used() {
    let mut w = world();
    let block = action("barricade", "封堵");
    run(&mut w, "r1", "block", block).unwrap();
    assert!(w.is_barricaded("loc_a"));

    let mut go = action("goto", "前往");
    go.intent.locale = Some("loc_a".into());
    let revision = w.actor("r2").unwrap().actions.revision;
    assert!(w.run_actions("r2", "go", revision, &[go]).is_err());

    let mut break_it = action("sabotage", "破坏");
    break_it.prop_id = Some("board".into());
    break_it.params.insert("target".into(), "board".into());
    run(&mut w, "r1", "break", break_it).unwrap();
    assert!(w.prop_broken("board"));
    let restored = common::restore(&w, world());
    assert!(restored.is_barricaded("loc_a"));
    assert!(restored.prop_broken("board"));
}

#[test]
fn fire_damages_people_in_the_room_and_expires() {
    let mut w = world();
    let health = w
        .actor("r1")
        .unwrap()
        .needs
        .track(protocol::Need::Health)
        .value;
    let mut ignite = action("ignite", "点火");
    ignite.params.insert("target".into(), "干草".into());
    run(&mut w, "r1", "fire", ignite).unwrap();
    w.step(20.0);
    let after = w
        .actor("r1")
        .unwrap()
        .needs
        .track(protocol::Need::Health)
        .value;
    assert!(after < health);
    w.step(200.0);
    assert!(w.environment().fires.is_empty());
}

/// 健康机制关闭时数值冻结：陷阱与火都不再扣健康、不挂伤势；陷阱照踩照消耗。
/// 机制开着时照样能伤人（见上面两个测试）。
#[test]
fn health_off_freezes_trap_and_fire() {
    let mut w = world();
    w.set_physiology(protocol::PhysiologySwitches {
        health: false,
        ..Default::default()
    });
    let health_of = |w: &World, who: &str| {
        w.actor(who)
            .unwrap()
            .needs
            .track(protocol::Need::Health)
            .value
    };
    let mut trap = action("set_trap", "布置陷阱");
    trap.params.insert("trap_type".into(), "尖刺".into());
    run(&mut w, "r1", "trap", trap).unwrap();
    let mut go = action("goto", "前往");
    go.intent.locale = Some("loc_a".into());
    run(&mut w, "r2", "go", go).unwrap();
    w.step(1.0);
    assert!(w.environment().traps.is_empty(), "陷阱照踩照消耗");
    let mut ignite = action("ignite", "点火");
    ignite.params.insert("target".into(), "干草".into());
    run(&mut w, "r1", "fire", ignite).unwrap();
    let before = (health_of(&w, "r1"), health_of(&w, "r2"));
    w.step(20.0);
    for (who, before) in [("r1", before.0), ("r2", before.1)] {
        assert_eq!(health_of(&w, who), before, "{who} 的健康被冻结");
        assert!(!w.actor(who).unwrap().needs.body.dead);
        assert!(
            !w.states(who)
                .iter()
                .any(|state| state.kind == kernel::state::StateKind::Injured),
            "{who} 不应挂上伤势"
        );
    }
}
