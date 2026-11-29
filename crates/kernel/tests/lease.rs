use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let mut w = common::world_with(
        common::two_places(json!([{
            "id": "basket", "name": "篮子", "locale": "loc_a", "portable": true, "verbs": []
        }])),
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        ownership: true,
        ..Default::default()
    });
    w
}

#[test]
fn leases_can_be_offered_and_ended() {
    let mut w = world();
    common::run(
        &mut w,
        "r1",
        "claim",
        json!({"intent": {"verb": "认领"}, "prop_id": "basket"}),
    )
    .unwrap();
    common::finish(&mut w, "r1", "claim");
    w.offer_lease("r1", "r2", "basket", 7, 2).unwrap();
    let lease = &w.lease_contracts("r2")[0];
    assert_eq!(lease.owner, "r1");
    assert_eq!(lease.fee, 2);
    w.end_lease("r1", "r2", "basket").unwrap();
    assert_eq!(
        w.lease_contracts("r2")[0].status,
        protocol::EmploymentStatus::Ended
    );
}
