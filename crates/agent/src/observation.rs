//! 只投影本人状态、眼前对象与已知地图。观察仪的世界全貌不进入村民上下文。
use crate::{interaction, prompts, resident, AgentError};
use kernel::{
    intent::BuiltinVerb,
    props::{Action, Condition, Completion, InstantEffect},
    topology::Prop,
    world::ActKind,
    World,
};
use protocol::{
    BodyConditionKind, Exposure, FactKind, Need, NeedBand, SurvivalThreatKind,
    SurvivalThreatSeverity, SurvivalThreatView, SurvivalThreatsView, WeatherKind,
};
use serde_json::{json, Value};
use std::cmp::Ordering;

/// 建镇生成器给户外活动区域生成的落脚点编号前缀（scripts/mapgen/spatial.mjs 的 spots）。
const SPOT_PREFIX: &str = "spot_";

/// 一次观察最多带的新事件数。
const EVENTS_PER_OBSERVATION: usize = 24;
/// 事件正文进入观察时的截断长度。
pub const EVENT_TEXT_CHARS: usize = 400;

/// 补给地点最多列几条，避免把题面撑大。
const SUPPLY_HINTS_MAX: usize = 6;

/// 一类生存资源：水、食物或治疗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SupplyKind {
    Water,
    Food,
    Health,
}

impl SupplyKind {
    fn label(self) -> &'static str {
        match self {
            Self::Water => "水",
            Self::Food => "食物",
            Self::Health => "治疗",
        }
    }
}

/// 本人知道的一处补给地点。只描述现有可供性，不替谁做决定。
struct Supply {
    kind: SupplyKind,
    /// 治疗的状况；只恢复健康（不对应具体状况）时为空。
    condition: Option<BodyConditionKind>,
    locale: String,
    name: String,
    prop: String,
    verb: String,
    /// 一次动作能补多少；治疗状况（不是恢复健康）时为空。
    gain: Option<u32>,
    remaining: Option<u32>,
    /// 这个来源能领取一份带走时，来源动作和份名。
    take_action: Option<String>,
    portion: Option<String>,
    /// 有限补给还有剩；不限量或没有补给字段也算可用。
    usable: bool,
    /// 供餐时段说明；只在不限时以外的食物动作上有。
    serving: Option<String>,
    /// 完成这个动作要花多少钱：动作价按地图倍率折算；免费或经济没开时为 0。
    price: i64,
    here: bool,
    home: bool,
}

/// 完成时恢复某项需求的量；`Chance` 里的效果也算。
fn instant_restore(effect: &InstantEffect, need: Need) -> f64 {
    match effect {
        InstantEffect::Restore {
            need: restored,
            amount,
        } if *restored == need => *amount,
        InstantEffect::Chance { effects, .. } => {
            effects.iter().map(|e| instant_restore(e, need)).sum()
        }
        _ => 0.0,
    }
}

/// 一次动作能补多少：过程恢复按每分钟速率乘时长，完成时恢复直接相加。
fn restore_points(spot: &kernel::affordance::Spot, need: Need, restore_scale: f64) -> f64 {
    let rate = match need {
        Need::Water => spot.water_rate,
        Need::Fullness => spot.fullness_rate,
        Need::Health => spot.health_rate,
        Need::Energy => 0.0,
    };
    let during = rate * spot.minutes;
    let on_complete = spot.action.as_ref().map_or(0.0, |action| {
        action
            .on_complete
            .iter()
            .map(|effect| instant_restore(effect, need))
            .sum()
    });
    let scale = if matches!(need, Need::Water | Need::Fullness) {
        restore_scale
    } else {
        1.0
    };
    (during + on_complete) * scale
}

/// 动作的起始条件此刻是否满足。
fn action_available(world: &World, actor: &str, locale: &str, action: &Action) -> bool {
    action.conditions.iter().all(|condition| match condition {
        Condition::MealWindow => {
            world.topo.meals.is_empty()
                || kernel::calendar::meal_at(&world.topo.meals, world.minutes()).is_some()
        }
        Condition::OwnHome => world.actor(actor).and_then(|a| a.home.as_deref()) == Some(locale),
    })
}

/// 给动作视图补上「此刻能不能开始」和供餐时段；没有条件的动作不写。
fn with_conditions(view: &mut Value, world: &World, actor: &str, locale: &str, action: &Action) {
    if action.conditions.is_empty() {
        return;
    }
    view["available"] = json!(action_available(world, actor, locale, action));
    if action.conditions.contains(&Condition::MealWindow) {
        if let Some(serving) = serving_text(world) {
            view["serving"] = json!(serving);
        }
    }
}

/// 给动作视图补上实付价钱：价格、工资与出售价都按地图倍率折算；
/// 经济没开或动作没有这个字段时不写，模型看到的其余内容不变。
fn with_money(view: &mut Value, world: &World, action: &Action) {
    if !world.features().economy {
        return;
    }
    let rules = world.economy_rules();
    if let Some(base) = action.price {
        view["price"] = json!(rules.price(base));
    }
    if let Some(base) = action.wage {
        view["wage"] = json!(rules.price(base));
    }
    if let Some(base) = action.sell_price {
        view["sell_price"] = json!(rules.price(base));
    }
}

/// 一天内的分钟数写成 HH:MM。
fn clock_hm(minutes: f64) -> String {
    let t = kernel::time_of_day(minutes);
    format!("{:02}:{:02}", (t / 60.0) as u32, (t % 60.0) as u32)
}

/// 三餐时段说明；空餐表（测试拓扑或不限时）为空。
fn serving_text(world: &World) -> Option<String> {
    (!world.topo.meals.is_empty()).then(|| {
        world
            .topo
            .meals
            .iter()
            .map(|meal| {
                format!(
                    "{} {}–{}",
                    meal.name,
                    clock_hm(meal.start),
                    clock_hm(meal.end)
                )
            })
            .collect::<Vec<_>>()
            .join("、")
    })
}

/// 食物动作带 meal_window 条件时，给出供餐时段说明。
fn food_serving(world: &World, spot: &kernel::affordance::Spot) -> Option<String> {
    spot.action
        .as_ref()
        .filter(|action| action.conditions.contains(&Condition::MealWindow))
        .and_then(|_| serving_text(world))
}

/// 此刻这个食物动作能不能开始；不限时的动作永远能开始。
fn serving_open(world: &World, serving: Option<&str>) -> bool {
    serving.is_none()
        || world.topo.meals.is_empty()
        || kernel::calendar::meal_at(&world.topo.meals, world.minutes()).is_some()
}

/// 先当前地点，再自己的家，再公共地点，按名字排。
fn supply_order(x: &Supply, y: &Supply) -> Ordering {
    y.here
        .cmp(&x.here)
        .then(y.home.cmp(&x.home))
        .then(x.name.cmp(&y.name))
        .then(x.kind.label().cmp(y.kind.label()))
}

/// 本人知道、还有剩量的补给地点。熟悉世界看全部地点；陌生世界只看记得的地方（含家和当前地点）。
/// 跳过别人住宅和看不见的东西；这里只查现有可供性，不新增动作，也不保证去了一定有。
fn known_supplies(world: &World, actor: &str, a: &kernel::world::Actor) -> Vec<Supply> {
    let here = a.locus.locale.as_str();
    let locales: Vec<String> = match world.known_places(actor) {
        Some(places) => places.into_iter().map(|p| p.id).collect(),
        None => world.topo.places.iter().map(|p| p.locale.clone()).collect(),
    };
    let mut supplies = Vec::new();
    for locale in locales {
        let Some(place) = world.topo.place_of(&locale) else {
            continue;
        };
        let home = a.home.as_deref() == Some(locale.as_str());
        if place.residential && !home {
            continue;
        }
        for spot in world.affordances.options(&locale) {
            if !world.sees_prop(actor, &spot.prop) {
                continue;
            }
            let remaining = spot
                .action
                .as_ref()
                .and_then(|action| world.props().supply_remaining(&spot.prop, action));
            let mut push = |kind: SupplyKind, condition: Option<BodyConditionKind>| {
                let need = match kind {
                    SupplyKind::Water => Some(Need::Water),
                    SupplyKind::Food => Some(Need::Fullness),
                    SupplyKind::Health if condition.is_none() => Some(Need::Health),
                    SupplyKind::Health => None,
                };
                let gain = need.and_then(|need| {
                    let points = restore_points(spot, need, a.needs.tuning.restore_scale);
                    (points > 0.0).then(|| points.round() as u32)
                });
                let (take_action, portion) = spot
                    .action
                    .as_ref()
                    .filter(|action| action.portion_name.is_some() && action.supply.is_some())
                    .map(|action| (Some(action.id.clone()), action.portion_name.clone()))
                    .unwrap_or((None, None));
                let price = spot
                    .action
                    .as_ref()
                    .filter(|_| world.features().economy)
                    .and_then(|action| action.price)
                    .map_or(0, |base| world.economy_rules().price(base));
                supplies.push(Supply {
                    kind,
                    condition,
                    locale: locale.clone(),
                    name: place.name.clone(),
                    prop: spot.prop.clone(),
                    verb: spot.verb.clone(),
                    gain,
                    remaining,
                    take_action,
                    portion,
                    usable: remaining != Some(0),
                    serving: (kind == SupplyKind::Food)
                        .then(|| food_serving(world, spot))
                        .flatten(),
                    price,
                    here: locale == here,
                    home,
                });
            };
            if spot.restores_water() {
                push(SupplyKind::Water, None);
            }
            if spot.restores_fullness() {
                push(SupplyKind::Food, None);
            }
            if spot.restores_health() {
                push(SupplyKind::Health, None);
            }
            for condition in [
                BodyConditionKind::Injury,
                BodyConditionKind::Illness,
                BodyConditionKind::Poison,
            ] {
                if spot.cures(condition) {
                    push(SupplyKind::Health, Some(condition));
                }
            }
        }
    }
    supplies.sort_by(supply_order);
    supplies
}

/// 静态地图里的补给索引：不带剩余量、路程和此刻是否供餐（system 前缀保持稳定），
/// 只给地点、需求和动词；食物另带时段说明。
fn supply_index(world: &World, actor: &str, a: &kernel::world::Actor) -> Vec<Value> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for s in known_supplies(world, actor, a) {
        if s.remaining == Some(0) || !seen.insert((s.locale.clone(), s.kind.label())) {
            continue;
        }
        let mut view = json!({
            "need": s.kind.label(),
            "place": s.locale,
            "name": s.name,
            "verb": s.verb
        });
        if let Some(gain) = s.gain {
            view["gain"] = json!(gain);
        }
        if s.remaining.is_none() {
            view["unlimited"] = json!(true);
        }
        if let Some(take_action) = &s.take_action {
            view["take_action"] = json!(take_action);
        }
        if let Some(portion) = &s.portion {
            view["portion"] = json!(portion);
        }
        if let Some(serving) = &s.serving {
            view["serving"] = json!(serving);
        }
        if s.price > 0 {
            view["price"] = json!(s.price);
        }
        out.push(view);
        if out.len() >= SUPPLY_HINTS_MAX {
            break;
        }
    }
    out
}

/// 饥渴进入紧急或崩溃档时，把本人知道的补水/进食地点随观察发出去：需要什么、去哪、要几分钟、
/// 到了做什么。水排在食物前面；供餐中的食物优先。只补信息，去不去、怎么去仍由模型决定；
/// 不知道时给空列表，模型得自己探索。
fn survival_hints(world: &World, actor: &str, a: &kernel::world::Actor) -> Option<Value> {
    let urgent: Vec<Need> = a
        .needs
        .states()
        .into_iter()
        .filter(|state| {
            matches!(state.kind, Need::Water | Need::Fullness)
                && matches!(state.band, NeedBand::Urgent | NeedBand::Collapse)
        })
        .map(|state| state.kind)
        .collect();
    if urgent.is_empty() {
        return None;
    }
    let mut supplies: Vec<Supply> = known_supplies(world, actor, a)
        .into_iter()
        .filter(|s| match s.kind {
            SupplyKind::Water => urgent.contains(&Need::Water),
            SupplyKind::Food => urgent.contains(&Need::Fullness),
            SupplyKind::Health => false,
        })
        .collect();
    supplies.sort_by(|x, y| {
        let rank = |kind| match kind {
            SupplyKind::Water => 0,
            SupplyKind::Food => 1,
            SupplyKind::Health => 2,
        };
        rank(x.kind)
            .cmp(&rank(y.kind))
            .then(y.usable.cmp(&x.usable))
            .then_with(|| {
                if x.kind == SupplyKind::Food {
                    serving_open(world, y.serving.as_deref())
                        .cmp(&serving_open(world, x.serving.as_deref()))
                } else {
                    Ordering::Equal
                }
            })
            .then(y.gain.cmp(&x.gain))
            .then(y.here.cmp(&x.here))
            .then(y.home.cmp(&x.home))
            .then(x.name.cmp(&y.name))
    });
    let mut seen = std::collections::BTreeSet::new();
    let mut hints = Vec::new();
    for s in supplies {
        if !seen.insert((s.locale.clone(), s.kind.label())) {
            continue;
        }
        let mut hint = json!({
            "need": s.kind.label(),
            "place": s.locale,
            "prop_id": s.prop,
            "name": s.name,
            "verb": s.verb
        });
        if let Some(gain) = s.gain {
            hint["gain"] = json!(gain);
        }
        if let Some(minutes) = world.travel_minutes(actor, &s.locale) {
            hint["minutes"] = json!(minutes.round().max(0.0) as u32);
        }
        if let Some(remaining) = s.remaining {
            hint["remaining"] = json!(remaining);
        } else {
            hint["unlimited"] = json!(true);
        }
        if let Some(take_action) = &s.take_action {
            hint["take_action"] = json!(take_action);
        }
        if let Some(portion) = &s.portion {
            hint["portion"] = json!(portion);
        }
        if s.kind == SupplyKind::Food {
            if let Some(serving) = &s.serving {
                hint["open"] = json!(serving_open(world, Some(serving)));
                hint["serving"] = json!(serving);
            }
        }
        if s.price > 0 {
            hint["price"] = json!(s.price);
        }
        if s.here {
            hint["here"] = json!(true);
        }
        hints.push(hint);
        if hints.len() >= SUPPLY_HINTS_MAX {
            break;
        }
    }
    Some(json!(hints))
}

pub fn survival_emergency(
    world: &World,
    actor: &str,
    a: &kernel::world::Actor,
    rules: &crate::behavior::BehaviorRules,
) -> Option<Value> {
    let switches = world.physiology();
    let water = if switches.water {
        a.needs.water.value
    } else {
        100.0
    };
    let fullness = if switches.fullness {
        a.needs.fullness.value
    } else {
        100.0
    };
    let health = if switches.health {
        a.needs.health.value
    } else {
        100.0
    };
    let emergency = water <= rules.survival_emergency_threshold
        || fullness <= rules.survival_emergency_threshold
        || health <= 20.0;
    if !emergency {
        return None;
    }
    let critical = water <= rules.survival_critical_threshold
        || fullness <= rules.survival_critical_threshold
        || health <= 10.0;
    let water_minutes =
        (a.needs.tuning.water_decay > 0.0).then(|| (water / a.needs.tuning.water_decay).max(0.0));
    let food_minutes = (a.needs.tuning.fullness_decay > 0.0)
        .then(|| (fullness / a.needs.tuning.fullness_decay).max(0.0));
    let minutes_to_incapacitation = if health <= 10.0 {
        Some(0.0)
    } else {
        [water_minutes, food_minutes]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    };
    let nearest_water = known_supplies(world, actor, a)
        .into_iter()
        .filter(|supply| supply.kind == SupplyKind::Water && supply.usable)
        .min_by(|x, y| {
            let travel = |supply: &Supply| {
                world
                    .travel_minutes(actor, &supply.locale)
                    .unwrap_or(f64::INFINITY)
            };
            travel(x)
                .total_cmp(&travel(y))
                .then(y.here.cmp(&x.here))
                .then(y.gain.cmp(&x.gain))
        })
        .map(|supply| {
            json!({
                "place": supply.locale,
                "name": supply.name,
                "travel_minutes": world
                    .travel_minutes(actor, &supply.locale)
                    .map_or(0.0, |minutes| minutes.round().max(0.0)),
                "here": supply.here
            })
        });
    let message = format!(
        "当前水分 {water:.0}%，饱腹 {fullness:.0}%，健康 {health:.0}%。{}如果你继续当前行动，预计会来不及。",
        minutes_to_incapacitation.map_or_else(
            || "身体已接近无法行动。".into(),
            |minutes| format!("按当前消耗速度，预计 {} 分钟后进入无法行动状态。", minutes.ceil() as u64)
        )
    );
    Some(json!({
        "status": if critical { "critical" } else { "emergency" },
        "water": water,
        "fullness": fullness,
        "health": health,
        "minutes_to_incapacitation": minutes_to_incapacitation.map(|minutes| minutes.ceil()),
        "nearest_water": nearest_water,
        "message": message
    }))
}

/// 有伤病或健康危险时，列出本人知道的、能治对应状况或恢复健康的地点。
fn treatment_hints(world: &World, actor: &str, a: &kernel::world::Actor) -> Option<Value> {
    let conditions: Vec<BodyConditionKind> = a
        .needs
        .active_conditions()
        .iter()
        .map(|condition| condition.kind)
        .collect();
    let health_low = a.needs.states().into_iter().any(|state| {
        state.kind == Need::Health && matches!(state.band, NeedBand::Urgent | NeedBand::Collapse)
    });
    if conditions.is_empty() && !health_low {
        return None;
    }
    let mut supplies: Vec<Supply> = known_supplies(world, actor, a)
        .into_iter()
        .filter(|s| s.kind == SupplyKind::Health)
        .filter(|s| match s.condition {
            Some(condition) => conditions.contains(&condition),
            None => health_low,
        })
        .collect();
    supplies.sort_by(|x, y| {
        y.usable
            .cmp(&x.usable)
            .then(y.here.cmp(&x.here))
            .then(y.home.cmp(&x.home))
            .then(y.gain.cmp(&x.gain))
            .then(x.name.cmp(&y.name))
    });
    let mut seen = std::collections::BTreeSet::new();
    let mut hints = Vec::new();
    for s in supplies {
        if !seen.insert((
            s.locale.clone(),
            s.condition.map(BodyConditionKind::label).unwrap_or("健康"),
        )) {
            continue;
        }
        let mut hint = json!({
            "place": s.locale,
            "prop_id": s.prop,
            "name": s.name,
            "verb": s.verb
        });
        match s.condition {
            Some(condition) => hint["condition"] = json!(condition.label()),
            None => hint["need"] = json!("健康"),
        }
        if let Some(gain) = s.gain {
            hint["gain"] = json!(gain);
        }
        if let Some(minutes) = world.travel_minutes(actor, &s.locale) {
            hint["minutes"] = json!(minutes.round().max(0.0) as u32);
        }
        if let Some(remaining) = s.remaining {
            hint["remaining"] = json!(remaining);
        } else {
            hint["unlimited"] = json!(true);
        }
        if let Some(take_action) = &s.take_action {
            hint["take_action"] = json!(take_action);
        }
        if let Some(portion) = &s.portion {
            hint["portion"] = json!(portion);
        }
        if s.here {
            hint["here"] = json!(true);
        }
        hints.push(hint);
        if hints.len() >= SUPPLY_HINTS_MAX {
            break;
        }
    }
    Some(json!(hints))
}

fn condition_health_per_hour(kind: BodyConditionKind) -> f64 {
    // 与 kernel::physiology::condition_damage 对齐，按小时换算给模型看。
    match kind {
        BodyConditionKind::Injury => 0.03 * 60.0,
        BodyConditionKind::Illness => 0.02 * 60.0,
        BodyConditionKind::Poison => 0.12 * 60.0,
    }
}

fn treatment_targets(
    world: &World,
    actor: &str,
    a: &kernel::world::Actor,
    condition: BodyConditionKind,
) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
    let mut labels = Vec::new();
    let mut locales = Vec::new();
    let mut props = Vec::new();
    let mut verbs = Vec::new();
    for supply in known_supplies(world, actor, a)
        .into_iter()
        .filter(|supply| {
            supply.kind == SupplyKind::Health
                && supply.usable
                && supply.condition == Some(condition)
        })
    {
        let target = supply.name.clone();
        if !labels.contains(&target) {
            labels.push(target);
        }
        if !locales.contains(&supply.locale) {
            locales.push(supply.locale.clone());
        }
        if !props.contains(&supply.prop) {
            props.push(supply.prop.clone());
        }
        if !verbs.contains(&supply.verb) {
            verbs.push(supply.verb.clone());
        }
    }
    (labels, locales, props, verbs)
}

fn condition_threats(
    world: &World,
    actor: &str,
    a: &kernel::world::Actor,
    health: f64,
) -> Vec<SurvivalThreatView> {
    if !world.physiology().health {
        return Vec::new();
    }
    a.needs
        .active_conditions()
        .iter()
        .map(|condition| {
            let loss = condition_health_per_hour(condition.kind) * condition.severity;
            let severity = if health <= 50.0 {
                SurvivalThreatSeverity::Severe
            } else if condition.severity >= 1.5 || health <= 70.0 {
                SurvivalThreatSeverity::Moderate
            } else {
                SurvivalThreatSeverity::Mild
            };
            let (labels, locales, props, verbs) =
                treatment_targets(world, actor, a, condition.kind);
            SurvivalThreatView {
                kind: match condition.kind {
                    BodyConditionKind::Injury => SurvivalThreatKind::Injury,
                    BodyConditionKind::Illness => SurvivalThreatKind::Illness,
                    BodyConditionKind::Poison => SurvivalThreatKind::Poison,
                },
                severity,
                approximate: false,
                detail: format!(
                    "{}（{}），健康每小时约损失 {loss:.1} 点{}",
                    condition.kind.label(),
                    condition.source,
                    if health <= 50.0 {
                        "，健康已经明显下降"
                    } else {
                        ""
                    }
                ),
                health_loss_per_hour: Some(loss),
                eta_minutes: (severity == SurvivalThreatSeverity::Severe).then_some(0.0),
                distance: None,
                treatment: labels,
                treatment_locales: locales,
                treatment_props: props,
                treatment_verbs: verbs,
            }
        })
        .collect()
}

fn indoor_targets(world: &World, actor: &str) -> (Vec<String>, Vec<String>) {
    let Some(context) = world.weather_context(actor) else {
        return (Vec::new(), Vec::new());
    };
    (
        context
            .indoor_alternatives
            .iter()
            .map(|place| place.name.clone())
            .collect(),
        context
            .indoor_alternatives
            .iter()
            .map(|place| place.locale.clone())
            .collect(),
    )
}

fn cold_threat(world: &World, actor: &str, a: &kernel::world::Actor) -> Option<SurvivalThreatView> {
    if !world.physiology().weather {
        return None;
    }
    let context = world.weather_context(actor)?;
    if context.exposure != Exposure::Outdoor
        || !matches!(
            context.weather.kind,
            WeatherKind::Rain
                | WeatherKind::HeavyRain
                | WeatherKind::Thunderstorm
                | WeatherKind::Snow
        )
    {
        return None;
    }
    let exposure = a.needs.body.exposure[2];
    let wet = a.needs.body.wet;
    let severe = exposure >= kernel::physiology::GRACE[2] - 1e-8
        || wet >= kernel::physiology::WET_LIMIT - 1e-8;
    let (indoor, locales) = indoor_targets(world, actor);
    Some(SurvivalThreatView {
        kind: SurvivalThreatKind::Cold,
        severity: if severe {
            SurvivalThreatSeverity::Severe
        } else {
            SurvivalThreatSeverity::Moderate
        },
        approximate: !severe,
        detail: if severe {
            format!(
                "当前在{}中，身体已在失温状态，健康每小时约损失 {:.1} 点",
                context.weather.kind.label(),
                kernel::physiology::DAMAGE[2] * 60.0
            )
        } else {
            format!(
                "当前在{}中，约 {:.0} 分钟后可能进入失温；环境数据为近似",
                context.weather.kind.label(),
                (kernel::physiology::GRACE[2] - exposure).max(0.0)
            )
        },
        health_loss_per_hour: severe.then_some(kernel::physiology::DAMAGE[2] * 60.0),
        eta_minutes: severe.then_some(0.0),
        distance: None,
        treatment: indoor,
        treatment_locales: locales,
        treatment_props: Vec::new(),
        treatment_verbs: Vec::new(),
    })
}

fn danger_threat(world: &World, actor: &str, locale: &str) -> Option<SurvivalThreatView> {
    let environment = world.environment_view(actor, locale);
    let (indoor, indoor_locales) = indoor_targets(world, actor);
    if let Some(fire) = environment.fires.first() {
        let loss = 0.35 * fire.intensity * 60.0;
        return Some(SurvivalThreatView {
            kind: SurvivalThreatKind::Danger,
            severity: SurvivalThreatSeverity::Severe,
            approximate: false,
            detail: format!(
                "{}的火灾强度 {:.1}，健康每小时约损失 {loss:.1} 点",
                fire.locale, fire.intensity
            ),
            health_loss_per_hour: Some(loss),
            eta_minutes: Some(0.0),
            distance: Some(0.0),
            treatment: {
                let mut targets = vec!["离开火场".into()];
                targets.extend(indoor);
                targets
            },
            treatment_locales: indoor_locales,
            treatment_props: Vec::new(),
            treatment_verbs: Vec::new(),
        });
    }
    let context = world.weather_context(actor)?;
    (context.exposure == Exposure::Outdoor && context.weather.kind == WeatherKind::Thunderstorm)
        .then(|| SurvivalThreatView {
            kind: SurvivalThreatKind::Danger,
            severity: SurvivalThreatSeverity::Severe,
            approximate: false,
            detail: "雷暴中人在露天，随时可能被雷击或倒下".into(),
            health_loss_per_hour: None,
            eta_minutes: Some(0.0),
            distance: None,
            treatment: {
                let mut targets = vec!["进入室内或避雷处".into()];
                targets.extend(indoor);
                targets
            },
            treatment_locales: indoor_locales,
            treatment_props: Vec::new(),
            treatment_verbs: Vec::new(),
        })
}

pub fn survival_threats_block(
    world: &World,
    actor: &str,
    a: &kernel::world::Actor,
    autopilot_active: bool,
) -> Option<SurvivalThreatsView> {
    let switches = world.physiology();
    let health = if switches.health {
        a.needs.health.value
    } else {
        100.0
    };
    let mut threats = condition_threats(world, actor, a, health);
    if let Some(cold) = cold_threat(world, actor, a) {
        threats.push(cold);
    }
    if let Some(danger) = danger_threat(world, actor, &a.locus.locale) {
        threats.push(danger);
    }
    threats.sort_by_key(|threat| match threat.severity {
        SurvivalThreatSeverity::Severe => 0,
        SurvivalThreatSeverity::Moderate => 1,
        SurvivalThreatSeverity::Mild => 2,
    });
    if threats.is_empty() {
        return None;
    }
    let mut message = String::from("【生存威胁】");
    for threat in &threats {
        message.push_str(&format!(
            "\n- {}：{}，建议：{}",
            threat.kind.label(),
            threat.detail,
            if threat.treatment.is_empty() {
                "先观察并远离危险源".into()
            } else {
                threat.treatment.join("、")
            }
        ));
        if threat.approximate {
            message.push_str("（近似）");
        }
    }
    if autopilot_active {
        message.push_str("\n当前正在自动处理吃喝，其他威胁将在吃喝完成后处理。");
    }
    Some(SurvivalThreatsView {
        threats,
        autopilot_active,
        message,
    })
}

/// 不随位置变化的部分：家、已知地图与基础动作。放在 system 消息里，请求前缀保持稳定。
/// 陌生环境里已知地图随探索变化，挪进观察（known_places、exits），这里不列。
pub fn static_map(world: &World, actor: &str) -> Result<Value, AgentError> {
    let a = resident(world, actor)?;
    let basic_actions = json!([
        {"verb":"前往","parameters":prompts::GO_PARAMETERS},
        {"verb":"停留","parameters":prompts::STAY_PARAMETERS},
        {"verb":"查看四周","parameters":prompts::LOOK_PARAMETERS},
        {"verb":"搜寻","parameters":prompts::SEARCH_PARAMETERS},
        {"verb":"藏","parameters":prompts::HIDE_PARAMETERS}
    ]);
    let mut basic_actions = basic_actions;
    if world.features().ownership {
        basic_actions.as_array_mut().unwrap().push(json!({
            "verb": "认领",
            "parameters": "prop_id；放弃/转让也填 prop_id，转让再填 recipient"
        }));
    }
    if world.strangers() {
        return Ok(json!({"home": a.home, "basic_actions": basic_actions}));
    }
    let places: Vec<_> = world
        .topo
        .places
        .iter()
        .map(|p| {
            // 别人的住宅只列名字；本人的家和公共处所列那里能做的事。
            let others_home = p.residential && a.home.as_deref() != Some(p.locale.as_str());
            let verbs: Vec<&str> = if others_home {
                vec![]
            } else {
                world
                    .affordances
                    .options(&p.locale)
                    .iter()
                    .map(|s| s.verb.as_str())
                    .collect()
            };
            json!({"id":p.locale,"name":p.name,"verbs":verbs})
        })
        .collect();
    let mut map = json!({
        "home": a.home,
        "known_places": places,
        "basic_actions": basic_actions
    });
    // 补给索引单独给，避免被 known_places 的字节额度截掉；没有补给点时不写这一栏。
    let supplies = supply_index(world, actor, a);
    if !supplies.is_empty() {
        map["supply_places"] = json!(supplies);
    }
    Ok(map)
}

/// 给村民看的一组物品：同样的东西一堆只列一个编号（堆里编号最小的那件）和件数，要几件时把编号写几遍，
/// 由系统从这一堆里挑（tools 的 expand_stacks）。编号是 64 位哈希的那些年头，一堆五件就是五个
/// 七十字的编号，背包在题面里被截成开头一段（大逃杀第三局）。`detail` 时再带能拿它做的事（动作名）
/// 和书信的元数据；动作的完整说明用 inspect 看。
pub(crate) fn item_stacks<'a>(
    world: &World,
    items: impl IntoIterator<Item = &'a Prop>,
    detail: bool,
) -> Vec<Value> {
    world
        .item_stacks(items)
        .into_iter()
        .map(|stack| {
            let p = stack[0];
            let mut view = json!({"id": p.id, "name": p.name, "quantity": stack.len()});
            if detail {
                let actions: Vec<_> = p
                    .verbs
                    .iter()
                    .filter(|v| v.action.is_some())
                    .map(|v| &v.verb)
                    .collect();
                if !actions.is_empty() {
                    view["actions"] = json!(actions);
                }
                if let Some(text) = &p.readable {
                    view["readable"] = json!(text.metadata());
                }
            }
            view
        })
        .collect()
}

/// 本人背包：格数照背包算，物品一堆一条。
fn inventory_view(world: &World, actor: &str) -> Value {
    let bag = world.inventory_view(actor);
    let carried = world
        .topo
        .props()
        .iter()
        .filter(|p| !p.withdrawn && world.inventory().carried_by(&p.id, actor));
    json!({"capacity": bag.capacity, "used": bag.used, "slots": item_stacks(world, carried, true)})
}

/// 本人看得到的容器里存着的东西，一堆一条；够不着或进不了别人家时为空。
fn stored_view(world: &World, actor: &str, container: &str) -> Vec<Value> {
    let ids: std::collections::BTreeSet<String> = world
        .container_items(actor, container)
        .into_iter()
        .map(|item| item.id)
        .collect();
    item_stacks(
        world,
        world.topo.props().iter().filter(|p| ids.contains(&p.id)),
        false,
    )
}

/// 这件道具上可以领取带走的一份：动作、份名、来源还剩多少。
fn portions_view(world: &World, p: &kernel::topology::Prop) -> Vec<Value> {
    p.verbs
        .iter()
        .filter_map(|v| {
            let action = v.action.as_ref()?;
            let name = action.portion_name.as_ref()?;
            let remaining = world.props().supply_remaining(&p.id, action)?;
            Some(json!({
                "action_id": action.id,
                "name": name,
                "remaining": remaining
            }))
        })
        .collect()
}

fn prop_view(world: &World, actor: &str, p: &kernel::topology::Prop) -> Value {
    let verbs: Vec<_> = p
        .verbs
        .iter()
        .map(|v| {
            let mut view = json!({
                "verb": v.verb,
                "action_id": v.action.as_ref().map(|a| &a.id),
                "minutes": v.duration_minutes,
                "description": v.action.as_ref().map(|a| kernel::props::action_description_for(a, world.physiology())),
                "remaining": v.action.as_ref().and_then(|a| world.props().supply_remaining(&p.id, a))
            });
            if let Some(action) = &v.action {
                with_conditions(&mut view, world, actor, &p.locale, action);
                with_money(&mut view, world, action);
            }
            view
        })
        .collect();
    let mut view = json!({
        "id": p.id,
        "name": p.name,
        "portable": p.portable,
        "storage_slots": p.storage_slots,
        "stored_items": stored_view(world, actor, &p.id),
        "readable": p.readable.as_ref().map(kernel::content::Text::metadata),
        "board": p.board,
        "bulletin_board": p.bulletin_board,
        "verbs": verbs
    });
    if world.features().ownership {
        if let Some(owner) = world.props().owner(&p.id) {
            view["owner"] = json!(world.actor(owner).map_or(owner, |a| a.name.as_str()));
            view["owned_by_self"] = json!(owner == actor);
        }
    }
    let portions = portions_view(world, p);
    if !portions.is_empty() {
        view["portions"] = json!(portions);
    }
    with_description(&mut view, p);
    // 别人正在用：看得出要等，不必试了才知道（回声湾一台咖啡机三个人抢，第一个小时失败 6 次）。
    // 没人用时不带这一栏，和原来一字不差。
    let users: Vec<_> = world
        .prop_occupants(&p.id)
        .iter()
        .filter(|id| *id != actor)
        .filter_map(|id| world.actor(id))
        .map(|a| match a.current.left_text() {
            left if left.is_empty() => format!("{}正在{}", a.name, a.current.verb),
            left => format!("{}正在{}，{left}", a.name, a.current.verb),
        })
        .collect();
    if !users.is_empty() {
        view["in_use"] = json!(users.join("；"));
    }
    view
}

/// 道具定义写了说明才附带；遮蔽处另外标出。
fn with_description(view: &mut Value, p: &kernel::topology::Prop) {
    if !p.description.is_empty() {
        view["description"] = json!(p.description);
    }
    if p.shelter {
        view["shelter"] = json!(true);
    }
}

fn people_here(world: &World, actor: &str, locale: &str) -> Vec<Value> {
    world
        .actor_ids()
        .into_iter()
        .filter(|id| id != actor)
        .filter_map(|id| {
            let other = world.actor(&id)?;
            if other.locus.locale != locale || !world.can_perceive_actor(actor, &id) {
                return None;
            }
            let mut body = json!({
                "life": if other.needs.body.dead { "dead" } else { "alive" },
                "conditions": other.needs.active_conditions().iter().map(|c| c.kind).collect::<Vec<_>>(),
                "limitation": other.needs.limitation()
            });
            // 遇害的尸体看得见伤口，看不见凶手。
            if let Some(k) = &other.needs.body.killed {
                body["wound"] = json!(k.wound);
            }
            let alive = !other.needs.body.dead;
            let awake = world.awake(&id);
            let carrying = item_stacks(
                world,
                world
                    .topo
                    .props()
                    .iter()
                    .filter(|p| !p.withdrawn && world.inventory().carried_by(&p.id, &id)),
                false,
            );
            // 眼下能对他动手的方式：活人能推；身上有东西时，醒着的能抢，睡着、倒下的能偷，死了的能搜身
            let mut force = Vec::new();
            if alive {
                force.push(BuiltinVerb::Push.label());
            }
            if !carrying.is_empty() {
                force.push(if !alive {
                    BuiltinVerb::Loot.label()
                } else if awake {
                    BuiltinVerb::Rob.label()
                } else {
                    BuiltinVerb::Steal.label()
                });
            }
            let mut view = json!({
                "id": id,
                "name": other.name,
                "activity": other.current.verb,
                "available": world.actor(&id).is_some_and(|a| a.interaction_available()),
                "can_talk": world.talk_available(&id),
                "body": body
            });
            if alive && !awake {
                view["asleep"] = json!(true);
            }
            if !carrying.is_empty() {
                view["carrying"] = json!(carrying);
            }
            if !other.is_avatar() && !force.is_empty() {
                view["force_verbs"] = json!(force);
            }
            Some(view)
        })
        .collect()
}

/// 没逐条列出的更早事件并进 earlier_events：几条、其中几句是交谈、从几点到几点。`skipped` 是
/// （时刻，是不是交谈），按时间先后；已有的 earlier_events 比它们更早，起点不变，别的栏目留着。
pub(crate) fn note_earlier(view: &mut Value, skipped: impl IntoIterator<Item = (f64, bool)>) {
    let earlier = &view["earlier_events"];
    let mut omitted = earlier["omitted"].as_u64().unwrap_or(0);
    let mut speech = earlier["speech"].as_u64().unwrap_or(0);
    let mut from = earlier["from"].as_str().map(str::to_owned);
    let mut to = None;
    for (at, said) in skipped {
        omitted += 1;
        speech += u64::from(said);
        from.get_or_insert_with(|| kernel::clock_string(at));
        to = Some(at);
    }
    if let Some(to) = to {
        let earlier = &mut view["earlier_events"];
        earlier["omitted"] = json!(omitted);
        earlier["speech"] = json!(speech);
        earlier["from"] = json!(from);
        earlier["to"] = json!(kernel::clock_string(to));
    }
}

/// 略过的交谈是和谁、在哪：醒来知道「刚才在哪、和谁聊了多久」，原话要时再 recall。
fn chat_partners(
    world: &World,
    actor: &str,
    skipped: &[protocol::WorldFact],
) -> (Vec<String>, Vec<String>) {
    let (mut with, mut places) = (Vec::new(), Vec::new());
    for event in skipped.iter().filter(|e| e.kind == FactKind::Speech) {
        let speaker = event.objects.first().filter(|id| *id != actor);
        if let Some(other) = speaker.and_then(|id| world.actor(id)) {
            if !with.contains(&other.name) {
                with.push(other.name.clone());
            }
        }
        for object in event
            .objects
            .iter()
            .filter(|o| world.topo.locales.contains_key(*o))
        {
            let name = world.topo.locale_name(object);
            if !places.contains(&name) {
                places.push(name);
            }
        }
    }
    (with, places)
}

/// 随时间和位置变化的部分：新事件、身体、眼前道具与人、互动。
///
/// 新事件积压多时只列最近的：交谈轮次不推进生活这边的游标（runtime/chat.rs），聊得久，攒下的多是
/// 聊天里听过的台词。从最早的一页页补看，醒来就活在几十分钟前（回声湾：到了灯塔还以为在老屋，一起聊
/// 过的小满落后两个多小时）。更早的只在 earlier_events 里报条数和时间段，游标照样到最新；原话照样进
/// 记忆（memory 有自己的进度），可以 recall。通知例外，照常列出。
pub fn observe(world: &World, actor: &str, after: u64) -> Result<(Value, u64), AgentError> {
    let a = resident(world, actor)?;
    let unread = a.journal.events_after(after);
    let cursor = unread.last().map_or(after, |event| event.event_id);
    let (older, recent) = unread.split_at(unread.len().saturating_sub(EVENTS_PER_OBSERVATION));
    let events: Vec<_> = older
        .iter()
        .filter(|event| event.kind == FactKind::Notice)
        .chain(recent)
        .map(|event| {
            let mut event = event.clone();
            event.text = event.text.chars().take(EVENT_TEXT_CHARS).collect();
            event
        })
        .collect();
    let props: Vec<_> = world
        .topo
        .props()
        .iter()
        .filter(|p| p.locale == a.locus.locale && !p.withdrawn && world.sees_prop(actor, &p.id))
        .map(|p| prop_view(world, actor, p))
        .collect();
    let remaining = match &a.current.kind {
        ActKind::Travel { journey, .. } => format!(
            "去{}，{}",
            world.topo.locale_name(&journey.dest_locale),
            a.current.left_text()
        ),
        _ => a.current.left_text(),
    };
    let interactions: Vec<_> = world
        .interactions()
        .for_actor(actor)
        .iter()
        .map(|i| interaction::observation(world, actor, i))
        .collect();
    let perceived = world.perceived_actors(actor);
    let heard = world.heard_actors(actor);
    let unseen = heard.iter().filter(|id| !perceived.contains(id)).count();
    let light = world.light_level(actor);
    let mut value = json!({
        "actor_id": actor,
        "perception": {
            "light": light.as_str(),
            "exposure": world.exposure_at(actor)
        },
        "environment": world.weather_context(actor),
        "inventory": inventory_view(world, actor),
        "sim_minutes": world.minutes(),
        "clock": world.clock(),
        "revision": a.actions.revision,
        "locale": a.locus.locale,
        "location": world.topo.locale_name(&a.locus.locale),
        "needs": needs_for_model(a),
        "body": world.body_view(actor),
        "current": {
            "verb": a.current.verb,
            "description": a.current.content_label(),
            "remaining": remaining
        },
        "visible_props": props,
        "people_here": people_here(world, actor, &a.locus.locale),
        "events": events,
        "event_cursor": cursor,
        "interactions": interactions,
        "nearby_chats": world.nearby_chats(actor),
    });
    if world.features().survival_threats_observation {
        if let Some(block) = survival_threats_block(world, actor, a, false) {
            value["survival_threats_block"] = serde_json::to_value(block)
                .map_err(|error| AgentError::Context(error.to_string()))?;
        }
    }
    if world.features().growth_permission_guard {
        let invitations: Vec<_> = world
            .interactions()
            .for_actor(actor)
            .into_iter()
            .filter_map(|item| {
                let status = match item.status {
                    protocol::InteractionStatus::Offered
                        if world.oral_agreement(&item.id).is_some() =>
                    {
                        "oral_agreement"
                    }
                    protocol::InteractionStatus::Offered => "pending",
                    protocol::InteractionStatus::Running
                    | protocol::InteractionStatus::Succeeded => "accepted",
                    protocol::InteractionStatus::Declined => "declined",
                    protocol::InteractionStatus::Expired => "expired",
                    _ => return None,
                };
                Some(json!({
                    "invitation_id": item.id,
                    "type": item.kind.label(),
                    "from": item.initiator,
                    "from_name": world.actor(&item.initiator).map(|a| &a.name),
                    "to": item.partner,
                    "to_name": world.actor(&item.partner).map(|a| &a.name),
                    "status": status,
                    "note": if status == "oral_agreement" {
                        "对方在对话中表示同意，但还不是系统接受；需要被邀请者调用 reply_invitation"
                    } else if status == "pending" {
                        "邀请还没有被正式回应"
                    } else {
                        ""
                    }
                }))
            })
            .collect();
        if !invitations.is_empty() {
            value["pending_invitations"] = json!(invitations);
        }
    }
    if unseen > 0 {
        value["nearby_sounds"] = json!({
            "unseen": unseen,
            "hint": "附近有看不清或躲着的人，只能听到动静"
        });
    }
    let offers = world.social_offers_for(actor);
    if !offers.is_empty() {
        value["social_offers"] = json!(offers
            .iter()
            .map(|offer| json!({
                "id": offer.id,
                "from": offer.from,
                "from_name": world.actor(&offer.from).map(|a| &a.name),
                "kind": offer.kind.as_str(),
                "label": offer.kind.label(),
                "terms": offer.terms,
                "expires_minutes": (offer.expires_at - world.minutes()).max(0.0)
            }))
            .collect::<Vec<_>>());
    }
    let alliances = world.alliances_for(actor);
    if !alliances.is_empty() {
        value["alliances"] = json!(alliances
            .iter()
            .map(|alliance| json!({
                "id": alliance.id,
                "members": alliance.members.iter().filter_map(|id| world.actor(id).map(|a| json!({"id":a.id,"name":a.name}))).collect::<Vec<_>>(),
                "terms": alliance.terms
            }))
            .collect::<Vec<_>>());
    }
    let promises = world.promises_for(actor);
    if !promises.is_empty() {
        value["promises"] = json!(promises
            .iter()
            .map(|promise| json!({
                "id": promise.id,
                "from": promise.from,
                "to": promise.to,
                "content": promise.content,
                "due_clock": promise.due_clock,
                "status": promise.status.as_str()
            }))
            .collect::<Vec<_>>());
    }
    let environment = world.environment_view(actor, &a.locus.locale);
    if environment != Default::default() {
        value["environment_state"] = json!(environment);
    }
    if !a.states.is_empty() {
        value["states"] = json!(a
            .states
            .iter()
            .map(|state| json!({
                "kind": state.kind.as_str(),
                "label": state.kind.label(),
                "source": state.source,
                "target": state.target,
                "remaining_minutes": state.remaining_minutes(world.minutes()),
                "magnitude": state.magnitude,
                "visibility": state.kind.visibility().as_str(),
                "blocks_action": state.kind.blocks_action(),
            }))
            .collect::<Vec<_>>());
    }
    note_earlier(
        &mut value,
        older
            .iter()
            .filter(|event| event.kind != FactKind::Notice)
            .map(|event| (event.at, event.kind == FactKind::Speech)),
    );
    let (with, places) = chat_partners(world, actor, older);
    if !with.is_empty() {
        value["earlier_events"]["with"] = json!(with);
    }
    if !places.is_empty() {
        value["earlier_events"]["places"] = json!(places);
    }
    // 建镇时生成的落脚点（水边、东头……）：停留时 target 填它的 id 就走过去
    let spots: Vec<_> = world
        .topo
        .stations
        .values()
        .filter(|s| s.locale == a.locus.locale && s.id.starts_with(SPOT_PREFIX))
        .map(|s| json!({"id": s.id, "name": s.name}))
        .collect();
    if !spots.is_empty() {
        value["spots"] = json!(spots);
    }
    // 玩法（潮水圈……）：开着的世界才有这一栏，键名是玩法的名字；没开时观察和原来一字不差
    if let Some(context) = world.game_mode_context(actor) {
        value[context.key()] = json!(context);
    }
    // 陌生环境：记得的地方和眼前出去的路随探索变，跟着观察走（没变时按慢变字段省略）
    if let Some(known) = world.known_places(actor) {
        value["known_places"] = json!(known);
    }
    if let Some(exits) = world.exits(actor) {
        value["exits"] = json!(exits);
    }
    // 饥渴进入紧急档：把知道的补水/进食地点随观察发出去。只补信息，走不走由本人决定。
    if let Some(hints) = survival_hints(world, actor, a) {
        value["survival_hints"] = hints;
    }
    // 受伤、疾病、中毒或健康危险：列出能治的地方。
    if let Some(hints) = treatment_hints(world, actor, a) {
        value["treatment_hints"] = hints;
    }
    if world.features().resources {
        let nodes: Vec<_> = world
            .topo
            .props()
            .iter()
            .filter(|p| p.locale == a.locus.locale && !p.withdrawn && world.sees_prop(actor, &p.id))
            .filter_map(|p| {
                let (action, recipe) = p
                    .verbs
                    .iter()
                    .filter_map(|v| v.action.as_ref())
                    .find_map(|action| action.resource.as_ref().map(|r| (action, r)))?;
                let remaining = world.props().supply_remaining(&p.id, action)?;
                Some(protocol::ResourceNodeView {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    kind: recipe.resource,
                    locale: p.locale.clone(),
                    remaining,
                    capacity: action
                        .supply
                        .as_ref()
                        .map_or(remaining, |supply| supply.initial),
                    actions: p
                        .verbs
                        .iter()
                        .filter(|v| v.action.as_ref().is_some_and(|a| a.resource.is_some()))
                        .map(|v| v.verb.clone())
                        .collect(),
                    skill: Some(recipe.skill),
                    tool: recipe.tool,
                    owner: world
                        .props()
                        .owner(&p.id)
                        .and_then(|id| world.actor(id))
                        .map(|a| a.name.clone()),
                })
            })
            .collect();
        if !nodes.is_empty() {
            value["resource_nodes"] = json!(nodes);
        }
        if world.features().skills && !a.skills.is_empty() {
            value["skills"] = json!(a
                .skills
                .iter()
                .map(|(skill, level)| json!({
                    "skill": skill,
                    "level": level.level,
                    "xp": level.xp
                }))
                .collect::<Vec<_>>());
        }
        let tools: Vec<_> = world
            .topo
            .props()
            .iter()
            .filter(|p| world.inventory().carried_by(&p.id, actor))
            .filter_map(|p| {
                let tool = p.tool?;
                Some(json!({
                    "id": p.id,
                    "name": p.name,
                    "kind": tool.kind,
                    "durability": world.props().tool_durability(&p.id, tool.durability),
                    "max_durability": tool.durability
                }))
            })
            .collect();
        if !tools.is_empty() {
            value["tools"] = json!(tools);
        }
    }
    let relationships = world.relationship_views(actor);
    if !relationships.is_empty() {
        value["relationships"] = json!(relationships);
    }
    if let Some(emotions) = world.emotion_view(actor) {
        value["emotions"] = json!(emotions);
    }
    let conflicts = world.conflict_views(actor);
    if !conflicts.is_empty() {
        value["conflicts"] = json!(conflicts);
    }
    if let Some(culture) = world.culture_view() {
        value["culture"] = json!(culture);
    }
    if let Some(wallet) = world.wallet_view(actor) {
        value["wallet"] = json!(wallet);
    }
    if let Some(bank) = world.bank_view(actor) {
        value["bank"] = json!(bank);
    }
    let loans = world.loan_contracts(actor);
    if !loans.is_empty() {
        value["loans"] = json!(loans);
    }
    let owned = world.owned_props(actor);
    if !owned.is_empty() {
        value["owned_props"] = json!(owned);
    }
    if let Some(life) = world.life_view(actor) {
        value["life"] = json!(life);
    }
    let employments = world.employment_contracts(actor);
    if !employments.is_empty() {
        value["employments"] = json!(employments);
    }
    let leases = world.lease_contracts(actor);
    if !leases.is_empty() {
        value["leases"] = json!(leases);
    }
    Ok((value, cursor))
}

pub fn inspect(world: &World, actor: &str, id: &str) -> Result<Value, AgentError> {
    resident(world, actor)?;
    if let Some(item) = world.interactions().of(actor, id) {
        return Ok(json!({"interaction":interaction::observation(world,actor,item)}));
    }
    if let Some(prop) = world
        .topo
        .props()
        .iter()
        .find(|p| p.id == id && world.can_access_prop(actor, p))
    {
        let switches = world.physiology();
        let actions: Vec<_> = prop
            .verbs
            .iter()
            .filter_map(|v| {
                let spot = world.affordances.for_prop(&prop.id, &v.verb)?;
                let mut action = json!({
                    "verb": v.verb,
                    "action_id": v.action.as_ref().map(|a| &a.id),
                    "description": v.action.as_ref().map(|a| kernel::props::action_description_for(a, switches)),
                    "minimum_minutes": spot.minutes,
                    "remaining": v.action.as_ref().and_then(|a| world.props().supply_remaining(&prop.id, a)),
                    "labor": spot.labor
                });
                // 关掉的生理项不出现在村民能看到的数值里。
                for (on, key, rate) in [
                    (switches.fullness, "fullness_per_minute", spot.fullness_rate),
                    (switches.energy, "energy_per_minute", spot.energy_rate),
                    (switches.water, "water_per_minute", spot.water_rate),
                    (switches.health, "health_per_minute", spot.health_rate),
                ] {
                    if on {
                        action[key] = json!(rate);
                    }
                }
                if let Some(definition) = &v.action {
                    with_conditions(&mut action, world, actor, &prop.locale, definition);
                    with_money(&mut action, world, definition);
                }
                Some(action)
            })
            .collect();
        let mut view = json!({
            "at": world.minutes(),
            "prop_id": prop.id,
            "portable": prop.portable,
            "stored_items": stored_view(world, actor, &prop.id),
            "location": world.inventory().location(&prop.id),
            "locale": prop.locale,
            "readable": prop.readable.as_ref().map(kernel::content::Text::metadata),
            "board": prop.board,
            "actions": actions,
            "occupants": world.prop_occupants(&prop.id)
        });
        let portions = portions_view(world, prop);
        if !portions.is_empty() {
            view["portions"] = json!(portions);
        }
        with_description(&mut view, prop);
        return Ok(view);
    }
    let known = world
        .known_places(actor)
        .is_none_or(|list| list.iter().any(|p| p.id == id));
    if let Some(place) = world.topo.places.iter().find(|p| p.locale == id && known) {
        return Ok(json!({"at":world.minutes(),"place_id":id,"name":place.name}));
    }
    Err(AgentError::NotFound(
        "对象不在眼前，也不属于已知地图".into(),
    ))
}

/// 给模型看的需求：名字、数值、档位与说明。需求种类只给前端判断用，不进观察，
/// 模型看到的内容与加这个字段之前相同。
fn needs_for_model(a: &kernel::world::Actor) -> Vec<Value> {
    a.needs
        .states()
        .into_iter()
        .map(|n| json!({"need": n.need, "value": n.value, "band": n.band, "text": n.text}))
        .collect()
}

pub struct AutopilotSupply {
    pub locale: String,
    pub prop_id: String,
    pub verb: String,
    pub here: bool,
}

pub fn autopilot_supply(
    world: &World,
    actor: &str,
    a: &kernel::world::Actor,
    need: Need,
) -> Option<AutopilotSupply> {
    let kind = match need {
        Need::Water => SupplyKind::Water,
        Need::Fullness => SupplyKind::Food,
        _ => return None,
    };
    known_supplies(world, actor, a)
        .into_iter()
        .filter(|supply| supply.kind == kind && supply.usable)
        // 买不起的补给不去：自动吃喝也不花超出余额的钱。
        .filter(|supply| supply.price <= a.wallet.max(0))
        .filter(|supply| {
            supply.kind != SupplyKind::Food || serving_open(world, supply.serving.as_deref())
        })
        .filter(|supply| world.travel_minutes(actor, &supply.locale).is_some())
        .min_by(|x, y| {
            let travel = |supply: &Supply| {
                world
                    .travel_minutes(actor, &supply.locale)
                    .unwrap_or(f64::INFINITY)
            };
            travel(x)
                .total_cmp(&travel(y))
                .then(y.here.cmp(&x.here))
                .then(y.gain.cmp(&x.gain))
        })
        .map(|supply| AutopilotSupply {
            locale: supply.locale,
            prop_id: supply.prop,
            verb: supply.verb,
            here: supply.here,
        })
}

/// 睡觉自动航路的床：完成方式是睡觉的道具。先看当前地点，再自己家，
/// 再其他记得的地方（不进别人家）；同档取路程最近的。没有可用的床返回 None。
pub fn autopilot_sleep(
    world: &World,
    actor: &str,
    a: &kernel::world::Actor,
) -> Option<AutopilotSupply> {
    let here = a.locus.locale.as_str();
    let locales: Vec<String> = match world.known_places(actor) {
        Some(places) => places.into_iter().map(|p| p.id).collect(),
        None => world.topo.places.iter().map(|p| p.locale.clone()).collect(),
    };
    let mut best: Option<((bool, bool, f64), AutopilotSupply)> = None;
    for locale in locales {
        let home = a.home.as_deref() == Some(locale.as_str());
        if !home && world.topo.place_of(&locale).is_some_and(|p| p.residential) {
            continue;
        }
        let Some(travel) = world.travel_minutes(actor, &locale) else {
            continue;
        };
        for spot in world.affordances.options(&locale) {
            if !world.sees_prop(actor, &spot.prop) {
                continue;
            }
            let Some(action) = spot.action.as_ref() else {
                continue;
            };
            if action.completion != Completion::Sleep {
                continue;
            }
            if world.props().supply_remaining(&spot.prop, action) == Some(0) {
                continue;
            }
            let at_home_here = locale == here;
            let key = (!at_home_here, !home, travel);
            if best.as_ref().is_none_or(|(best_key, _)| key < *best_key) {
                best = Some((
                    key,
                    AutopilotSupply {
                        locale: locale.clone(),
                        prop_id: spot.prop.clone(),
                        verb: spot.verb.clone(),
                        here: at_home_here,
                    },
                ));
            }
        }
    }
    best.map(|(_, supply)| supply)
}
