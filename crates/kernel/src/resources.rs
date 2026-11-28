//! 采集：资源节点沿用道具实例与 Supply/Restock；这里只做技能、工具和产出结算。
use crate::error::{KernelError, Result};
use crate::intent::Intent;
use crate::props::InstantEffect;
use crate::{actor::Actor, topology::Topology, World};
use protocol::{ActionDraft, GatherRecipe, ToolKind};

const SKILL_MINUTES_STEP: f64 = 0.08;
const TOOL_MINUTES_FACTOR: f64 = 0.8;
const SKILL_MAX: u32 = 5;

fn recipe_of<'a>(
    topo: &'a Topology,
    node: &str,
    action_id: &str,
) -> Result<(
    &'a crate::topology::Prop,
    &'a crate::props::Action,
    &'a GatherRecipe,
)> {
    let prop = topo
        .prop(node)
        .ok_or_else(|| KernelError::props("资源节点不存在"))?;
    let action = prop
        .verbs
        .iter()
        .filter_map(|v| v.action.as_ref())
        .find(|a| a.id == action_id)
        .ok_or_else(|| KernelError::props("资源节点没有这个采集动作"))?;
    let recipe = action
        .resource
        .as_ref()
        .ok_or_else(|| KernelError::props("这个动作不是采集动作"))?;
    Ok((prop, action, recipe))
}

fn level_of(a: &Actor, recipe: &GatherRecipe) -> u32 {
    a.skills
        .get(&recipe.skill)
        .map_or(0, |skill| skill.level.min(SKILL_MAX))
}

fn tool_of<'w>(
    world: &'w World,
    actor: &str,
    tool_id: Option<&str>,
    expected: Option<ToolKind>,
) -> Result<Option<(&'w crate::topology::Prop, protocol::ToolSpec)>> {
    let Some(tool_id) = tool_id else {
        return Ok(None);
    };
    let prop = world
        .topo
        .prop(tool_id)
        .filter(|p| !p.withdrawn && !world.props.is_removed(&p.id))
        .ok_or_else(|| KernelError::props("工具不存在"))?;
    world.owner_blocks(actor, &prop.id)?;
    let spec = prop
        .tool
        .ok_or_else(|| KernelError::props("这件东西不是工具"))?;
    if expected != Some(spec.kind) {
        return Err(KernelError::props("工具种类不适合采集这个资源"));
    }
    if !world
        .inventory
        .at_hand(&world.props, actor, prop, &world.actors[actor].locus.locale)
    {
        return Err(KernelError::props("工具须在眼前或随身"));
    }
    let left = world.props.tool_durability(&prop.id, spec.durability);
    if left < 1 {
        return Err(KernelError::props("工具耐久已耗尽"));
    }
    Ok(Some((prop, spec)))
}

impl World {
    pub(crate) fn check_gather(
        &self,
        actor: &str,
        locale: &str,
        draft: &ActionDraft,
    ) -> Result<Intent> {
        let gather = draft
            .gather
            .as_ref()
            .ok_or_else(|| KernelError::props("缺少采集请求"))?;
        ensure!(
            self.features.resources,
            KernelError::props("资源采集开关未开启")
        );
        let node = draft
            .prop_id
            .as_deref()
            .ok_or_else(|| KernelError::props("采集要填资源节点 prop_id"))?;
        ensure!(
            draft.inventory.is_none()
                && draft.writing.is_none()
                && draft.recipient.is_none()
                && draft.intent.locale.is_none()
                && draft.intent.target.is_none()
                && draft.intent.duration_minutes.is_none()
                && draft.intent.until.is_none(),
            KernelError::props("采集只填 prop_id 和 gather")
        );
        let (prop, action, recipe) = recipe_of(&self.topo, node, &gather.action_id)?;
        ensure!(
            prop.locale == locale && !prop.withdrawn && !self.props.is_removed(node),
            KernelError::props("资源节点不在当前地点或已耗尽")
        );
        self.owner_blocks(actor, node)?;
        if let Some(supply) = &action.supply {
            ensure!(
                self.props.supply_remaining(node, action).unwrap_or(0) >= supply.cost,
                KernelError::props("资源节点已耗尽")
            );
        }
        let a = self
            .actors
            .get(actor)
            .ok_or_else(|| KernelError::NoSuchActor(actor.into()))?;
        ensure!(
            a.needs.can_labor(),
            KernelError::props("身体低值，不能采集")
        );
        let skill = level_of(a, recipe);
        let mut minutes = action.duration_minutes * (1.0 - f64::from(skill) * SKILL_MINUTES_STEP);
        let tool = tool_of(self, actor, gather.tool_id.as_deref(), recipe.tool)?;
        if let Some((prop, spec)) = tool {
            let left = self.props.tool_durability(&prop.id, spec.durability);
            ensure!(
                left >= recipe.tool_durability_cost.max(1),
                KernelError::props("工具耐久不足")
            );
            minutes *= TOOL_MINUTES_FACTOR;
        }
        Ok(Intent::Gather {
            prop: node.into(),
            action: action.id.clone(),
            tool: gather.tool_id.clone(),
            minutes: minutes.max(1.0),
        })
    }

    pub(crate) fn finish_gather(
        &mut self,
        actor: &str,
        draft: &ActionDraft,
    ) -> Result<Vec<String>> {
        let gather = draft
            .gather
            .as_ref()
            .ok_or_else(|| KernelError::props("缺少采集请求"))?;
        let node = draft
            .prop_id
            .clone()
            .ok_or_else(|| KernelError::props("采集要填资源节点 prop_id"))?;
        let (_, action, recipe) = recipe_of(&self.topo, &node, &gather.action_id)?;
        self.owner_blocks(actor, &node)?;
        let action = action.clone();
        let recipe = recipe.clone();
        let skill = level_of(&self.actors[actor], &recipe);
        let tool = tool_of(self, actor, gather.tool_id.as_deref(), recipe.tool)?
            .map(|(prop, spec)| (prop.id.clone(), prop.name.clone(), spec));
        let mut count = recipe.base_yield.max(1) + skill / 2;
        if tool.is_some() {
            count += (count * recipe.tool_bonus_percent).div_ceil(100);
        }
        let mut effects = action.on_complete.clone();
        let mut gave = false;
        for effect in &mut effects {
            if let InstantEffect::GiveItem { count: n, .. } = effect {
                *n = count;
                gave = true;
                break;
            }
        }
        if !gave {
            return Err(KernelError::props("资源动作没有产出物品"));
        }
        let key = format!("{}/{}@{}", node, action.id, self.minutes.to_bits());
        self.check_made_items(actor, &effects, &key)?;
        let mut changes = self.make_things(actor, &effects, &key)?;
        if let Some(supply) = &action.supply {
            let remaining = self
                .props
                .consume_supply(&node, &action, supply.cost.max(1));
            changes.push(crate::outcome::supply_used(supply.cost, remaining));
        }
        if let Some((tool_id, tool_name, spec)) = tool {
            let left = self.props.spend_tool(
                &tool_id,
                spec.durability,
                recipe.tool_durability_cost.max(1),
            );
            changes.push(format!("使用{tool_name}采集，耐久剩 {left}"));
        }
        if self.features.skills {
            let skill = self
                .actor_mut(actor)
                .skills
                .entry(recipe.skill)
                .or_default();
            skill.xp += 1;
            skill.level = (skill.xp / 3).min(SKILL_MAX);
            changes.push(format!(
                "{}经验 +1",
                crate::props::gather_skill_label(recipe.skill)
            ));
        }
        self.record_culture("labor", 0.2, None);
        Ok(changes)
    }
}
