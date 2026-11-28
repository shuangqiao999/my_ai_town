//! 技能：采集和工作动作都会增长；长期不用按天亮结算衰减。
use protocol::GatherSkill;

const SKILL_MAX: u32 = 5;
const DECAY_AFTER_MINUTES: f64 = 7.0 * 24.0 * 60.0;

impl crate::World {
    pub(crate) fn gain_skill(&mut self, actor: &str, skill: GatherSkill) -> Option<String> {
        if !self.features.skills {
            return None;
        }
        let now = self.minutes;
        let entry = self.actor_mut(actor).skills.entry(skill).or_default();
        entry.xp += 1;
        entry.level = (entry.xp / 3).min(SKILL_MAX);
        entry.last_used = now;
        Some(format!(
            "{}经验 +1",
            crate::props::gather_skill_label(skill)
        ))
    }

    pub(crate) fn decay_skills(&mut self) {
        if !self.features.skills {
            return;
        }
        let now = self.minutes;
        for a in self.actors.values_mut() {
            for level in a.skills.values_mut() {
                if level.last_used > 0.0 && now - level.last_used > DECAY_AFTER_MINUTES {
                    level.xp = level.xp.saturating_sub(1);
                    level.level = (level.xp / 3).min(SKILL_MAX);
                    level.last_used = now;
                }
            }
            a.skills.retain(|_, level| level.xp > 0);
        }
    }
}
