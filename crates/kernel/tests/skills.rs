use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let topo = common::two_places(json!([{
        "id": "bench", "name": "工作台", "locale": "loc_a",
        "verbs": [{
            "verb": "做木工", "duration_minutes": 1,
            "action": {
                "id": "work", "label": "做木工", "duration_minutes": 1,
                "completion": "activity", "skill": "woodcutting"
            }
        }]
    }]));
    let mut w = common::world_with(topo, 420.0, &[("r", "阿树", "loc_a")]);
    w.set_features(FeatureFlags {
        skills: true,
        ..Default::default()
    });
    w
}

#[test]
fn work_actions_grow_skills_and_flag_off_does_not() {
    let mut w = world();
    common::run(
        &mut w,
        "r",
        "w1",
        json!({"intent": {"verb": "做木工"}, "prop_id": "bench"}),
    )
    .unwrap();
    common::finish(&mut w, "r", "w1");
    assert_eq!(
        w.actor("r").unwrap().skills[&protocol::GatherSkill::Woodcutting].xp,
        1
    );
    assert_eq!(
        w.actor("r").unwrap().skills[&protocol::GatherSkill::Woodcutting].last_used,
        421.0
    );

    let mut off = common::world_with(
        common::two_places(json!([{
            "id": "bench", "name": "工作台", "locale": "loc_a",
            "verbs": [{"verb": "做木工", "duration_minutes": 1,
                "action": {"id": "work", "label": "做木工", "duration_minutes": 1,
                    "completion": "activity", "skill": "woodcutting"}}]
        }])),
        420.0,
        &[("r", "阿树", "loc_a")],
    );
    common::run(
        &mut off,
        "r",
        "w1",
        json!({"intent": {"verb": "做木工"}, "prop_id": "bench"}),
    )
    .unwrap();
    common::finish(&mut off, "r", "w1");
    assert!(off.actor("r").unwrap().skills.is_empty());
}
