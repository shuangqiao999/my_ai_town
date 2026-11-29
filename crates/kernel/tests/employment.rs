use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let mut w = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a"), ("b", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        economy: true,
        ..Default::default()
    });
    w
}

#[test]
fn employment_contracts_can_be_offered_and_ended() {
    let mut w = world();
    w.offer_employment("a", "b", 20, 30).unwrap();
    let job = &w.employment_contracts("b")[0];
    assert_eq!(job.employer, "a");
    assert_eq!(job.wage, 20);
    assert_eq!(job.status, protocol::EmploymentStatus::Active);
    w.end_employment("a", "b").unwrap();
    assert_eq!(
        w.employment_contracts("b")[0].status,
        protocol::EmploymentStatus::Ended
    );
}

#[test]
fn employment_is_rejected_without_economy_flag() {
    let mut w = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a"), ("b", "小禾", "loc_a")],
    );
    assert!(w.offer_employment("a", "b", 20, 30).is_err());
}
