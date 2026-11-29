//! 生命周期：每天增龄，成年/老年分段；到寿时按年迈死亡，沿用既有继承。
use protocol::{LifeStage, LifeView};

const CHILD_DAYS: f64 = 18.0 * 365.0;
const ELDER_DAYS: f64 = 65.0 * 365.0;
const MAX_DAYS: f64 = 90.0 * 365.0;

impl crate::World {
    pub fn life_view(&self, actor: &str) -> Option<LifeView> {
        if !self.features.lifecycle {
            return None;
        }
        let age_days = self.actors.get(actor)?.age_days;
        let stage = if age_days < CHILD_DAYS {
            LifeStage::Child
        } else if age_days < ELDER_DAYS {
            LifeStage::Adult
        } else {
            LifeStage::Elder
        };
        Some(LifeView { age_days, stage })
    }

    pub(crate) fn settle_aging(&mut self) {
        if !self.features.lifecycle {
            return;
        }
        let ids: Vec<_> = self.actors.keys().cloned().collect();
        for id in ids {
            let Some(actor) = self.actors.get_mut(&id) else {
                continue;
            };
            actor.age_days += 1.0;
            if actor.age_days < MAX_DAYS || actor.needs.body.dead {
                continue;
            }
            let was = actor.needs.abilities();
            actor.needs.health.value = 0.0;
            self.reconcile_body(&id, was, "年迈", protocol::DeathCause::default());
        }
    }
}
