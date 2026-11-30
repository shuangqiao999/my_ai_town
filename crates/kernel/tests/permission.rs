use crate::common;
use protocol::{InteractionCommand, InteractionKind};

#[test]
fn oral_agreement_is_explicit_and_does_not_accept_the_invitation() {
    let mut w = common::world_with(
        common::two_places(serde_json::json!([])),
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    );
    let revision = w.actor("r1").unwrap().actions.revision;
    w.interact(
        "r1",
        "offer",
        revision,
        &InteractionCommand::Offer {
            partner_id: "r2".into(),
            interaction: InteractionKind::Talk,
            message: "聊聊".into(),
        },
    )
    .unwrap();
    let id = w.interactions().for_actor("r2")[0].id.clone();
    w.orally_agree("r2", &id, "可以").unwrap();
    let item = w.interactions().of("r2", &id).unwrap();
    assert_eq!(item.status, protocol::InteractionStatus::Offered);
    assert!(item.accepted.is_none());
    assert!(w.oral_agreement(&id).is_some());
    assert!(w.orally_agree("r1", &id, "替他同意").is_err());
}
