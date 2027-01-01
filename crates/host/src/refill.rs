//! 自动补充人口（population_refill 开关）：有人去世后，从村民库再请一位入住，
//! 活人数不超过建镇以来的最高值（Population::peak_population）。死者住宅先腾退给新人；
//! 玩法进行中不补。补充复用加入事务：腾房、安置、登记会话与人口在一个事务里，存盘失败整体回滚。
use crate::{
    join::JoinRequest,
    network::{broadcast, Clients},
    transaction::Abort,
};
use host::population::living_count;
use protocol::{ModelChoice, ResidentTemplate, ServerMsg};
use std::collections::BTreeSet;

impl crate::runtime::Runtime {
    /// 一拍检查一次：开关开着、世界就绪、没有玩法在跑、世界在走，且活人少于峰值时才补。
    /// 规则不通过（没有可用模板、没有空房）属正常状态，静默跳过下一拍再试；存盘失败才报。
    pub(crate) fn refill_population(&mut self, clients: &Clients) {
        if !self.world.features().population_refill
            || !self.world_settings.ready()
            || self.world.game_mode().is_some()
            || self.speed <= 0.0
        {
            return;
        }
        let living = living_count(&self.world);
        if living >= self.population.peak_population as usize {
            return;
        }
        let Some(template) = self.refill_template() else {
            return;
        };
        // 空房：现有空置的，或死者腾退后空出来的；一处也没有时不必开工。
        let homes = self.world.homes();
        let vacancy = homes.is_empty()
            || homes.iter().any(|h| match &h.occupant {
                None => true,
                Some(occupant) => self
                    .world
                    .actor(occupant)
                    .is_some_and(|a| a.needs.body.dead),
            });
        if !vacancy {
            return;
        }
        let (template_id, template_version, name) =
            (template.template_id.clone(), template.version, template.fields.name.trim().to_string());
        let req = JoinRequest {
            op_id: format!(
                "refill-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ),
            world_id: self.population.world_id.clone(),
            template_id,
            template_version,
            name,
            // 不指定住宅：腾退后按地点表顺序分下一处空房。
            home: None,
            // 模型沿用村里还在用的；都没有时先不绑，玩家选了模型再行动。
            model: self.refill_model(),
            persona: None,
        };
        let print = req.fingerprint();
        let earlier = self.world.take_events();
        self.driver.dispatch(&self.world, earlier, clients);
        let result = self.transact(|rt| -> Result<protocol::JoinOutcome, String> {
            // 死者住宅腾退：登记与世界两边同时置空，新人才能住进空出来的房子。
            let deceased: Vec<String> = rt
                .population
                .residents
                .iter()
                .filter(|(id, r)| {
                    r.home.is_some()
                        && rt
                            .world
                            .actor(id)
                            .is_some_and(|a| a.needs.body.dead)
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in &deceased {
                rt.world.vacate_home(id).map_err(|e| e.to_string())?;
                if let Some(registration) = rt.population.residents.get_mut(id) {
                    registration.home = None;
                }
            }
            let plan = rt.plan_join(&req)?;
            rt.admit(&plan, &req, print).map_err(|e| e.to_string())
        });
        match result {
            Ok(outcome) => {
                let placed = self.world.take_events();
                self.driver.dispatch(&self.world, placed, clients);
                println!("[host] {}", outcome.message);
                broadcast(clients, &ServerMsg::ResidentJoined { outcome });
                broadcast(clients, &self.population_msg());
            }
            Err(aborted) => {
                if let Abort::SaveFailed(error) = &aborted.cause {
                    eprintln!(
                        "[host] 补充人口失败，已回滚：{error}{}",
                        aborted.leftover_note()
                    );
                }
            }
        }
    }

    /// 可用的模板：没有收进村民库、任何登记（含已去世的）都没在用、姓名不与世界里的人冲突。
    fn refill_template(&self) -> Option<&ResidentTemplate> {
        let taken: BTreeSet<String> = self
            .world
            .actor_ids()
            .into_iter()
            .filter_map(|id| self.world.actor(&id).map(|a| a.name.trim().to_string()))
            .collect();
        self.library
            .all()
            .filter(|t| !t.archived)
            .filter(|t| self.population.joined_from(&t.template_id).is_none())
            .find(|t| !taken.contains(t.fields.name.trim()))
    }

    /// 新人跟着村里还在用的模型：第一个现在就能用的绑定；都没有时不绑。
    fn refill_model(&self) -> Option<ModelChoice> {
        self.population
            .ordered()
            .into_iter()
            .filter(|r| {
                self.world
                    .actor(&r.id)
                    .is_some_and(|a| !a.needs.body.dead)
            })
            .filter_map(|r| r.model_binding.clone())
            .find(|choice| self.settings.missing_model(Some(choice)).is_none())
    }
}

