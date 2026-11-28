use crate::common;
use kernel::World;
use protocol::{EconomyRules, FeatureFlags};
use serde_json::json;

fn world() -> World {
    let topo = common::two_places(json!([{
        "id": "bank", "name": "银行柜台", "locale": "loc_a",
        "verbs": [{
            "verb": "存款", "duration_minutes": 1,
            "action": {
                "id": "deposit", "label": "存款", "duration_minutes": 1,
                "completion": "activity", "bank": true
            }
        }]
    }]));
    let mut w = common::world_with(topo, 420.0, &[("r1", "阿树", "loc_a")]);
    w.set_features(FeatureFlags {
        economy: true,
        finance: true,
        ..Default::default()
    });
    w.set_economy_rules(EconomyRules {
        treasury: 200,
        ..Default::default()
    });
    w
}

#[test]
fn bank_deposit_withdraw_borrow_and_repay() {
    let mut w = world();
    assert!(w.has_bank("r1"));
    w.set_wallet("r1", 20);
    w.bank_deposit("r1", 10).unwrap();
    assert_eq!(w.wallet("r1"), Some(10));
    assert_eq!(w.bank_view("r1").unwrap().deposits, 10);

    w.bank_withdraw("r1", 5).unwrap();
    assert_eq!(w.wallet("r1"), Some(15));
    assert_eq!(w.bank_view("r1").unwrap().deposits, 5);

    w.bank_borrow("r1", 30).unwrap();
    assert_eq!(w.wallet("r1"), Some(45));
    assert_eq!(w.bank_view("r1").unwrap().debt, 30);
    assert_eq!(w.treasury(), 170);
    assert_eq!(w.loan_contracts("r1")[0].outstanding, 30);

    w.bank_repay("r1", 10).unwrap();
    assert_eq!(w.wallet("r1"), Some(35));
    assert_eq!(w.bank_view("r1").unwrap().debt, 20);
    assert_eq!(w.treasury(), 180);
    assert_eq!(w.loan_contracts("r1")[0].outstanding, 20);
}

#[test]
fn bank_is_hidden_when_finance_flag_is_off() {
    let mut w = world();
    w.set_features(FeatureFlags {
        economy: true,
        ..Default::default()
    });
    assert!(!w.has_bank("r1"));
    assert!(w.bank_view("r1").is_none());
    assert!(w.bank_deposit("r1", 1).is_err());
}
