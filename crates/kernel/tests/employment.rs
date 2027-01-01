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

/// 天不亮开始（350 分钟），跨过第一个天亮发工资；合同只签 1 天，
/// 第二个天亮到期结束，之后不再发钱。
#[test]
fn wages_settle_at_dawn_and_contract_expires() {
    let mut w = common::world_with(
        common::two_places(json!([])),
        350.0,
        &[("a", "阿树", "loc_a"), ("b", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        economy: true,
        ..Default::default()
    });
    // 关掉饱腹与水分，免得长时间推进里饿死渴死干扰工资断言。
    w.set_physiology(protocol::PhysiologySwitches {
        fullness: false,
        water: false,
        ..Default::default()
    });
    w.set_wallet("a", 100);
    w.set_wallet("b", 0);
    w.offer_employment("a", "b", 20, 1).unwrap();

    // 第一个天亮（360）：未到期，雇主按日付薪。
    w.step(20.0);
    assert_eq!(w.wallet("a"), Some(80));
    assert_eq!(w.wallet("b"), Some(20));
    assert_eq!(
        w.employment_contracts("b")[0].status,
        protocol::EmploymentStatus::Active
    );

    // 第二个天亮（1800）：到期，合同结束，不再付薪。
    w.step(1810.0 - w.minutes());
    assert_eq!(
        w.employment_contracts("b")[0].status,
        protocol::EmploymentStatus::Ended
    );
    assert_eq!(w.wallet("a"), Some(80));
    assert_eq!(w.wallet("b"), Some(20));
}

/// 雇主拿不出工资时不扣钱、不欠账，雇员知道这件事。
#[test]
fn wages_are_not_paid_when_employer_cannot_afford() {
    let mut w = common::world_with(
        common::two_places(json!([])),
        350.0,
        &[("a", "阿树", "loc_a"), ("b", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        economy: true,
        ..Default::default()
    });
    w.set_physiology(protocol::PhysiologySwitches {
        fullness: false,
        water: false,
        ..Default::default()
    });
    w.set_wallet("a", 5);
    w.set_wallet("b", 0);
    w.offer_employment("a", "b", 20, 30).unwrap();

    w.step(20.0);
    assert_eq!(w.wallet("a"), Some(5));
    assert_eq!(w.wallet("b"), Some(0));
}
