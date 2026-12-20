//! 按玩法与地图处境给模型的策略要点：只取稳定的世界状态，不随回合变化，保持会话前缀稳定。
use kernel::World;

/// 当前处境的策略简报（不含玩法策略；玩法简报由内核 `Rules::brief` 提供）。
pub fn situation_brief(world: &World, actor: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    if world.strangers() {
        parts
            .push("陌生环境：你只认识去过的地方和眼前的出口；先探索、问路并记住地方，再决定远行。");
    }
    if world.default_tuning().restore_scale < 1.0 {
        parts.push("资源紧缺：补给恢复有限，省着用；出远门带好干粮和水，能合作就多合作。");
    }
    let switches = world.physiology();
    if switches.fullness || switches.water {
        parts.push("身体会饿会渴：出门带吃喝，按时吃喝和休息，别硬撑。");
    }
    if world.weather().is_some() {
        parts.push("天气会变：下雨、下雪或雷暴时优先找室内或遮蔽处，出门先看天。");
    }
    if world.climate() == protocol::Climate::Tropical {
        parts.push("这里是热带气候：雨多、雷暴少，淋雨一样会湿透。");
    }
    if world.features().resources {
        parts.push("镇上有可采集的资源：看到能采的草木、材料或工具就用起来。");
    }
    if world.features().skills {
        parts.push("常见的劳动会磨炼手艺，常用的技能会越长越好。");
    }
    if world.features().economy || world.has_bank(actor) {
        parts.push("镇上有工钱和银行：打工、买卖、存取都按这里的规矩来。");
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// 完整策略要点：玩法简报（若有）加上处境简报（若有）。
pub fn strategy_brief(world: &World, actor: &str) -> Option<String> {
    let mode = world
        .game_mode_brief()
        .filter(|text| !text.trim().is_empty());
    let situation = situation_brief(world, actor).filter(|text| !text.trim().is_empty());
    match (mode, situation) {
        (Some(mode), Some(situation)) => Some(format!("{mode}\n{situation}")),
        (Some(mode), None) => Some(mode),
        (None, Some(situation)) => Some(situation),
        (None, None) => None,
    }
}
