//! 腾退住宅（vacate_home）：只有去世的居民能腾退；腾退后住宅回到可分配的空房，新人住得进；
//! 遗体留在世界里，登记与世界的住宅要同步清空才过存档校验（host 负责，这里只管内核这一半）。
use crate::common;
use kernel::{
    population::{Admission, Entry},
    World,
};
use serde_json::json;

/// 甲地设为可分配住宅；甲住进甲地，从乙地入口来。
fn settled_world() -> World {
    let topo = common::topology(&common::two_places_json(|data| {
        data["places"][0]["residential"] = json!(true);
    }));
    let mut w = World::new(topo, 0.0, common::need_rules());
    w.admit(Admission {
        id: "a",
        name: "甲",
        home: Some("loc_a"),
        entry: Some(Entry {
            locale: "loc_b",
            station: None,
        }),
    })
    .unwrap();
    w
}

fn die(w: &mut World, id: &str) {
    // 直接设身体数值即结算：健康归零当场死亡。
    w.set_body_values(id, None, None, None, Some(0.0)).unwrap();
    assert!(w.actor(id).unwrap().needs.body.dead);
}

#[test]
fn only_the_dead_vacate_and_the_vacated_home_becomes_assignable() {
    let mut w = settled_world();
    assert!(w.homes().iter().any(|h| h.locale == "loc_a" && h.occupant.as_deref() == Some("a")));

    // 活人、不存在的人都不腾退。
    assert!(w.vacate_home("a").is_err());
    assert!(w.vacate_home("nobody").is_err());

    die(&mut w, "a");
    w.vacate_home("a").unwrap();
    let a = w.actor("a").unwrap();
    assert!(a.home.is_none(), "遗体留在世界里，只是家空了");
    assert!(
        w.homes()
            .iter()
            .any(|h| h.locale == "loc_a" && h.occupant.is_none()),
        "腾出来的住宅回到可分配的空房"
    );
    // 没有住宅可腾退了。
    assert!(w.vacate_home("a").is_err());

    // 空房分给新人：同样的入住检查这次要过。
    w.admit(Admission {
        id: "b",
        name: "乙",
        home: Some("loc_a"),
        entry: Some(Entry {
            locale: "loc_b",
            station: None,
        }),
    })
    .unwrap();
    assert_eq!(w.actor("b").unwrap().home.as_deref(), Some("loc_a"));
}
