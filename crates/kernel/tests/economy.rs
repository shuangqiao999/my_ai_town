use crate::common;
use kernel::World;
use protocol::{EconomyRules, FeatureFlags};
use serde_json::json;

fn world() -> World {
    let topo = common::two_places(json!([
        {
            "id": "shop", "name": "摊位", "locale": "loc_a",
            "verbs": [{
                "verb": "买面包", "duration_minutes": 1,
                "action": {
                    "id": "buy", "label": "买面包", "duration_minutes": 1,
                    "completion": "activity", "price": 5,
                    "on_complete": [{
                        "kind": "give_item", "count": 1,
                        "item": {"id": "test:bread", "version": 1, "name": "面包", "portable": true, "stack_limit": 5, "actions": []}
                    }]
                }
            }]
        },
        {
            "id": "job", "name": "工位", "locale": "loc_a",
            "verbs": [{
                "verb": "干活", "duration_minutes": 1,
                "action": {
                    "id": "work", "label": "干活", "duration_minutes": 1,
                    "completion": "activity", "wage": 12
                }
            }]
        }
    ]));
    let mut w = common::world_with(
        topo,
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        economy: true,
        ..Default::default()
    });
    w.set_economy_rules(EconomyRules {
        treasury: 50,
        tax_percent: 10.0,
        ..Default::default()
    });
    w
}

fn act(w: &mut World, actor: &str, id: &str, verb: &str, prop: &str) {
    common::run(
        w,
        actor,
        id,
        json!({"intent": {"verb": verb}, "prop_id": prop}),
    )
    .unwrap();
    common::finish(w, actor, id);
}

#[test]
fn buying_pays_price_and_taxes_and_wages_pay_from_treasury() {
    let mut w = world();
    w.set_wallet("r1", 10);
    act(&mut w, "r1", "buy", "买面包", "shop");
    assert_eq!(w.wallet("r1"), Some(5));
    assert_eq!(w.treasury(), 55);
    assert!(w.topo.props().iter().any(|p| p
        .definition
        .as_deref()
        .is_some_and(|d| d.starts_with("test:bread"))
        && w.inventory().carried_by(&p.id, "r1")));

    act(&mut w, "r1", "work", "干活", "job");
    assert_eq!(w.wallet("r1"), Some(17));
    assert_eq!(w.treasury(), 43);
}

#[test]
fn transfer_is_atomic_and_rejects_overdraft() {
    let mut w = world();
    w.set_wallet("r1", 10);
    w.transfer_money("r1", "r2", 4).unwrap();
    assert_eq!(w.wallet("r1"), Some(6));
    assert_eq!(w.wallet("r2"), Some(4));
    assert!(w.transfer_money("r1", "r2", 7).is_err());
    assert_eq!(w.wallet("r1"), Some(6));
    assert_eq!(w.wallet("r2"), Some(4));
}

#[test]
fn economy_hides_wallet_and_prices_when_flag_is_off() {
    let mut w = world();
    w.set_features(FeatureFlags::default());
    w.set_wallet("r1", 1);
    act(&mut w, "r1", "buy", "买面包", "shop");
    assert_eq!(w.wallet("r1"), Some(1));
    assert!(w.wallet_view("r1").is_none());
}

#[test]
fn admit_grants_starting_balance_only_with_economy() {
    let mut w = world();
    w.set_economy_rules(EconomyRules {
        starting_balance: 30,
        ..Default::default()
    });
    let admit = |w: &mut World, id: &str, name: &str| {
        w.admit(kernel::population::Admission {
            id,
            name,
            home: None,
            entry: Some(kernel::population::Entry {
                locale: "loc_a",
                station: None,
            }),
        })
        .unwrap();
    };
    admit(&mut w, "r3", "小满");
    assert_eq!(w.wallet("r3"), Some(30));

    // 经济关着不发初始钱包：旧档与无经济地图的行为不变。
    w.set_features(FeatureFlags::default());
    admit(&mut w, "r4", "小秋");
    assert_eq!(w.wallet("r4"), Some(0));
}
