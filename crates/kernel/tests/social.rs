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
        common::two_places(serde_json::json!([])),
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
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
fn alliance_needs_consent_and_betrayal_has_consequences() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        conflicts: true,
        ..Default::default()
    });
    let mut offer = action("ally", "结盟");
    offer.recipient = Some("r2".into());
    offer.params.insert("terms".into(), "一起守夜".into());
    run(&mut w, "r1", "ally", offer).unwrap();
    assert_eq!(w.social_offers_for("r2").len(), 1);
    assert!(w.alliances_for("r1").is_empty());

    let offer_id = w.social_offers_for("r2")[0].id.clone();
    let mut accept = action("accept_social", "接受约定");
    accept.params.insert("offer_id".into(), offer_id);
    run(&mut w, "r2", "accept", accept).unwrap();
    assert_eq!(w.alliances_for("r1").len(), 1);
    assert_eq!(w.alliances_for("r2").len(), 1);
    let restored = common::restore(&w, world());
    assert_eq!(restored.alliances_for("r1").len(), 1);

    let mut betray = action("betray", "背叛");
    betray.recipient = Some("r2".into());
    betray
        .params
        .insert("method".into(), "把守夜位置说出去".into());
    run(&mut w, "r1", "betray", betray).unwrap();
    assert!(w.alliances_for("r1").is_empty());
    assert!(w
        .conflict_views("r2")
        .iter()
        .any(|conflict| conflict.actor_id == "r1"));
}

#[test]
fn promise_due_time_expires_and_notifies_the_receiver() {
    let mut w = world();
    let mut promise = action("promise", "承诺");
    promise.recipient = Some("r2".into());
    promise
        .params
        .insert("content".into(), "傍晚带水回来".into());
    promise.params.insert("due_clock".into(), "D1 07:30".into());
    run(&mut w, "r1", "promise", promise).unwrap();
    assert_eq!(w.promises_for("r1").len(), 1);
    w.step(31.0);
    assert!(w.promises_for("r1").is_empty());
    assert!(w
        .actor("r2")
        .unwrap()
        .journal
        .events
        .iter()
        .any(|event| event.text.contains("到期")));
}
