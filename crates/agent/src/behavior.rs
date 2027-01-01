//! 行为保护：连续空动作、重复想法与后续断点共用的可存档计数。
use crate::conversation::ToolCall;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BehaviorRules {
    pub max_empty_action_rounds: u32,
    pub max_repeated_thoughts: u32,
    pub max_same_place_lookup_rounds: u32,
    pub max_reflection_retries_per_wake: u32,
    pub force_goal_after_idle_rounds: u32,
    pub survival_emergency_threshold: f64,
    pub survival_critical_threshold: f64,
    /// 元学习门槛：终身累计成功结果至少这么多次才允许二阶学习（看 lifetime_successful_outcomes）。
    pub meta_learning_min_outcomes: u32,
    /// 空闲事件门控：一次代模型推迟多少分钟。
    #[serde(default = "default_idle_gate_minutes")]
    pub idle_gate_minutes: f64,
    /// 空闲事件门控最多连续推迟几次，到了就发真请求。
    #[serde(default = "default_idle_gate_max_consecutive")]
    pub idle_gate_max_consecutive: u32,
}

fn default_idle_gate_minutes() -> f64 {
    30.0
}

fn default_idle_gate_max_consecutive() -> u32 {
    6
}

impl Default for BehaviorRules {
    fn default() -> Self {
        Self {
            max_empty_action_rounds: 2,
            max_repeated_thoughts: 3,
            max_same_place_lookup_rounds: 2,
            max_reflection_retries_per_wake: 1,
            force_goal_after_idle_rounds: 2,
            survival_emergency_threshold: 15.0,
            survival_critical_threshold: 10.0,
            meta_learning_min_outcomes: 3,
            idle_gate_minutes: default_idle_gate_minutes(),
            idle_gate_max_consecutive: default_idle_gate_max_consecutive(),
        }
    }
}

impl BehaviorRules {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_empty_action_rounds == 0
            || self.max_repeated_thoughts == 0
            || self.max_same_place_lookup_rounds == 0
            || self.max_reflection_retries_per_wake == 0
            || self.force_goal_after_idle_rounds == 0
            || self.meta_learning_min_outcomes == 0
        {
            return Err("行为保护轮数必须大于 0".into());
        }
        if !self.survival_emergency_threshold.is_finite()
            || !self.survival_critical_threshold.is_finite()
            || !(0.0..=100.0).contains(&self.survival_emergency_threshold)
            || !(0.0..=100.0).contains(&self.survival_critical_threshold)
            || self.survival_critical_threshold > self.survival_emergency_threshold
        {
            return Err("生存阈值须在 0–100，且崩溃阈值不高于紧急阈值".into());
        }
        if !self.idle_gate_minutes.is_finite() || self.idle_gate_minutes <= 0.0 {
            return Err("空闲门控时长必须大于 0 分钟".into());
        }
        if self.idle_gate_max_consecutive == 0 {
            return Err("空闲门控连续上限必须大于 0".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BehaviorGuard {
    #[serde(default)]
    pub empty_action_rounds: u32,
    #[serde(default)]
    pub repeated_thought_rounds: u32,
    #[serde(default)]
    pub same_place_lookup_rounds: u32,
    /// 原地查看/等待停滞 episode 数；只有真实行动才清零。
    #[serde(default)]
    pub stuck_episodes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup_locale: Option<String>,
    #[serde(default)]
    pub last_thoughts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeated_thought: Option<String>,
    #[serde(default)]
    pub forced_waits: u32,
    #[serde(default)]
    pub survival_priority_rounds: u32,
    #[serde(default)]
    pub goal_intent_rounds: u32,
    #[serde(default)]
    pub speech_guard_rounds: u32,
    #[serde(default)]
    pub successful_outcomes: u32,
    /// 终身累计的成功结果；元学习门槛看这个，不随整理周期清零。
    #[serde(default)]
    pub lifetime_successful_outcomes: u32,
}

impl BehaviorGuard {
    pub fn note_life_reply(
        &mut self,
        thought: &str,
        calls: &[ToolCall],
        max_repeated_thoughts: u32,
        locale: Option<&str>,
    ) -> bool {
        let idle = is_empty_action(calls);
        if idle {
            self.empty_action_rounds = self.empty_action_rounds.saturating_add(1);
        } else {
            self.empty_action_rounds = 0;
        }
        if has_progress_action(calls) {
            self.clear_lookup_loop();
        } else if is_lookup_only_action(calls) {
            let same = self
                .lookup_locale
                .as_deref()
                .is_some_and(|last| Some(last) == locale);
            if same {
                self.same_place_lookup_rounds = self.same_place_lookup_rounds.saturating_add(1);
            } else {
                self.lookup_locale = locale.map(str::to_owned);
                self.same_place_lookup_rounds = 1;
            }
        } else if !is_wait_only_action(calls) && !calls.is_empty() {
            // 未知或非行动类调用也不算进度，但保持原地锁定的连续性。
            let same = self
                .lookup_locale
                .as_deref()
                .is_some_and(|last| Some(last) == locale);
            if same {
                self.same_place_lookup_rounds = self.same_place_lookup_rounds.saturating_add(1);
            } else {
                self.lookup_locale = locale.map(str::to_owned);
                self.same_place_lookup_rounds = 1;
            }
        }
        self.note_thought(thought, max_repeated_thoughts);
        idle
    }

    pub fn clear_lookup_loop(&mut self) {
        self.same_place_lookup_rounds = 0;
        self.stuck_episodes = 0;
        self.lookup_locale = None;
    }

    /// 记录一次强制等待造成的停滞；计数保留不清零。
    pub fn note_lookup_stagnation(&mut self) -> u32 {
        self.stuck_episodes = self.stuck_episodes.saturating_add(1);
        self.stuck_episodes
    }

    pub fn lookup_locked(&self) -> bool {
        self.stuck_episodes > 0
    }

    /// 被硬门控打回的回复同样计入重复想法，避免动作拦截掩盖原地打转信号。
    pub fn note_blocked_thought(&mut self, thought: &str, max_repeated_thoughts: u32) {
        self.note_thought(thought, max_repeated_thoughts);
    }

    fn note_thought(&mut self, thought: &str, max_repeated_thoughts: u32) {
        let thought = thought.trim();
        if thought.is_empty() {
            self.repeated_thought_rounds = 0;
            self.repeated_thought = None;
            return;
        }
        let similar = self
            .last_thoughts
            .iter()
            .any(|previous| thought_similar(previous, thought));
        self.repeated_thought_rounds = if similar {
            self.repeated_thought_rounds.saturating_add(1)
        } else {
            1
        };
        if self.repeated_thought_rounds >= max_repeated_thoughts {
            self.repeated_thought = Some(thought.chars().take(60).collect());
        } else {
            self.repeated_thought = None;
        }
        self.last_thoughts.push(thought.chars().take(120).collect());
        if self.last_thoughts.len() > 3 {
            self.last_thoughts.remove(0);
        }
    }

    pub fn action_reminder(&self, rules: &BehaviorRules) -> Option<String> {
        (self.empty_action_rounds >= rules.max_empty_action_rounds
            && self.empty_action_rounds < rules.max_empty_action_rounds.saturating_add(1))
        .then(|| {
            format!(
                "你已经连续 {} 轮只有想法、没有提交任何工具调用。这一轮你必须提交至少一个工具调用（run_actions / wait_for / interact / offer_invitation / set_goal 之一）。只写想法不提交动作，等于这一轮什么都没做。",
                self.empty_action_rounds
            )
        })
    }

    pub fn force_wait(&self, rules: &BehaviorRules) -> bool {
        self.empty_action_rounds >= rules.max_empty_action_rounds.saturating_add(1)
    }

    pub fn clear_empty_actions(&mut self) {
        self.empty_action_rounds = 0;
    }

    pub fn note_forced_wait(&mut self) {
        self.forced_waits = self.forced_waits.saturating_add(1);
        self.clear_empty_actions();
    }

    pub fn repeated_reminder(&self, rules: &BehaviorRules) -> Option<String> {
        if self.repeated_thought_rounds < rules.max_repeated_thoughts {
            return None;
        }
        let summary = self.repeated_thought.as_deref()?;
        Some(format!(
            "你已经在重复同一个想法（'{summary}'）{} 次。重复同一个想法不会改变世界。这一轮你必须做点不一样的事：要么提交一个具体的工具调用，要么改变策略方向。",
            self.repeated_thought_rounds
        ))
    }

    pub fn lookup_loop_reminder(&self, rules: &BehaviorRules) -> Option<String> {
        let rounds = self.same_place_lookup_rounds;
        if self.stuck_episodes == 0 && rounds < rules.max_same_place_lookup_rounds {
            return None;
        }
        if self.stuck_episodes >= 2 {
            return Some(format!(
                "你已经进入二级停滞锁定（连续 {rounds} 轮无进展，已强制等待 {} 次）。下一轮只接受真实行动：移动、使用道具或与人交谈；查看、wait_for 和只记目标都会被拦下，直到你做出行动。",
                self.stuck_episodes
            ));
        }
        if self.stuck_episodes == 1 {
            return Some(format!(
                "你已经进入停滞锁定（连续 {rounds} 轮无进展）。下一轮必须提交真实行动：移动、使用道具、交谈或邀请；查看、wait_for 和只记目标都会被拦下，直到你做出行动。"
            ));
        }
        Some(format!(
            "你已经在同一地点连续 {rounds} 轮只做查看或思考，没有移动、使用道具或与人交谈。下一轮必须换一种做法：先移动、使用道具或交谈；继续只提交原地查看会被运行器拦下。"
        ))
    }

    pub fn lookup_loop_blocked(&self, rules: &BehaviorRules) -> bool {
        self.same_place_lookup_rounds >= rules.max_same_place_lookup_rounds || self.lookup_locked()
    }
}

/// 这一轮是否只提交了不改变世界的查看/记录类调用。
pub fn is_lookup_only_action(calls: &[ToolCall]) -> bool {
    !calls.is_empty()
        && calls.iter().all(|call| {
            call.name
                .parse::<crate::tools::ToolName>()
                .is_ok_and(crate::tools::ToolName::is_lookup)
        })
}

pub fn is_wait_only_action(calls: &[ToolCall]) -> bool {
    !calls.is_empty() && calls.iter().all(|call| call.name == "wait_for")
}

/// 真实改变世界或对他人发起动作的调用才算进度；查看、记目标、等待都不算。
pub fn has_progress_action(calls: &[ToolCall]) -> bool {
    calls.iter().any(|call| {
        call.name
            .parse::<crate::tools::ToolName>()
            .is_ok_and(crate::tools::ToolName::changes_world)
    })
}

/// 二级锁定是否允许这个调用（只准真实行动，排除与推进无关的杂项世界调用）。
pub fn is_locked_progress_action(calls: &[ToolCall]) -> bool {
    calls.iter().any(|call| {
        matches!(
            call.name.parse::<crate::tools::ToolName>(),
            Ok(crate::tools::ToolName::RunActions
                | crate::tools::ToolName::Gather
                | crate::tools::ToolName::Interact
                | crate::tools::ToolName::OfferInvitation
                | crate::tools::ToolName::ReplyInvitation
                | crate::tools::ToolName::AgreeOrally
                | crate::tools::ToolName::ModeAction)
        )
    })
}

pub fn quoted_dialogue(text: &str) -> Option<String> {
    for (open, close) in [('“', '”'), ('「', '」'), ('"', '"')] {
        let mut rest = text;
        while let Some(start) = rest.find(open) {
            let after = &rest[start + open.len_utf8()..];
            let Some(end) = after.find(close) else {
                break;
            };
            let quote = after[..end].trim();
            if quote.chars().count() >= 6 {
                return Some(quote.chars().take(60).collect());
            }
            rest = &after[end + close.len_utf8()..];
        }
    }
    None
}

pub fn has_speech_call(calls: &[ToolCall]) -> bool {
    calls.iter().any(|call| {
        call.name == "offer_invitation"
            || (call.name == "interact" && call.arguments["operation"] == "say")
    })
}

pub(crate) fn is_empty_action(calls: &[ToolCall]) -> bool {
    calls.is_empty()
        || calls.iter().all(|call| {
            call.name == "wait_for"
                && call.arguments.get("event").is_none()
                && call
                    .arguments
                    .get("minutes")
                    .and_then(serde_json::Value::as_f64)
                    .is_some_and(|minutes| minutes <= 1.0)
        })
}

fn thought_similar(a: &str, b: &str) -> bool {
    let grams = |text: &str| -> BTreeSet<(char, char)> {
        let chars: Vec<char> = text
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
            .collect();
        if chars.len() < 2 {
            return BTreeSet::new();
        }
        chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    let (a, b) = (grams(a), grams(b));
    if a.is_empty() || b.is_empty() {
        return a.is_empty() && b.is_empty();
    }
    let common = a.intersection(&b).count();
    common * 5 >= a.union(&b).count() * 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str) -> ToolCall {
        ToolCall {
            id: "c".into(),
            name: name.into(),
            arguments: json!({}),
        }
    }

    #[test]
    fn same_place_lookups_count_and_reset_on_progress_or_move() {
        let rules = BehaviorRules::default();
        let mut guard = BehaviorGuard::default();
        let observe = [call("observe")];
        guard.note_life_reply("先看看", &observe, 3, Some("loc_a"));
        assert_eq!(guard.same_place_lookup_rounds, 1);
        assert!(guard.lookup_loop_reminder(&rules).is_none());
        guard.note_life_reply("再看看", &observe, 3, Some("loc_a"));
        assert_eq!(guard.same_place_lookup_rounds, 2);
        assert!(guard.lookup_loop_reminder(&rules).is_some());
        assert!(guard.lookup_loop_blocked(&rules));
        guard.note_life_reply(
            "等一会儿",
            &[ToolCall {
                id: "w".into(),
                name: "wait_for".into(),
                arguments: json!({"minutes": 5}),
            }],
            3,
            Some("loc_a"),
        );
        assert_eq!(
            guard.same_place_lookup_rounds, 2,
            "等待不应清零原地查看计数"
        );
        assert!(guard.lookup_loop_blocked(&rules));
        assert_eq!(guard.note_lookup_stagnation(), 1);
        assert!(guard.lookup_locked());
        assert!(guard
            .lookup_loop_reminder(&rules)
            .is_some_and(|text| text.contains("锁定")));
        guard.note_life_reply("走过去", &[call("run_actions")], 3, Some("loc_a"));
        assert_eq!(guard.same_place_lookup_rounds, 0);
        assert!(!guard.lookup_loop_blocked(&rules));
        assert!(!guard.lookup_locked());
        guard.note_life_reply("看看新地方", &observe, 3, Some("loc_b"));
        assert_eq!(guard.same_place_lookup_rounds, 1);
        assert!(!guard.lookup_loop_blocked(&rules));
    }
}
