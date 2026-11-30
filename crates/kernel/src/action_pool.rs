//! 动作目录：一个动作的稳定编号、分类、参数和可见性。
//! 这里只描述动作；真正执行仍走 `intent`、`force`、道具可供性和内核校验。

use crate::state::StateKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionCategory {
    Movement,
    Acquisition,
    Confrontation,
    Deception,
    Cooperation,
    Environment,
    Body,
    Observation,
    Social,
}

impl ActionCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movement => "movement",
            Self::Acquisition => "acquisition",
            Self::Confrontation => "confrontation",
            Self::Deception => "deception",
            Self::Cooperation => "cooperation",
            Self::Environment => "environment",
            Self::Body => "body",
            Self::Observation => "observation",
            Self::Social => "social",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionVisibility {
    Public,
    Private,
    Mixed,
}

impl ActionVisibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Mixed => "mixed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ActionCost {
    pub minutes: f64,
    pub energy: f64,
}

/// 一个动作的稳定定义。参数先用名字描述，实际 schema 仍由工具路由校验。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionDef {
    pub action_id: &'static str,
    pub category: ActionCategory,
    pub verb: &'static str,
    pub description: &'static str,
    pub params: &'static [&'static str],
    pub preconditions: &'static [&'static str],
    pub cost: ActionCost,
    pub outcome: &'static [&'static str],
    pub state_effects: &'static [StateKind],
    pub interactions: &'static [&'static str],
    pub visibility: ActionVisibility,
    pub reflection_hint: &'static str,
}

impl ActionDef {
    pub fn by_id(id: &str) -> Option<&'static Self> {
        ACTIONS.iter().find(|action| action.action_id == id)
    }

    pub fn by_verb(verb: &str) -> Option<&'static Self> {
        ACTIONS.iter().find(|action| action.verb == verb)
    }
}

const fn cost(minutes: f64, energy: f64) -> ActionCost {
    ActionCost { minutes, energy }
}

/// 阶段 1 先登记已有动作的稳定编号；新增动作在后续批次追加，不改已有编号。
pub const ACTIONS: &[ActionDef] = &[
    ActionDef {
        action_id: "goto",
        category: ActionCategory::Movement,
        verb: "前往",
        description: "移动到已知地点",
        params: &["locale", "target"],
        preconditions: &["地点已知", "能移动", "天气允许"],
        cost: cost(0.0, 0.0),
        outcome: &["位置改变"],
        state_effects: &[],
        interactions: &["到达后可接查看、交谈、道具动作"],
        visibility: ActionVisibility::Public,
        reflection_hint: "先确认目的地与当前目标一致；无目的地的移动只会浪费时间",
    },
    ActionDef {
        action_id: "stay",
        category: ActionCategory::Body,
        verb: "停留",
        description: "原地停留或坐下躺下",
        params: &["duration_minutes", "until", "target"],
        preconditions: &["能移动", "时长或结束条件合法"],
        cost: cost(0.0, 0.0),
        outcome: &["时间推进", "恢复体力和需求"],
        state_effects: &[],
        interactions: &["休息后可接观察或目标动作"],
        visibility: ActionVisibility::Public,
        reflection_hint: "有明确休息理由时使用；没有恢复需求就继续目标",
    },
    ActionDef {
        action_id: "look",
        category: ActionCategory::Observation,
        verb: "查看四周",
        description: "看清眼前地点、人和物",
        params: &[],
        preconditions: &["能行动"],
        cost: cost(3.0, 0.0),
        outcome: &["获得眼前详细情报"],
        state_effects: &[],
        interactions: &["查看后可接抢夺、交谈或移动"],
        visibility: ActionVisibility::Public,
        reflection_hint: "信息不足时先查看；已有足够信息不要重复查看",
    },
    ActionDef {
        action_id: "search",
        category: ActionCategory::Observation,
        verb: "搜寻",
        description: "在原地翻找隐藏物",
        params: &[],
        preconditions: &["能行动"],
        cost: cost(20.0, 2.0),
        outcome: &["可能找到隐藏道具"],
        state_effects: &[],
        interactions: &["找到后可接拾取或使用"],
        visibility: ActionVisibility::Public,
        reflection_hint: "怀疑有藏匿物时使用；无信息时收益低",
    },
    ActionDef {
        action_id: "hide",
        category: ActionCategory::Environment,
        verb: "藏",
        description: "把自己随身物品藏起来",
        params: &["prop_id"],
        preconditions: &["物品随身", "当前地点可放置"],
        cost: cost(2.0, 0.0),
        outcome: &["物品进入隐藏状态"],
        state_effects: &[],
        interactions: &["藏后可离开或观察"],
        visibility: ActionVisibility::Mixed,
        reflection_hint: "保护关键资源时使用；要记住位置，否则可能再也找不到",
    },
    ActionDef {
        action_id: "push",
        category: ActionCategory::Confrontation,
        verb: "推搡",
        description: "推对方一把并打断动作",
        params: &["recipient"],
        preconditions: &["对方在场", "自己相邻", "对方活着"],
        cost: cost(1.0, 5.0),
        outcome: &["对方受伤或被打断"],
        state_effects: &[StateKind::Injured],
        interactions: &["可先推搡再抢或逃"],
        visibility: ActionVisibility::Public,
        reflection_hint: "有阻止威胁或夺回物品的动机时合理；为伤害而伤害 risk=high",
    },
    ActionDef {
        action_id: "rob",
        category: ActionCategory::Acquisition,
        verb: "抢",
        description: "当面夺走对方一件物品",
        params: &["recipient", "prop_id"],
        preconditions: &["对方醒着", "相邻", "物品随身", "背包放得下"],
        cost: cost(2.0, 8.0),
        outcome: &["物品转移", "关系下降", "对方警惕"],
        state_effects: &[StateKind::Wary, StateKind::Exposed],
        interactions: &["可接快跑逃跑", "被殴打可打断"],
        visibility: ActionVisibility::Public,
        reflection_hint: "目标物品对生存或目标关键时合理；无故抢夺 risk=high",
    },
    ActionDef {
        action_id: "steal",
        category: ActionCategory::Acquisition,
        verb: "偷",
        description: "趁对方睡着或倒下拿走物品",
        params: &["recipient", "prop_id"],
        preconditions: &["对方失去行动", "相邻", "物品随身", "背包放得下"],
        cost: cost(3.0, 5.0),
        outcome: &["物品转移", "可能惊醒", "被发现则关系下降"],
        state_effects: &[StateKind::Wary],
        interactions: &["得手后接快跑或躲藏"],
        visibility: ActionVisibility::Mixed,
        reflection_hint: "没有资源动机的偷窃 risk=high；被发现后要承担报复",
    },
    ActionDef {
        action_id: "loot",
        category: ActionCategory::Acquisition,
        verb: "搜身",
        description: "拿走死者身上放得下的物品",
        params: &["recipient"],
        preconditions: &["对方死亡", "身上有物品", "背包放得下"],
        cost: cost(5.0, 6.0),
        outcome: &["物品转移"],
        state_effects: &[],
        interactions: &["可接查看或离开"],
        visibility: ActionVisibility::Public,
        reflection_hint: "有明确物资需求时使用；对同伴遗体要有关系判断",
    },
    ActionDef {
        action_id: "pick_up",
        category: ActionCategory::Acquisition,
        verb: "拾取",
        description: "把物品拿进背包",
        params: &["items"],
        preconditions: &["物品可拾取", "背包有空位"],
        cost: cost(1.0, 1.0),
        outcome: &["物品进入背包"],
        state_effects: &[],
        interactions: &["拾取后可使用或带走"],
        visibility: ActionVisibility::Public,
        reflection_hint: "为当前目标或生存携带；不要只囤积",
    },
    ActionDef {
        action_id: "drop",
        category: ActionCategory::Acquisition,
        verb: "放下",
        description: "把随身物品放到当前地点",
        params: &["items"],
        preconditions: &["物品随身"],
        cost: cost(1.0, 0.0),
        outcome: &["物品离开背包"],
        state_effects: &[],
        interactions: &["放下后可交给别人或腾出背包"],
        visibility: ActionVisibility::Public,
        reflection_hint: "背包满或需要交换时使用",
    },
    ActionDef {
        action_id: "store",
        category: ActionCategory::Acquisition,
        verb: "存放",
        description: "把物品放进容器",
        params: &["items", "container"],
        preconditions: &["物品随身", "容器可用"],
        cost: cost(1.0, 1.0),
        outcome: &["物品进入容器"],
        state_effects: &[],
        interactions: &["存放后可再接取回"],
        visibility: ActionVisibility::Public,
        reflection_hint: "保护资源或整理背包时使用",
    },
    ActionDef {
        action_id: "retrieve",
        category: ActionCategory::Acquisition,
        verb: "取回",
        description: "从容器取回物品",
        params: &["items", "container"],
        preconditions: &["容器有物品", "背包放得下"],
        cost: cost(1.0, 1.0),
        outcome: &["物品进入背包"],
        state_effects: &[],
        interactions: &["取回后可使用或带走"],
        visibility: ActionVisibility::Public,
        reflection_hint: "需要已存放的资源时使用",
    },
    ActionDef {
        action_id: "take",
        category: ActionCategory::Acquisition,
        verb: "领取",
        description: "从公共来源领取一份物品",
        params: &["source", "action", "quantity"],
        preconditions: &["来源有剩余", "背包放得下"],
        cost: cost(1.0, 1.0),
        outcome: &["物品进入背包"],
        state_effects: &[],
        interactions: &["领取后可食用或带走"],
        visibility: ActionVisibility::Public,
        reflection_hint: "出发或补给不足时领取；不要超过需要的量",
    },
    ActionDef {
        action_id: "claim",
        category: ActionCategory::Acquisition,
        verb: "认领",
        description: "认领无主物品",
        params: &["prop_id"],
        preconditions: &["物品无主", "当前地点可认领"],
        cost: cost(1.0, 0.0),
        outcome: &["获得所有权"],
        state_effects: &[],
        interactions: &["认领后可转让"],
        visibility: ActionVisibility::Public,
        reflection_hint: "有长期使用价值时认领",
    },
    ActionDef {
        action_id: "release",
        category: ActionCategory::Acquisition,
        verb: "放弃",
        description: "放弃自己物品的所有权",
        params: &["prop_id"],
        preconditions: &["物品归自己"],
        cost: cost(1.0, 0.0),
        outcome: &["物品变无主"],
        state_effects: &[],
        interactions: &["可用于交换或让步"],
        visibility: ActionVisibility::Public,
        reflection_hint: "承担不起维护成本或要交换时使用",
    },
    ActionDef {
        action_id: "transfer",
        category: ActionCategory::Acquisition,
        verb: "转让",
        description: "把物品所有权转给别人",
        params: &["prop_id", "recipient"],
        preconditions: &["物品归自己", "对方在场"],
        cost: cost(1.0, 0.0),
        outcome: &["所有权转移"],
        state_effects: &[],
        interactions: &["可作为合作或贿赂的一部分"],
        visibility: ActionVisibility::Public,
        reflection_hint: "建立关系或履行承诺时使用",
    },
];
