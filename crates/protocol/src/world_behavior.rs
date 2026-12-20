//! 世界级行为倾向：玩家通过世界观把自定义规范变成结构化行为规则。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldTendency {
    Forbid,
    Default,
    Allow,
    Encourage,
}

impl Default for WorldTendency {
    fn default() -> Self {
        Self::Default
    }
}

impl WorldTendency {
    pub fn label(self) -> &'static str {
        match self {
            Self::Forbid => "禁止",
            Self::Default => "默认",
            Self::Allow => "允许",
            Self::Encourage => "鼓励",
        }
    }

    pub fn is_forbidden(self) -> bool {
        self == Self::Forbid
    }

    pub fn is_allowed(self) -> bool {
        matches!(self, Self::Allow | Self::Encourage)
    }

    pub fn is_encouraged(self) -> bool {
        self == Self::Encourage
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldRisk {
    SelfFirst,
    Balanced,
    Bold,
}

impl Default for WorldRisk {
    fn default() -> Self {
        Self::Balanced
    }
}

impl WorldRisk {
    pub fn label(self) -> &'static str {
        match self {
            Self::SelfFirst => "自保优先",
            Self::Balanced => "平衡",
            Self::Bold => "冒险",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldBehavior {
    /// 打架、推搡、威胁、挑战、勒索等肢体/正面对抗。
    pub conflict: WorldTendency,
    /// 辱骂、挑衅等言语攻击。
    pub insult: WorldTendency,
    /// 抢夺、偷窃、搜身、勒索财物等财产侵犯。
    pub property: WorldTendency,
    /// 欺骗、挑拨、造谣、背叛等权谋手段。
    pub deception: WorldTendency,
    /// 表白、拥抱、安慰、道歉、和解、结交等亲密与修复行为。
    pub romance: WorldTendency,
    /// 对风险和安全的态度；不改变身体与世界机制。
    pub risk: WorldRisk,
}

impl Default for WorldBehavior {
    fn default() -> Self {
        Self {
            conflict: WorldTendency::Default,
            insult: WorldTendency::Default,
            property: WorldTendency::Default,
            deception: WorldTendency::Default,
            romance: WorldTendency::Default,
            risk: WorldRisk::Balanced,
        }
    }
}

impl WorldBehavior {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn conflict_allowed(&self) -> bool {
        !self.conflict.is_forbidden()
    }

    pub fn conflict_actively_allowed(&self) -> bool {
        self.conflict.is_allowed()
    }

    pub fn conflict_encouraged(&self) -> bool {
        self.conflict.is_encouraged()
    }

    pub fn insult_allowed(&self) -> bool {
        !self.insult.is_forbidden() && self.conflict_allowed()
    }

    pub fn insult_actively_allowed(&self) -> bool {
        self.insult.is_allowed()
    }

    pub fn property_allowed(&self) -> bool {
        !self.property.is_forbidden() && self.conflict_allowed()
    }

    pub fn property_actively_allowed(&self) -> bool {
        self.property.is_allowed()
    }

    pub fn deception_allowed(&self) -> bool {
        !self.deception.is_forbidden()
    }

    pub fn deception_actively_allowed(&self) -> bool {
        self.deception.is_allowed()
    }

    pub fn romance_allowed(&self) -> bool {
        !self.romance.is_forbidden()
    }

    pub fn romance_actively_allowed(&self) -> bool {
        self.romance.is_allowed()
    }

    pub fn bold(&self) -> bool {
        self.risk == WorldRisk::Bold
    }

    pub fn self_first(&self) -> bool {
        self.risk == WorldRisk::SelfFirst
    }
}
