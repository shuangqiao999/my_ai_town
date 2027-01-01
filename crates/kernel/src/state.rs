//! 人物状态：由动作、事件或环境施加，带来源和到期时间。
//! 这里只保存状态和判定辅助，不决定谁该做什么。

use crate::error::{KernelError, Result};
use crate::World;
use serde::{Deserialize, Serialize};

/// 状态种类。新增状态先加在这里，旧存档靠 `serde(default)` 读成空列表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateKind {
    Deceived,
    Stunned,
    Exposed,
    Hidden,
    Fleeing,
    Injured,
    Wary,
    OffGuard,
    PlayingDead,
}

/// 谁看得到这个状态。私密状态只进本人观察，混合状态只在被发现后公开。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateVisibility {
    Private,
    Public,
    Mixed,
}

impl StateVisibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Public => "public",
            Self::Mixed => "mixed",
        }
    }
}

impl StateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deceived => "deceived",
            Self::Stunned => "stunned",
            Self::Exposed => "exposed",
            Self::Hidden => "hidden",
            Self::Fleeing => "fleeing",
            Self::Injured => "injured",
            Self::Wary => "wary",
            Self::OffGuard => "off_guard",
            Self::PlayingDead => "playing_dead",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Deceived => "被迷惑",
            Self::Stunned => "眩晕",
            Self::Exposed => "暴露",
            Self::Hidden => "躲藏",
            Self::Fleeing => "逃跑",
            Self::Injured => "受伤",
            Self::Wary => "警惕",
            Self::OffGuard => "破绽",
            Self::PlayingDead => "装死",
        }
    }

    pub fn visibility(self) -> StateVisibility {
        match self {
            Self::Deceived | Self::Hidden | Self::Wary | Self::OffGuard => StateVisibility::Private,
            Self::PlayingDead => StateVisibility::Mixed,
            Self::Stunned | Self::Exposed | Self::Fleeing | Self::Injured => {
                StateVisibility::Public
            }
        }
    }

    /// 这个状态是否让本人无法提交新动作。
    pub fn blocks_action(self) -> bool {
        matches!(self, Self::Stunned | Self::PlayingDead)
    }
}

/// 一个实际挂在人物身上的状态。`target` 是关系对象，例如对某人的警惕。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterState {
    pub kind: StateKind,
    /// 产生状态的动作或事件，写入观察和角色卡时保留。
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub started_at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<f64>,
    #[serde(default = "one")]
    pub magnitude: f64,
}

fn one() -> f64 {
    1.0
}

impl CharacterState {
    pub fn new(
        kind: StateKind,
        source: impl Into<String>,
        started_at: f64,
        duration_minutes: Option<f64>,
        target: Option<String>,
    ) -> Self {
        Self {
            kind,
            source: source.into(),
            target,
            started_at,
            expires_at: duration_minutes.map(|m| started_at + m),
            magnitude: 1.0,
        }
    }

    pub fn expired_at(&self, now: f64) -> bool {
        self.expires_at.is_some_and(|at| now >= at)
    }

    pub fn remaining_minutes(&self, now: f64) -> Option<f64> {
        self.expires_at.map(|at| (at - now).max(0.0))
    }

    /// 状态对某个动作成功率的修正。具体动作只读这里，不各自发明魔数。
    pub fn success_bonus(&self, action_id: &str) -> f64 {
        match self.kind {
            StateKind::Deceived if matches!(action_id, "snatch" | "rob") => 0.30,
            StateKind::Injured if matches!(action_id, "sprint" | "strike") => -0.20,
            StateKind::Wary if matches!(action_id, "deceive") => -0.30,
            StateKind::Fleeing if matches!(action_id, "sprint") => 0.20,
            StateKind::OffGuard if matches!(action_id, "snatch" | "strike") => 0.20,
            _ => 0.0,
        }
    }

    pub fn validate(&self, now: f64) -> Result<()> {
        if self.source.trim().is_empty()
            || self.source.chars().count() > 80
            || !self.started_at.is_finite()
            || self.started_at > now
            || !self.magnitude.is_finite()
            || self.magnitude < 0.0
        {
            return Err(KernelError::snapshot("人物状态来源、时间或幅度无效"));
        }
        if let Some(at) = self.expires_at {
            if !at.is_finite() || at <= self.started_at {
                return Err(KernelError::snapshot("人物状态到期时间无效"));
            }
        }
        Ok(())
    }
}

impl World {
    /// 本人当前状态；没有本人时返回空表。
    pub fn states(&self, actor: &str) -> &[CharacterState] {
        self.actor(actor).map_or(&[], |a| a.states.as_slice())
    }

    /// 挂载或覆盖同一目标上的同类状态。动作实现只调用这一个入口。
    pub fn apply_state(&mut self, actor: &str, state: CharacterState) -> Result<()> {
        state.validate(self.minutes)?;
        let a = self
            .actors
            .get_mut(actor)
            .ok_or_else(|| KernelError::NoSuchActor(actor.into()))?;
        a.states
            .retain(|old| !(old.kind == state.kind && old.target == state.target));
        a.states.push(state);
        a.states.sort_by_key(|s| (s.kind, s.target.clone()));
        // 16 是防病态堆积的兜底（按 (kind,target) 去重后，9 种状态要挂满多个不同
        // 目标才可能触顶；到期清理每拍都在跑）。触顶时逐出排序首项，属兜底而非策略。
        if a.states.len() > 16 {
            a.states.remove(0);
        }
        Ok(())
    }

    /// 移除已经到期的状态；模拟循环每拍调用。
    pub(crate) fn expire_states(&mut self) {
        let now = self.minutes;
        for actor in self.actors.values_mut() {
            actor.states.retain(|state| !state.expired_at(now));
        }
    }
}
