//! 社会契约：结盟、谈判、承诺和背叛留下的状态。
//! 模型只能提出和接受，不能替别人答应；所有改变都经过这里写入世界快照。

use crate::error::{KernelError, Result};
use crate::state::{CharacterState, StateKind};
use crate::World;
use protocol::EventInfo;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 一条社会提议未回应多久作废（模拟分钟）。
pub const OFFER_MINUTES: f64 = 600.0;
/// 同一个世界保留多少条已结束的承诺与提议，避免 world.json 越长越大。
const SOCIAL_HISTORY_LIMIT: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocialOfferKind {
    Ally,
    Negotiate,
}

impl SocialOfferKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ally => "ally",
            Self::Negotiate => "negotiate",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ally => "结盟",
            Self::Negotiate => "谈判",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SocialOffer {
    pub id: String,
    pub from: String,
    pub to: String,
    pub kind: SocialOfferKind,
    pub terms: String,
    pub created_at: f64,
    pub expires_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alliance {
    pub id: String,
    pub members: BTreeSet<String>,
    pub terms: String,
    pub created_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromiseStatus {
    Active,
    Kept,
    Broken,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Promise {
    pub id: String,
    pub from: String,
    pub to: String,
    pub content: String,
    pub created_at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_clock: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_minutes: Option<f64>,
    pub status: PromiseStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<f64>,
}

impl PromiseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Kept => "kept",
            Self::Broken => "broken",
            Self::Expired => "expired",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "进行中",
            Self::Kept => "已履行",
            Self::Broken => "已违背",
            Self::Expired => "已过期",
        }
    }
}

/// 把 `D2 14:00` 换成世界分钟；格式不对时拒绝。
pub(crate) fn parse_due_clock(text: &str) -> Result<f64> {
    let parsed = text.strip_prefix('D').and_then(|s| {
        let (day, time) = s.split_once(' ')?;
        let (hour, minute) = time.split_once(':')?;
        Some((
            day.parse::<u32>().ok()?,
            hour.parse::<u32>().ok()?,
            minute.parse::<u32>().ok()?,
        ))
    });
    match parsed {
        Some((day, hour, minute)) if day > 0 && hour < 24 && minute < 60 && day <= 100_000 => {
            Ok((day as f64 - 1.0) * crate::DAY + hour as f64 * 60.0 + minute as f64)
        }
        _ => Err(KernelError::action(
            "due_clock 须写成 D日数 HH:MM，例如 D2 14:00",
        )),
    }
}

impl World {
    pub fn social_offer(&self, id: &str) -> Option<&SocialOffer> {
        self.social_offers.get(id)
    }

    /// 发给某个人的、还没过期且还没回应的提议。
    pub fn social_offers_for(&self, actor: &str) -> Vec<SocialOffer> {
        self.social_offers
            .values()
            .filter(|offer| offer.to == actor && offer.expires_at > self.minutes)
            .cloned()
            .collect()
    }

    /// 本人参与的所有联盟。
    pub fn alliances_for(&self, actor: &str) -> Vec<Alliance> {
        self.alliances
            .values()
            .filter(|alliance| alliance.members.contains(actor))
            .cloned()
            .collect()
    }

    /// 本人许下或收到的仍在进行的承诺。
    pub fn promises_for(&self, actor: &str) -> Vec<Promise> {
        self.promises
            .values()
            .filter(|promise| {
                promise.status == PromiseStatus::Active
                    && (promise.from == actor || promise.to == actor)
            })
            .cloned()
            .collect()
    }

    pub fn alliance_with(&self, a: &str, b: &str) -> Option<&Alliance> {
        self.alliances
            .values()
            .find(|alliance| alliance.members.contains(a) && alliance.members.contains(b))
    }

    pub(crate) fn offer_alliance(&mut self, from: &str, to: &str, terms: &str) -> Result<String> {
        if let Some(existing) = self.alliance_with(from, to) {
            return Err(KernelError::action(format!(
                "你们已经结盟（{}）",
                existing.id
            )));
        }
        if self.social_offers.values().any(|offer| {
            offer.from == from && offer.to == to && offer.kind == SocialOfferKind::Ally
        }) {
            return Err(KernelError::action("已经发出过结盟请求，等对方回应"));
        }
        let id = format!(
            "offer:{}:{}:{}",
            from,
            (self.minutes * 1000.0) as u64,
            self.social_offers.len() + 1
        );
        let offer = SocialOffer {
            id: id.clone(),
            from: from.into(),
            to: to.into(),
            kind: SocialOfferKind::Ally,
            terms: terms.into(),
            created_at: self.minutes,
            expires_at: self.minutes + OFFER_MINUTES,
        };
        self.social_offers.insert(id.clone(), offer);
        self.notify(
            to,
            format!(
                "{}想和你结盟：{}。用 run_actions 的 accept_social 或 reject_social 回应",
                self.actors[from].name,
                if terms.is_empty() {
                    "共同目标和分工"
                } else {
                    terms
                }
            ),
        );
        wlog(
            self,
            from,
            format!(
                "{}向{}提出结盟：{}",
                self.actors[from].name,
                self.actors[to].name,
                if terms.is_empty() {
                    "共同目标和分工"
                } else {
                    terms
                }
            ),
            true,
        );
        Ok(id)
    }

    pub(crate) fn offer_negotiation(
        &mut self,
        from: &str,
        to: &str,
        terms: &str,
    ) -> Result<String> {
        let id = format!(
            "offer:{}:{}:{}",
            from,
            (self.minutes * 1000.0) as u64,
            self.social_offers.len() + 1
        );
        let offer = SocialOffer {
            id: id.clone(),
            from: from.into(),
            to: to.into(),
            kind: SocialOfferKind::Negotiate,
            terms: terms.into(),
            created_at: self.minutes,
            expires_at: self.minutes + OFFER_MINUTES,
        };
        self.social_offers.insert(id.clone(), offer);
        self.notify(
            to,
            format!(
                "{}想和你谈条件：{}。用 run_actions 的 accept_social 或 reject_social 回应",
                self.actors[from].name,
                if terms.is_empty() {
                    "交换与配合"
                } else {
                    terms
                }
            ),
        );
        wlog(
            self,
            from,
            format!(
                "{}向{}提出谈判：{}",
                self.actors[from].name,
                self.actors[to].name,
                if terms.is_empty() {
                    "交换与配合"
                } else {
                    terms
                }
            ),
            true,
        );
        Ok(id)
    }

    pub(crate) fn accept_social_offer(&mut self, actor: &str, id: &str) -> Result<Vec<String>> {
        let offer = self
            .social_offers
            .get(id)
            .cloned()
            .ok_or_else(|| KernelError::action("没有这项约定，可能已过期"))?;
        if offer.to != actor {
            return Err(KernelError::action("这项约定不是发给你的"));
        }
        if offer.expires_at <= self.minutes {
            self.social_offers.remove(id);
            return Err(KernelError::action("这项约定已经过期"));
        }
        self.social_offers.remove(id);
        let from_name = self.actors[&offer.from].name.clone();
        let to_name = self.actors[&offer.to].name.clone();
        match offer.kind {
            SocialOfferKind::Ally => {
                let alliance = Alliance {
                    id: format!(
                        "alliance:{}:{}:{}",
                        offer.from,
                        offer.to,
                        self.alliances.len() + 1
                    ),
                    members: [offer.from.clone(), offer.to.clone()].into(),
                    terms: offer.terms.clone(),
                    created_at: self.minutes,
                };
                let alliance_id = alliance.id.clone();
                self.alliances.insert(alliance_id.clone(), alliance);
                self.adjust_relationship(&offer.from, &offer.to, 8.0, 12.0, 0.0);
                self.adjust_relationship(&offer.to, &offer.from, 8.0, 12.0, 0.0);
                self.notify(&offer.from, format!("{to_name}答应了结盟"));
                self.notify(&offer.to, format!("你答应了和{from_name}结盟"));
                wlog(
                    self,
                    &offer.from,
                    format!("{from_name}和{to_name}结成了联盟"),
                    true,
                );
                Ok(vec![format!(
                    "和{from_name}结盟（{alliance_id}）：{}",
                    if offer.terms.is_empty() {
                        "共同目标和分工"
                    } else {
                        &offer.terms
                    }
                )])
            }
            SocialOfferKind::Negotiate => {
                self.adjust_relationship(&offer.from, &offer.to, 3.0, 5.0, 0.0);
                self.adjust_relationship(&offer.to, &offer.from, 3.0, 5.0, 0.0);
                self.notify(&offer.from, format!("{to_name}接受了你的条件"));
                self.notify(&offer.to, format!("你接受了{from_name}的条件"));
                wlog(
                    self,
                    &offer.from,
                    format!("{from_name}和{to_name}谈成了条件"),
                    true,
                );
                Ok(vec![format!(
                    "和{from_name}谈成：{}",
                    if offer.terms.is_empty() {
                        "交换与配合"
                    } else {
                        &offer.terms
                    }
                )])
            }
        }
    }

    pub(crate) fn reject_social_offer(&mut self, actor: &str, id: &str) -> Result<Vec<String>> {
        let offer = self
            .social_offers
            .get(id)
            .cloned()
            .ok_or_else(|| KernelError::action("没有这项约定，可能已过期"))?;
        if offer.to != actor {
            return Err(KernelError::action("这项约定不是发给你的"));
        }
        self.social_offers.remove(id);
        let name = self.actors[&offer.from].name.clone();
        self.adjust_relationship(&offer.from, &offer.to, -2.0, -3.0, 0.0);
        self.notify(
            &offer.from,
            format!("{}没有答应你的提议", self.actors[actor].name),
        );
        self.notify(actor, format!("你拒绝了{name}的提议"));
        let kind = offer.kind.label();
        wlog(
            self,
            actor,
            format!("{}拒绝了{}的{kind}", self.actors[actor].name, name),
            false,
        );
        Ok(vec![format!("拒绝了{name}的{kind}")])
    }

    pub(crate) fn make_promise(
        &mut self,
        from: &str,
        to: &str,
        content: &str,
        due_clock: Option<&str>,
    ) -> Result<Vec<String>> {
        if content.trim().is_empty() {
            return Err(KernelError::action("承诺内容不能为空"));
        }
        let due_minutes = due_clock.map(parse_due_clock).transpose()?;
        if due_minutes.is_some_and(|due| due <= self.minutes) {
            return Err(KernelError::action("承诺期限必须晚于当前时刻"));
        }
        let id = format!(
            "promise:{}:{}:{}",
            from,
            (self.minutes * 1000.0) as u64,
            self.promises.len() + 1
        );
        self.promises.insert(
            id.clone(),
            Promise {
                id: id.clone(),
                from: from.into(),
                to: to.into(),
                content: content.into(),
                created_at: self.minutes,
                due_clock: due_clock.map(str::to_owned),
                due_minutes,
                status: PromiseStatus::Active,
                ended_at: None,
            },
        );
        self.notify(to, format!("{}答应你：{content}", self.actors[from].name));
        wlog(
            self,
            from,
            format!(
                "{}向{}承诺：{content}",
                self.actors[from].name, self.actors[to].name
            ),
            false,
        );
        Ok(vec![format!("向{}承诺：{content}", self.actors[to].name)])
    }

    pub(crate) fn betray_alliance(
        &mut self,
        actor: &str,
        target: &str,
        method: &str,
    ) -> Result<Vec<String>> {
        let alliance = self
            .alliance_with(actor, target)
            .cloned()
            .ok_or_else(|| KernelError::action("你们没有联盟，无法背叛"))?;
        self.alliances.remove(&alliance.id);
        let actor_name = self.actors[actor].name.clone();
        let target_name = self.actors[target].name.clone();
        self.adjust_relationship(target, actor, -35.0, -45.0, 12.0);
        self.add_grievance(target, actor, 35.0, "盟友背叛");
        self.adjust_emotions_with_reason(target, -20.0, 30.0, 0.0, "盟友背叛");
        self.apply_state(
            target,
            CharacterState::new(
                StateKind::Wary,
                format!("{actor_name}背叛"),
                self.minutes,
                Some(180.0),
                Some(actor.into()),
            ),
        )?;
        self.notify(target, format!("{actor_name}背叛了联盟：{method}"));
        for member in &alliance.members {
            if member != actor && member != target {
                self.notify(member, format!("{actor_name}背叛了和{target_name}的联盟"));
            }
        }
        wlog(
            self,
            actor,
            format!("{actor_name}背叛了{target_name}的联盟：{method}"),
            true,
        );
        Ok(vec![format!("背叛了{target_name}：{method}")])
    }

    /// 承诺到期：没履行的记为过期，并让双方都感到失信。
    pub(crate) fn expire_promises(&mut self) {
        let now = self.minutes;
        let expired: Vec<Promise> = self
            .promises
            .values()
            .filter(|p| {
                p.status == PromiseStatus::Active && p.due_minutes.is_some_and(|due| due <= now)
            })
            .cloned()
            .collect();
        for mut promise in expired {
            promise.status = PromiseStatus::Expired;
            promise.ended_at = Some(now);
            let from_name = self.actors.get(&promise.from).map(|a| a.name.clone());
            let to_name = self.actors.get(&promise.to).map(|a| a.name.clone());
            self.promises.insert(promise.id.clone(), promise.clone());
            if let (Some(from_name), Some(to_name)) = (from_name, to_name) {
                self.adjust_relationship(&promise.to, &promise.from, -6.0, -10.0, 1.0);
                self.notify(
                    &promise.from,
                    format!("你答应{to_name}的事到期了：{}", promise.content),
                );
                self.notify(
                    &promise.to,
                    format!("{from_name}答应你的事到期了：{}", promise.content),
                );
                wlog(
                    self,
                    &promise.from,
                    format!(
                        "{from_name}答应{to_name}的事到期未履行：{}",
                        promise.content
                    ),
                    false,
                );
            }
        }
        if self.promises.len() > SOCIAL_HISTORY_LIMIT {
            let extra: Vec<String> = self
                .promises
                .values()
                .filter(|p| p.status != PromiseStatus::Active)
                .map(|p| p.id.clone())
                .take(self.promises.len() - SOCIAL_HISTORY_LIMIT)
                .collect();
            for id in extra {
                self.promises.remove(&id);
            }
        }
        self.social_offers.retain(|_, offer| offer.expires_at > now);
    }
}

fn wlog(world: &mut World, actor: &str, text: String, public: bool) {
    if public {
        let name = world.actors[actor].name.clone();
        world.log(EventInfo::about(actor, &name), text);
    } else {
        let now = world.minutes;
        world.actor_mut(actor).journal.record(now, text);
    }
}

/// 读档校验：契约只引用存在的人，成员集合和状态合法。
pub(crate) fn validate(
    actors: &BTreeMap<String, crate::actor::Actor>,
    alliances: &BTreeMap<String, Alliance>,
    promises: &BTreeMap<String, Promise>,
    offers: &BTreeMap<String, SocialOffer>,
) -> Result<()> {
    for (id, alliance) in alliances {
        if id != &alliance.id || alliance.members.len() < 2 || !alliance.created_at.is_finite() {
            return Err(KernelError::snapshot("联盟状态无效"));
        }
        if alliance
            .members
            .iter()
            .any(|member| !actors.contains_key(member))
        {
            return Err(KernelError::snapshot("联盟引用了不存在的村民"));
        }
    }
    for (id, promise) in promises {
        if id != &promise.id
            || !actors.contains_key(&promise.from)
            || !actors.contains_key(&promise.to)
            || promise.from == promise.to
            || promise.content.trim().is_empty()
            || !promise.created_at.is_finite()
        {
            return Err(KernelError::snapshot("承诺状态无效"));
        }
    }
    for (id, offer) in offers {
        if id != &offer.id
            || !actors.contains_key(&offer.from)
            || !actors.contains_key(&offer.to)
            || offer.from == offer.to
            || !offer.created_at.is_finite()
            || !offer.expires_at.is_finite()
        {
            return Err(KernelError::snapshot("社会提议状态无效"));
        }
    }
    Ok(())
}
