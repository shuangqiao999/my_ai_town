//! 仓库里发布的内容能被 host 正常加载：HD-2D 地图、内置道具库、内置村民库与带注释的出厂配置。
//! 只有这些用例读真实内容，其余用例都用 tests/fixtures 下的夹具。
use crate::support::*;
use host::application::{
    COMPATIBILITY_PATH, LEGACY_PROP_CATALOG_PATH, PROP_CATALOG_PATH, SCENE_ASSETS_PATH,
};
use kernel::avatar::WalkMap;
use serde_json::{json, Value};

/// 随应用发布的内置地图和独立玩法地图。
const PUBLISHED_MAPS: [&str; 4] = [
    "data/maps/2d-town/map.json",
    "data/maps/spring-valley/map.json",
    "data/maps/broken-towers/map.json",
    "data/maps/frostlight/map.json",
];
const LIBRARY: &str = "config/resident-library";

fn published(relative: &str) -> String {
    repo_root().join(relative).to_string_lossy().into_owned()
}

/// 按 host 启动时的做法：读道具库（含地图引用的旧道具）、校验地图、编译行走地图。
fn walk_map(path: &str) -> (Value, WalkMap) {
    let doc = read_json(&repo_root().join(path));
    let catalog = host::props::PropLibrary::load(
        &published(PROP_CATALOG_PATH),
        &published(LEGACY_PROP_CATALOG_PATH),
        None,
        &doc,
    )
    .unwrap()
    .catalog;
    let validated =
        host::maps::validate(&doc, &catalog, &repo_root().join(SCENE_ASSETS_PATH)).unwrap();
    let topo = kernel::Topology::from_json(&validated.topology, &catalog).unwrap();
    let map = host::maps::walk::compile(&doc, &topo).unwrap().unwrap();
    (doc, map)
}

#[test]
fn published_maps_props_and_library_load_in_the_host() {
    for path in PUBLISHED_MAPS {
        // 二维地图：每个房间一对进出口，门两侧都有不被家具挡住的落脚点。
        let (doc, map) = walk_map(path);
        assert_eq!(
            map.portals.len(),
            doc["layout"]["spaces"].as_array().unwrap().len() * 2
        );
        for p in &map.portals {
            assert!(
                map.safe_near(&p.from, &map.obstacles).is_some(),
                "{path} {} 外侧",
                p.id
            );
            assert!(
                map.safe_near(&p.to, &map.obstacles).is_some(),
                "{path} {} 内侧",
                p.id
            );
        }
        // HD-2D 地图都能用正式道具库与村民库启动 host，村民库里的第一份模板可以加入。
        let mut town = Town::empty();
        town.write(
            "config/application.json",
            json!({
                "port":0,"topology_path":published(path),
                "prop_catalog_path":published(PROP_CATALOG_PATH),
                "legacy_prop_catalog_path":published(LEGACY_PROP_CATALOG_PATH),
                "scene_assets_path":published(SCENE_ASSETS_PATH),
                "compatibility_path":published(COMPATIBILITY_PATH),
                "resident_library_path":published(LIBRARY),
                "providers_path":"config/providers.json","credentials_path":"config/credentials.json"
            }),
        );
        town.args = map_args(&published(path));
        let mut ws = town.start();
        let library = reply(
            &mut ws,
            json!({"type":"get_resident_library","filter":{}}),
            "resident_library",
        );
        let template = library["templates"][0]["template_id"].as_str().unwrap();
        let outcome = join(&mut ws, template, None);
        assert_eq!(outcome["ok"], true, "{path}：{outcome}");
    }
}

/// 带注释的出厂配置去掉注释后必须解析得过：features 解析失败会静默退回全关，
/// behavior/growth 直接拒绝启动——注释写坏语法会悄悄改变出厂行为，这里守住。
#[test]
fn shipped_configs_parse_after_comment_stripping() {
    let stripped = |relative: &str| {
        let source = std::fs::read_to_string(repo_root().join(relative)).unwrap();
        host::config::strip_json_comments(&source)
    };
    let features: protocol::FeatureFlags =
        serde_json::from_str(&stripped("config/features.json")).unwrap();
    assert!(
        features.population_refill,
        "出厂配置开着去世自动补充人口"
    );
    let behavior: agent::behavior::BehaviorRules =
        serde_json::from_str(&stripped("config/behavior.json")).unwrap();
    behavior.validate().unwrap();
    let growth: agent::growth::GrowthRules =
        serde_json::from_str(&stripped("config/growth.json")).unwrap();
    growth.validate().unwrap();
}
