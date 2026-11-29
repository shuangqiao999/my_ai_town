//! 产权：认领、放弃和在场转让。归属按道具实例记，开关关闭时完全不参与校验。
use crate::error::{KernelError, Result};
use crate::intent::{BuiltinVerb, Intent};
use protocol::ActionDraft;

pub(crate) const CLAIM_MINUTES: f64 = 2.0;

fn claimable(prop: &crate::topology::Prop) -> bool {
    prop.portable
        || prop
            .verbs
            .iter()
            .filter_map(|v| v.action.as_ref())
            .any(|a| a.resource.is_some())
}

impl crate::World {
    pub(crate) fn owner_blocks(&self, actor: &str, prop: &str) -> Result<()> {
        if !self.features.ownership {
            return Ok(());
        }
        if let Some(owner) = self.props.owner(prop) {
            ensure!(
                owner == actor || self.lease_allows(actor, prop),
                KernelError::props("这件东西归别人所有，先征得同意")
            );
        }
        Ok(())
    }

    pub(crate) fn check_claim(&self, actor: &str, draft: &ActionDraft) -> Result<Intent> {
        ensure!(
            self.features.ownership,
            KernelError::props("产权开关未开启")
        );
        let verb = BuiltinVerb::parse(&draft.intent.verb)
            .filter(|v| {
                matches!(
                    v,
                    BuiltinVerb::Claim | BuiltinVerb::Release | BuiltinVerb::Transfer
                )
            })
            .ok_or_else(|| KernelError::props("不是产权动作"))?;
        ensure!(
            draft.inventory.is_none()
                && draft.writing.is_none()
                && draft.intent.locale.is_none()
                && draft.intent.target.is_none()
                && draft.intent.until.is_none()
                && draft.intent.duration_minutes.is_none(),
            KernelError::props("产权动作只填写 prop_id、recipient 和动作词")
        );
        let prop_id = draft
            .prop_id
            .as_deref()
            .ok_or_else(|| KernelError::props("产权动作要填道具编号"))?;
        let prop = self
            .topo
            .prop(prop_id)
            .filter(|p| !p.withdrawn && !self.props.is_removed(prop_id))
            .ok_or_else(|| KernelError::props("道具不存在或已被移除"))?;
        ensure!(
            self.actors
                .get(actor)
                .is_some_and(|a| a.locus.locale == prop.locale)
                || self.inventory.carried_by(prop_id, actor),
            KernelError::props("只能在道具所在处所或随身处理归属")
        );
        ensure!(claimable(prop), KernelError::props("这件东西不能认领"));
        let owner = self.props.owner(prop_id);
        let (release, to) = match verb {
            BuiltinVerb::Claim => {
                ensure!(owner.is_none(), KernelError::props("这件东西已经有主"));
                (false, None)
            }
            BuiltinVerb::Release => {
                ensure!(
                    owner == Some(actor),
                    KernelError::props("只能放弃自己名下的东西")
                );
                ensure!(
                    draft.recipient.is_none(),
                    KernelError::props("放弃不填 recipient")
                );
                (true, None)
            }
            BuiltinVerb::Transfer => {
                ensure!(
                    owner == Some(actor),
                    KernelError::props("只能转让自己名下的东西")
                );
                let to = draft
                    .recipient
                    .as_deref()
                    .ok_or_else(|| KernelError::props("转让要填 recipient"))?;
                ensure!(to != actor, KernelError::props("不能转给自己"));
                let receiver = self
                    .actors
                    .get(to)
                    .filter(|a| a.locus.locale == self.actors[actor].locus.locale)
                    .ok_or_else(|| KernelError::props("对方不在当前处所"))?;
                ensure!(
                    !receiver.needs.body.dead,
                    KernelError::props("不能转给已死的人")
                );
                (false, Some(to.to_string()))
            }
            _ => unreachable!(),
        };
        Ok(Intent::Claim {
            prop: prop_id.into(),
            release,
            to,
        })
    }

    pub(crate) fn finish_claim(&mut self, actor: &str, draft: &ActionDraft) -> Result<Vec<String>> {
        let intent = self.check_claim(actor, draft)?;
        let Intent::Claim { prop, release, to } = intent else {
            unreachable!()
        };
        if release {
            self.props.clear_owner(&prop);
            return Ok(vec![format!("放弃了对 {} 的归属", self.name_of(&prop))]);
        }
        if let Some(to) = to {
            let name = self
                .actors
                .get(&to)
                .map_or_else(|| to.clone(), |a| a.name.clone());
            self.props
                .set_owner(&prop, &to, protocol::OwnedPropSource::Gift);
            return Ok(vec![format!("把 {} 转给了 {name}", self.name_of(&prop))]);
        }
        self.props
            .set_owner(&prop, actor, protocol::OwnedPropSource::Claim);
        Ok(vec![format!("认领了 {}", self.name_of(&prop))])
    }

    pub fn owned_props(&self, actor: &str) -> Vec<protocol::OwnedPropView> {
        if !self.features.ownership {
            return vec![];
        }
        let mut groups: std::collections::BTreeMap<
            (String, String, protocol::OwnedPropSource, bool),
            (String, u32),
        > = std::collections::BTreeMap::new();
        for (id, owner) in &self.props.owners {
            if owner != actor {
                continue;
            }
            let Some(prop) = self.topo.prop(id).filter(|p| !p.withdrawn) else {
                continue;
            };
            let source = self.props.owner_source(id);
            let key = (
                prop.name.clone(),
                prop.locale.clone(),
                source,
                prop.portable,
            );
            let entry = groups.entry(key).or_insert((id.clone(), 0));
            entry.1 += 1;
        }
        groups
            .into_iter()
            .map(
                |((name, locale, source, tradable), (id, quantity))| protocol::OwnedPropView {
                    id,
                    name,
                    locale,
                    quantity,
                    source,
                    tradable,
                },
            )
            .collect()
    }

    fn name_of(&self, prop: &str) -> String {
        self.topo
            .prop(prop)
            .map_or_else(|| prop.into(), |p| p.name.clone())
    }
}
