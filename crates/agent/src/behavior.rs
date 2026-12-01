//! 行为保护：连续空动作、重复想法与后续断点共用的可存档计数。
use crate::conversation::ToolCall;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BehaviorRules {
    pub max_empty_action_rounds: u32,
    pub max_repeated_thoughts: u32,
    pub force_goal_after_idle_rounds: u32,
    pub survival_emergency_threshold: f64,
    pub survival_critical_threshold: f64,
    pub meta_learning_min_outcomes: u32,
}

impl Default for BehaviorRules {
    fn default() -> Self {
        Self {
            max_empty_action_rounds: 2,
            max_repeated_thoughts: 3,
            force_goal_after_idle_rounds: 2,
            survival_emergency_threshold: 15.0,
            survival_critical_threshold: 10.0,
            meta_learning_min_outcomes: 3,
        }
    }
}

impl BehaviorRules {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_empty_action_rounds == 0
            || self.max_repeated_thoughts == 0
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
}

impl BehaviorGuard {
    pub fn note_life_reply(
        &mut self,
        thought: &str,
        calls: &[ToolCall],
        max_repeated_thoughts: u32,
    ) -> bool {
        let idle = is_empty_action(calls);
        if idle {
            self.empty_action_rounds = self.empty_action_rounds.saturating_add(1);
        } else {
            self.empty_action_rounds = 0;
        }
        let thought = thought.trim();
        if thought.is_empty() {
            self.repeated_thought_rounds = 0;
            self.repeated_thought = None;
            return idle;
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
        idle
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
