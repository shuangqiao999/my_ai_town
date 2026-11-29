//! 技能：采集和工作动作都会增长；长期不用按天亮结算衰减。
use crate::props::{Definition, InstantEffect};
use protocol::{GatherSkill, ToolKind, ToolSpec};

const SKILL_MAX: u32 = 5;
const DECAY_AFTER_MINUTES: f64 = 7.0 * 24.0 * 60.0;
const CRAFT_COST: i64 = 15;
const REPAIR_COST: i64 = 3;
const TOOL_DURABILITY: u32 = 20;

fn tool_key(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Axe => "axe",
        ToolKind::Pick => "pick",
        ToolKind::Knife => "knife",
        ToolKind::Basket => "basket",
        ToolKind::FishingRod => "fishing_rod",
    }
}

fn tool_label(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Axe => "手斧",
        ToolKind::Pick => "镐",
        ToolKind::Knife => "小刀",
        ToolKind::Basket => "篮子",
        ToolKind::FishingRod => "钓竿",
    }
}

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

    pub fn craft_tool(&mut self, actor: &str, kind: ToolKind) -> crate::error::Result<Vec<String>> {
        ensure!(
            self.features.skills,
            crate::error::KernelError::props("技能开关未开启")
        );
        if self.features.economy {
            ensure!(
                self.actors[actor].wallet >= CRAFT_COST,
                crate::error::KernelError::props("现金不足，做不了工具")
            );
        }
        let def = Definition {
            id: format!("crafted:{}", tool_key(kind)),
            version: 1,
            name: tool_label(kind).into(),
            description: "自己做的工具".into(),
            portable: true,
            stack_limit: 1,
            storage_slots: 0,
            actions: vec![],
            readable: None,
            bulletin_board: false,
            shelter: false,
            hidden: false,
            tool: Some(ToolSpec {
                kind,
                durability: TOOL_DURABILITY,
            }),
        };
        let effects = vec![InstantEffect::GiveItem {
            item: Box::new(def),
            count: 1,
        }];
        let key = format!("craft:{}:{}", actor, self.minutes.to_bits());
        self.check_made_items(actor, &effects, &key)?;
        let mut changes = self.make_things(actor, &effects, &key)?;
        if self.features.economy {
            self.actor_mut(actor).wallet -= CRAFT_COST;
            changes.push(format!("制作工具花费 {CRAFT_COST}"));
        }
        changes.push(format!("做好了一件{}", tool_label(kind)));
        Ok(changes)
    }

    pub fn repair_tool(&mut self, actor: &str, tool_id: &str) -> crate::error::Result<Vec<String>> {
        ensure!(
            self.features.skills,
            crate::error::KernelError::props("技能开关未开启")
        );
        let prop = self
            .topo
            .prop(tool_id)
            .filter(|p| !p.withdrawn)
            .ok_or_else(|| crate::error::KernelError::props("工具不存在"))?;
        let spec = prop
            .tool
            .ok_or_else(|| crate::error::KernelError::props("这件东西不是工具"))?;
        ensure!(
            self.inventory.carried_by(tool_id, actor) || self.props.owner(tool_id) == Some(actor),
            crate::error::KernelError::props("只能修自己的工具")
        );
        if self.features.economy {
            ensure!(
                self.actors[actor].wallet >= REPAIR_COST,
                crate::error::KernelError::props("现金不足，修不了工具")
            );
        }
        let left = self.props.tool_durability(tool_id, spec.durability);
        ensure!(
            left < spec.durability,
            crate::error::KernelError::props("工具不需要修理")
        );
        let name = prop.name.clone();
        self.props.set_tool_durability(tool_id, spec.durability);
        if self.features.economy {
            self.actor_mut(actor).wallet -= REPAIR_COST;
        }
        Ok(vec![format!("把{name}修好了")])
    }
}
