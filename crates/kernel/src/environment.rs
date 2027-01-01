//! 环境状态：陷阱、火、封堵、破坏和标记。
//! 这些不是叙事效果：它们会改变到达、通行、健康或道具可用性，并随世界快照保存。

use crate::error::{KernelError, Result};
use crate::state::{CharacterState, StateKind};
use crate::World;
use protocol::EventInfo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 火在没有人添柴时持续多久（模拟分钟）。
const FIRE_MINUTES: f64 = 120.0;
/// 封堵持续多久；到期自动失效，避免永久锁死地图。
const BARRICADE_MINUTES: f64 = 720.0;
/// 破坏持续多久；到期自动恢复，设施不会永久消失。
const SABOTAGE_MINUTES: f64 = 360.0;
/// 陷阱存在多久后失效，避免旧陷阱无限堆积。
const TRAP_MINUTES: f64 = 1440.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trap {
    pub id: String,
    pub locale: String,
    pub owner: String,
    pub kind: String,
    pub created_at: f64,
    pub expires_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fire {
    pub locale: String,
    pub owner: String,
    pub intensity: f64,
    pub started_at: f64,
    pub expires_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Barricade {
    pub locale: String,
    pub owner: String,
    pub created_at: f64,
    pub expires_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub locale: String,
    pub owner: String,
    pub symbol: String,
    pub created_at: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentState {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub traps: BTreeMap<String, Trap>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fires: BTreeMap<String, Fire>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub barricades: BTreeMap<String, Barricade>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub broken_props: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, Mark>,
}

impl EnvironmentState {
    pub fn is_empty(&self) -> bool {
        self.traps.is_empty()
            && self.fires.is_empty()
            && self.barricades.is_empty()
            && self.broken_props.is_empty()
            && self.marks.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrapView {
    pub id: String,
    pub locale: String,
    pub kind: String,
    pub owner: String,
    pub expires_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FireView {
    pub locale: String,
    pub owner: String,
    pub intensity: f64,
    pub expires_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarricadeView {
    pub locale: String,
    pub owner: String,
    pub expires_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkView {
    pub locale: String,
    pub owner: String,
    pub symbol: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentView {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traps: Vec<TrapView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fires: Vec<FireView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub barricades: Vec<BarricadeView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broken_props: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<MarkView>,
}

impl World {
    pub fn environment(&self) -> &EnvironmentState {
        &self.environment
    }

    /// 这个处所能不能进入。封堵到期后自动放行。
    pub fn is_barricaded(&self, locale: &str) -> bool {
        self.environment
            .barricades
            .get(locale)
            .is_some_and(|barricade| barricade.expires_at > self.minutes)
    }

    /// 这件道具是否被破坏。
    pub fn prop_broken(&self, prop: &str) -> bool {
        self.environment
            .broken_props
            .get(prop)
            .is_some_and(|until| *until > self.minutes)
    }

    pub(crate) fn place_trap(
        &mut self,
        owner: &str,
        locale: &str,
        kind: &str,
    ) -> Result<Vec<String>> {
        let id = format!(
            "trap:{}:{}",
            locale,
            (self.minutes * 1000.0) as u64 + self.environment.traps.len() as u64
        );
        self.environment.traps.insert(
            id.clone(),
            Trap {
                id: id.clone(),
                locale: locale.into(),
                owner: owner.into(),
                kind: if kind.trim().is_empty() {
                    "简易陷阱".into()
                } else {
                    kind.into()
                },
                created_at: self.minutes,
                expires_at: self.minutes + TRAP_MINUTES,
            },
        );
        let now = self.minutes;
        let place = self.topo.locale_name(locale);
        self.actor_mut(owner)
            .journal
            .record(now, format!("在{place}布置了{kind}（{id}）"));
        Ok(vec![format!("在{place}布置了陷阱")])
    }

    pub(crate) fn trigger_trap(&mut self, actor: &str, locale: &str) -> Option<String> {
        let now = self.minutes;
        let trap = self
            .environment
            .traps
            .values()
            .find(|trap| trap.locale == locale && trap.owner != actor && trap.expires_at > now)
            .cloned()?;
        self.environment.traps.remove(&trap.id);
        let name = self.actors[actor].name.clone();
        let owner_name = self
            .actors
            .get(&trap.owner)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        // 健康机制关闭时数值冻结：不扣健康、不挂伤势（与推搡、身体用途的把关一致）；
        // 陷阱照踩照消耗，只是不伤人。
        let hurt = self.actors[actor].needs.on(protocol::Need::Health);
        let lost = if hurt {
            let lost = self.actor_mut(actor).needs.lose_health(12.0);
            let _ = self.apply_condition(
                actor,
                protocol::BodyConditionKind::Injury,
                1.0,
                &format!("{}的{}", owner_name, trap.kind),
            );
            let _ = self.apply_state(
                actor,
                CharacterState::new(
                    StateKind::Injured,
                    format!("触发{}", trap.kind),
                    now,
                    Some(60.0),
                    Some(trap.owner.clone()),
                ),
            );
            lost
        } else {
            0.0
        };
        let text = if hurt {
            format!("{name}触发了{}布置的{}，受伤 {lost}", owner_name, trap.kind)
        } else {
            format!("{name}触发了{}布置的{}", owner_name, trap.kind)
        };
        self.notify(
            actor,
            if hurt {
                format!("你触发了{}，受伤 {lost}", trap.kind)
            } else {
                format!("你触发了{}", trap.kind)
            },
        );
        self.log(EventInfo::about(actor, &name), text.clone());
        Some(text)
    }

    pub(crate) fn barricade(&mut self, owner: &str, locale: &str) -> Vec<String> {
        self.environment.barricades.insert(
            locale.into(),
            Barricade {
                locale: locale.into(),
                owner: owner.into(),
                created_at: self.minutes,
                expires_at: self.minutes + BARRICADE_MINUTES,
            },
        );
        let name = self.actors[owner].name.clone();
        let text = format!("{name}封住了{}", self.topo.locale_name(locale));
        self.log(EventInfo::about(owner, &name), text.clone());
        vec![text]
    }

    pub(crate) fn start_fire(
        &mut self,
        owner: &str,
        locale: &str,
        target: Option<&str>,
    ) -> Vec<String> {
        let key = locale.to_string();
        let now = self.minutes;
        let fire = self.environment.fires.entry(key).or_insert(Fire {
            locale: locale.into(),
            owner: owner.into(),
            intensity: 1.0,
            started_at: now,
            expires_at: now + FIRE_MINUTES,
        });
        fire.intensity = (fire.intensity + 0.5).min(3.0);
        fire.expires_at = (fire.expires_at + FIRE_MINUTES / 2.0).min(now + FIRE_MINUTES * 3.0);
        let owner_name = self.actors[owner].name.clone();
        let what = target.unwrap_or("可燃物");
        let text = format!(
            "{owner_name}点燃了{}的{what}",
            self.topo.locale_name(locale)
        );
        for id in self.actor_ids() {
            if self.actors[&id].locus.locale == locale {
                self.notify(&id, "附近起火了，留在原地会持续受伤".into());
            }
        }
        self.log(EventInfo::about(owner, &owner_name), text.clone());
        vec![text]
    }

    pub(crate) fn sabotage(&mut self, owner: &str, prop: &str) -> Result<Vec<String>> {
        let name = self
            .topo
            .prop(prop)
            .map(|p| p.name.clone())
            .ok_or_else(|| KernelError::action("要破坏的道具不在眼前"))?;
        self.environment
            .broken_props
            .insert(prop.into(), self.minutes + SABOTAGE_MINUTES);
        let owner_name = self.actors[owner].name.clone();
        let text = format!("{owner_name}破坏了{name}");
        self.log(EventInfo::about(owner, &owner_name), text.clone());
        Ok(vec![format!("{name}已经损坏，暂时不能使用")])
    }

    pub(crate) fn place_mark(&mut self, owner: &str, locale: &str, symbol: &str) -> Vec<String> {
        self.environment.marks.insert(
            locale.into(),
            Mark {
                locale: locale.into(),
                owner: owner.into(),
                symbol: if symbol.trim().is_empty() {
                    "记号".into()
                } else {
                    symbol.into()
                },
                created_at: self.minutes,
            },
        );
        let name = self.actors[owner].name.clone();
        let now = self.minutes;
        let text = format!("{name}在{}留下了{}", self.topo.locale_name(locale), symbol);
        self.actor_mut(owner).journal.record(now, text.clone());
        vec![text]
    }

    /// 每次时间推进会调用：火造成持续伤害，到期环境状态自动清理。
    pub(crate) fn advance_environment(&mut self, step: f64) {
        if step <= 0.0 {
            return;
        }
        let now = self.minutes;
        let fires: Vec<Fire> = self
            .environment
            .fires
            .values()
            .filter(|fire| fire.expires_at > now)
            .cloned()
            .collect();
        for fire in fires {
            for id in self.actor_ids() {
                if self.actors[&id].locus.locale != fire.locale || self.actors[&id].needs.body.dead
                {
                    continue;
                }
                // 健康机制关闭时数值冻结：火不扣健康、不挂伤势。
                if !self.actors[&id].needs.on(protocol::Need::Health) {
                    continue;
                }
                let damage = 0.35 * fire.intensity * step;
                self.actor_mut(&id).needs.lose_health(damage);
                let injured = self.actors[&id]
                    .needs
                    .active_conditions()
                    .iter()
                    .any(|condition| condition.kind == protocol::BodyConditionKind::Injury);
                if !injured {
                    let _ =
                        self.apply_condition(&id, protocol::BodyConditionKind::Injury, 1.0, "火灾");
                }
            }
        }
        self.environment
            .fires
            .retain(|_, fire| fire.expires_at > now);
        self.environment
            .broken_props
            .retain(|_, until| *until > now);
        self.environment
            .barricades
            .retain(|_, barricade| barricade.expires_at > now);
        self.environment
            .traps
            .retain(|_, trap| trap.expires_at > now);
    }

    /// 本人能看见的环境状态。陷阱只给布置者看；火、封堵、破坏和记号是公共可见的。
    pub fn environment_view(&self, actor: &str, locale: &str) -> EnvironmentView {
        let now = self.minutes;
        let mut view = EnvironmentView::default();
        for trap in self.environment.traps.values() {
            if trap.locale == locale && trap.owner == actor && trap.expires_at > now {
                view.traps.push(TrapView {
                    id: trap.id.clone(),
                    locale: trap.locale.clone(),
                    kind: trap.kind.clone(),
                    owner: trap.owner.clone(),
                    expires_minutes: (trap.expires_at - now).max(0.0),
                });
            }
        }
        for fire in self.environment.fires.values() {
            if fire.locale == locale && fire.expires_at > now {
                view.fires.push(FireView {
                    locale: fire.locale.clone(),
                    owner: fire.owner.clone(),
                    intensity: fire.intensity,
                    expires_minutes: (fire.expires_at - now).max(0.0),
                });
            }
        }
        if let Some(barricade) = self.environment.barricades.get(locale) {
            if barricade.expires_at > now {
                view.barricades.push(BarricadeView {
                    locale: barricade.locale.clone(),
                    owner: barricade.owner.clone(),
                    expires_minutes: (barricade.expires_at - now).max(0.0),
                });
            }
        }
        for (prop, until) in &self.environment.broken_props {
            if *until > now
                && self
                    .topo
                    .prop(prop)
                    .is_some_and(|prop| prop.locale == locale)
            {
                view.broken_props.push(prop.clone());
            }
        }
        if let Some(mark) = self.environment.marks.get(locale) {
            view.marks.push(MarkView {
                locale: mark.locale.clone(),
                owner: mark.owner.clone(),
                symbol: mark.symbol.clone(),
            });
        }
        view
    }
}

/// 读档校验：环境状态只能引用存在的处所、人物和道具。
pub(crate) fn validate(
    world: &World,
    actors: &BTreeMap<String, crate::actor::Actor>,
    state: &EnvironmentState,
) -> Result<()> {
    for trap in state.traps.values() {
        if !world.topo.locales.contains_key(&trap.locale)
            || !actors.contains_key(&trap.owner)
            || !trap.created_at.is_finite()
            || !trap.expires_at.is_finite()
        {
            return Err(KernelError::snapshot("陷阱状态无效"));
        }
    }
    for fire in state.fires.values() {
        if !world.topo.locales.contains_key(&fire.locale)
            || !actors.contains_key(&fire.owner)
            || !fire.intensity.is_finite()
        {
            return Err(KernelError::snapshot("火状态无效"));
        }
    }
    for barricade in state.barricades.values() {
        if !world.topo.locales.contains_key(&barricade.locale)
            || !actors.contains_key(&barricade.owner)
        {
            return Err(KernelError::snapshot("封堵状态无效"));
        }
    }
    for prop in state.broken_props.keys() {
        if world.topo.prop(prop).is_none() {
            return Err(KernelError::snapshot("破坏状态引用了不存在的道具"));
        }
    }
    for mark in state.marks.values() {
        if !world.topo.locales.contains_key(&mark.locale) || !actors.contains_key(&mark.owner) {
            return Err(KernelError::snapshot("标记状态无效"));
        }
    }
    Ok(())
}
